//! The files of one turn (docs/digital-executive-v1-files.md §2): those the agent makes in it, those
//! of the message it answers, those the alarm that woke it keeps, and those a capability returns
//! in it (docs/digital-executive-v1-layer-3.md §14, step 4). A Digital Executive names them in a
//! message of a case (`case_write`, `case_tell`) or keeps them with an alarm (`task_add`); the
//! turn's answer carries the files it made and those capabilities returned that nothing took
//! (`AnswerFiles`), as many as one message carries.
//!
//! - **A file travels by the blob,** never in a message (docs/blob-annex-spec.md §1): a file the
//!   agent made is written there once, when something takes it, and the message carries its
//!   `BlobRef`. The files of the message it answers, those an alarm keeps and those a capability
//!   returns are blobs already: a capability's are waited for, as they may come from another hive.
//! - **A file a message or an alarm takes leaves the answer** (§0, point 2): the answer goes to
//!   whoever wrote, and a case is told only to its own people. Those of the message and of the
//!   alarm never go in it by themselves.
//! - **A name finds one file,** whatever its case: one it is not, or two it is, are refused, and
//!   nothing goes. A file it finds that is not in the blob yet is waited for while the blob may
//!   still get it, until the turn's one deadline (`TurnFiles::named_when_here`, `FilesDeadline`);
//!   one past the days the blob keeps a file is gone.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{NaiveDate, Utc};
use fluxbee_sdk::blob::{
    BlobConfig, BlobRef, BlobToolkit, ResolveRetryConfig, BLOB_ACTIVE_RETAIN_DAYS,
};
use serde_json::{json, Value};

use crate::errors::{AiSdkError, Result};
use crate::function_calling::ToolErrorCode;
use crate::output::AiUserArtifact;
use crate::tasks_tools::tool_error;
use crate::turn_origin::TurnOrigin;

/// The files one message carries at most: a turn's answer, or a message of a case. Its channel's IO
/// sends them in one message.
pub const MESSAGE_FILES_MAX: usize = 8;

/// How long a turn waits for files not yet in its hive's blob, past the 11 to 14 s Syncthing takes
/// between two hives (docs/digital-executive-v1-files.md §6): from its start for the files it
/// starts with (`FilesDeadline`), and from a capability's answer for the files that answer returns
/// (docs/digital-executive-v1-layer-3.md §14, step 4).
pub const FILES_WAIT: Duration = Duration::from_secs(20);

/// When a turn stops waiting for the files it starts with that are not in its hive's blob yet:
/// `FILES_WAIT` after it starts. One deadline for all its waits, so a file that never comes is
/// waited for once in a turn (FINDINGS A-502): those of the message it answers
/// (`ModelInputOptions::blob_wait`), those of a capability's later result, those a tool names
/// (`TurnFiles::named_when_here`) and the blobs ai.generic's `read_blob` reads. Past it, a file is
/// looked for once. A capability asked in the turn returns files of its own, waited for
/// `FILES_WAIT` from its answer (`TurnFiles::join_returned`).
#[derive(Debug, Clone, Copy)]
pub struct FilesDeadline(Instant);

impl FilesDeadline {
    /// The deadline `wait` from now.
    pub fn after(wait: Duration) -> Self {
        Self(Instant::now() + wait)
    }

    /// The time left until it: none once it passed.
    pub fn left(&self) -> Duration {
        self.0.saturating_duration_since(Instant::now())
    }
}

impl Default for FilesDeadline {
    /// The deadline of a turn that starts now: `FILES_WAIT` from now.
    fn default() -> Self {
        Self::after(FILES_WAIT)
    }
}

/// What the tools that take `files` name their refusals with (their cards' `errors`).
const NO_SUCH_FILE: &str = "no_such_file";
const TWO_FILES_NAMED: &str = "two_files_named";
const FILE_GONE: &str = "file_gone";
const FILE_NOT_HERE: &str = "file_not_here";
const FILE_NOT_WRITTEN: &str = "file_not_written";

const NO_SUCH_FILE_MEANING: &str = "A name in `files` is no file of your turn: the message names \
    those it has. Nothing was done.";

const TWO_FILES_NAMED_MEANING: &str = "Two files of your turn have a name in `files`: make yours \
    again with another name, or forward the message whole. Nothing was done.";

const FILE_GONE_MEANING: &str = "A file in `files` is no longer kept: the blob keeps a file 30 \
    days. Nothing was done: tell whoever asked.";

const FILE_NOT_HERE_MEANING: &str = "A file in `files` is not here yet: it may still be on its way \
    from another hive. Nothing was done: try again in a while, and if it has not come, tell whoever \
    asked.";

const FILE_NOT_WRITTEN_MEANING: &str = "A file you made could not be written to go. Nothing was \
    done; `retryable` says whether trying again may help.";

/// What `TurnFiles::keep` did with a file.
#[derive(Debug, PartialEq, Eq)]
pub enum KeptFile {
    /// It goes after the files the turn made before it.
    Added,
    /// It took the place of the turn's file of the same name: one turn never makes a name twice,
    /// and the new file takes no other place. It goes in the answer unless something takes it
    /// again.
    Replaced,
    /// It was dropped: the turn made `MESSAGE_FILES_MAX` files already, or its answer carries as
    /// many with those capabilities returned.
    Full,
}

