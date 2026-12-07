//! A Digital Executive's own files (docs/digital-executive-v1-memory.md §2, §4, §6): `MEMORY.md`,
//! what lasts, and `EVENTS.md`, the short term, in its conscious node's own directory beside the
//! node's `config.json`, so a purge of the node takes them too.
//!
//! - **The names are fixed** (`OwnFile`), and the store builds the path: the model names only the
//!   file and never sees a path. An absent file reads as empty, and the first change makes it.
//! - **Text only:** UTF-8 with no control character but newline and tab (`invalid_text`).
//! - **Bounded as a message carries them** (§6): a file's size is its text as a JSON string
//!   (`own_file_size`), at most 12 KiB for MEMORY.md and 48 KiB for EVENTS.md, so one message holds
//!   both. A change past its bound is refused (`too_large`) and nothing is written: the ED makes
//!   room itself, and the store never drops a line by itself.
//! - **One lock per node** (`OwnFiles`), for both files and for a `CONFIG_SET`'s write (§4, §5):
//!   changes apply one at a time, in the order they come, each to the current file. Each is written
//!   to a new file in the same directory and renamed over the old one, so a crash leaves the old
//!   file or the new one, never half of one.
//! - **No earlier versions are kept:** a file is its current text. Its hash (`sha256:<hex>` of its
//!   bytes) is what a whole-file write is conditioned on (`OwnFiles::write_whole`, §5).
//! - **EVENTS.md is dated in the ED's zone** (docs/digital-executive-v1-tasks.md §2.1), which the
//!   node hands the store (`OwnFiles::set_zone`), with the zone written beside each date.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::ed_time::EdZone;
use crate::installation::sha256_hex;
use crate::{AiSdkError, Result};

/// The name of the file that holds what lasts (§2).
pub const MEMORY_FILE: &str = "MEMORY.md";

/// The name of the file that holds the short term (§2).
pub const EVENTS_FILE: &str = "EVENTS.md";

/// MEMORY.md's bound, as a message carries it (§6): about 3,000 tokens in every turn.
pub const MEMORY_FILE_BOUND: usize = 12 * 1024;

/// EVENTS.md's bound, as a message carries it (§6): about 12,000 tokens per read. With
/// MEMORY.md's, 60 KiB, within half a frame, so `CONFIG_GET`'s answer holds both.
pub const EVENTS_FILE_BOUND: usize = 48 * 1024;

/// From this share of its bound, in percent, a turn's block says how full a file is (§6).
pub const OWN_FILE_NEAR_BOUND_PERCENT: usize = 80;

// Both files fit in half a frame (128 KiB), with room for the rest of `CONFIG_GET`'s answer and
// SY.admin's envelope (§6).
const _: () = assert!(MEMORY_FILE_BOUND + EVENTS_FILE_BOUND <= 64 * 1024);

/// One of an ED's two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnFile {
    /// `MEMORY.md`: how the company works, who is who, its people's preferences.
    Memory,
    /// `EVENTS.md`: what happened that matters, what the ED promised and what it waits for.
    Events,
}

impl OwnFile {
    /// Both files, in the order they are shown.
    pub const ALL: [OwnFile; 2] = [OwnFile::Memory, OwnFile::Events];

    /// Its fixed name.
    pub fn name(self) -> &'static str {
        match self {
            OwnFile::Memory => MEMORY_FILE,
            OwnFile::Events => EVENTS_FILE,
        }
    }

    /// Its bound, as `own_file_size` measures a text.
    pub fn bound(self) -> usize {
        match self {
            OwnFile::Memory => MEMORY_FILE_BOUND,
            OwnFile::Events => EVENTS_FILE_BOUND,
        }
    }

    /// The file named `name`, exactly as `MEMORY_FILE` or `EVENTS_FILE`; None for any other name.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|file| file.name() == name)
    }

    /// Whether `bytes` reaches `OWN_FILE_NEAR_BOUND_PERCENT` of its bound: the turn's block then
    /// says the file's size (§6).
    pub fn near_bound(self, bytes: usize) -> bool {
        bytes.saturating_mul(100) >= self.bound().saturating_mul(OWN_FILE_NEAR_BOUND_PERCENT)
    }
}

/// The size `text` takes in a message (§6): its length as a JSON string, without the quotes
/// around it, so a quote, a backslash, a newline or a tab counts twice. With no control
/// characters but those two, it stays near the text's own size.
pub fn own_file_size(text: &str) -> usize {
    serde_json::to_string(text)
        .map(|json| json.len().saturating_sub(2))
        .unwrap_or(text.len())
}

/// The hash a file is known by: `sha256:<hex>` of its bytes. An absent file's is the empty text's.
pub fn own_file_hash(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

/// The first character of `text` that a file never holds: a control character other than newline
/// and tab.
fn control_character(text: &str) -> Option<char> {
    text.chars()
        .find(|c| c.is_control() && *c != '\n' && *c != '\t')
}

/// What a file holds now (§4, §5): its text, its size as a message carries it and its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFileState {
    pub file: OwnFile,
    /// Its text: empty while the file is absent.
    pub text: String,
    /// Its size, as `own_file_size` measures it, which its bound is checked against.
    pub bytes: usize,
    /// `own_file_hash` of its bytes.
    pub hash: String,
}

impl OwnFileState {
    fn of(file: OwnFile, bytes: Vec<u8>) -> Self {
        let hash = own_file_hash(&bytes);
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
        };
        Self {
            file,
            bytes: own_file_size(&text),
            text,
            hash,
        }
    }

    /// Its bound.
    pub fn bound(&self) -> usize {
        self.file.bound()
    }

    /// `{text, bytes, bound, hash}`, as `CONFIG_GET`'s `own_files` shows a file (§5).
    pub fn to_json(&self) -> Value {
        json!({
            "text": self.text,
            "bytes": self.bytes,
            "bound": self.bound(),
            "hash": self.hash,
        })
    }
}

/// One change to a file (§4), as `own_file_edit` takes it: `{"add": {"text", "under"?}}`,
/// `{"replace": {"old", "new"}}` or `{"remove": {"old"}}`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OwnFileChange {
    /// New lines at the end of the file, or at the end of the section under the heading `under`,
    /// which is made at the file's end if it is missing.
    Add {
        text: String,
        #[serde(default)]
        under: Option<String>,
    },
    /// `old`, which must appear exactly once, becomes `new`.
    Replace { old: String, new: String },
    /// `old`, which must appear exactly once, goes; when it is whole lines, their line ends go too.
    Remove { old: String },
}