/// A file the agent made in the turn.
struct MadeFile {
    file: AiUserArtifact,
    /// Its blob, once a message or an alarm took it: it is written once, whatever takes it after.
    blob: Option<BlobRef>,
    /// Whether it left the answer: a message or an alarm took it, or the answer did.
    taken: bool,
}

/// A file a capability returned in the turn, once in the blob.
struct ReturnedFile {
    blob: BlobRef,
    /// Whether it is out of the answer: a message or an alarm took it, the answer did, or the
    /// answer had no room for it when it came.
    taken: bool,
}

/// The files of one turn: those its tools make (`keep`); those of the message it answers,
/// `text/v1`'s attachments; on the turn a task is due in, those its alarm kept; and those
/// capabilities returned in it (`join_returned`), or, on a capability's result that comes later,
/// its attachments (`TurnOrigin::returned`). The answer carries those made and those returned that
/// no message or alarm took (`take`). A file generator keeps its file here and answers the model
/// only the file's name, type and size, so the bytes never go back into the model's context
/// (FINDINGS A-98, A-99).
pub struct TurnFiles {
    made: Mutex<Vec<MadeFile>>,
    received: Vec<BlobRef>,
    held: Vec<BlobRef>,
    /// The files capabilities returned in the turn, once in the blob.
    returned: Mutex<Vec<ReturnedFile>>,
    /// The blob store a made file is written to when something takes it, and where a returned
    /// one is waited for: the node's own.
    blob: BlobConfig,
    /// When the turn stops waiting for its files not in the blob yet (`FilesDeadline`): those of
    /// its message, of its alarm and of a capability's later result, that a tool names.
    due: FilesDeadline,
}

impl Default for TurnFiles {
    fn default() -> Self {
        Self::new(Vec::new(), Vec::new())
    }
}

/// The files of a turn's answer (`TurnFiles::take`): those it made, which the answer writes to the
/// blob, and those capabilities returned, in the blob already (docs/digital-executive-v1-layer-3.md
/// §14, step 4). `MESSAGE_FILES_MAX` at most in all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnswerFiles {
    /// The files the turn made that nothing took, in the order they were made.
    pub made: Vec<AiUserArtifact>,
    /// The files capabilities returned that nothing took, in the order they came.
    pub returned: Vec<BlobRef>,
}

impl AnswerFiles {
    /// Whether the answer carries no file.
    pub fn is_empty(&self) -> bool {
        self.made.is_empty() && self.returned.is_empty()
    }

    /// Their names, those made first.
    pub fn names(&self) -> Vec<&str> {
        self.made
            .iter()
            .map(|file| file.filename.as_str())
            .chain(
                self.returned
                    .iter()
                    .map(|file| file.filename_original.as_str()),
            )
            .collect()
    }
}

/// What `TurnFiles::join_returned` did with the files a capability returned.
#[derive(Debug)]
pub(crate) struct JoinedFiles {
    /// Those in the blob, files of the turn from now on, each name once.
    pub(crate) arrived: Vec<BlobRef>,
    /// Those that did not arrive: no files of the turn.
    pub(crate) missing: Vec<BlobRef>,
    /// Those of `arrived` the answer has no room for (`MESSAGE_FILES_MAX` in all): only a message
    /// that names them sends them.
    pub(crate) left_out: Vec<BlobRef>,
}

/// The files `TurnFiles::named` found: their blobs, in the order named, and which of them the turn
/// made. Those and the ones capabilities returned leave the answer once they went
/// (`TurnFiles::took`).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct NamedFiles {
    pub(crate) blobs: Vec<BlobRef>,
    made: Vec<String>,
}

impl NamedFiles {
    /// What a message's answer and its case's line add for its files: `, with pedido.pdf and
    /// remito.pdf`; nothing for none.
    pub(crate) fn with_part(&self) -> String {
        if self.blobs.is_empty() {
            return String::new();
        }
        format!(", with {}", self.listed())
    }

    /// Their names: `a.pdf`, `a.pdf and b.pdf`, `a.pdf, b.pdf and c.pdf`.
    pub(crate) fn listed(&self) -> String {
        listed(&self.blobs)
    }
}