impl OwnFileChange {
    /// What the change takes that is no change at all: an `add` with no text, a heading of more
    /// than one line, an empty `old`. An argument error, as a call whose arguments do not fit the
    /// tool's input is.
    fn check_arguments(&self) -> Result<()> {
        let refuse = |reason: &str| Err(AiSdkError::Protocol(reason.to_string()));
        match self {
            OwnFileChange::Add { text, under } => {
                if text.trim().is_empty() {
                    return refuse("add.text is empty: there is nothing to add");
                }
                if under.as_deref().is_some_and(|under| under.contains('\n')) {
                    return refuse("add.under is one heading, on one line");
                }
                Ok(())
            }
            OwnFileChange::Replace { old, .. } | OwnFileChange::Remove { old }
                if old.is_empty() =>
            {
                refuse("old is empty: quote the text to change, as the file has it")
            }
            OwnFileChange::Replace { .. } | OwnFileChange::Remove { .. } => Ok(()),
        }
    }

    /// The first character a file never holds in what the change writes or quotes.
    fn control_character(&self) -> Option<char> {
        match self {
            OwnFileChange::Add { text, under } => {
                control_character(text).or_else(|| under.as_deref().and_then(control_character))
            }
            OwnFileChange::Replace { old, new } => {
                control_character(old).or_else(|| control_character(new))
            }
            OwnFileChange::Remove { old } => control_character(old),
        }
    }
}

/// Why a change or a whole-file write was refused, with nothing written (§4, §5, §6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnFileRefusal {
    /// The change would take the file past its bound.
    TooLarge {
        /// The file's size now.
        bytes: usize,
        /// The size the change would reach.
        would_be: usize,
        bound: usize,
    },
    /// `old` is not in the file.
    NotFound,
    /// `old` is in the file more than once.
    NotUnique { times: usize },
    /// A text holds a control character other than newline and tab.
    InvalidText { character: char },
    /// The file's hash is no longer the one the write was based on: `hash` is the current one.
    FileChanged { hash: String },
}

impl OwnFileRefusal {
    /// Its code, as the tool's result and `CONFIG_SET`'s answer name it.
    pub fn code(&self) -> &'static str {
        match self {
            OwnFileRefusal::TooLarge { .. } => "too_large",
            OwnFileRefusal::NotFound => "not_found",
            OwnFileRefusal::NotUnique { .. } => "not_unique",
            OwnFileRefusal::InvalidText { .. } => "invalid_text",
            OwnFileRefusal::FileChanged { .. } => "FILE_CHANGED",
        }
    }

    /// What it says of `file`, and what to do (§4).
    pub fn message(&self, file: OwnFile) -> String {
        let name = file.name();
        match self {
            OwnFileRefusal::TooLarge {
                bytes,
                would_be,
                bound,
            } => format!(
                "{name} is {bytes} bytes, and this change would make it {would_be}, past its bound \
                 of {bound}: nothing was written. Make room first: remove what is closed or no \
                 longer serves, merge what repeats; then redo the change."
            ),
            OwnFileRefusal::NotFound => format!(
                "old is not in {name} now: nothing was written. Read it again and redo the change \
                 on its current text."
            ),
            OwnFileRefusal::NotUnique { times } => format!(
                "old appears {times} times in {name}: nothing was written. Read it again and quote \
                 enough of the line that it appears once."
            ),
            OwnFileRefusal::InvalidText { character } => format!(
                "the text holds the control character U+{:04X}; a file holds text only, with no \
                 control character but newline and tab: nothing was written.",
                u32::from(*character)
            ),
            OwnFileRefusal::FileChanged { hash } => format!(
                "{name} changed since it was read: its hash is now {hash}, and nothing was written. \
                 Read it again and write it from what it holds now."
            ),
        }
    }
}