/// The names of `blobs`, as a sentence lists them.
fn listed(blobs: &[BlobRef]) -> String {
    let names = blobs
        .iter()
        .map(|blob| blob.filename_original.trim())
        .collect::<Vec<_>>();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Whether two names name the same file: as written, but for spaces around them and case.
fn same_name(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// Puts `file` last in `files`, taking out the file of its name there was.
fn put_by_name(files: &mut Vec<BlobRef>, file: BlobRef) {
    files.retain(|earlier| !same_name(&earlier.filename_original, &file.filename_original));
    files.push(file);
}

/// The files of `files` that are not in `blob` after waiting `wait` at most for all of them, each
/// looked for every half second as `read_blob` looks for a blob (`ResolveRetryConfig::steady`): a
/// file from another hive comes by Syncthing in 11 to 14 s (docs/digital-executive-v1-files.md §6).
/// Past `wait`, each is looked for once. A ref that is no blob's is one of them; all are, when the
/// store cannot be opened.
pub async fn wait_for_files(blob: &BlobConfig, files: &[BlobRef], wait: Duration) -> Vec<BlobRef> {
    let Ok(store) = BlobToolkit::new(blob.clone()) else {
        return files.to_vec();
    };
    let until = Instant::now() + wait;
    let mut missing = Vec::new();
    for file in files {
        let retry = ResolveRetryConfig::steady(until.saturating_duration_since(Instant::now()));
        if store.resolve_with_retry(file, retry).await.is_err() {
            missing.push(file.clone());
        }
    }
    missing
}

/// Whether a file of `spool_day` is past the days the blob keeps one, on `today`
/// (`BLOB_ACTIVE_RETAIN_DAYS`): its GC may have let it go, by the file's time, which is its day's.
/// Before them, a file not in the blob may still come. A day that is no date is past them: no
/// blob is found by it.
fn past_its_days(spool_day: &str, today: NaiveDate) -> bool {
    match NaiveDate::parse_from_str(spool_day.trim(), "%Y-%m-%d") {
        Ok(day) => today.signed_duration_since(day).num_days() >= BLOB_ACTIVE_RETAIN_DAYS as i64,
        Err(_) => true,
    }
}

/// The names of `names`, trimmed, each once, in the order first named.
fn wanted(names: &[String]) -> Vec<&str> {
    let mut wanted: Vec<&str> = Vec::new();
    for name in names.iter().map(|name| name.trim()) {
        if !wanted.iter().any(|earlier| same_name(earlier, name)) {
            wanted.push(name);
        }
    }
    wanted
}

impl TurnFiles {
    /// The files of a turn whose message carries `received`, woken by an alarm that kept `held`.
    pub fn new(received: Vec<BlobRef>, held: Vec<BlobRef>) -> Self {
        Self {
            made: Mutex::default(),
            received,
            held,
            returned: Mutex::default(),
            blob: BlobConfig::default(),
            due: FilesDeadline::default(),
        }
    }

    /// The files of the turn `origin` comes from: its message's, those its alarm kept, and, on a
    /// capability's result that comes later, those it returned (`join`).
    pub fn of_turn(origin: &TurnOrigin) -> Self {
        let files = Self::new(origin.received.clone(), origin.held.clone());
        let (joined, left_out) = files.join(origin.returned.clone());
        if !left_out.is_empty() {
            // Their number alone: their names and blobs are the permission to read them
            // (FINDINGS A-106).
            tracing::warn!(
                files = joined.len(),
                left_out = left_out.len(),
                max = MESSAGE_FILES_MAX,
                "a capability's result carries more files than one answer does: those past it go \
                 only by name"
            );
        }
        files
    }

    /// These files, a made one written to `blob` when something takes it: a test's store.
    pub fn in_blob(mut self, blob: BlobConfig) -> Self {
        self.blob = blob;
        self
    }

    /// These files, waited for until `due`: the deadline of the turn, which started with its
    /// message or its task's fire, before these files were gathered (`FilesDeadline`).
    pub fn due_by(mut self, due: FilesDeadline) -> Self {
        self.due = due;
        self
    }

    /// When the turn stops waiting for its files (`FilesDeadline`): ai.generic's `read_blob` waits
    /// for a blob until then too.
    pub fn due(&self) -> FilesDeadline {
        self.due
    }

    /// The files made, whatever a call that panicked holding them left.
    fn made(&self) -> MutexGuard<'_, Vec<MadeFile>> {
        self.made
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The files returned so far, whatever a call that panicked holding them left.
    fn returned(&self) -> MutexGuard<'_, Vec<ReturnedFile>> {
        self.returned
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Joins `files`, which a capability returned in this turn, to the turn's
    /// (docs/digital-executive-v1-layer-3.md §14, step 4): each is waited for in the blob, `wait`
    /// at most for all of them (`wait_for_files`), and those that arrived are the turn's from now
    /// on (`join`).
    pub(crate) async fn join_returned(&self, files: Vec<BlobRef>, wait: Duration) -> JoinedFiles {
        let missing = wait_for_files(&self.blob, &files, wait).await;
        let arrived = files
            .into_iter()
            .filter(|file| !missing.contains(file))
            .collect();
        let (arrived, left_out) = self.join(arrived);
        JoinedFiles {
            arrived,
            missing,
            left_out,
        }
    }

    /// Joins `files`, a capability's, in the blob, to the turn's: each name once, a file of a name
    /// returned before in the earlier one's place, as a file made again under its name is (`keep`).
    /// The answer carries each unless something takes it, while it has room, `MESSAGE_FILES_MAX`
    /// in all with those made; the ones past it stay out of the answer, files of the turn a
    /// message may name. Gives back those joined and, of them, those the answer leaves out.
    fn join(&self, files: Vec<BlobRef>) -> (Vec<BlobRef>, Vec<BlobRef>) {
        let mut joined = Vec::new();
        for file in files {
            put_by_name(&mut joined, file);
        }
        let made = self.made().iter().filter(|made| !made.taken).count();
        let mut returned = self.returned();
        returned.retain(|earlier| {
            !joined
                .iter()
                .any(|file| same_name(&file.filename_original, &earlier.blob.filename_original))
        });
        let carried = made + returned.iter().filter(|earlier| !earlier.taken).count();
        let mut room = MESSAGE_FILES_MAX.saturating_sub(carried);
        let mut left_out = Vec::new();
        for file in &joined {
            let taken = room == 0;
            if taken {
                left_out.push(file.clone());
            } else {
                room -= 1;
            }
            returned.push(ReturnedFile {
                blob: file.clone(),
                taken,
            });
        }
        (joined, left_out)
    }

    /// Keeps `file`, made in this turn (`KeptFile`).
    pub fn keep(&self, file: AiUserArtifact) -> KeptFile {
        let returned = self
            .returned()
            .iter()
            .filter(|returned| !returned.taken)
            .count();
        let mut made = self.made();
        let fresh = |file| MadeFile {
            file,
            blob: None,
            taken: false,
        };
        if let Some(earlier) = made
            .iter_mut()
            .find(|earlier| earlier.file.filename == file.filename)
        {
            *earlier = fresh(file);
            return KeptFile::Replaced;
        }
        let carried = made.iter().filter(|made| !made.taken).count() + returned;
        if made.len() >= MESSAGE_FILES_MAX || carried >= MESSAGE_FILES_MAX {
            return KeptFile::Full;
        }
        made.push(fresh(file));
        KeptFile::Added
    }

    /// The files of the turn's answer (`AnswerFiles`): those made and those capabilities returned
    /// that nothing took, in the order they were made and came, `MESSAGE_FILES_MAX` at most in all,
    /// those made first. Each is given once: the answer takes it.
    pub fn take(&self) -> AnswerFiles {
        let made = self
            .made()
            .iter_mut()
            .filter(|made| !made.taken)
            .map(|made| {
                made.taken = true;
                made.file.clone()
            })
            .collect::<Vec<_>>();
        let room = MESSAGE_FILES_MAX.saturating_sub(made.len());
        let returned = self
            .returned()
            .iter_mut()
            .filter(|returned| !returned.taken)
            .take(room)
            .map(|returned| {
                returned.taken = true;
                returned.blob.clone()
            })
            .collect();
        AnswerFiles { made, returned }
    }

    /// `named`, once the files `names` names that may still come are in the blob, until the turn's
    /// deadline at most for all of them (`FilesDeadline`, `wait_for_files`): a file of a message
    /// from another hive comes by Syncthing in 11 to 14 s (docs/digital-executive-v1-files.md §6).
    /// Those are the files of the message, of the alarm and of capabilities that a name alone
    /// finds, within the days the blob keeps a file (`on_their_way`); one that does not come is
    /// refused, `file_not_here`, and nothing goes. The turn waited for its message's files before
    /// the model read them, so past the deadline one that did not come is looked for once
    /// (FINDINGS A-502).
    pub(crate) async fn named_when_here(
        &self,
        tool: &str,
        names: &[String],
    ) -> Result<std::result::Result<NamedFiles, Value>> {
        let awaited = self.on_their_way(names);
        if !awaited.is_empty() {
            wait_for_files(&self.blob, &awaited, self.due.left()).await;
        }
        self.named(tool, names)
    }

    /// The files `names` names that are not in the blob but may still come: each one of the
    /// message, of the alarm or of a capability that its name alone finds (no file the turn made
    /// has it, nor another), not past the days the blob keeps a file (`past_its_days`). None past
    /// `MESSAGE_FILES_MAX` names, which `named` refuses.
    fn on_their_way(&self, names: &[String]) -> Vec<BlobRef> {
        let wanted = wanted(names);
        if wanted.is_empty() || wanted.len() > MESSAGE_FILES_MAX {
            return Vec::new();
        }
        let Ok(blob) = BlobToolkit::new(self.blob.clone()) else {
            return Vec::new();
        };
        let returned = self
            .returned()
            .iter()
            .map(|returned| returned.blob.clone())
            .collect::<Vec<_>>();
        let made = self.made();
        let today = Utc::now().date_naive();
        let mut awaited: Vec<BlobRef> = Vec::new();
        for name in wanted {
            if made.iter().any(|made| same_name(&made.file.filename, name)) {
                continue;
            }
            if let [one] = self.theirs(&returned, name).as_slice() {
                if !blob.exists(one) && !past_its_days(&one.spool_day, today) {
                    awaited.push((*one).clone());
                }
            }
        }
        awaited
    }

    /// The files of the message, those of the alarm and those capabilities `returned` that are
    /// named `name`, each blob once.
    fn theirs<'a>(&'a self, returned: &'a [BlobRef], name: &str) -> Vec<&'a BlobRef> {
        let mut theirs: Vec<&BlobRef> = Vec::new();
        for found in self
            .received
            .iter()
            .chain(&self.held)
            .chain(returned)
            .filter(|found| same_name(&found.filename_original, name))
        {
            if !theirs
                .iter()
                .any(|earlier| earlier.blob_name == found.blob_name)
            {
                theirs.push(found);
            }
        }
        theirs
    }

    /// The files `names` names, each once, in the order named (`NamedFiles`): a file made in this
    /// turn, written to the blob now if nothing wrote it yet; one of the message the turn answers;
    /// one its alarm kept; one a capability returned in it. Or `tool`'s refusal, and nothing goes:
    /// `no_such_file`, `two_files_named`, `file_gone`, `file_not_here`, `file_not_written`. Past
    /// `MESSAGE_FILES_MAX` names, an argument error. A file not in the blob is refused at once:
    /// `named_when_here` waits for those that may still come.
    pub(crate) fn named(
        &self,
        tool: &str,
        names: &[String],
    ) -> Result<std::result::Result<NamedFiles, Value>> {
        let wanted = wanted(names);
        if wanted.len() > MESSAGE_FILES_MAX {
            return Err(AiSdkError::Protocol(format!(
                "{tool}: `files` names {} files, past the {MESSAGE_FILES_MAX} one message carries",
                wanted.len()
            )));
        }
        let mut named = NamedFiles::default();
        if wanted.is_empty() {
            return Ok(Ok(named));
        }
        let blob = match BlobToolkit::new(self.blob.clone()) {
            Ok(blob) => blob,
            Err(err) => return Ok(Err(not_written(tool, &err.to_string()))),
        };
        let returned = self
            .returned()
            .iter()
            .map(|returned| returned.blob.clone())
            .collect::<Vec<_>>();
        let mut made = self.made();
        let today = Utc::now().date_naive();
        for name in wanted {
            let ours = made
                .iter()
                .position(|made| same_name(&made.file.filename, name));
            let theirs = self.theirs(&returned, name);
            match (ours, theirs.as_slice()) {
                (None, []) => return Ok(Err(self.no_such_file(tool, name, &made, &returned))),
                (Some(_), [_, ..]) | (None, [_, _, ..]) => {
                    return Ok(Err(tool_error(
                        tool,
                        TWO_FILES_NAMED,
                        &format!(
                            "two files of your turn are named {name:?}: make yours again with \
                             another name, or forward the message whole. Nothing was done."
                        ),
                        false,
                    )))
                }
                (None, [one]) => {
                    if !blob.exists(one) {
                        return Ok(Err(if past_its_days(&one.spool_day, today) {
                            tool_error(
                                tool,
                                FILE_GONE,
                                &format!(
                                    "{name:?} is no longer kept: the blob keeps a file 30 days. \
                                     Nothing was done: tell whoever asked."
                                ),
                                false,
                            )
                        } else {
                            tool_error(
                                tool,
                                FILE_NOT_HERE,
                                &format!(
                                    "{name:?} is not here yet: it may still be on its way from \
                                     another hive. Nothing was done: try again in a while, and \
                                     if it has not come, tell whoever asked."
                                ),
                                true,
                            )
                        }));
                    }
                    named.blobs.push((*one).clone());
                }
                (Some(at), []) => {
                    let file = &mut made[at];
                    let written = match file.blob.clone() {
                        Some(written) => written,
                        None => {
                            let written = blob
                                .put_bytes(&file.file.bytes, &file.file.filename, &file.file.mime)
                                .and_then(|written| blob.promote(&written).map(|()| written));
                            match written {
                                Ok(written) => {
                                    file.blob = Some(written.clone());
                                    written
                                }
                                Err(err) => return Ok(Err(not_written(tool, &err.to_string()))),
                            }
                        }
                    };
                    named.made.push(file.file.filename.clone());
                    named.blobs.push(written);
                }
            }
        }
        Ok(Ok(named))
    }

    /// The files of `named` went in a message, or an alarm keeps them: those the turn made and
    /// those capabilities returned leave its answer.
    pub(crate) fn took(&self, named: &NamedFiles) {
        for made in self.made().iter_mut() {
            if named.made.contains(&made.file.filename) {
                made.taken = true;
            }
        }
        for returned in self.returned().iter_mut() {
            if named
                .blobs
                .iter()
                .any(|blob| blob.blob_name == returned.blob.blob_name)
            {
                returned.taken = true;
            }
        }
    }

    /// `tool`'s refusal of `name`, which no file of the turn has, naming those it has: `made`, its
    /// message's, its alarm's and those capabilities `returned`.
    fn no_such_file(
        &self,
        tool: &str,
        name: &str,
        made: &[MadeFile],
        returned: &[BlobRef],
    ) -> Value {
        let names = made
            .iter()
            .map(|made| made.file.filename.as_str())
            .chain(
                self.received
                    .iter()
                    .chain(&self.held)
                    .chain(returned)
                    .map(|blob| blob.filename_original.as_str()),
            )
            .collect::<Vec<_>>();
        let has = if names.is_empty() {
            "your turn has no file".to_string()
        } else {
            format!("its files are {}", names.join(", "))
        };
        tool_error(
            tool,
            NO_SUCH_FILE,
            &format!("no file of your turn is named {name:?}: {has}. Nothing was done."),
            false,
        )
    }
}

/// `tool`'s refusal of a made file the blob did not take, for `why`.
fn not_written(tool: &str, why: &str) -> Value {
    tool_error(
        tool,
        FILE_NOT_WRITTEN,
        &format!("a file you made could not be written to go: {why}. Nothing was done."),
        true,
    )
}

/// A card's `files` input, `description` saying what they are for.
pub(crate) fn files_input(description: &str) -> Value {
    json!({
        "type": "array",
        "items": {"type": "string", "minLength": 1},
        "maxItems": MESSAGE_FILES_MAX,
        "description": description
    })
}

/// The refusals of a tool that takes `files`, for its card.
pub(crate) fn files_errors() -> Vec<ToolErrorCode> {
    vec![
        ToolErrorCode::new(NO_SUCH_FILE, NO_SUCH_FILE_MEANING),
        ToolErrorCode::new(TWO_FILES_NAMED, TWO_FILES_NAMED_MEANING),
        ToolErrorCode::new(FILE_GONE, FILE_GONE_MEANING),
        ToolErrorCode::new(FILE_NOT_HERE, FILE_NOT_HERE_MEANING),
        ToolErrorCode::new(FILE_NOT_WRITTEN, FILE_NOT_WRITTEN_MEANING),
    ]
}

/// What the turn of a due task reads of what its alarm kept (docs/digital-executive-v1-files.md
/// §3): its files by name, and the message it forwards. None when it kept nothing.
pub fn alarm_kept_prompt_block(origin: &TurnOrigin) -> Option<String> {
    let mut lines = Vec::new();
    if !origin.held.is_empty() {
        lines.push(format!(
            "This alarm keeps files for this turn: {}. Nothing goes by itself: to send one, name \
             it in `files` of case_write or case_tell. Moved (task_move), the alarm keeps them.",
            listed(&origin.held)
        ));
    }
    if let Some(forwardable) = origin.forwardable.as_ref().filter(|_| origin.due.is_some()) {
        lines.push(format!(
            "This alarm keeps the message of {} to forward: case_write or case_tell with \
             `forward` sends it.",
            forwardable.writer
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn blob_root(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "fluxbee-turn-files-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    fn store(root: &Path) -> BlobConfig {
        BlobConfig {
            blob_root: root.to_path_buf(),
            ..BlobConfig::default()
        }
    }

    /// A file of a message, written to the blob under `root` as its IO writes it.
    fn received(root: &Path, name: &str, bytes: &[u8]) -> BlobRef {
        let blob = BlobToolkit::new(store(root)).expect("a blob store");
        let written = blob.put_bytes(bytes, name, "application/pdf").expect("put");
        blob.promote(&written).expect("promote");
        written
    }

    fn made(name: &str) -> AiUserArtifact {
        AiUserArtifact::new(b"month,sales\n".to_vec(), "text/csv", name)
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn code(refusal: &Value) -> &str {
        refusal["error_code"].as_str().unwrap_or_default()
    }

    /// The spool day `days` days before today's.
    fn days_ago(days: u64) -> String {
        (Utc::now().date_naive() - chrono::Days::new(days))
            .format("%F")
            .to_string()
    }

    /// §2: a name finds a file the turn made, one of its message, or one its alarm kept, whatever its
    /// case and once however often named; a made one is written once, and leaves the answer when
    /// it went.
    #[test]
    fn a_name_finds_one_file_of_the_turn() {
        let root = blob_root("find");
        let pedido = received(&root, "pedido.pdf", b"%PDF-1.7 pedido");
        let remito = received(&root, "remito.pdf", b"%PDF-1.7 remito");
        let files =
            TurnFiles::new(vec![pedido.clone()], vec![remito.clone()]).in_blob(store(&root));
        assert_eq!(files.keep(made("ventas.csv")), KeptFile::Added);
        assert_eq!(files.keep(made("resumen.csv")), KeptFile::Added);

        let named = files
            .named(
                "case_write",
                &names(&[" Ventas.CSV", "pedido.pdf", "ventas.csv", "remito.pdf"]),
            )
            .expect("arguments")
            .expect("found");
        assert_eq!(
            named
                .blobs
                .iter()
                .map(|blob| blob.filename_original.as_str())
                .collect::<Vec<_>>(),
            ["ventas.csv", "pedido.pdf", "remito.pdf"]
        );
        assert_eq!(named.blobs[1], pedido);
        assert_eq!(named.blobs[2], remito);
        assert!(BlobToolkit::new(store(&root))
            .expect("blob")
            .exists(&named.blobs[0]));
        assert_eq!(
            named.with_part(),
            ", with ventas.csv, pedido.pdf and remito.pdf"
        );
        // Written once, whatever takes it after.
        let again = files
            .named("case_tell", &names(&["ventas.csv"]))
            .expect("arguments")
            .expect("found");
        assert_eq!(again.blobs[0], named.blobs[0]);

        // Until it went, the answer has it; then only the file nothing took. The message's file
        // and the alarm's never go in it.
        files.took(&named);
        let answer = files.take();
        assert_eq!(
            answer
                .made
                .iter()
                .map(|file| file.filename.as_str())
                .collect::<Vec<_>>(),
            ["resumen.csv"]
        );
        assert!(answer.returned.is_empty());
        assert!(files.take().is_empty());
        // Made again, it is a new file: the answer has it, unless something takes it again.
        assert_eq!(files.keep(made("ventas.csv")), KeptFile::Replaced);
        assert_eq!(files.take().made.len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// §2: a name that is no file of the turn, or that names two, is refused, naming the turn's
    /// files; a kept file not in the blob is not here yet within the days the blob keeps one, which
    /// trying again may mend, and gone past them (A-500); past eight names, an argument error.
    #[test]
    fn a_name_that_finds_none_or_two_is_refused() {
        let root = blob_root("refused");
        let pedido = received(&root, "pedido.pdf", b"%PDF-1.7 pedido");
        let other = received(&root, "pedido.pdf", b"%PDF-1.7 another");
        let files = TurnFiles::new(vec![pedido.clone()], Vec::new()).in_blob(store(&root));
        files.keep(made("ventas.csv"));

        let refusal = files
            .named("case_write", &names(&["factura.pdf"]))
            .expect("arguments")
            .expect_err("refused");
        assert_eq!(code(&refusal), NO_SUCH_FILE);
        let message = refusal["message"].as_str().expect("message");
        assert!(message.contains("ventas.csv, pedido.pdf"), "{message}");
        assert_eq!(
            code(
                &TurnFiles::default()
                    .named("task_add", &names(&["x.pdf"]))
                    .expect("arguments")
                    .expect_err("refused")
            ),
            NO_SUCH_FILE
        );

        files.keep(made("pedido.pdf"));
        let refusal = files
            .named("case_write", &names(&["pedido.pdf"]))
            .expect("arguments")
            .expect_err("refused");
        assert_eq!(code(&refusal), TWO_FILES_NAMED);
        let two = TurnFiles::new(vec![pedido.clone(), other], Vec::new()).in_blob(store(&root));
        assert_eq!(
            code(
                &two.named("case_tell", &names(&["pedido.pdf"]))
                    .expect("arguments")
                    .expect_err("refused")
            ),
            TWO_FILES_NAMED
        );

        let gone = BlobToolkit::new(store(&root))
            .expect("blob")
            .resolve(&pedido);
        std::fs::remove_file(gone).expect("the GC takes it");
        let kept = TurnFiles::new(Vec::new(), vec![pedido.clone()]).in_blob(store(&root));
        let refusal = kept
            .named("case_write", &names(&["pedido.pdf"]))
            .expect("arguments")
            .expect_err("refused");
        assert_eq!(code(&refusal), FILE_NOT_HERE);
        assert_eq!(refusal["retryable"], json!(true));
        let old = BlobRef {
            spool_day: days_ago(BLOB_ACTIVE_RETAIN_DAYS),
            ..pedido
        };
        let kept = TurnFiles::new(Vec::new(), vec![old]).in_blob(store(&root));
        let refusal = kept
            .named("case_write", &names(&["pedido.pdf"]))
            .expect("arguments")
            .expect_err("refused");
        assert_eq!(code(&refusal), FILE_GONE);
        assert_eq!(refusal["retryable"], json!(false));

        let nine = (0..=MESSAGE_FILES_MAX)
            .map(|at| format!("f{at}.csv"))
            .collect::<Vec<_>>();
        assert!(files.named("case_write", &nine).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A-500: a file is past its days from the 30th day after its own, when the blob's GC may let
    /// it go; before them, or on a day ahead of this hive's, a file not here may still come.
    #[test]
    fn a_file_is_past_its_days_from_the_thirtieth() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 13).expect("a day");
        assert!(!past_its_days("2026-11-14", today), "29 days");
        assert!(past_its_days("2026-11-13", today), "30 days");
        assert!(!past_its_days("2026-12-14", today), "a day ahead");
        assert!(past_its_days("13/12/2026", today), "no date");
    }

    /// A-500: a file of the message not in the blob yet is waited for, and named once it comes; one
    /// that does not come is not here yet, which trying again may mend; one past the days the blob
    /// keeps a file is gone, and not waited for. A-502: all until the turn's one deadline, past
    /// which a file is looked for once, however often it is named.
    #[tokio::test]
    async fn a_named_file_on_its_way_is_waited_for() {
        let (root, other_hive) = (blob_root("on-its-way"), blob_root("on-its-way-elsewhere"));
        let late = received(&other_hive, "pedido.pdf", b"%PDF-1.7 pedido");
        let never = received(&other_hive, "remito.pdf", b"%PDF-1.7 remito");
        let old = BlobRef {
            spool_day: days_ago(BLOB_ACTIVE_RETAIN_DAYS + 1),
            ..received(&other_hive, "factura.pdf", b"%PDF-1.7 factura")
        };
        let files = TurnFiles::new(vec![late.clone(), never, old], Vec::new())
            .in_blob(store(&root))
            .due_by(FilesDeadline::after(Duration::from_millis(1500)));
        let syncthing = {
            let (from, to, late) = (other_hive.clone(), root.clone(), late.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                arrive(&from, &to, &late);
            })
        };
        let named = files
            .named_when_here("case_write", &names(&["pedido.pdf"]))
            .await
            .expect("arguments")
            .expect("it came");
        syncthing.await.expect("Syncthing");
        assert_eq!(named.blobs, [late]);

        let started = Instant::now();
        let refusal = files
            .named_when_here("task_add", &names(&["factura.pdf"]))
            .await
            .expect("arguments")
            .expect_err("gone");
        assert_eq!(code(&refusal), FILE_GONE);
        assert!(
            started.elapsed() < Duration::from_millis(400),
            "not waited for"
        );

        let refusal = files
            .named_when_here("case_tell", &names(&["remito.pdf"]))
            .await
            .expect("arguments")
            .expect_err("it did not come");
        assert_eq!(code(&refusal), FILE_NOT_HERE);
        assert_eq!(refusal["retryable"], json!(true));
        assert!(
            files.due().left() < Duration::from_millis(100),
            "it waited until the deadline"
        );

        let started = Instant::now();
        let refusal = files
            .named_when_here("case_write", &names(&["remito.pdf"]))
            .await
            .expect("arguments")
            .expect_err("it did not come");
        assert_eq!(code(&refusal), FILE_NOT_HERE);
        assert!(
            started.elapsed() < Duration::from_millis(400),
            "past the deadline it is looked for once"
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other_hive);
    }

    /// `file`, written to another hive's blob under `from`, reaches the one under `to`, as
    /// Syncthing brings it.
    fn arrive(from: &Path, to: &Path, file: &BlobRef) {
        let source = BlobToolkit::new(store(from)).expect("blob").resolve(file);
        let target = BlobToolkit::new(store(to)).expect("blob").resolve(file);
        std::fs::create_dir_all(target.parent().expect("its folder")).expect("its folder");
        std::fs::copy(source, target).expect("Syncthing brings it");
    }

    /// Step 4 (docs/digital-executive-v1-layer-3.md §14): the files a capability returned are the
    /// turn's once in its blob, waited for, one that comes during the wait too; one that does not
    /// come is given back, and is no file of the turn. A name finds them as any file of the turn,
    /// a name returned again the later file. The answer carries those no message took.
    #[tokio::test]
    async fn a_capabilitys_files_are_the_turns_once_they_arrive() {
        let (root, other_hive) = (blob_root("returned"), blob_root("returned-elsewhere"));
        let informe = received(&root, "informe.pdf", b"%PDF-1.7 informe");
        let late = received(&other_hive, "anexo.pdf", b"%PDF-1.7 anexo");
        let never = received(&other_hive, "nunca.pdf", b"%PDF-1.7 nunca");
        let pedido = received(&root, "pedido.pdf", b"%PDF-1.7 pedido");
        let files = TurnFiles::new(vec![pedido], Vec::new()).in_blob(store(&root));
        let syncthing = {
            let (from, to, late) = (other_hive.clone(), root.clone(), late.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                arrive(&from, &to, &late);
            })
        };
        let joined = files
            .join_returned(
                vec![informe.clone(), late.clone(), never.clone()],
                Duration::from_secs(2),
            )
            .await;
        syncthing.await.expect("Syncthing");
        assert_eq!(joined.arrived, [informe.clone(), late.clone()]);
        assert_eq!(joined.missing, [never]);
        assert!(joined.left_out.is_empty());

        let named = files
            .named(
                "case_tell",
                &names(&["Informe.PDF", "anexo.pdf", "pedido.pdf"]),
            )
            .expect("arguments")
            .expect("found");
        assert_eq!(named.blobs[..2], [informe, late.clone()]);
        let refusal = files
            .named("case_write", &names(&["nunca.pdf"]))
            .expect("arguments")
            .expect_err("refused");
        assert_eq!(code(&refusal), NO_SUCH_FILE);
        let message = refusal["message"].as_str().expect("message");
        assert!(
            message.contains("pedido.pdf, informe.pdf, anexo.pdf"),
            "{message}"
        );

        // Returned again under its name, the later file; under the name of the message's, two.
        let again = received(&root, "informe.pdf", b"%PDF-1.7 informe, again");
        let other = received(&root, "pedido.pdf", b"%PDF-1.7 another pedido");
        let joined = files
            .join_returned(vec![again.clone(), other.clone()], Duration::ZERO)
            .await;
        assert_eq!((joined.arrived.len(), joined.missing.len()), (2, 0));
        let named = files
            .named("task_add", &names(&["informe.pdf"]))
            .expect("arguments")
            .expect("found");
        assert_eq!(named.blobs, [again]);
        assert_eq!(
            code(
                &files
                    .named("case_write", &names(&["pedido.pdf"]))
                    .expect("arguments")
                    .expect_err("refused")
            ),
            TWO_FILES_NAMED
        );
        // The answer carries those nothing took, in the order they came, once: a name alone takes
        // none, the message or the alarm that took it does.
        files.took(&named);
        assert_eq!(
            files.take(),
            AnswerFiles {
                made: Vec::new(),
                returned: vec![late, other],
            }
        );
        assert!(files.take().is_empty());
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&other_hive);
    }

    /// Step 4: a turn's answer carries `MESSAGE_FILES_MAX` files at most, those made and those
    /// returned. A returned file past them stays a file of the turn, out of the answer, and is
    /// given back as such; a file made past them is not made. On a capability's result that comes
    /// later, its attachments are the turn's returned files, which the answer carries.
    #[tokio::test]
    async fn the_answer_carries_eight_files_at_most_of_those_made_and_returned() {
        let root = blob_root("room");
        let files = TurnFiles::default().in_blob(store(&root));
        for at in 0..6 {
            assert_eq!(files.keep(made(&format!("f{at}.csv"))), KeptFile::Added);
        }
        let returned = (0..3)
            .map(|at| {
                received(
                    &root,
                    &format!("r{at}.pdf"),
                    format!("%PDF r{at}").as_bytes(),
                )
            })
            .collect::<Vec<_>>();
        let joined = files.join_returned(returned.clone(), Duration::ZERO).await;
        assert_eq!(joined.arrived, returned);
        assert_eq!(joined.left_out, returned[2..]);
        assert_eq!(files.keep(made("one-more.csv")), KeptFile::Full);
        let named = files
            .named("case_write", &names(&["r2.pdf"]))
            .expect("arguments")
            .expect("a file of the turn");
        assert_eq!(named.blobs, returned[2..]);
        let answer = files.take();
        assert_eq!(answer.made.len(), 6);
        assert_eq!(answer.returned, returned[..2]);

        let origin = TurnOrigin {
            returned: returned.clone(),
            ..TurnOrigin::default()
        };
        assert_eq!(TurnFiles::of_turn(&origin).take().returned, returned);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The answer's files: at most `MESSAGE_FILES_MAX` made, a name made again in the place of the
    /// first.
    #[test]
    fn a_turn_makes_at_most_eight_files() {
        let files = TurnFiles::default();
        for at in 0..MESSAGE_FILES_MAX {
            assert_eq!(files.keep(made(&format!("f{at}.csv"))), KeptFile::Added);
        }
        assert_eq!(files.keep(made("one-more.csv")), KeptFile::Full);
        assert_eq!(files.keep(made("f3.csv")), KeptFile::Replaced);
        assert_eq!(files.take().made.len(), MESSAGE_FILES_MAX);
    }
}