/// The places `needle` starts at in `text`, overlapping ones too: `old` is unique only when no
/// other place, however it overlaps, holds it.
fn places_of(text: &str, needle: &str) -> Vec<usize> {
    let mut places = Vec::new();
    let mut from = 0;
    while from <= text.len() {
        let Some(found) = text[from..].find(needle) else {
            break;
        };
        let at = from + found;
        places.push(at);
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    places
}

/// The one place `old` starts at in `text`.
fn only_place(text: &str, old: &str) -> std::result::Result<usize, OwnFileRefusal> {
    match places_of(text, old).as_slice() {
        [] => Err(OwnFileRefusal::NotFound),
        [at] => Ok(*at),
        places => Err(OwnFileRefusal::NotUnique {
            times: places.len(),
        }),
    }
}

/// A markdown heading line's level and title: one to six `#`, a space, and a title.
fn heading_of(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_end();
    let level = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &line[level..];
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let title = rest.trim();
    (!title.is_empty()).then_some((level, title))
}

/// The title `under` names, with the `#`s it may start with, and the level it asks for.
fn wanted_heading(under: &str) -> (usize, &str) {
    let under = under.trim();
    let level = under.chars().take_while(|c| *c == '#').count();
    let title = under[level..].trim();
    let level = if (1..=6).contains(&level) { level } else { 2 };
    (level, title)
}

fn same_title(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// `text`'s lines at the end of `current`, on lines of their own.
fn append_lines(current: &str, lines: &str) -> String {
    if current.is_empty() {
        format!("{lines}\n")
    } else if current.ends_with('\n') {
        format!("{current}{lines}\n")
    } else {
        format!("{current}\n{lines}\n")
    }
}

/// `add`: `text`'s lines at the end of `current`, or at the end of the section under the heading
/// `under`, after its last line that is not blank. A section ends at the next heading of its
/// level or above. The first heading with that title, in any case and with any level, is the
/// section's; with none, the heading is made at the file's end, at the level `under` names (`##`
/// without one), after a blank line.
fn add_lines(current: &str, text: &str, under: Option<&str>) -> String {
    let lines = text.trim_matches('\n');
    let Some(under) = under.map(str::trim).filter(|under| !under.is_empty()) else {
        return append_lines(current, lines);
    };
    let (level, title) = wanted_heading(under);
    if title.is_empty() {
        return append_lines(current, lines);
    }
    let mut offset = 0;
    let numbered = current
        .split_inclusive('\n')
        .map(|line| {
            let at = offset;
            offset += line.len();
            (at, line)
        })
        .collect::<Vec<_>>();
    let Some(heading) = numbered
        .iter()
        .position(|(_, line)| heading_of(line).is_some_and(|(_, found)| same_title(found, title)))
    else {
        let made = format!("{} {title}\n{lines}\n", "#".repeat(level));
        let kept = current.trim_end_matches('\n');
        return if kept.trim().is_empty() {
            made
        } else {
            format!("{kept}\n\n{made}")
        };
    };
    let section_level = heading_of(numbered[heading].1).map_or(level, |(found, _)| found);
    let end = numbered[heading + 1..]
        .iter()
        .position(|(_, line)| heading_of(line).is_some_and(|(found, _)| found <= section_level))
        .map_or(numbered.len(), |next| heading + 1 + next);
    let last = (heading + 1..end)
        .rev()
        .find(|index| !numbered[*index].1.trim().is_empty())
        .unwrap_or(heading);
    let (at, line) = numbered[last];
    let insert_at = at + line.len();
    let mut changed = String::with_capacity(current.len() + lines.len() + 2);
    changed.push_str(&current[..insert_at]);
    if !line.ends_with('\n') {
        changed.push('\n');
    }
    changed.push_str(lines);
    changed.push('\n');
    changed.push_str(&current[insert_at..]);
    changed
}

/// `remove`: `text` without its `len` bytes at `at`. When they start a line and end it, the line
/// goes whole: its line end too, or, for the file's last line, the one before it.
fn remove_at(text: &str, at: usize, len: usize) -> String {
    let (mut start, mut end) = (at, at + len);
    let starts_line = start == 0 || text[..start].ends_with('\n');
    if starts_line && !text[start..end].ends_with('\n') {
        if text[end..].starts_with('\n') {
            end += 1;
        } else if end == text.len() && start > 0 {
            start -= 1;
        }
    }
    format!("{}{}", &text[..start], &text[end..])
}

/// The date and time the tool writes on an EVENTS.md entry (§2, FINDINGS A-405;
/// docs/digital-executive-v1-tasks.md §2.1): the node's clock in the ED's zone, to the minute, with
/// the zone beside it, `2026-11-30 12:25 (America/Argentina/Buenos_Aires)`. The software dates what
/// happens, so a turn's model writes no date of its own, and the zone written beside it keeps the
/// agent from taking one zone for another.
pub fn events_stamp(zone: EdZone, now: DateTime<Utc>) -> String {
    zone.stamp(now)
}

/// The mark that closes an entry, `[closed: what happened]` or `[closed]`, as the model writes it:
/// with no date.
const CLOSED_MARK: &str = "[closed";

/// The mark of an entry that is not closed, as the card gives it.
const OPEN_MARK: &str = "[open]";

/// How much of its open lines a turn shows (`open_events_block`), the newest: about 1,000 tokens.
const OPEN_EVENTS_MAX_BYTES: usize = 4 * 1024;

/// What the ED has open in EVENTS.md (`events`, its text), for the turn of a capability's result and
/// the one of a due task: each ends something the ED had noted, and an ED left it open and told a
/// person it was still pending (FINDINGS A-458). Its lines are as the file holds them, so the model
/// quotes one to close it without reading the file; past `OPEN_EVENTS_MAX_BYTES`, the block counts the
/// older ones. None when nothing is open.
///
/// ```text
/// What you have open in EVENTS.md:
/// - 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · [open] waiting · billing's reconcile of C-77
/// If this turn finishes one of them, close its line before you answer, with own_file_edit: nothing does that on its own.
/// ```
pub fn open_events_block(events: &str) -> Option<String> {
    let open = events
        .lines()
        .filter(|line| line.to_ascii_lowercase().contains(OPEN_MARK))
        .collect::<Vec<_>>();
    if open.is_empty() {
        return None;
    }
    let mut bytes = 0;
    let shown = open
        .iter()
        .rev()
        .take_while(|line| {
            bytes += line.len() + 1;
            bytes <= OPEN_EVENTS_MAX_BYTES
        })
        .count();
    let older = open.len() - shown;
    let first = match older {
        0 => "What you have open in EVENTS.md:".to_string(),
        _ => format!("What you have open in EVENTS.md, and {older} older in the file:"),
    };
    Some(format!(
        "{first}\n{}\nIf this turn finishes one of them, close its line before you answer, with \
         own_file_edit: nothing does that on its own.",
        open[older..].join("\n")
    ))
}

/// `text` with each undated close given `stamp`: `[closed:` becomes `[closed <stamp>:` and
/// `[closed]` becomes `[closed <stamp>]`. A close that already carries something after the mark
/// is left as it is.
fn dated_closes(text: &str, stamp: &str) -> String {
    let mut out = String::with_capacity(text.len() + stamp.len());
    let mut rest = text;
    while let Some(at) = rest.find(CLOSED_MARK) {
        let after = &rest[at + CLOSED_MARK.len()..];
        out.push_str(&rest[..at + CLOSED_MARK.len()]);
        if after.starts_with(':') || after.starts_with(']') {
            out.push(' ');
            out.push_str(stamp);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `change` as EVENTS.md takes it at `stamp` (§2, FINDINGS A-405): the tool dates the entries, not
/// the model.
/// - **An `add`:** each line it brings is an entry, written `- <stamp> · <its text>`. A bullet of its
///   own (`- ` or `* `) is dropped, and a blank line is left out.
/// - **An undated close,** in an added line or in a `replace`'s `new`, takes the stamp too
///   (`dated_closes`).
/// - **`old` and a `remove`** are as they came, since they quote the file.
fn dated_events_change(change: &OwnFileChange, stamp: &str) -> OwnFileChange {
    match change {
        OwnFileChange::Add { text, under } => {
            let lines = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let entry = line
                        .strip_prefix("- ")
                        .or_else(|| line.strip_prefix("* "))
                        .unwrap_or(line)
                        .trim_start();
                    format!("- {stamp} · {}", dated_closes(entry, stamp))
                })
                .collect::<Vec<_>>();
            OwnFileChange::Add {
                text: lines.join("\n"),
                under: under.clone(),
            }
        }
        OwnFileChange::Replace { old, new } => OwnFileChange::Replace {
            old: old.clone(),
            new: dated_closes(new, stamp),
        },
        OwnFileChange::Remove { .. } => change.clone(),
    }
}

/// `current` with `change` made, or why not.
fn apply_change(
    current: &str,
    change: &OwnFileChange,
) -> std::result::Result<String, OwnFileRefusal> {
    match change {
        OwnFileChange::Add { text, under } => Ok(add_lines(current, text, under.as_deref())),
        OwnFileChange::Replace { old, new } => {
            let at = only_place(current, old)?;
            Ok(format!(
                "{}{new}{}",
                &current[..at],
                &current[at + old.len()..]
            ))
        }
        OwnFileChange::Remove { old } => {
            let at = only_place(current, old)?;
            Ok(remove_at(current, at, old.len()))
        }
    }
}

/// Whether `next` may replace a file of `file` whose size is `bytes` now: within its bound, or no
/// larger than the file already is (a file past its bound, written by hand, may still shrink).
fn within_bound(
    file: OwnFile,
    bytes: usize,
    next: &str,
) -> std::result::Result<(), OwnFileRefusal> {
    let would_be = own_file_size(next);
    if would_be > file.bound() && would_be > bytes {
        return Err(OwnFileRefusal::TooLarge {
            bytes,
            would_be,
            bound: file.bound(),
        });
    }
    Ok(())
}

/// Writes `text` to `path` through a new file in `dir`, synced and renamed over it: a crash leaves
/// the old file or the new one. The new file is removed when any step fails.
fn write_atomically(dir: &Path, path: &Path, temp_name: &str, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(temp_name);
    let written = std::fs::File::create(&temp)
        .and_then(|mut out| {
            out.write_all(text.as_bytes())?;
            out.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// The ED's zone as the node last handed it to the store (`OwnFiles::set_zone`).
#[derive(Debug, Default)]
struct HandedZone {
    /// The personality's `timezone` as handed, trimmed, None for none; None until the node hands
    /// one.
    handed: Option<Option<String>>,
    /// The zone EVENTS.md is dated in: the handed one, or UTC.
    zone: EdZone,
}

/// An ED's two files, in its conscious node's own directory, and the node's one lock for them.
/// The node keeps one and shares it with its tools and its `CONFIG_SET` (§4, §5). It holds the
/// ED's zone too, which EVENTS.md is dated in and the node reads the ED's time in
/// (docs/digital-executive-v1-tasks.md §2).
#[derive(Debug)]
pub struct OwnFiles {
    dir: PathBuf,
    /// Every write takes it: a change, or a whole file from `CONFIG_SET`.
    lock: Mutex<()>,
    zone: std::sync::Mutex<HandedZone>,
}

impl OwnFiles {
    /// The files of the node whose own directory is `dir`: the one that holds its `config.json`.
    /// They are dated in UTC until the node hands the ED's zone (`set_zone`).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            lock: Mutex::new(()),
            zone: std::sync::Mutex::default(),
        }
    }

    /// The node's directory, where both files are.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Hands the store the ED's zone, its conscious's personality `timezone`
    /// (docs/digital-executive-v1-tasks.md §2.1): EVENTS.md is dated in it from now on. The node
    /// hands it as its definition loads and again as it changes; the same one again changes
    /// nothing and logs nothing. A zone that is no IANA name, or none, dates in UTC, written
    /// `(UTC)`, with a WARN that names the node and why; a new zone is an INFO line. Gives the zone
    /// it dates in now.
    pub fn set_zone(&self, node_name: &str, timezone: Option<&str>) -> EdZone {
        let timezone = timezone
            .map(str::trim)
            .filter(|timezone| !timezone.is_empty())
            .map(str::to_string);
        let mut current = self.zone.lock().unwrap_or_else(PoisonError::into_inner);
        if current.handed.as_ref() == Some(&timezone) {
            return current.zone;
        }
        let zone = match EdZone::named(timezone.as_deref()) {
            Ok(zone) => {
                tracing::info!(
                    node_name = %node_name,
                    zone = zone.name(),
                    "the ED's zone: EVENTS.md, the turn's time and the tasks are written in it"
                );
                zone
            }
            Err(reason) => {
                tracing::warn!(
                    node_name = %node_name,
                    timezone = ?timezone,
                    reason = %reason,
                    "the ED's personality names no IANA zone: its EVENTS.md, its turn's time and \
                     its tasks are written in UTC, (UTC)"
                );
                EdZone::UTC
            }
        };
        *current = HandedZone {
            handed: Some(timezone),
            zone,
        };
        zone
    }

    /// The ED's zone the store dates EVENTS.md in now: the one the node last handed, or UTC.
    pub fn zone(&self) -> EdZone {
        self.zone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .zone
    }

    fn path(&self, file: OwnFile) -> PathBuf {
        self.dir.join(file.name())
    }

    /// The file now. A write renames a whole new file over it, so a read never sees half of one
    /// and takes no lock.
    pub async fn read(&self, file: OwnFile) -> Result<OwnFileState> {
        let bytes = match tokio::fs::read(self.path(file)).await {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => {
                return Err(AiSdkError::Protocol(format!(
                    "{} cannot be read: {err}",
                    file.name()
                )))
            }
        };
        Ok(OwnFileState::of(file, bytes))
    }

    /// Makes `change` to the file as it is now, under the node's lock, and gives the file as
    /// written; or the refusal, with nothing written. Arguments that make no change (an `add` with
    /// no text, an empty `old`) are an error. A change to EVENTS.md is dated first, by the node's
    /// clock in the ED's zone (`dated_events_change`, FINDINGS A-405, `set_zone`).
    pub async fn change(
        &self,
        file: OwnFile,
        change: &OwnFileChange,
    ) -> Result<std::result::Result<OwnFileState, OwnFileRefusal>> {
        change.check_arguments()?;
        if let Some(character) = change.control_character() {
            return Ok(Err(OwnFileRefusal::InvalidText { character }));
        }
        let dated;
        let change = match file {
            OwnFile::Events => {
                dated = dated_events_change(change, &events_stamp(self.zone(), Utc::now()));
                &dated
            }
            OwnFile::Memory => change,
        };
        let _write = self.lock.lock().await;
        let current = self.read(file).await?;
        let next = match apply_change(&current.text, change) {
            Ok(next) => next,
            Err(refusal) => return Ok(Err(refusal)),
        };
        if let Err(refusal) = within_bound(file, current.bytes, &next) {
            return Ok(Err(refusal));
        }
        self.write(file, &next).await?;
        Ok(Ok(OwnFileState::of(file, next.into_bytes())))
    }

    /// Replaces the file whole with `text` (`CONFIG_SET`'s `own_file`, §5), under the node's lock,
    /// only while its hash is still `base_hash`; an empty `text` empties it. Gives the file as
    /// written, or the refusal, with nothing written: `FILE_CHANGED` with the current hash, or the
    /// bound's.
    pub async fn write_whole(
        &self,
        file: OwnFile,
        text: &str,
        base_hash: &str,
    ) -> Result<std::result::Result<OwnFileState, OwnFileRefusal>> {
        if let Some(character) = control_character(text) {
            return Ok(Err(OwnFileRefusal::InvalidText { character }));
        }
        let _write = self.lock.lock().await;
        let current = self.read(file).await?;
        if !current.hash.eq_ignore_ascii_case(base_hash.trim()) {
            return Ok(Err(OwnFileRefusal::FileChanged { hash: current.hash }));
        }
        if let Err(refusal) = within_bound(file, current.bytes, text) {
            return Ok(Err(refusal));
        }
        self.write(file, text).await?;
        Ok(Ok(OwnFileState::of(file, text.as_bytes().to_vec())))
    }

    /// Writes `text` as the file (`write_atomically`), off the runtime's threads.
    async fn write(&self, file: OwnFile, text: &str) -> Result<()> {
        let dir = self.dir.clone();
        let path = self.path(file);
        let temp_name = format!(".{}.{}.tmp", file.name(), uuid::Uuid::new_v4().simple());
        let text = text.to_string();
        tokio::task::spawn_blocking(move || write_atomically(&dir, &path, &temp_name, &text))
            .await
            .map_err(|err| AiSdkError::Protocol(format!("{} write stopped: {err}", file.name())))?
            .map_err(|err| {
                AiSdkError::Protocol(format!("{} cannot be written: {err}", file.name()))
            })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "fluxbee-own-files-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    fn add(text: &str, under: Option<&str>) -> OwnFileChange {
        OwnFileChange::Add {
            text: text.to_string(),
            under: under.map(str::to_string),
        }
    }

    fn replace(old: &str, new: &str) -> OwnFileChange {
        OwnFileChange::Replace {
            old: old.to_string(),
            new: new.to_string(),
        }
    }

    fn remove(old: &str) -> OwnFileChange {
        OwnFileChange::Remove {
            old: old.to_string(),
        }
    }

    #[test]
    fn the_names_are_fixed_and_the_bounds_hold_one_message() {
        assert_eq!(OwnFile::named("MEMORY.md"), Some(OwnFile::Memory));
        assert_eq!(OwnFile::named("EVENTS.md"), Some(OwnFile::Events));
        for other in [
            "memory.md",
            " MEMORY.md",
            "MEMORY",
            "../MEMORY.md",
            "NOTES.md",
            "",
        ] {
            assert_eq!(OwnFile::named(other), None, "{other:?}");
        }
        assert_eq!(OwnFile::Memory.bound(), 12_288);
        assert_eq!(OwnFile::Events.bound(), 49_152);
    }

    /// §6: a size is the text as a JSON string carries it, without its quotes.
    #[test]
    fn a_size_is_the_text_as_a_json_string() {
        assert_eq!(own_file_size(""), 0);
        assert_eq!(own_file_size("abc"), 3);
        assert_eq!(own_file_size("a\nb"), 4);
        assert_eq!(own_file_size("tab\there"), 9);
        assert_eq!(own_file_size("say \"hi\""), 10);
        assert_eq!(own_file_size("a\\b"), 4);
        // Text that is not ASCII counts its UTF-8 bytes, which JSON does not escape.
        assert_eq!(own_file_size("cotización · ok"), "cotización · ok".len());
    }

    #[test]
    fn near_the_bound_from_80_percent() {
        assert!(!OwnFile::Memory.near_bound(9_830));
        assert!(OwnFile::Memory.near_bound(9_831));
        assert!(OwnFile::Memory.near_bound(12_288));
        assert!(!OwnFile::Events.near_bound(39_321));
        assert!(OwnFile::Events.near_bound(39_322));
    }

    #[test]
    fn the_hash_is_sha256_of_the_bytes() {
        assert_eq!(
            own_file_hash(b""),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            own_file_hash(b"abc"),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn an_add_goes_at_the_end_on_lines_of_its_own() {
        assert_eq!(
            apply_change("", &add("- the boss is Ana\n\n", None)),
            Ok("- the boss is Ana\n".to_string())
        );
        assert_eq!(
            apply_change("- one", &add("- two", None)),
            Ok("- one\n- two\n".to_string())
        );
        assert_eq!(
            apply_change("- one\n", &add("- two\n- three", None)),
            Ok("- one\n- two\n- three\n".to_string())
        );
    }

    #[test]
    fn an_add_under_a_heading_ends_its_section_or_makes_it() {
        let memory = "## Who is who\n- Ana: the boss\n\n## Preferences\n- Pedro: WhatsApp\n";
        // At the end of its section, before the blank line and the next heading.
        assert_eq!(
            apply_change(memory, &add("- Juan: finance", Some("## Who is who"))),
            Ok(
                "## Who is who\n- Ana: the boss\n- Juan: finance\n\n## Preferences\n- Pedro: WhatsApp\n"
                    .to_string()
            )
        );
        // The title alone, in any case, finds it; the last section ends at the file's end.
        assert_eq!(
            apply_change(memory, &add("- Ana: by mail", Some("preferences"))),
            Ok(
                "## Who is who\n- Ana: the boss\n\n## Preferences\n- Pedro: WhatsApp\n- Ana: by mail\n"
                    .to_string()
            )
        );
        // A sub-heading belongs to its section: the section ends at a heading of its level.
        let nested = "## Who is who\n- Ana\n### Finance\n- Juan\n## Preferences\n";
        assert_eq!(
            apply_change(nested, &add("- Pedro", Some("Who is who"))),
            Ok("## Who is who\n- Ana\n### Finance\n- Juan\n- Pedro\n## Preferences\n".to_string())
        );
        // A heading with nothing under it yet.
        assert_eq!(
            apply_change("## Who is who\n", &add("- Ana", Some("## Who is who"))),
            Ok("## Who is who\n- Ana\n".to_string())
        );
        // Missing: made at the end, after a blank line, at the level asked (## without one).
        assert_eq!(
            apply_change(
                memory,
                &add(
                    "- quotes above USD 5,000 need Juan's OK",
                    Some("How the company works")
                )
            ),
            Ok(format!(
                "{memory}\n## How the company works\n- quotes above USD 5,000 need Juan's OK\n"
            ))
        );
        assert_eq!(
            apply_change("", &add("- Ana", Some("# People"))),
            Ok("# People\n- Ana\n".to_string())
        );
        // A line that only looks like a heading is none.
        assert_eq!(
            apply_change("#Who\n", &add("- Ana", Some("Who"))),
            Ok("#Who\n\n## Who\n- Ana\n".to_string())
        );
    }

    #[test]
    fn a_replace_or_a_remove_needs_old_exactly_once() {
        let events =
            "- [open] 2026-12-02 · waiting · Juan's OK\n- [open] 2026-12-01 · promised · a quote\n";
        assert_eq!(
            apply_change(
                events,
                &replace(
                    "- [open] 2026-12-01 · promised · a quote",
                    "- [closed 2026-12-03: sent] 2026-12-01 · promised · a quote"
                )
            ),
            Ok("- [open] 2026-12-02 · waiting · Juan's OK\n- [closed 2026-12-03: sent] 2026-12-01 · promised · a quote\n".to_string())
        );
        assert_eq!(
            apply_change(events, &replace("nowhere", "x")),
            Err(OwnFileRefusal::NotFound)
        );
        assert_eq!(
            apply_change(events, &replace("[open]", "[closed]")),
            Err(OwnFileRefusal::NotUnique { times: 2 })
        );
        // Overlapping places count too.
        assert_eq!(
            apply_change("aaa", &remove("aa")),
            Err(OwnFileRefusal::NotUnique { times: 2 })
        );
        assert_eq!(
            apply_change(events, &remove("nowhere")),
            Err(OwnFileRefusal::NotFound)
        );
    }

    #[test]
    fn a_remove_of_whole_lines_takes_their_line_ends() {
        let text = "- one\n- two\n- three\n";
        assert_eq!(
            apply_change(text, &remove("- two")),
            Ok("- one\n- three\n".to_string())
        );
        assert_eq!(
            apply_change(text, &remove("- two\n")),
            Ok("- one\n- three\n".to_string())
        );
        assert_eq!(
            apply_change(text, &remove("- one")),
            Ok("- two\n- three\n".to_string())
        );
        // The last line, with no line end of its own, takes the one before it.
        assert_eq!(
            apply_change("- one\n- two", &remove("- two")),
            Ok("- one".to_string())
        );
        // Part of a line leaves the rest of it.
        assert_eq!(
            apply_change(text, &remove(" two")),
            Ok("- one\n-\n- three\n".to_string())
        );
    }

    #[test]
    fn a_change_that_changes_nothing_is_an_argument_error() {
        for change in [
            add("", None),
            add("\n\n", None),
            add("- ok", Some("one\ntwo")),
            replace("", "x"),
            remove(""),
        ] {
            assert!(change.check_arguments().is_err(), "{change:?}");
        }
        assert!(add("- ok", Some("## Who is who")).check_arguments().is_ok());
        assert!(replace("a", "").check_arguments().is_ok());
    }

    /// §2: text only, newline and tab its only control characters.
    #[test]
    fn a_control_character_is_invalid_text() {
        assert_eq!(add("- a\tb\n- c", None).control_character(), None);
        assert_eq!(add("- a\rb", None).control_character(), Some('\r'));
        assert_eq!(
            add("- a", Some("## X\u{7}")).control_character(),
            Some('\u{7}')
        );
        assert_eq!(replace("a", "b\u{0}").control_character(), Some('\u{0}'));
        assert_eq!(remove("\u{1b}[0m").control_character(), Some('\u{1b}'));
        assert_eq!(control_character("a\u{85}b"), Some('\u{85}'));
        let message = OwnFileRefusal::InvalidText { character: '\r' }.message(OwnFile::Memory);
        assert!(message.contains("U+000D"), "{message}");
    }

    /// The change is read as the tool takes it: one of the three, with exactly its fields.
    #[test]
    fn a_change_reads_as_one_of_three() {
        let read = |value: Value| serde_json::from_value::<OwnFileChange>(value);
        assert_eq!(
            read(json!({"add": {"text": "- a", "under": "## X"}})).expect("add"),
            add("- a", Some("## X"))
        );
        assert_eq!(
            read(json!({"add": {"text": "- a"}})).expect("add"),
            add("- a", None)
        );
        assert_eq!(
            read(json!({"replace": {"old": "a", "new": "b"}})).expect("replace"),
            replace("a", "b")
        );
        assert_eq!(
            read(json!({"remove": {"old": "a"}})).expect("remove"),
            remove("a")
        );
        for wrong in [
            json!({}),
            json!({"add": {"text": "a"}, "remove": {"old": "a"}}),
            json!({"append": {"text": "a"}}),
            json!({"add": {"text": "a", "file": "MEMORY.md"}}),
            json!({"replace": {"old": "a"}}),
            json!("add"),
        ] {
            assert!(read(wrong.clone()).is_err(), "{wrong}");
        }
    }

    #[tokio::test]
    async fn an_absent_file_reads_empty_and_the_first_change_makes_it() {
        let dir = temp_dir("absent");
        let files = OwnFiles::new(&dir);
        let empty = files.read(OwnFile::Memory).await.expect("read");
        assert_eq!(empty.text, "");
        assert_eq!(empty.bytes, 0);
        assert_eq!(empty.bound(), MEMORY_FILE_BOUND);
        assert_eq!(empty.hash, own_file_hash(b""));
        assert_eq!(
            empty.to_json(),
            json!({"text": "", "bytes": 0, "bound": 12_288, "hash": own_file_hash(b"")})
        );

        let written = files
            .change(OwnFile::Memory, &add("- the boss is Ana", None))
            .await
            .expect("change")
            .expect("written");
        assert_eq!(written.text, "- the boss is Ana\n");
        assert_eq!(written.bytes, own_file_size("- the boss is Ana\n"));
        assert_eq!(written.hash, own_file_hash(b"- the boss is Ana\n"));
        assert_eq!(
            std::fs::read_to_string(dir.join("MEMORY.md")).expect("the file"),
            "- the boss is Ana\n"
        );
        assert_eq!(files.read(OwnFile::Memory).await.expect("read"), written);
        // The other file is still absent.
        assert!(!dir.join("EVENTS.md").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// §6: past its bound, as JSON measures it, a change is refused and nothing is written.
    #[tokio::test]
    async fn a_change_past_the_bound_is_refused_with_the_sizes() {
        let dir = temp_dir("bound");
        let files = OwnFiles::new(&dir);
        // Its line end counts twice.
        let full = format!("{}\n", "x".repeat(MEMORY_FILE_BOUND - 12));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("MEMORY.md"), &full).expect("seed");
        let before = files.read(OwnFile::Memory).await.expect("read");
        assert_eq!(before.bytes, MEMORY_FILE_BOUND - 10);

        // Eight characters and a line end fit exactly: 10 more bytes.
        let fits = files
            .change(OwnFile::Memory, &add("12345678", None))
            .await
            .expect("change")
            .expect("written");
        assert_eq!(fits.bytes, MEMORY_FILE_BOUND);

        // A quote counts twice: one byte of text is two of the bound.
        let refused = files
            .change(OwnFile::Memory, &add("\"", None))
            .await
            .expect("change")
            .expect_err("refused");
        assert_eq!(
            refused,
            OwnFileRefusal::TooLarge {
                bytes: MEMORY_FILE_BOUND,
                would_be: MEMORY_FILE_BOUND + 4,
                bound: MEMORY_FILE_BOUND
            }
        );
        assert_eq!(refused.code(), "too_large");
        let message = refused.message(OwnFile::Memory);
        assert!(message.contains("12288"), "{message}");
        assert!(message.contains("remove what is closed"), "{message}");
        assert_eq!(files.read(OwnFile::Memory).await.expect("read"), fits);

        // Making room works at the wall.
        assert!(files
            .change(OwnFile::Memory, &remove("12345678"))
            .await
            .expect("change")
            .is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_refused_change_writes_nothing() {
        let dir = temp_dir("refused");
        let files = OwnFiles::new(&dir);
        files
            .change(OwnFile::Events, &add("- [open] a\n- [open] b", None))
            .await
            .expect("change")
            .expect("written");
        let before = files.read(OwnFile::Events).await.expect("read");
        for (change, code) in [
            (replace("[open] c", "x"), "not_found"),
            (remove("[open]"), "not_unique"),
            (add("- a\u{7}", None), "invalid_text"),
        ] {
            let refusal = files
                .change(OwnFile::Events, &change)
                .await
                .expect("change")
                .expect_err("refused");
            assert_eq!(refusal.code(), code);
        }
        assert!(files.change(OwnFile::Events, &remove("")).await.is_err());
        assert_eq!(files.read(OwnFile::Events).await.expect("read"), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// §4: two turns at once each add their line, and both stay; one that changes a line another
    /// already changed gets `not_found`.
    #[tokio::test]
    async fn concurrent_changes_apply_one_at_a_time() {
        let dir = temp_dir("concurrent");
        let files = Arc::new(OwnFiles::new(&dir));
        let mut turns = tokio::task::JoinSet::new();
        for turn in 0..16 {
            let files = files.clone();
            turns.spawn(async move {
                files
                    .change(OwnFile::Memory, &add(&format!("- fact {turn}"), None))
                    .await
            });
        }
        while let Some(done) = turns.join_next().await {
            done.expect("joined").expect("change").expect("written");
        }
        let memory = files.read(OwnFile::Memory).await.expect("read");
        for turn in 0..16 {
            assert!(
                memory
                    .text
                    .lines()
                    .any(|line| line == format!("- fact {turn}")),
                "fact {turn} lost: {}",
                memory.text
            );
        }
        assert_eq!(memory.text.lines().count(), 16);

        let first = files
            .change(OwnFile::Memory, &replace("- fact 3", "- fact three"))
            .await
            .expect("change");
        let second = files
            .change(OwnFile::Memory, &replace("- fact 3", "- fact 3 (again)"))
            .await
            .expect("change");
        assert!(first.is_ok());
        assert_eq!(second, Err(OwnFileRefusal::NotFound));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// §5: a whole file only while its hash is the one read; the bound applies; empty empties it.
    #[tokio::test]
    async fn a_whole_file_is_written_only_on_the_hash_it_was_read_at() {
        let dir = temp_dir("whole");
        let files = OwnFiles::new(&dir);
        let read = files.read(OwnFile::Memory).await.expect("read");
        let written = files
            .write_whole(OwnFile::Memory, "## Who is who\n- Ana\n", &read.hash)
            .await
            .expect("write")
            .expect("written");
        assert_eq!(written.text, "## Who is who\n- Ana\n");

        // The hash read before the write is stale now.
        let stale = files
            .write_whole(OwnFile::Memory, "something else", &read.hash)
            .await
            .expect("write")
            .expect_err("refused");
        assert_eq!(
            stale,
            OwnFileRefusal::FileChanged {
                hash: written.hash.clone()
            }
        );
        assert_eq!(stale.code(), "FILE_CHANGED");
        assert!(stale.message(OwnFile::Memory).contains(&written.hash));

        let too_large = files
            .write_whole(
                OwnFile::Memory,
                &"y".repeat(MEMORY_FILE_BOUND + 1),
                &written.hash,
            )
            .await
            .expect("write")
            .expect_err("refused");
        assert_eq!(too_large.code(), "too_large");
        let invalid = files
            .write_whole(OwnFile::Memory, "a\u{0}b", &written.hash)
            .await
            .expect("write")
            .expect_err("refused");
        assert_eq!(invalid.code(), "invalid_text");
        assert_eq!(files.read(OwnFile::Memory).await.expect("read"), written);

        // The hash in any case, and an empty text empties the file.
        let emptied = files
            .write_whole(
                OwnFile::Memory,
                "",
                &written.hash.to_uppercase().replace("SHA256:", "sha256:"),
            )
            .await
            .expect("write")
            .expect("written");
        assert_eq!(emptied.text, "");
        assert_eq!(emptied.hash, own_file_hash(b""));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// §4: the new file is written beside the old one and renamed over it; nothing else stays.
    #[tokio::test]
    async fn a_write_leaves_the_file_and_nothing_else() {
        let dir = temp_dir("atomic");
        let files = OwnFiles::new(&dir);
        for line in ["- one", "- two"] {
            files
                .change(OwnFile::Memory, &add(line, None))
                .await
                .expect("change")
                .expect("written");
        }
        let names = std::fs::read_dir(&dir)
            .expect("dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["MEMORY.md"]);
        assert_eq!(
            std::fs::read_to_string(dir.join("MEMORY.md")).expect("file"),
            "- one\n- two\n"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A write that cannot rename over its file leaves what was there and no new file behind.
    #[test]
    fn a_failed_write_leaves_the_old_file_and_no_new_one() {
        let dir = temp_dir("failed-write");
        std::fs::create_dir_all(dir.join("MEMORY.md")).expect("a directory in the file's place");
        std::fs::write(dir.join("MEMORY.md").join("keep"), "kept").expect("seed");
        let failed = write_atomically(&dir, &dir.join("MEMORY.md"), ".MEMORY.md.x.tmp", "new");
        assert!(failed.is_err());
        assert!(!dir.join(".MEMORY.md.x.tmp").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("MEMORY.md").join("keep")).expect("kept"),
            "kept"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    const BUENOS_AIRES: &str = "America/Argentina/Buenos_Aires";

    /// docs/digital-executive-v1-tasks.md §2.1: the stamp is the node's clock in the ED's zone, to
    /// the minute, with the zone beside it, so an evening in Buenos Aires is dated as Buenos Aires
    /// lives it; without a zone, UTC, written `(UTC)`.
    #[test]
    fn the_events_stamp_is_the_eds_zone_to_the_minute() {
        use chrono::TimeZone as _;
        let now = Utc.with_ymd_and_hms(2026, 12, 1, 2, 59, 59).unwrap();
        let zone = EdZone::named(Some(BUENOS_AIRES)).expect("a zone");
        assert_eq!(
            events_stamp(zone, now),
            "2026-11-30 23:59 (America/Argentina/Buenos_Aires)"
        );
        assert_eq!(events_stamp(EdZone::UTC, now), "2026-12-01 02:59 (UTC)");
    }

    /// FINDINGS A-405: each line an `add` brings to EVENTS.md is dated by the tool, its own bullet
    /// dropped and a blank line left out, and an undated close takes the date too.
    #[test]
    fn an_events_add_dates_each_line_and_an_undated_close() {
        let stamp = "2026-11-30 12:25 (America/Argentina/Buenos_Aires)";
        let change = add(
            "- [open] promised · Pedro, a quote by Friday\n\n* [closed: sent] waiting · Juan's OK\n  [open] waiting · Ana's number",
            Some("## Open"),
        );
        assert_eq!(
            dated_events_change(&change, stamp),
            add(
                "- 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · [open] promised · Pedro, a quote by Friday\n\
                 - 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · [closed 2026-11-30 12:25 (America/Argentina/Buenos_Aires): sent] waiting · Juan's OK\n\
                 - 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · [open] waiting · Ana's number",
                Some("## Open"),
            )
        );
    }

    /// FINDINGS A-405: closing an entry dates its close; `old`, a dated close and a `remove` are as
    /// they came, a line dated in UTC before the zone (0.1.175) among them.
    #[test]
    fn an_events_close_is_dated_and_old_and_a_remove_are_not() {
        let stamp = "2026-12-04 09:02 (America/Argentina/Buenos_Aires)";
        assert_eq!(
            dated_events_change(
                &replace(
                    "- 2026-11-30 15:25 UTC · [open] promised · Pedro",
                    "- 2026-11-30 15:25 UTC · [closed: sent] promised · Pedro"
                ),
                stamp
            ),
            replace(
                "- 2026-11-30 15:25 UTC · [open] promised · Pedro",
                "- 2026-11-30 15:25 UTC · [closed 2026-12-04 09:02 (America/Argentina/Buenos_Aires): sent] promised · Pedro"
            )
        );
        assert_eq!(
            dated_events_change(
                &replace("[closed: a]", "[closed 2026-12-01 10:00 UTC: x] and [closed]"),
                stamp
            ),
            replace(
                "[closed: a]",
                "[closed 2026-12-01 10:00 UTC: x] and [closed 2026-12-04 09:02 (America/Argentina/Buenos_Aires)]"
            )
        );
        assert_eq!(
            dated_events_change(&remove("[closed: a]"), stamp),
            remove("[closed: a]")
        );
    }

    /// FINDINGS A-458: a turn that ends something shows the open lines as the file holds them, and
    /// past the bound the newest, with how many are left out; nothing with none open.
    #[test]
    fn the_open_lines_are_shown_as_the_file_holds_them() {
        assert_eq!(open_events_block(""), None);
        let closed = "- 2026-12-07 20:14 (UTC) · [closed 2026-12-07 20:15 (UTC): told Ana] C-99";
        assert_eq!(open_events_block(closed), None);
        let open = "- 2026-12-07 20:14 (UTC) · [open] waiting · billing's reconcile of C-77";
        assert_eq!(
            open_events_block(&format!("{closed}\n{open}\n{closed}\n")).as_deref(),
            Some(
                format!(
                    "What you have open in EVENTS.md:\n{open}\nIf this turn finishes one of them, \
                     close its line before you answer, with own_file_edit: nothing does that on \
                     its own."
                )
                .as_str()
            )
        );
        let many = (0..100)
            .map(|n| format!("- [open] {n:03} {}", "x".repeat(87)))
            .collect::<Vec<_>>();
        let block = open_events_block(&many.join("\n")).expect("a block");
        assert!(
            block.starts_with("What you have open in EVENTS.md, and 60 older in the file:\n"),
            "{block}"
        );
        assert!(!block.contains("[open] 059 ") && block.contains("[open] 060 "));
        assert!(block.contains("[open] 099 "));
    }

    /// The date of the store's EVENTS.md line, and the rest of it.
    fn dated_line(text: &str) -> (&str, &str) {
        text.strip_prefix("- ")
            .and_then(|rest| rest.split_once(" · "))
            .expect("a dated line")
    }

    /// FINDINGS A-405: the store dates what EVENTS.md takes, never MEMORY.md; in UTC, written
    /// `(UTC)`, until the node hands it the ED's zone.
    #[tokio::test]
    async fn the_store_dates_events_and_never_memory() {
        let dir = temp_dir("dated");
        let files = OwnFiles::new(&dir);
        assert_eq!(files.zone(), EdZone::UTC);
        let events = files
            .change(OwnFile::Events, &add("[open] waiting · Juan's OK", None))
            .await
            .expect("change")
            .expect("written");
        let (stamp, entry) = dated_line(&events.text);
        assert_eq!(stamp.len(), "2026-11-30 15:25 (UTC)".len(), "{stamp}");
        assert!(
            stamp.ends_with(" (UTC)") && stamp.as_bytes()[4] == b'-',
            "{stamp}"
        );
        assert_eq!(entry, "[open] waiting · Juan's OK\n");
        let memory = files
            .change(OwnFile::Memory, &add("- [closed: kept] as written", None))
            .await
            .expect("change")
            .expect("written");
        assert_eq!(memory.text, "- [closed: kept] as written\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// docs/digital-executive-v1-tasks.md §2.1: the store dates in the zone the node hands it, the
    /// zone beside each date, and the lines written before stay as they are; a zone that is no IANA
    /// name, or none, dates in UTC.
    #[tokio::test]
    async fn the_store_dates_events_in_the_zone_the_node_hands_it() {
        let dir = temp_dir("zone");
        let files = OwnFiles::new(&dir);
        files
            .change(OwnFile::Events, &add("[open] before the zone", None))
            .await
            .expect("change")
            .expect("written");
        let zone = files.set_zone("AI.ed4qm7k2xa@worker1", Some(&format!(" {BUENOS_AIRES} ")));
        assert_eq!(zone.name(), BUENOS_AIRES);
        assert_eq!(files.zone(), zone);
        // The same zone again changes nothing.
        assert_eq!(
            files.set_zone("AI.ed4qm7k2xa@worker1", Some(BUENOS_AIRES)),
            zone
        );
        let events = files
            .change(OwnFile::Events, &add("[open] in the zone", None))
            .await
            .expect("change")
            .expect("written");
        let lines = events.text.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 2);
        assert!(dated_line(lines[0]).0.ends_with(" (UTC)"), "{}", lines[0]);
        let (stamp, entry) = dated_line(lines[1]);
        assert!(
            stamp.ends_with(" (America/Argentina/Buenos_Aires)"),
            "{stamp}"
        );
        assert_eq!(entry, "[open] in the zone");

        for no_zone in [Some("Mars/Olympus"), Some("  "), None] {
            assert_eq!(
                files.set_zone("AI.ed4qm7k2xa@worker1", no_zone),
                EdZone::UTC,
                "{no_zone:?}"
            );
            assert_eq!(files.zone(), EdZone::UTC);
        }
        assert_eq!(
            files
                .set_zone("AI.ed4qm7k2xa@worker1", Some("Europe/Madrid"))
                .name(),
            "Europe/Madrid"
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
