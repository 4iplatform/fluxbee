//! An ED's cases (docs/digital-executive-v1-cases.md): the work it carries between people, in a
//! registry of its own (§2, §5). A case holds its people by ILK, its conversations as their IO gave
//! them, a log and its alarms. Nothing in it is one channel's: it serves every IO the same, and a
//! case is found by conversation and by person, whatever the channel (§0).
//!
//! The registry is one SQLite file, `cases.db`, in the conscious's own directory, kept as
//! SY.cognition keeps its state (src/bin/sy_cognition/state_store.rs): WAL, the directory 0700, and
//! the file and its sidecars 0600 from their creation. Each call is one transaction, short and
//! local, made where it is called: an ED runs up to four turns at once, and each write stays whole.
//! A call that is refused comes back as a `CaseRefusal`, and nothing of it is written.
//!
//! A case keeps the ILK it was opened under, and nobody rewrites it
//! (docs/ich-and-identifiers-v1.md §8.4): when identity merges that ILK into another, the person is
//! found by any of their names (`CasePeople`), the ILK that stays and every ILK merged into it.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use fluxbee_sdk::blob::BlobRef;
use fluxbee_sdk::{read_ilk_aliases_from_hive_id, IlkAliases};
use rusqlite::types::Value as SqlValue;
use rusqlite::{
    params, params_from_iter, Connection, OptionalExtension, Params, Row, Transaction,
    TransactionBehavior,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capabilities::CapabilityConversation;
use crate::tasks::{TaskId, TASK_ID_ALPHABET};

/// The file's name in the conscious's own directory, beside its config.json, MEMORY.md and
/// EVENTS.md (§5).
pub const CASES_FILE_NAME: &str = "cases.db";

/// The file's shape, its `PRAGMA user_version` (§5). It is raised only by additions an older reader
/// can ignore: a file of a newer shape is read as it is, with a WARN, and its shape is never
/// lowered. 2: the files and the message an alarm keeps (`case_alarm_files`,
/// docs/digital-executive-v1-files.md §3). 3: who passed a case and whom it was passed to
/// (`passed_by`, `passed_to`), docs/digital-executive-v1-layer-3.md, step 3. 4: each matter's count
/// of messages between EDs with the time of its first (`between_eds_count`, FINDINGS A-550), in
/// place of shape 3's `case_fuse`, which is dropped with what it held: nothing is migrated, and an
/// older reader makes its own table again, empty.
pub const CASES_SHAPE: i64 = 4;

/// The open cases an ED keeps (§2.5): past them no case opens (`too_many_cases`).
pub const OPEN_CASES_MAX: usize = 200;

/// The people a case holds (§2.5).
pub const CASE_PEOPLE_MAX: usize = 20;

/// The conversations a case holds (§2.5).
pub const CASE_CONVERSATIONS_MAX: usize = 20;

/// The cases of other EDs one case records as its children (§4.3). A reference is anyone's to
/// write, so past them none is recorded.
pub const CASE_CHILDREN_MAX: usize = 20;

/// What a case is about, in characters (§2.5).
pub const CASE_WHAT_MAX_CHARS: usize = 1_000;

/// A line of a case's log, a note or an outcome, in characters (§2.5). The ED's own past it are
/// refused; the software's are cut.
pub const CASE_LINE_MAX_CHARS: usize = 500;

/// A person's label, in characters: what the software gives is cut past it.
pub const CASE_LABEL_MAX_CHARS: usize = 200;

/// The lines a case's log keeps, its last (§2.5).
pub const CASE_LOG_KEPT: usize = 200;

/// The lines of a case's log a turn shows, its last (§2.5).
pub const CASE_LOG_SHOWN: usize = 10;

/// The days an open case lasts without a line in its log: then the software closes it as
/// `expired`, the operator's cap (§2.3).
pub const CASE_IDLE_DAYS: i64 = 30;

/// The days a closed case is kept: then it is deleted, with everything it holds (§2.3, §9.2).
pub const CASE_CLOSED_KEPT_DAYS: i64 = 30;

/// The outcome of a case the cap closed (§2.3).
pub const CASE_EXPIRED_OUTCOME: &str = "expired";

/// The software's line in the log of a closed case that opens again (§2.3).
const CASE_REOPENED_LINE: &str = "Opened again.";

/// The characters of a case's reference (§2.2): 26 of the tasks' 32, 130 bits.
pub const CASE_REF_LEN: usize = 26;

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

/// The byte of a version 4 UUID whose low bits hold part of its version, not chance.
const UUID_VERSION_BYTE: usize = 6;

/// The ids `open_case` draws before it gives up on a free one: one of 32^5 each, with at most a few
/// hundred taken.
const ID_DRAWS: usize = 16;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS cases (
    id           TEXT PRIMARY KEY,
    case_ref     TEXT NOT NULL UNIQUE,
    parent       TEXT,
    root         TEXT NOT NULL,
    what         TEXT NOT NULL,
    opened_at_ms INTEGER NOT NULL,
    moved_at_ms  INTEGER NOT NULL,
    closed_at_ms INTEGER,
    closed_by    TEXT,
    outcome      TEXT,
    cap_seen     INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS idx_cases_closed_moved ON cases (closed_at_ms, moved_at_ms);
CREATE INDEX IF NOT EXISTS idx_cases_root ON cases (root);
CREATE TABLE IF NOT EXISTS case_people (
    case_id TEXT NOT NULL REFERENCES cases (id) ON DELETE CASCADE,
    ilk     TEXT NOT NULL,
    role    TEXT NOT NULL,
    label   TEXT NOT NULL,
    PRIMARY KEY (case_id, ilk)
);
CREATE INDEX IF NOT EXISTS idx_case_people_ilk ON case_people (ilk);
CREATE TABLE IF NOT EXISTS case_conversations (
    case_id      TEXT NOT NULL REFERENCES cases (id) ON DELETE CASCADE,
    thread_id    TEXT NOT NULL,
    person_ilk   TEXT,
    joined       TEXT NOT NULL,
    conversation TEXT NOT NULL,
    PRIMARY KEY (case_id, thread_id)
);
CREATE INDEX IF NOT EXISTS idx_case_conversations_thread ON case_conversations (thread_id);
CREATE TABLE IF NOT EXISTS case_log (
    case_id TEXT NOT NULL REFERENCES cases (id) ON DELETE CASCADE,
    seq     INTEGER NOT NULL,
    at_ms   INTEGER NOT NULL,
    author  TEXT NOT NULL,
    line    TEXT NOT NULL,
    PRIMARY KEY (case_id, seq)
);
CREATE TABLE IF NOT EXISTS case_alarms (
    task    TEXT PRIMARY KEY,
    case_id TEXT NOT NULL REFERENCES cases (id) ON DELETE CASCADE,
    due_ms  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_case_alarms_case ON case_alarms (case_id, due_ms);
CREATE TABLE IF NOT EXISTS case_alarm_files (
    task    TEXT PRIMARY KEY REFERENCES case_alarms (task) ON DELETE CASCADE,
    files   TEXT NOT NULL,
    forward TEXT
);
CREATE TABLE IF NOT EXISTS case_children (
    case_id   TEXT NOT NULL REFERENCES cases (id) ON DELETE CASCADE,
    child_ref TEXT NOT NULL,
    at_ms     INTEGER NOT NULL,
    PRIMARY KEY (case_id, child_ref)
);
CREATE TABLE IF NOT EXISTS between_eds_count (
    root        TEXT PRIMARY KEY,
    count       INTEGER NOT NULL,
    since_ms    INTEGER NOT NULL,
    moved_at_ms INTEGER NOT NULL
);
DROP TABLE IF EXISTS case_fuse;
"#;

/// The columns shape 3 adds to `cases`, each a party as JSON (`CaseParty`): added to a file of an
/// older shape as it opens.
const CASES_ADDED_COLUMNS: [&str; 2] = ["passed_by", "passed_to"];

const CASE_COLUMNS: &str = "id, case_ref, parent, root, what, opened_at_ms, moved_at_ms, \
     closed_at_ms, closed_by, outcome, passed_by, passed_to";

/// Each case with whom it is for and its next alarm, in the order the map gives them: the soonest
/// alarm first, then the cases with none, the last moved first.
const SUMMARIES_SELECT: &str = "SELECT id, what, opened_at_ms, moved_at_ms, for_label, next_task, \
     next_due FROM (SELECT c.id AS id, c.what AS what, c.opened_at_ms AS opened_at_ms, \
     c.moved_at_ms AS moved_at_ms, c.closed_at_ms AS closed_at_ms, c.cap_seen AS cap_seen, \
     (SELECT p.label FROM case_people p WHERE p.case_id = c.id AND p.role = 'for' \
     ORDER BY p.rowid LIMIT 1) AS for_label, \
     (SELECT a.task FROM case_alarms a WHERE a.case_id = c.id ORDER BY a.due_ms, a.task LIMIT 1) \
     AS next_task, \
     (SELECT a.due_ms FROM case_alarms a WHERE a.case_id = c.id ORDER BY a.due_ms, a.task LIMIT 1) \
     AS next_due \
     FROM cases c)";
const SUMMARIES_ORDER: &str = "ORDER BY next_due IS NULL, next_due, moved_at_ms DESC, id";

/// The messages between EDs of one matter (a root), as an ED counts them: those it sent and took,
/// and when the first went (FINDINGS A-550). A fact its model reads; it bounds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatterCount {
    pub count: u32,
    pub since_ms: i64,
}

/// What a call that may be refused gives: the store's failure, or what was asked, or its refusal,
/// with nothing written.
pub type Refusable<T> = Result<Result<T, CaseRefusal>, CaseStoreError>;

/// A case's id, the model's: `c` and 5 characters of the tasks' alphabet, `c4m2xa` (§2.2). It is
/// unique in its ED.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CaseId(String);

impl CaseId {
    /// A new id, drawn at random: one of 32^5. A clash with one the ED keeps is drawn again
    /// (`CaseStore::open_case`).
    pub fn draw() -> Self {
        let random = uuid::Uuid::new_v4().into_bytes();
        let mut id = String::with_capacity(6);
        id.push('c');
        for byte in &random[..5] {
            id.push(char::from(TASK_ID_ALPHABET[usize::from(byte % 32)]));
        }
        Self(id)
    }

    /// The id `text` names, trimmed and in any case: `c4m2xa`. None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let id = text.trim().to_ascii_lowercase();
        let valid = id.len() == 6
            && id.starts_with('c')
            && id
                .bytes()
                .skip(1)
                .all(|byte| TASK_ID_ALPHABET.contains(&byte));
        valid.then_some(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A case's name outside its ED (§2.2): 26 random characters of the tasks' alphabet, 130 bits. It
/// holds nothing but chance: no name, ILK, tenant or hive. The model never sees it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CaseRef(String);

impl CaseRef {
    /// A new reference: 5 random bits a character, from the bytes of version 4 UUIDs, past the
    /// byte that holds their version.
    pub fn draw() -> Self {
        let reference: String = std::iter::repeat_with(|| uuid::Uuid::new_v4().into_bytes())
            .flat_map(|random| {
                random
                    .into_iter()
                    .enumerate()
                    .filter(|(at, _)| *at != UUID_VERSION_BYTE)
                    .map(|(_, byte)| byte)
            })
            .take(CASE_REF_LEN)
            .map(|byte| char::from(TASK_ID_ALPHABET[usize::from(byte % 32)]))
            .collect();
        Self(reference)
    }

    /// The reference `text` names, trimmed and in any case. None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let reference = text.trim().to_ascii_lowercase();
        let valid = reference.len() == CASE_REF_LEN
            && reference
                .bytes()
                .all(|byte| TASK_ID_ALPHABET.contains(&byte));
        valid.then_some(Self(reference))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CaseRef {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| {
            format!(
                "a case's reference is {CASE_REF_LEN} characters of a-z and 2-7; this one is {} \
                 characters",
                text.chars().count()
            )
        })
    }
}

impl From<CaseRef> for String {
    fn from(reference: CaseRef) -> Self {
        reference.0
    }
}

impl fmt::Display for CaseRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What travels with each message of a case, to whoever it goes (§4.2): `{"ref": …, "root": …}`.
/// One that arrives is only recorded, never looked up: a case is found by the ED's own data (§4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseReference {
    /// The case's own reference.
    #[serde(rename = "ref")]
    pub reference: CaseRef,
    /// The reference its whole tree shares (§4.1).
    pub root: CaseRef,
}

/// What a person is in a case (§2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseRole {
    /// Whom the case is for: the person of the conversation it opened in.
    For,
    /// Someone the ED wrote to for the case.
    Asked,
}

impl CaseRole {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseRole::For => "for",
            CaseRole::Asked => "asked",
        }
    }

    fn of(text: &str) -> Option<Self> {
        match text {
            "for" => Some(CaseRole::For),
            "asked" => Some(CaseRole::Asked),
            _ => None,
        }
    }
}

/// How a conversation joined its case (§2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseJoin {
    /// The conversation the case was asked in.
    AskedIn,
    /// A conversation the ED opened for the case.
    Opened,
}

impl CaseJoin {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseJoin::AskedIn => "asked_in",
            CaseJoin::Opened => "opened",
        }
    }

    fn of(text: &str) -> Option<Self> {
        match text {
            "asked_in" => Some(CaseJoin::AskedIn),
            "opened" => Some(CaseJoin::Opened),
            _ => None,
        }
    }
}

/// Who wrote a line of a case's log (§2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseAuthor {
    /// The software: it wrote to someone, someone answered, an alarm, a child case, closed.
    Software,
    /// The ED's own note (`case_note`).
    Ed,
}

impl CaseAuthor {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseAuthor::Software => "software",
            CaseAuthor::Ed => "ed",
        }
    }

    fn of(text: &str) -> Option<Self> {
        match text {
            "software" => Some(CaseAuthor::Software),
            "ed" => Some(CaseAuthor::Ed),
            _ => None,
        }
    }
}

/// Who closed a case (§2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseCloser {
    /// The ED, with what came of it (`case_close`).
    Ed,
    /// The software's cap, after the case did not move for `CASE_IDLE_DAYS`.
    Cap,
}

impl CaseCloser {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseCloser::Ed => "ed",
            CaseCloser::Cap => "cap",
        }
    }

    fn of(text: &str) -> Option<Self> {
        match text {
            "ed" => Some(CaseCloser::Ed),
            "cap" => Some(CaseCloser::Cap),
            _ => None,
        }
    }
}

/// A person of a case (§2.1): by ILK, never by a name or an address of the case's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CasePerson {
    pub ilk: String,
    pub role: CaseRole,
    /// What a turn shows of them: identity's name, else the name their message gave, else their
    /// address.
    pub label: String,
}

/// An ED or a person a case was passed by or to (docs/digital-executive-v1-layer-3.md, step 3): their
/// ILK, and how the case names them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseParty {
    pub ilk: String,
    pub label: String,
}

/// A conversation of a case, as its IO gave it, and how it joined (§2.1).
#[derive(Debug, Clone, PartialEq)]
pub struct CaseConversation {
    pub conversation: CapabilityConversation,
    pub joined: CaseJoin,
}

/// A line of a case's log (§2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseLine {
    pub at_ms: i64,
    pub author: CaseAuthor,
    pub text: String,
}

/// An alarm of a case: a task set for it, by id and due (§2.1). The task itself is SY.timer's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseAlarm {
    pub task: TaskId,
    pub due_ms: i64,
}

/// What an alarm keeps for its due turn (docs/digital-executive-v1-files.md §3): the files the ED
/// named as it set it, by their blobs, and the message it forwards then, as the turn's origin holds
/// one (`crate::turn_origin::Forwardable`). It goes with the alarm: when the alarm comes due, is
/// closed, or its case closes or goes, it is let go, and the blob's GC takes the bytes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlarmKept {
    pub files: Vec<BlobRef>,
    pub forward: Option<Value>,
}

impl AlarmKept {
    /// Whether it keeps nothing.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.forward.is_none()
    }
}

/// How a case closed (§2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseClosure {
    pub at_ms: i64,
    pub by: CaseCloser,
    pub outcome: String,
}

/// A case, whole (§2.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub id: CaseId,
    pub reference: CaseRef,
    /// The reference of the case that asked for this one (§4.3), if one did.
    pub parent: Option<CaseRef>,
    /// Its parent's root, or its own reference.
    pub root: CaseRef,
    pub what: String,
    pub opened_at_ms: i64,
    /// When its log last had a line, or when it opened: the cap counts from it.
    pub moved_at_ms: i64,
    pub closed: Option<CaseClosure>,
    /// Its people, in the order they joined.
    pub people: Vec<CasePerson>,
    /// Its conversations, in the order they joined.
    pub conversations: Vec<CaseConversation>,
    /// The last lines of its log, as many as were asked for, the oldest first.
    pub log: Vec<CaseLine>,
    /// The lines its log keeps, the ones not in `log` too.
    pub log_kept: usize,
    /// Its alarms, the soonest first.
    pub alarms: Vec<CaseAlarm>,
    /// The ED that passed it to this one, when it came by a pass.
    pub passed_by: Option<CaseParty>,
    /// Whom this ED passed it to: it closed then.
    pub passed_to: Option<CaseParty>,
}

/// A case to open, in one write (§2.3, §5): what it holds from its start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewCase {
    pub what: String,
    /// Its people, in order: whom it is for first, the person of the conversation it opens in, as a
    /// person of role `for` (none for the ED's own); then anyone written to as it opened.
    pub people: Vec<CasePerson>,
    /// Its conversations, in order: the one it opens in, then any opened for it.
    pub conversations: Vec<CaseConversation>,
    /// The reference the message that asked for it brought: its parent and its root (§4.3).
    pub asked_within: Option<CaseReference>,
    /// An alarm set as it opened: a task set for no case opens one (§3.4).
    pub alarm: Option<CaseAlarm>,
    /// The software's first lines in its log.
    pub lines: Vec<String>,
    /// Its reference, when the caller drew it to send a message with it before the case opens; a
    /// new one when None.
    pub reference: Option<CaseRef>,
    /// The ED that passed it to this one, when a pass opens it.
    pub passed_by: Option<CaseParty>,
}

/// What joins a case in one write (§5): a person, a conversation, the software's line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CaseJoining {
    pub person: Option<CasePerson>,
    pub conversation: Option<CaseConversation>,
    pub line: Option<String>,
}

/// What a join added: false for one the case already held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaseJoined {
    pub person: bool,
    pub conversation: bool,
    /// Whether the case was closed, and opened again with it (§2.3).
    pub reopened: bool,
}

/// A case in one line of the map (§3.1): what it is about, whom it is for, its next alarm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseSummary {
    pub id: CaseId,
    pub what: String,
    /// The label of the first person it is for; None for the ED's own.
    pub for_label: Option<String>,
    pub next_alarm: Option<CaseAlarm>,
    pub opened_at_ms: i64,
    pub moved_at_ms: i64,
}

/// The ED's open cases, and the ones the cap closed since the last map (§2.3, §3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseMap {
    /// The open cases but the ones left out, the soonest alarm first, as many as were asked for.
    pub open: Vec<CaseSummary>,
    /// The open cases past them.
    pub more: usize,
    /// The cases the cap closed that no map gave yet: each is given once.
    pub expired: Vec<CaseSummary>,
}

/// A case the cap closed, with the alarms to cancel on SY.timer (§2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredCase {
    pub id: CaseId,
    pub alarms: Vec<TaskId>,
}

/// What a sweep did (§5): the cases the cap closed, and how many closed ones it deleted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CasesSwept {
    pub expired: Vec<ExpiredCase>,
    pub deleted: usize,
}

/// Why a call wrote nothing (§2.5, §3.2): the tool's result names its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseRefusal {
    /// The ED keeps `OPEN_CASES_MAX` open cases already.
    TooManyCases,
    /// The case holds the most people or conversations it holds.
    CaseFull { holds: &'static str, max: usize },
    /// No case of the ED's has that id.
    NoSuchCase,
    /// The case is closed.
    CaseClosed,
    /// The ED's text is past its bound.
    TooLong {
        field: &'static str,
        chars: usize,
        max: usize,
    },
    /// The text is empty, or blank.
    EmptyText { field: &'static str },
}

impl CaseRefusal {
    /// Its code, as a tool's result names it.
    pub fn code(&self) -> &'static str {
        match self {
            CaseRefusal::TooManyCases => "too_many_cases",
            CaseRefusal::CaseFull { .. } => "case_full",
            CaseRefusal::NoSuchCase => "no_such_case",
            CaseRefusal::CaseClosed => "case_closed",
            CaseRefusal::TooLong { .. } => "too_long",
            CaseRefusal::EmptyText { .. } => "empty_text",
        }
    }

    /// What it says, and what to do.
    pub fn message(&self) -> String {
        match self {
            CaseRefusal::TooManyCases => format!(
                "You keep {OPEN_CASES_MAX} open cases, the most you keep: nothing was opened. Close \
                 the ones that are done (case_close), then do it again."
            ),
            CaseRefusal::CaseFull { holds, max } => format!(
                "The case holds {max} {holds} already, the most it holds: nothing was added."
            ),
            CaseRefusal::NoSuchCase => "No case of yours has that id: nothing was done. This turn \
                                        shows your open cases; case_read gives one whole."
                .to_string(),
            CaseRefusal::CaseClosed => "That case is closed: nothing was done. Writing to someone \
                                        of it (case_tell), or a task in it (task_add), opens it \
                                        again."
                .to_string(),
            CaseRefusal::TooLong { field, chars, max } => format!(
                "The {field} is {chars} characters, past its {max}: nothing was written. Say it \
                 shorter."
            ),
            CaseRefusal::EmptyText { field } => {
                format!("The {field} is empty: nothing was written.")
            }
        }
    }
}

/// The store failed: its file, its directory, or what it holds. The turn says its cases could not
/// be read (§5).
#[derive(Debug, thiserror::Error)]
pub enum CaseStoreError {
    #[error("the cases file: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("the cases file's directory: {0}")]
    Io(#[from] std::io::Error),
    #[error("the cases file holds a conversation that cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the cases file holds what this node cannot read: {0}")]
    Corrupt(String),
}

/// The value, or the refusal the enclosing call gives, with nothing written.
macro_rules! or_refuse {
    ($done:expr) => {
        match $done {
            Ok(value) => value,
            Err(refusal) => return Ok(Err(refusal)),
        }
    };
}

/// Reads the ILKs merged into another (`IlkAliases`), or why not.
pub type AliasesRead = Arc<dyn Fn() -> std::result::Result<IlkAliases, String> + Send + Sync>;

/// Who is who among the ILKs an ED's cases keep (docs/ich-and-identifiers-v1.md §8.4): the ILKs
/// identity merged into another, read from its shared memory at each use. A case keeps the ILK it
/// was opened under, so its people are found and compared through it. With no reader, as the tests
/// of what needs none have it, an ILK is itself alone.
#[derive(Clone, Default)]
pub struct CasePeople(Option<AliasesRead>);

impl CasePeople {
    /// Read from the identity shared memory of the hive of the node named `node_name`
    /// (`AI.ed4qm7k2xa@worker1`). With no reader for a name without a hive.
    pub fn of_node(node_name: &str) -> Self {
        let Some(hive) = node_name
            .rsplit_once('@')
            .map(|(_, hive)| hive.trim().to_string())
            .filter(|hive| !hive.is_empty())
        else {
            return Self::default();
        };
        Self(Some(Arc::new(move || {
            read_ilk_aliases_from_hive_id(&hive).map_err(|err| err.to_string())
        })))
    }

    /// Read by `read`: the tests' own.
    pub fn read_by(read: AliasesRead) -> Self {
        Self(Some(read))
    }

    /// Who is who now. When it cannot be read an ILK is itself alone, with a WARN: until it can, a
    /// case kept under a merged ILK is not found by the ILK that stays.
    pub fn now(&self) -> IlkAliases {
        let Some(read) = &self.0 else {
            return IlkAliases::default();
        };
        read().unwrap_or_else(|err| {
            tracing::warn!(
                error = %err,
                "identity's merged ILKs could not be read: an ED's cases compare each ILK as \
                 itself alone"
            );
            IlkAliases::default()
        })
    }
}

impl fmt::Debug for CasePeople {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Some(_) => "CasePeople(identity)",
            None => "CasePeople(none)",
        })
    }
}

/// A person's names for a query over what the cases keep: `ilk` as it was given, then the ILK that
/// stays and every ILK merged into it.
fn names_of(people: &IlkAliases, ilk: &str) -> Vec<String> {
    let given = ilk.trim().to_string();
    let mut names = people.names_of(&given);
    if !names.contains(&given) {
        names.insert(0, given);
    }
    names
}

/// `?first, ?first+1, …`: the placeholders of `count` values of a query.
fn placeholders(first: usize, count: usize) -> String {
    (first..first + count)
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// An ED's cases, in their file, and the one connection to it. Its calls are short and never wait
/// on the network, so they run where they are made. The node keeps one and shares it with its
/// tools.
#[derive(Debug)]
pub struct CaseStore {
    path: PathBuf,
    conn: Mutex<Connection>,
    people: CasePeople,
}

impl CaseStore {
    /// Opens the file in `dir`, the conscious's own directory, making both what they must be
    /// first. Its people are each their ILK alone (`open_knowing` reads who is who).
    pub fn open(dir: &Path) -> Result<Self, CaseStoreError> {
        Self::open_knowing(dir, CasePeople::default())
    }

    /// `open`, with who is who among the ILKs its cases keep.
    pub fn open_knowing(dir: &Path, people: CasePeople) -> Result<Self, CaseStoreError> {
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        let path = dir.join(CASES_FILE_NAME);
        // Made 0600 before SQLite opens it: SQLite gives its WAL and shared-memory files the mode of
        // the database file.
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        let conn = Connection::open(&path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let shape: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        conn.execute_batch(SCHEMA_SQL)?;
        add_missing_columns(&conn)?;
        if shape < CASES_SHAPE {
            conn.pragma_update(None, "user_version", CASES_SHAPE)?;
        } else if shape > CASES_SHAPE {
            tracing::warn!(
                path = %path.display(),
                shape,
                read_shape = CASES_SHAPE,
                "an ED's cases file is of a newer shape than this node's; it is read as it is, and \
                 its shape is kept"
            );
        }
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = path.clone().into_os_string();
            sidecar.push(suffix);
            let sidecar = PathBuf::from(sidecar);
            if sidecar.exists() {
                fs::set_permissions(&sidecar, fs::Permissions::from_mode(0o600))?;
            }
        }
        Ok(Self {
            path,
            conn: Mutex::new(conn),
            people,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Who is who among the ILKs the cases keep, read now (`CasePeople::now`): what a tool compares
    /// a case's person with the person of a message by, since the case keeps the ILK it was opened
    /// under.
    pub fn people(&self) -> IlkAliases {
        self.people.now()
    }

    /// Opens a case with all `new` holds, in one write (§2.3, §5). Its parent and root are the
    /// reference the asking message brought, if it brought one; else it has no parent and is its
    /// own root (§2.2). Refused past `OPEN_CASES_MAX` open cases, past a case's bounds, and for a
    /// `what` that is empty or too long: then nothing of it is written.
    pub fn open_case(&self, new: &NewCase, now_ms: i64) -> Refusable<CaseId> {
        self.open_case_keeping(new, &AlarmKept::default(), now_ms)
    }

    /// `open_case`, with what its alarm keeps for its due turn (`AlarmKept`): a task set with files
    /// or a message to forward, for no case (docs/digital-executive-v1-files.md §3).
    pub fn open_case_keeping(
        &self,
        new: &NewCase,
        kept: &AlarmKept,
        now_ms: i64,
    ) -> Refusable<CaseId> {
        let what = or_refuse!(text_within(&new.what, "what", CASE_WHAT_MAX_CHARS));
        let lines = new
            .lines
            .iter()
            .filter_map(|line| software_line(line))
            .collect::<Vec<_>>();
        let people = match new.people.is_empty() {
            true => IlkAliases::default(),
            false => self.people(),
        };
        self.write(|tx| {
            if open_cases(tx)? >= OPEN_CASES_MAX {
                return Ok(Err(CaseRefusal::TooManyCases));
            }
            let id = free_id(tx)?;
            let reference = new.reference.clone().unwrap_or_else(CaseRef::draw);
            let (parent, root) = match &new.asked_within {
                Some(asked) => (Some(asked.reference.clone()), asked.root.clone()),
                None => (None, reference.clone()),
            };
            tx.execute(
                "INSERT INTO cases (id, case_ref, parent, root, what, opened_at_ms, moved_at_ms, \
                 passed_by) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
                params![
                    id.as_str(),
                    reference.as_str(),
                    parent.as_ref().map(CaseRef::as_str),
                    root.as_str(),
                    what,
                    now_ms,
                    party_json(new.passed_by.as_ref())?
                ],
            )?;
            let case = CaseRow {
                id: id.clone(),
                reference,
                parent,
                root,
                closed: None,
            };
            for person in &new.people {
                or_refuse!(add_person(tx, &case, person, &people)?);
            }
            for entry in &new.conversations {
                or_refuse!(add_conversation(tx, &case, entry)?);
            }
            if let Some(alarm) = &new.alarm {
                put_alarm(tx, &case.id, &alarm.task, alarm.due_ms, kept)?;
            }
            tracing::info!(
                case_id = %case.id,
                case_ref = %case.reference,
                case_parent = case.parent.as_ref().map(CaseRef::as_str).unwrap_or("none"),
                case_root = %case.root,
                what = %what,
                "an ED's case opened"
            );
            for line in &lines {
                add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
            }
            Ok(Ok(id))
        })
    }

    /// How many cases the ED keeps open (§2.5): a tool that would open one asks before it sends or
    /// sets anything.
    pub fn open_count(&self) -> Result<usize, CaseStoreError> {
        open_cases(&self.connection())
    }

    /// The case `id` names, whole, with the last `log_lines` lines of its log; None when the ED has
    /// no such case, or no longer has it.
    pub fn case(&self, id: &CaseId, log_lines: usize) -> Result<Option<Case>, CaseStoreError> {
        let conn = self.connection();
        let Some(raw) = raw_case(&conn, id)? else {
            return Ok(None);
        };
        whole_case(&conn, raw, log_lines).map(Some)
    }

    /// Adds to a case, in one write: a person, a conversation, the software's line (§5). A person or
    /// a conversation the case holds already is kept, with the label and the route given now. A
    /// closed case opens again with it (§2.3). Refused for a case the ED has not, past the case's
    /// bounds, and for a closed one past `OPEN_CASES_MAX`: then nothing of it is written.
    pub fn join(&self, id: &CaseId, joining: &CaseJoining, now_ms: i64) -> Refusable<CaseJoined> {
        let line = joining.line.as_deref().and_then(software_line);
        let people = match joining.person {
            Some(_) => self.people(),
            None => IlkAliases::default(),
        };
        self.write(|tx| {
            let (case, reopened) = or_refuse!(working_case_row(tx, id, now_ms)?);
            let mut joined = CaseJoined {
                reopened,
                ..CaseJoined::default()
            };
            if let Some(person) = &joining.person {
                joined.person = or_refuse!(add_person(tx, &case, person, &people)?);
            }
            if let Some(entry) = &joining.conversation {
                joined.conversation = or_refuse!(add_conversation(tx, &case, entry)?);
            }
            if let Some(line) = &line {
                add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
            }
            Ok(Ok(joined))
        })
    }

    /// A message to someone of the case went (`case_tell`): the software's line, in its log. A closed
    /// case opens again with it (§2.3): true then. Refused as `join` is.
    pub fn told(&self, id: &CaseId, line: &str, now_ms: i64) -> Refusable<bool> {
        let joining = CaseJoining {
            line: Some(line.to_string()),
            ..CaseJoining::default()
        };
        Ok(self
            .join(id, &joining, now_ms)?
            .map(|joined| joined.reopened))
    }

    /// The software's line in an open case's log: someone wrote. Cut past `CASE_LINE_MAX_CHARS`,
    /// never refused for its length.
    pub fn log(&self, id: &CaseId, line: &str, now_ms: i64) -> Refusable<()> {
        let Some(line) = software_line(line) else {
            return Ok(Err(CaseRefusal::EmptyText { field: "line" }));
        };
        self.write(|tx| {
            let case = or_refuse!(open_case_row(tx, id)?);
            add_line(tx, &case, CaseAuthor::Software, &line, now_ms)?;
            Ok(Ok(()))
        })
    }

    /// The ED's own line in an open case's log (`case_note`): refused when empty or past
    /// `CASE_LINE_MAX_CHARS`.
    pub fn note(&self, id: &CaseId, line: &str, now_ms: i64) -> Refusable<()> {
        let line = or_refuse!(text_within(line, "note", CASE_LINE_MAX_CHARS));
        self.write(|tx| {
            let case = or_refuse!(open_case_row(tx, id)?);
            add_line(tx, &case, CaseAuthor::Ed, &line, now_ms)?;
            Ok(Ok(()))
        })
    }

    /// Sets `task` as an alarm of a case, due at `due_ms`, keeping `kept` for its due turn, with the
    /// software's line (§3.4). A task that was another case's alarm is this one's now. A closed case
    /// opens again with it (§2.3): true then. Refused as `join` is.
    pub fn set_alarm(
        &self,
        id: &CaseId,
        task: &TaskId,
        due_ms: i64,
        kept: &AlarmKept,
        line: Option<&str>,
        now_ms: i64,
    ) -> Refusable<bool> {
        let line = line.and_then(software_line);
        self.write(|tx| {
            let (case, reopened) = or_refuse!(working_case_row(tx, id, now_ms)?);
            put_alarm(tx, &case.id, task, due_ms, kept)?;
            if let Some(line) = &line {
                add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
            }
            Ok(Ok(reopened))
        })
    }

    /// The case `task` is an alarm of, if it is one: the case its due turn shows (§3.1).
    pub fn case_of_alarm(&self, task: &TaskId) -> Result<Option<CaseId>, CaseStoreError> {
        let conn = self.connection();
        alarm_case(&conn, task)
    }

    /// `task` moved to `due_ms` (`task_move`): its case's alarm moves with it, with the software's
    /// line if the case is open. The case, if it has one.
    pub fn move_alarm(
        &self,
        task: &TaskId,
        due_ms: i64,
        line: Option<&str>,
        now_ms: i64,
    ) -> Result<Option<CaseId>, CaseStoreError> {
        let line = line.and_then(software_line);
        self.write_all(|tx| {
            let Some(id) = alarm_case(tx, task)? else {
                return Ok(None);
            };
            tx.execute(
                "UPDATE case_alarms SET due_ms = ?2 WHERE task = ?1",
                params![task.as_str(), due_ms],
            )?;
            if let (Some(line), Some(case)) = (&line, raw_case(tx, &id)?) {
                let case = case.row()?;
                if case.closed.is_none() {
                    add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
                }
            }
            Ok(Some(id))
        })
    }

    /// `task` is gone from SY.timer: it came due, or was closed (`task_close`). Its case's alarm
    /// goes, with what it kept, with the software's line if the case is open. The case, if it had
    /// one.
    pub fn alarm_gone(
        &self,
        task: &TaskId,
        line: Option<&str>,
        now_ms: i64,
    ) -> Result<Option<CaseId>, CaseStoreError> {
        Ok(self
            .alarm_due(task, line, now_ms)?
            .map(|(case, _kept)| case))
    }

    /// `task` came due: its case's alarm goes, as `alarm_gone`, and gives what it kept for its turn
    /// (`AlarmKept`, docs/digital-executive-v1-files.md §3), which the turn holds from then on. The
    /// case, if it had one.
    pub fn alarm_due(
        &self,
        task: &TaskId,
        line: Option<&str>,
        now_ms: i64,
    ) -> Result<Option<(CaseId, AlarmKept)>, CaseStoreError> {
        let line = line.and_then(software_line);
        self.write_all(|tx| {
            let Some(id) = alarm_case(tx, task)? else {
                return Ok(None);
            };
            let kept = alarm_kept(tx, task)?;
            tx.execute(
                "DELETE FROM case_alarms WHERE task = ?1",
                params![task.as_str()],
            )?;
            if let (Some(line), Some(case)) = (&line, raw_case(tx, &id)?) {
                let case = case.row()?;
                if case.closed.is_none() {
                    add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
                }
            }
            Ok(Some((id, kept)))
        })
    }

    /// Closes an open case with what came of it (`case_close`, §2.3). Its alarms leave it, and are
    /// given back to be canceled on SY.timer, the soonest first.
    pub fn close(&self, id: &CaseId, outcome: &str, now_ms: i64) -> Refusable<Vec<TaskId>> {
        let outcome = or_refuse!(text_within(outcome, "outcome", CASE_LINE_MAX_CHARS));
        self.write(|tx| {
            let case = or_refuse!(open_case_row(tx, id)?);
            let alarms = take_alarms(tx, &case.id)?;
            add_line(
                tx,
                &case,
                CaseAuthor::Software,
                &format!("Closed: {outcome}"),
                now_ms,
            )?;
            tx.execute(
                "UPDATE cases SET closed_at_ms = ?2, closed_by = ?3, outcome = ?4 WHERE id = ?1",
                params![case.id.as_str(), now_ms, CaseCloser::Ed.as_str(), outcome],
            )?;
            Ok(Ok(alarms))
        })
    }

    /// The case was passed to `to` (`case_pass`, docs/digital-executive-v1-layer-3.md, step 3): it
    /// closes as passed, with `line` in its log, and its alarms leave it as on `close`. A case passed
    /// already takes only the line, and stays closed: its message was sent on. `joins` is the
    /// turn's conversation with its contact, which the case may not hold yet (FINDINGS A-498): it
    /// joins in this same write, so a passed case does not open again for it.
    pub fn pass(
        &self,
        id: &CaseId,
        to: &CaseParty,
        line: &str,
        joins: Option<&CaseConversation>,
        now_ms: i64,
    ) -> Refusable<Vec<TaskId>> {
        let Some(line) = software_line(line) else {
            return Ok(Err(CaseRefusal::EmptyText { field: "line" }));
        };
        let outcome = cut(format!("passed to {}", to.label), CASE_LINE_MAX_CHARS);
        let to_json = party_json(Some(to))?;
        self.write(|tx| {
            let Some(raw) = raw_case(tx, id)? else {
                return Ok(Err(CaseRefusal::NoSuchCase));
            };
            let passed_already = raw.passed_to.is_some();
            let case = raw.row()?;
            if let Some(entry) = joins {
                or_refuse!(add_conversation(tx, &case, entry)?);
            }
            add_line(tx, &case, CaseAuthor::Software, &line, now_ms)?;
            if passed_already {
                return Ok(Ok(Vec::new()));
            }
            let alarms = take_alarms(tx, &case.id)?;
            tx.execute(
                "UPDATE cases SET closed_at_ms = COALESCE(closed_at_ms, ?2), \
                 closed_by = COALESCE(closed_by, ?3), outcome = ?4, passed_to = ?5, cap_seen = 1 \
                 WHERE id = ?1",
                params![
                    case.id.as_str(),
                    now_ms,
                    CaseCloser::Ed.as_str(),
                    outcome,
                    to_json
                ],
            )?;
            Ok(Ok(alarms))
        })
    }

    /// The messages between EDs of the matter `root` this ED sent and took, and when the first
    /// went (FINDINGS A-550): none yet is `None`.
    pub fn matter_count(&self, root: &CaseRef) -> Result<Option<MatterCount>, CaseStoreError> {
        let conn = self.connection();
        Ok(conn
            .query_row(
                "SELECT count, since_ms FROM between_eds_count WHERE root = ?1",
                params![root.as_str()],
                |row| {
                    Ok(MatterCount {
                        count: row.get(0)?,
                        since_ms: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// One more message between EDs of the matter `root`, sent or taken: the count it makes, with
    /// the time of the matter's first, which the first sets.
    pub fn count_between_eds(
        &self,
        root: &CaseRef,
        now_ms: i64,
    ) -> Result<MatterCount, CaseStoreError> {
        self.write_all(|tx| {
            tx.execute(
                "INSERT INTO between_eds_count (root, count, since_ms, moved_at_ms) \
                 VALUES (?1, 1, ?2, ?2) \
                 ON CONFLICT (root) DO UPDATE SET count = count + 1, moved_at_ms = ?2",
                params![root.as_str(), now_ms],
            )?;
            Ok(tx.query_row(
                "SELECT count, since_ms FROM between_eds_count WHERE root = ?1",
                params![root.as_str()],
                |row| {
                    Ok(MatterCount {
                        count: row.get(0)?,
                        since_ms: row.get(1)?,
                    })
                },
            )?)
        })
    }

    /// The open cases another ED passed to this one whose contact is the person `ilk` (the person
    /// they are `for`), by any of their names, the last moved first.
    pub fn passed_cases_of(&self, ilk: &str) -> Result<Vec<CaseId>, CaseStoreError> {
        let names = names_of(&self.people(), ilk);
        let conn = self.connection();
        case_ids(
            &conn,
            &format!(
                "SELECT c.id FROM cases c WHERE c.passed_by IS NOT NULL AND c.closed_at_ms IS NULL \
                 AND EXISTS (SELECT 1 FROM case_people p WHERE p.case_id = c.id \
                 AND p.role = 'for' AND p.ilk IN ({})) ORDER BY c.moved_at_ms DESC, c.id",
                placeholders(1, names.len())
            ),
            params_from_iter(names.iter()),
        )
    }

    /// The cases whose parent is `parent`, the open ones first, then the last moved: the case this
    /// ED opened for another ED's case (§4.3), found by its own data.
    pub fn of_parent(&self, parent: &CaseRef) -> Result<Vec<CaseId>, CaseStoreError> {
        let conn = self.connection();
        case_ids(
            &conn,
            "SELECT id FROM cases WHERE parent = ?1 \
             ORDER BY closed_at_ms IS NOT NULL, moved_at_ms DESC, id",
            params![parent.as_str()],
        )
    }

    /// The open cases a conversation is in, by its thread, the last moved first (§3.1).
    pub fn of_conversation(&self, thread_id: &str) -> Result<Vec<CaseId>, CaseStoreError> {
        let conn = self.connection();
        case_ids(
            &conn,
            "SELECT c.id FROM cases c JOIN case_conversations v ON v.case_id = c.id \
             WHERE v.thread_id = ?1 AND c.closed_at_ms IS NULL ORDER BY c.moved_at_ms DESC, c.id",
            params![thread_id],
        )
    }

    /// The open cases a person is in, by their ILK or the ILK of anyone merged into them, the last
    /// moved first (§3.1).
    pub fn of_person(&self, ilk: &str) -> Result<Vec<CaseId>, CaseStoreError> {
        let names = names_of(&self.people(), ilk);
        let conn = self.connection();
        case_ids(
            &conn,
            &format!(
                "SELECT c.id FROM cases c WHERE c.closed_at_ms IS NULL \
                 AND EXISTS (SELECT 1 FROM case_people p WHERE p.case_id = c.id \
                 AND p.ilk IN ({})) ORDER BY c.moved_at_ms DESC, c.id",
                placeholders(1, names.len())
            ),
            params_from_iter(names.iter()),
        )
    }

    /// The closed cases a message may go on with (§3.1), up to `limit`: the ones its conversation is
    /// in, by its thread, then the ones its person is in, by any of their names; in each, the last
    /// closed first.
    pub fn closed_of(
        &self,
        thread_id: Option<&str>,
        ilk: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CaseId>, CaseStoreError> {
        let names = ilk
            .map(|ilk| names_of(&self.people(), ilk))
            .unwrap_or_default();
        let mut values = vec![
            thread_id.map_or(SqlValue::Null, |thread| SqlValue::Text(thread.to_string())),
            SqlValue::Integer(i64::try_from(limit).unwrap_or(i64::MAX)),
        ];
        values.extend(names.iter().cloned().map(SqlValue::Text));
        let conn = self.connection();
        case_ids(
            &conn,
            &format!(
                "SELECT id FROM (SELECT c.id AS id, c.closed_at_ms AS closed_at_ms, \
                 EXISTS (SELECT 1 FROM case_conversations v \
                 WHERE v.case_id = c.id AND v.thread_id = ?1) AS here, \
                 EXISTS (SELECT 1 FROM case_people p WHERE p.case_id = c.id \
                 AND p.ilk IN ({})) AS theirs \
                 FROM cases c WHERE c.closed_at_ms IS NOT NULL) \
                 WHERE here OR theirs ORDER BY here DESC, closed_at_ms DESC, id LIMIT ?2",
                placeholders(3, names.len())
            ),
            params_from_iter(values.iter()),
        )
    }

    /// The ED's open cases but `except`, the soonest alarm first and up to `limit`, with how many
    /// more there are; and up to `limit` of the cases the cap closed that no map gave yet, which
    /// this one gives once, the rest left for the next (§2.3, §3.1).
    pub fn map(&self, limit: usize, except: &[CaseId]) -> Result<CaseMap, CaseStoreError> {
        self.write_all(|tx| {
            let mut open: Vec<CaseSummary> = summaries(tx, "closed_at_ms IS NULL")?
                .into_iter()
                .filter(|summary| !except.contains(&summary.id))
                .collect();
            let more = open.len().saturating_sub(limit);
            open.truncate(limit);
            let mut expired = summaries(tx, "closed_at_ms IS NOT NULL AND cap_seen = 0")?;
            expired.truncate(limit);
            for summary in &expired {
                tx.execute(
                    "UPDATE cases SET cap_seen = 1 WHERE id = ?1",
                    params![summary.id.as_str()],
                )?;
            }
            Ok(CaseMap {
                open,
                more,
                expired,
            })
        })
    }

    /// A message arrived in `conversation`: each case that holds it with the same person is renewed
    /// by it (§2.1), a closed one too, which may open again (§2.3); one that takes no answer (a
    /// machine's mail) leaves the conversation they have (`renewed_by`). The same person is the one the case keeps or anyone merged with them; someone
    /// else's message in the same thread renews nothing. The cases they wrote in.
    pub fn arrived(
        &self,
        conversation: &CapabilityConversation,
    ) -> Result<Vec<CaseId>, CaseStoreError> {
        let given = renewed_by(conversation)?;
        let person = person_of(conversation);
        let names = person
            .map(|ilk| names_of(&self.people(), ilk))
            .unwrap_or_default();
        let mut values = vec![SqlValue::Text(conversation.thread_id.clone())];
        values.extend(names.iter().cloned().map(SqlValue::Text));
        self.write_all(|tx| {
            let renewed = case_ids(
                tx,
                &format!(
                    "SELECT c.id FROM cases c JOIN case_conversations v ON v.case_id = c.id \
                     WHERE v.thread_id = ?1 AND (v.person_ilk IS NULL OR v.person_ilk IN ({})) \
                     ORDER BY c.moved_at_ms DESC, c.id",
                    placeholders(2, names.len())
                ),
                params_from_iter(values.iter()),
            )?;
            for id in &renewed {
                tx.execute(
                    "UPDATE case_conversations SET conversation = COALESCE(?3, conversation), \
                     person_ilk = COALESCE(person_ilk, ?4) WHERE case_id = ?1 AND thread_id = ?2",
                    params![id.as_str(), conversation.thread_id, given, person],
                )?;
            }
            Ok(renewed)
        })
    }

    /// A message arrived in a conversation, bringing `brought`, another case's reference (§4.3).
    /// Each open case that holds the conversation and shares its root, and is neither it nor its
    /// parent, records it as its child once, with the software's line. The reference picks no
    /// case: the conversation does. The cases that recorded it.
    pub fn record_child(
        &self,
        thread_id: &str,
        brought: &CaseReference,
        line: &str,
        now_ms: i64,
    ) -> Result<Vec<CaseId>, CaseStoreError> {
        let line = software_line(line);
        self.write_all(|tx| {
            let candidates = case_ids(
                tx,
                "SELECT c.id FROM cases c JOIN case_conversations v ON v.case_id = c.id \
                 WHERE v.thread_id = ?1 AND c.closed_at_ms IS NULL AND c.root = ?2 \
                 AND c.case_ref <> ?3 AND (c.parent IS NULL OR c.parent <> ?3) ORDER BY c.id",
                params![thread_id, brought.root.as_str(), brought.reference.as_str()],
            )?;
            let mut recorded = Vec::new();
            for id in candidates {
                let Some(case) = raw_case(tx, &id)? else {
                    continue;
                };
                let case = case.row()?;
                let known = tx
                    .query_row(
                        "SELECT 1 FROM case_children WHERE case_id = ?1 AND child_ref = ?2",
                        params![case.id.as_str(), brought.reference.as_str()],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if known {
                    continue;
                }
                let held: usize = tx.query_row(
                    "SELECT COUNT(*) FROM case_children WHERE case_id = ?1",
                    params![case.id.as_str()],
                    |row| row.get(0),
                )?;
                if held >= CASE_CHILDREN_MAX {
                    tracing::warn!(
                        case_id = %case.id,
                        case_ref = %case.reference,
                        case_root = %case.root,
                        child_ref = %brought.reference,
                        "an ED's case holds the most children it records; this one is not recorded"
                    );
                    continue;
                }
                tx.execute(
                    "INSERT INTO case_children (case_id, child_ref, at_ms) VALUES (?1, ?2, ?3)",
                    params![case.id.as_str(), brought.reference.as_str(), now_ms],
                )?;
                tracing::info!(
                    case_id = %case.id,
                    case_ref = %case.reference,
                    case_root = %case.root,
                    child_ref = %brought.reference,
                    "an ED's case: a child case recorded"
                );
                if let Some(line) = &line {
                    add_line(tx, &case, CaseAuthor::Software, line, now_ms)?;
                }
                recorded.push(case.id);
            }
            Ok(recorded)
        })
    }

    /// The cap, run at start and in each turn's read (§5): the open cases without a line in their
    /// log for `CASE_IDLE_DAYS` close as `expired`, with their alarms given back to be canceled;
    /// the cases closed `CASE_CLOSED_KEPT_DAYS` ago are deleted, with all they hold.
    pub fn sweep(&self, now_ms: i64) -> Result<CasesSwept, CaseStoreError> {
        let idle_since = now_ms.saturating_sub(CASE_IDLE_DAYS * DAY_MS);
        let closed_since = now_ms.saturating_sub(CASE_CLOSED_KEPT_DAYS * DAY_MS);
        let line = format!(
            "Closed by the software: nothing moved in it for {CASE_IDLE_DAYS} days \
             ({CASE_EXPIRED_OUTCOME})."
        );
        self.write_all(|tx| {
            let idle = case_ids(
                tx,
                "SELECT id FROM cases WHERE closed_at_ms IS NULL AND moved_at_ms <= ?1 \
                 ORDER BY moved_at_ms, id",
                params![idle_since],
            )?;
            let mut expired = Vec::new();
            for id in idle {
                let Some(case) = raw_case(tx, &id)? else {
                    continue;
                };
                let case = case.row()?;
                let alarms = take_alarms(tx, &case.id)?;
                add_line(tx, &case, CaseAuthor::Software, &line, now_ms)?;
                tx.execute(
                    "UPDATE cases SET closed_at_ms = ?2, closed_by = ?3, outcome = ?4, \
                     cap_seen = 0 WHERE id = ?1",
                    params![
                        case.id.as_str(),
                        now_ms,
                        CaseCloser::Cap.as_str(),
                        CASE_EXPIRED_OUTCOME
                    ],
                )?;
                expired.push(ExpiredCase { id, alarms });
            }
            let deleted = tx.execute(
                "DELETE FROM cases WHERE closed_at_ms IS NOT NULL AND closed_at_ms <= ?1",
                params![closed_since],
            )?;
            tx.execute(
                "DELETE FROM between_eds_count WHERE moved_at_ms <= ?1",
                params![closed_since],
            )?;
            if deleted > 0 {
                tracing::info!(
                    deleted,
                    kept_days = CASE_CLOSED_KEPT_DAYS,
                    "an ED's closed cases deleted"
                );
            }
            Ok(CasesSwept { expired, deleted })
        })
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `work` in one transaction that takes the file's write lock at once. It is committed
    /// when `work` does what it was asked, and rolled back when `work` refuses or fails: a refused
    /// call writes nothing.
    fn write<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Refusable<T>) -> Refusable<T> {
        let mut conn = self.connection();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = work(&tx)?;
        if done.is_ok() {
            tx.commit()?;
        }
        Ok(done)
    }

    /// `write`, for work that is never refused.
    fn write_all<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T, CaseStoreError>,
    ) -> Result<T, CaseStoreError> {
        let mut conn = self.connection();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = work(&tx)?;
        tx.commit()?;
        Ok(done)
    }
}

/// An ED's cases on its conscious (§5): their file in the node's own directory, opened at its
/// first use and kept open. A file that failed to open is tried again at the next use, with an
/// ERROR each time: meanwhile the turn says its cases could not be read, and the case tools refuse.
/// The node keeps one and shares it with its tools and its turns.
#[derive(Debug)]
pub struct Cases {
    dir: PathBuf,
    store: Mutex<Option<Arc<CaseStore>>>,
    people: CasePeople,
}

impl Cases {
    /// The cases whose file is in `dir`, the conscious's own directory, each of their people their
    /// ILK alone. Nothing is opened yet.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::knowing(dir, CasePeople::default())
    }

    /// `new`, with who is who among the ILKs the cases keep: the node's, read from the identity
    /// shared memory of its hive (`CasePeople::of_node`).
    pub fn knowing(dir: impl Into<PathBuf>, people: CasePeople) -> Self {
        Self {
            dir: dir.into(),
            store: Mutex::new(None),
            people,
        }
    }

    /// The store, opened now if it was not yet.
    pub fn store(&self) -> Result<Arc<CaseStore>, CaseStoreError> {
        let mut kept = self.store.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = kept.as_ref() {
            return Ok(store.clone());
        }
        let store = CaseStore::open_knowing(&self.dir, self.people.clone())
            .map(Arc::new)
            .inspect_err(|err| {
                tracing::error!(
                    dir = %self.dir.display(),
                    error = %err,
                    "an ED's cases could not be opened: its turns say so, and its case tools refuse"
                );
            })?;
        *kept = Some(store.clone());
        Ok(store)
    }
}

/// Sets `task` as an alarm of the case `id`, due at `due_ms`, keeping `kept` and nothing else: a
/// task that was another case's alarm is this one's now.
fn put_alarm(
    tx: &Transaction<'_>,
    id: &CaseId,
    task: &TaskId,
    due_ms: i64,
    kept: &AlarmKept,
) -> Result<(), CaseStoreError> {
    tx.execute(
        "INSERT INTO case_alarms (task, case_id, due_ms) VALUES (?1, ?2, ?3) \
         ON CONFLICT (task) DO UPDATE SET case_id = excluded.case_id, due_ms = excluded.due_ms",
        params![task.as_str(), id.as_str(), due_ms],
    )?;
    if kept.is_empty() {
        tx.execute(
            "DELETE FROM case_alarm_files WHERE task = ?1",
            params![task.as_str()],
        )?;
        return Ok(());
    }
    let files = serde_json::to_string(&kept.files)
        .map_err(|err| corrupt(format!("an alarm's files: {err}")))?;
    let forward = kept
        .forward
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|err| corrupt(format!("an alarm's message: {err}")))?;
    tx.execute(
        "INSERT INTO case_alarm_files (task, files, forward) VALUES (?1, ?2, ?3) \
         ON CONFLICT (task) DO UPDATE SET files = excluded.files, forward = excluded.forward",
        params![task.as_str(), files, forward],
    )?;
    Ok(())
}

/// What the alarm `task` keeps for its due turn; nothing when it keeps none.
fn alarm_kept(conn: &Connection, task: &TaskId) -> Result<AlarmKept, CaseStoreError> {
    let row: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT files, forward FROM case_alarm_files WHERE task = ?1",
            params![task.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((files, forward)) = row else {
        return Ok(AlarmKept::default());
    };
    let files = serde_json::from_str(&files)
        .map_err(|err| corrupt(format!("alarm {task}: its files: {err}")))?;
    let forward = forward
        .map(|forward| serde_json::from_str(&forward))
        .transpose()
        .map_err(|err| corrupt(format!("alarm {task}: its message: {err}")))?;
    Ok(AlarmKept { files, forward })
}

/// A case's own row, without what it holds.
struct CaseRow {
    id: CaseId,
    reference: CaseRef,
    parent: Option<CaseRef>,
    root: CaseRef,
    closed: Option<CaseClosure>,
}

/// A case's row as the file holds it.
struct RawCase {
    id: String,
    case_ref: String,
    parent: Option<String>,
    root: String,
    what: String,
    opened_at_ms: i64,
    moved_at_ms: i64,
    closed_at_ms: Option<i64>,
    closed_by: Option<String>,
    outcome: Option<String>,
    passed_by: Option<String>,
    passed_to: Option<String>,
}

impl RawCase {
    fn of(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            case_ref: row.get(1)?,
            parent: row.get(2)?,
            root: row.get(3)?,
            what: row.get(4)?,
            opened_at_ms: row.get(5)?,
            moved_at_ms: row.get(6)?,
            closed_at_ms: row.get(7)?,
            closed_by: row.get(8)?,
            outcome: row.get(9)?,
            passed_by: row.get(10)?,
            passed_to: row.get(11)?,
        })
    }

    fn row(&self) -> Result<CaseRow, CaseStoreError> {
        let closed = match self.closed_at_ms {
            None => None,
            Some(at_ms) => {
                let by = self
                    .closed_by
                    .as_deref()
                    .and_then(CaseCloser::of)
                    .ok_or_else(|| corrupt(format!("case {}: who closed it", self.id)))?;
                Some(CaseClosure {
                    at_ms,
                    by,
                    outcome: self.outcome.clone().unwrap_or_default(),
                })
            }
        };
        Ok(CaseRow {
            id: CaseId::parse(&self.id).ok_or_else(|| corrupt(format!("an id {:?}", self.id)))?,
            reference: reference_of(&self.case_ref, &self.id)?,
            parent: self
                .parent
                .as_deref()
                .map(|parent| reference_of(parent, &self.id))
                .transpose()?,
            root: reference_of(&self.root, &self.id)?,
            closed,
        })
    }
}

fn corrupt(what: impl fmt::Display) -> CaseStoreError {
    CaseStoreError::Corrupt(what.to_string())
}

fn reference_of(text: &str, case: &str) -> Result<CaseRef, CaseStoreError> {
    CaseRef::parse(text).ok_or_else(|| corrupt(format!("case {case}: a reference")))
}

fn raw_case(conn: &Connection, id: &CaseId) -> Result<Option<RawCase>, CaseStoreError> {
    let raw = conn
        .query_row(
            &format!("SELECT {CASE_COLUMNS} FROM cases WHERE id = ?1"),
            params![id.as_str()],
            RawCase::of,
        )
        .optional()?;
    Ok(raw)
}

/// The case `id` names, if it is open; else the refusal for none, or for one closed.
fn open_case_row(conn: &Connection, id: &CaseId) -> Refusable<CaseRow> {
    let Some(raw) = raw_case(conn, id)? else {
        return Ok(Err(CaseRefusal::NoSuchCase));
    };
    let case = raw.row()?;
    if case.closed.is_some() {
        return Ok(Err(CaseRefusal::CaseClosed));
    }
    Ok(Ok(case))
}

/// The case `id` names, for new work in it: a closed one opens again (§2.3), with its line, and
/// whether it did. Refused for none, and for a closed one past `OPEN_CASES_MAX`.
fn working_case_row(conn: &Connection, id: &CaseId, now_ms: i64) -> Refusable<(CaseRow, bool)> {
    let Some(raw) = raw_case(conn, id)? else {
        return Ok(Err(CaseRefusal::NoSuchCase));
    };
    let mut case = raw.row()?;
    if case.closed.take().is_none() {
        return Ok(Ok((case, false)));
    }
    if open_cases(conn)? >= OPEN_CASES_MAX {
        return Ok(Err(CaseRefusal::TooManyCases));
    }
    conn.execute(
        "UPDATE cases SET closed_at_ms = NULL, closed_by = NULL, outcome = NULL, cap_seen = 1 \
         WHERE id = ?1",
        params![case.id.as_str()],
    )?;
    add_line(
        conn,
        &case,
        CaseAuthor::Software,
        CASE_REOPENED_LINE,
        now_ms,
    )?;
    Ok(Ok((case, true)))
}

/// How many cases are open.
fn open_cases(conn: &Connection) -> Result<usize, CaseStoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM cases WHERE closed_at_ms IS NULL",
        [],
        |row| row.get(0),
    )?)
}

/// An id no case of the ED's has.
fn free_id(conn: &Connection) -> Result<CaseId, CaseStoreError> {
    for _ in 0..ID_DRAWS {
        let id = CaseId::draw();
        let taken = conn
            .query_row(
                "SELECT 1 FROM cases WHERE id = ?1",
                params![id.as_str()],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !taken {
            return Ok(id);
        }
    }
    Err(corrupt(format!("no free id in {ID_DRAWS} draws")))
}

fn case_ids(
    conn: &Connection,
    sql: &str,
    params: impl Params,
) -> Result<Vec<CaseId>, CaseStoreError> {
    let mut statement = conn.prepare(sql)?;
    let raw = statement
        .query_map(params, |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    raw.iter()
        .map(|id| CaseId::parse(id).ok_or_else(|| corrupt(format!("an id {id:?}"))))
        .collect()
}

fn whole_case(conn: &Connection, raw: RawCase, log_lines: usize) -> Result<Case, CaseStoreError> {
    let row = raw.row()?;
    let id = row.id.as_str();

    let mut statement =
        conn.prepare("SELECT ilk, role, label FROM case_people WHERE case_id = ?1 ORDER BY rowid")?;
    let people = statement
        .query_map(params![id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let people = people
        .into_iter()
        .map(|(ilk, role, label)| -> Result<CasePerson, CaseStoreError> {
            let role = CaseRole::of(&role)
                .ok_or_else(|| corrupt(format!("case {id}: a person's role {role:?}")))?;
            Ok(CasePerson { ilk, role, label })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut statement = conn.prepare(
        "SELECT joined, conversation FROM case_conversations WHERE case_id = ?1 ORDER BY rowid",
    )?;
    let conversations = statement
        .query_map(params![id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let conversations = conversations
        .into_iter()
        .map(
            |(joined, conversation)| -> Result<CaseConversation, CaseStoreError> {
                let joined = CaseJoin::of(&joined).ok_or_else(|| {
                    corrupt(format!("case {id}: a conversation's join {joined:?}"))
                })?;
                Ok(CaseConversation {
                    conversation: serde_json::from_str(&conversation)?,
                    joined,
                })
            },
        )
        .collect::<Result<Vec<_>, _>>()?;

    let mut statement = conn.prepare(
        "SELECT at_ms, author, line FROM case_log WHERE case_id = ?1 ORDER BY seq DESC LIMIT ?2",
    )?;
    let log = statement
        .query_map(params![id, log_lines], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let log = log
        .into_iter()
        .rev()
        .map(
            |(at_ms, author, text)| -> Result<CaseLine, CaseStoreError> {
                let author = CaseAuthor::of(&author)
                    .ok_or_else(|| corrupt(format!("case {id}: a line's author {author:?}")))?;
                Ok(CaseLine {
                    at_ms,
                    author,
                    text,
                })
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    let log_kept: usize = conn.query_row(
        "SELECT COUNT(*) FROM case_log WHERE case_id = ?1",
        params![id],
        |row| row.get(0),
    )?;

    let mut statement = conn
        .prepare("SELECT task, due_ms FROM case_alarms WHERE case_id = ?1 ORDER BY due_ms, task")?;
    let alarms = statement
        .query_map(params![id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let alarms = alarms
        .into_iter()
        .map(|(task, due_ms)| -> Result<CaseAlarm, CaseStoreError> {
            let task = TaskId::parse(&task)
                .ok_or_else(|| corrupt(format!("case {id}: an alarm's task {task:?}")))?;
            Ok(CaseAlarm { task, due_ms })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let passed_by = party_of(raw.passed_by.as_deref(), id)?;
    let passed_to = party_of(raw.passed_to.as_deref(), id)?;
    Ok(Case {
        id: row.id,
        reference: row.reference,
        parent: row.parent,
        root: row.root,
        what: raw.what,
        opened_at_ms: raw.opened_at_ms,
        moved_at_ms: raw.moved_at_ms,
        closed: row.closed,
        people,
        conversations,
        log,
        log_kept,
        alarms,
        passed_by,
        passed_to,
    })
}

/// A party as the file holds it, JSON; None for none.
fn party_json(party: Option<&CaseParty>) -> Result<Option<String>, CaseStoreError> {
    party
        .map(serde_json::to_string)
        .transpose()
        .map_err(CaseStoreError::from)
}

/// The party a column holds, for the case `case`.
fn party_of(text: Option<&str>, case: &str) -> Result<Option<CaseParty>, CaseStoreError> {
    text.map(|text| {
        serde_json::from_str(text).map_err(|err| corrupt(format!("case {case}: a party: {err}")))
    })
    .transpose()
}

/// Adds to `cases` the columns a file of an older shape lacks (`CASES_ADDED_COLUMNS`).
fn add_missing_columns(conn: &Connection) -> Result<(), CaseStoreError> {
    let mut statement = conn.prepare("SELECT name FROM pragma_table_info('cases')")?;
    let present = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for column in CASES_ADDED_COLUMNS {
        if !present.iter().any(|name| name == column) {
            conn.execute_batch(&format!("ALTER TABLE cases ADD COLUMN {column} TEXT;"))?;
        }
    }
    Ok(())
}

/// The cases `filter` keeps, in one line each, in the map's order.
fn summaries(conn: &Connection, filter: &str) -> Result<Vec<CaseSummary>, CaseStoreError> {
    let mut statement = conn.prepare(&format!(
        "{SUMMARIES_SELECT} WHERE {filter} {SUMMARIES_ORDER}"
    ))?;
    let raw = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter()
        .map(
            |(id, what, opened_at_ms, moved_at_ms, for_label, next_task, next_due)|
             -> Result<CaseSummary, CaseStoreError> {
                let next_alarm = match (next_task, next_due) {
                    (Some(task), Some(due_ms)) => Some(CaseAlarm {
                        task: TaskId::parse(&task).ok_or_else(|| {
                            corrupt(format!("case {id}: an alarm's task {task:?}"))
                        })?,
                        due_ms,
                    }),
                    _ => None,
                };
                Ok(CaseSummary {
                    id: CaseId::parse(&id).ok_or_else(|| corrupt(format!("an id {id:?}")))?,
                    what,
                    for_label,
                    next_alarm,
                    opened_at_ms,
                    moved_at_ms,
                })
            },
        )
        .collect()
}

fn alarm_case(conn: &Connection, task: &TaskId) -> Result<Option<CaseId>, CaseStoreError> {
    let id: Option<String> = conn
        .query_row(
            "SELECT case_id FROM case_alarms WHERE task = ?1",
            params![task.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    id.map(|id| CaseId::parse(&id).ok_or_else(|| corrupt(format!("an id {id:?}"))))
        .transpose()
}

/// Takes a case's alarms out of it, the soonest first.
fn take_alarms(conn: &Connection, id: &CaseId) -> Result<Vec<TaskId>, CaseStoreError> {
    let mut statement =
        conn.prepare("SELECT task FROM case_alarms WHERE case_id = ?1 ORDER BY due_ms, task")?;
    let raw = statement
        .query_map(params![id.as_str()], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let alarms = raw
        .iter()
        .map(|task| {
            TaskId::parse(task)
                .ok_or_else(|| corrupt(format!("case {id}: an alarm's task {task:?}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    conn.execute(
        "DELETE FROM case_alarms WHERE case_id = ?1",
        params![id.as_str()],
    )?;
    Ok(alarms)
}

/// Adds a person to a case, or gives the one it holds the label given now. True for a new one. The
/// case holds them already under any of their names (`people`): the ILK it keeps stays as it is.
fn add_person(
    conn: &Connection,
    case: &CaseRow,
    person: &CasePerson,
    people: &IlkAliases,
) -> Refusable<bool> {
    let ilk = person.ilk.trim();
    if ilk.is_empty() {
        return Ok(Err(CaseRefusal::EmptyText { field: "person" }));
    }
    let label = cut(one_line(&person.label), CASE_LABEL_MAX_CHARS);
    let names = names_of(people, ilk);
    let mut values = vec![SqlValue::Text(case.id.as_str().to_string())];
    values.extend(names.iter().cloned().map(SqlValue::Text));
    let known: Option<String> = conn
        .query_row(
            &format!(
                "SELECT ilk FROM case_people WHERE case_id = ?1 AND ilk IN ({}) \
                 ORDER BY rowid LIMIT 1",
                placeholders(2, names.len())
            ),
            params_from_iter(values.iter()),
            |row| row.get(0),
        )
        .optional()?;
    if let Some(kept) = known {
        if !label.is_empty() {
            conn.execute(
                "UPDATE case_people SET label = ?3 WHERE case_id = ?1 AND ilk = ?2",
                params![case.id.as_str(), kept, label],
            )?;
        }
        return Ok(Ok(false));
    }
    let held: usize = conn.query_row(
        "SELECT COUNT(*) FROM case_people WHERE case_id = ?1",
        params![case.id.as_str()],
        |row| row.get(0),
    )?;
    if held >= CASE_PEOPLE_MAX {
        return Ok(Err(CaseRefusal::CaseFull {
            holds: "people",
            max: CASE_PEOPLE_MAX,
        }));
    }
    let label = if label.is_empty() {
        ilk.to_string()
    } else {
        label
    };
    conn.execute(
        "INSERT INTO case_people (case_id, ilk, role, label) VALUES (?1, ?2, ?3, ?4)",
        params![case.id.as_str(), ilk, person.role.as_str(), label],
    )?;
    Ok(Ok(true))
}

/// What `conversation` gives a case that holds it already, as it is kept: itself, when an answer
/// can reach it; none when none can (`takes_answer`, as a machine's mail comes), so the case keeps
/// the one it has and its next message still goes (FINDINGS A-484). A conversation holds no way
/// back (docs/ich-and-identifiers-v1.md §6.2), so what a message renews is only that it takes an
/// answer.
fn renewed_by(conversation: &CapabilityConversation) -> Result<Option<String>, serde_json::Error> {
    conversation
        .takes_answer
        .then(|| serde_json::to_string(conversation))
        .transpose()
}

/// Adds a conversation to a case, or renews the one it holds (`renewed_by`).
/// True for a new one.
fn add_conversation(
    conn: &Connection,
    case: &CaseRow,
    entry: &CaseConversation,
) -> Refusable<bool> {
    let conversation = &entry.conversation;
    if conversation.thread_id.trim().is_empty() {
        return Ok(Err(CaseRefusal::EmptyText {
            field: "conversation",
        }));
    }
    let person = person_of(conversation);
    let known = conn
        .query_row(
            "SELECT 1 FROM case_conversations WHERE case_id = ?1 AND thread_id = ?2",
            params![case.id.as_str(), conversation.thread_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if known {
        conn.execute(
            "UPDATE case_conversations SET person_ilk = ?3, \
             conversation = COALESCE(?4, conversation) WHERE case_id = ?1 AND thread_id = ?2",
            params![
                case.id.as_str(),
                conversation.thread_id,
                person,
                renewed_by(conversation)?
            ],
        )?;
        return Ok(Ok(false));
    }
    let held: usize = conn.query_row(
        "SELECT COUNT(*) FROM case_conversations WHERE case_id = ?1",
        params![case.id.as_str()],
        |row| row.get(0),
    )?;
    if held >= CASE_CONVERSATIONS_MAX {
        return Ok(Err(CaseRefusal::CaseFull {
            holds: "conversations",
            max: CASE_CONVERSATIONS_MAX,
        }));
    }
    conn.execute(
        "INSERT INTO case_conversations (case_id, thread_id, person_ilk, joined, conversation) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            case.id.as_str(),
            conversation.thread_id,
            person,
            entry.joined.as_str(),
            serde_json::to_string(conversation)?
        ],
    )?;
    Ok(Ok(true))
}

/// Adds a line to a case's log: it moves the case, the log keeps its last `CASE_LOG_KEPT` lines,
/// and the line goes to the node's log too, with the case's id, reference and root (§4.5).
fn add_line(
    conn: &Connection,
    case: &CaseRow,
    author: CaseAuthor,
    text: &str,
    now_ms: i64,
) -> Result<(), CaseStoreError> {
    let seq: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM case_log WHERE case_id = ?1",
        params![case.id.as_str()],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO case_log (case_id, seq, at_ms, author, line) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![case.id.as_str(), seq, now_ms, author.as_str(), text],
    )?;
    conn.execute(
        "DELETE FROM case_log WHERE case_id = ?1 AND seq <= ?2",
        params![case.id.as_str(), seq - CASE_LOG_KEPT as i64],
    )?;
    conn.execute(
        "UPDATE cases SET moved_at_ms = MAX(moved_at_ms, ?2) WHERE id = ?1",
        params![case.id.as_str(), now_ms],
    )?;
    tracing::info!(
        case_id = %case.id,
        case_ref = %case.reference,
        case_root = %case.root,
        author = author.as_str(),
        line = %text,
        "an ED's case: a line in its log"
    );
    Ok(())
}

/// The person a conversation is with, as its IO gave it.
fn person_of(conversation: &CapabilityConversation) -> Option<&str> {
    conversation
        .person_ilk
        .as_deref()
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty())
}

/// `text` in one line: each run of blanks and control characters is one space, and none is left at
/// its ends.
fn one_line(text: &str) -> String {
    text.split(|ch: char| ch.is_whitespace() || ch.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` cut to `max` characters, the last an ellipsis, when it is longer.
fn cut(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The ED's text in one line, or its refusal: empty, or past `max` characters.
fn text_within(text: &str, field: &'static str, max: usize) -> Result<String, CaseRefusal> {
    let text = one_line(text);
    let chars = text.chars().count();
    if chars == 0 {
        return Err(CaseRefusal::EmptyText { field });
    }
    if chars > max {
        return Err(CaseRefusal::TooLong { field, chars, max });
    }
    Ok(text)
}

/// The software's text in one line, cut past `CASE_LINE_MAX_CHARS`; None when it is empty.
fn software_line(text: &str) -> Option<String> {
    let text = one_line(text);
    (!text.is_empty()).then(|| cut(text, CASE_LINE_MAX_CHARS))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// A moment of 2027, in milliseconds.
    const T0: i64 = 1_800_000_000_000;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "fluxbee-cases-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    fn conversation(thread_id: &str, person_ilk: &str) -> CapabilityConversation {
        CapabilityConversation {
            thread_id: thread_id.to_string(),
            person_ilk: Some(person_ilk.to_string()),
            io_node: "IO.email.laura@worker1".to_string(),
            channel: Some("email".to_string()),
            ich: Some("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    fn in_case(thread_id: &str, person_ilk: &str, joined: CaseJoin) -> CaseConversation {
        CaseConversation {
            conversation: conversation(thread_id, person_ilk),
            joined,
        }
    }

    fn person(ilk: &str, role: CaseRole, label: &str) -> CasePerson {
        CasePerson {
            ilk: ilk.to_string(),
            role,
            label: label.to_string(),
        }
    }

    fn new_case(what: &str) -> NewCase {
        NewCase {
            what: what.to_string(),
            ..NewCase::default()
        }
    }

    fn opened(store: &CaseStore, what: &str, now_ms: i64) -> CaseId {
        store
            .open_case(&new_case(what), now_ms)
            .expect("store")
            .expect("opened")
    }

    fn task(id: &str) -> TaskId {
        TaskId::parse(id).expect("a task's id")
    }

    fn whole(store: &CaseStore, id: &CaseId) -> Case {
        store
            .case(id, CASE_LOG_KEPT)
            .expect("store")
            .expect("the case")
    }

    fn rows(store: &CaseStore, table: &str, id: &CaseId) -> i64 {
        store
            .connection()
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE case_id = ?1"),
                params![id.as_str()],
                |row| row.get(0),
            )
            .expect("count")
    }

    /// What an alarm set with no files and no message keeps.
    fn nothing() -> AlarmKept {
        AlarmKept::default()
    }

    /// The rows of what alarms keep, every alarm's.
    fn kept_rows(store: &CaseStore) -> i64 {
        store
            .connection()
            .query_row("SELECT COUNT(*) FROM case_alarm_files", [], |row| {
                row.get(0)
            })
            .expect("count")
    }

    fn shape(store: &CaseStore) -> i64 {
        store
            .connection()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("shape")
    }

    /// A person's case is found under any of their names (docs/ich-and-identifiers-v1.md §8.4,
    /// §11.2): identity merges the ILK a contact wrote from into the person's, and the case, which
    /// keeps the ILK it was opened under, is found by the ILK that stays: open, closed and passed;
    /// their next message renews its route; and joining them again adds nobody.
    #[test]
    fn a_case_is_found_by_any_name_of_its_person_and_keeps_the_ilk_it_was_opened_under() {
        const CONTACT: &str = "ilk:00000000-0000-4000-8000-0000000000b1";
        const ACCOUNT: &str = "ilk:00000000-0000-4000-8000-0000000000a1";
        const OTHER: &str = "ilk:00000000-0000-4000-8000-0000000000c1";
        let dir = temp_dir("names");
        // Who is who, as identity's shared memory says it now: nothing merged at first.
        let merged = Arc::new(Mutex::new(IlkAliases::default()));
        let read = merged.clone();
        let people = CasePeople::read_by(Arc::new(move || Ok(read.lock().unwrap().clone())));
        let store = CaseStore::open_knowing(&dir, people).expect("open");
        let case_for = |thread: &str, passed: bool| {
            let new = NewCase {
                people: vec![person(CONTACT, CaseRole::For, "Ana")],
                conversations: vec![in_case(thread, CONTACT, CaseJoin::AskedIn)],
                passed_by: passed.then(|| CaseParty {
                    ilk: OTHER.to_string(),
                    label: "Marta".to_string(),
                }),
                ..new_case("Quote")
            };
            store
                .open_case(&new, 1_000)
                .expect("store")
                .expect("opened")
        };
        let open = case_for("thread-open", true);
        let closed = case_for("thread-closed", false);
        store
            .close(&closed, "Done.", 2_000)
            .expect("store")
            .expect("closed");

        // Before the merge the account's ILK names nobody the cases hold.
        assert!(store.of_person(ACCOUNT).expect("read").is_empty());
        assert!(store
            .arrived(&conversation("thread-open", ACCOUNT))
            .expect("write")
            .is_empty());

        // Identity merges the contact into the account.
        merged.lock().unwrap().insert(CONTACT, ACCOUNT);
        for name in [ACCOUNT, CONTACT] {
            assert_eq!(store.of_person(name).expect("read"), vec![open.clone()]);
            assert_eq!(
                store.passed_cases_of(name).expect("read"),
                vec![open.clone()]
            );
            assert_eq!(
                store.closed_of(None, Some(name), 5).expect("read"),
                vec![closed.clone()]
            );
        }
        assert!(store.of_person(OTHER).expect("read").is_empty());
        assert!(store
            .closed_of(None, Some(OTHER), 5)
            .expect("read")
            .is_empty());

        // Their next message, under the ILK that stays, renews the conversation; someone
        // else's in the same thread renews nothing.
        assert!(store
            .arrived(&conversation("thread-open", OTHER))
            .expect("write")
            .is_empty());
        let next = conversation("thread-open", ACCOUNT);
        assert_eq!(store.arrived(&next).expect("write"), vec![open.clone()]);
        let held = whole(&store, &open);
        assert_eq!(held.conversations[0].conversation.thread_id, next.thread_id);
        assert!(held.conversations[0].conversation.takes_answer);

        // Joining them again, under the ILK that stays, adds nobody: the case keeps the ILK it was
        // opened under, with the label given now.
        let joined = store
            .join(
                &open,
                &CaseJoining {
                    person: Some(person(ACCOUNT, CaseRole::Asked, "Ana López")),
                    ..CaseJoining::default()
                },
                3_000,
            )
            .expect("store")
            .expect("joined");
        assert!(!joined.person);
        let held = whole(&store, &open);
        assert_eq!(
            held.people,
            vec![person(CONTACT, CaseRole::For, "Ana López")]
        );
        assert!(store.people().same_person(CONTACT, ACCOUNT));

        // Someone else joins as themselves.
        let joined = store
            .join(
                &open,
                &CaseJoining {
                    person: Some(person(OTHER, CaseRole::Asked, "Marta")),
                    ..CaseJoining::default()
                },
                4_000,
            )
            .expect("store")
            .expect("joined");
        assert!(joined.person);
        assert_eq!(rows(&store, "case_people", &open), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_case_id_is_c_and_five_of_the_tasks_alphabet() {
        for _ in 0..100 {
            let id = CaseId::draw();
            assert_eq!(id.as_str().len(), 6);
            assert!(id.as_str().starts_with('c'));
            assert_eq!(CaseId::parse(id.as_str()), Some(id.clone()));
        }
        assert_eq!(
            CaseId::parse(" C4M2XA ").map(|id| id.to_string()),
            Some("c4m2xa".to_string())
        );
        for wrong in ["t4m2xa", "c4m2x", "c4m2xa7", "c4m2x1", "c4m2x8", "", "c"] {
            assert_eq!(CaseId::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_case_reference_is_26_characters_of_chance() {
        let one = CaseRef::draw();
        let other = CaseRef::draw();
        assert_eq!(one.as_str().len(), CASE_REF_LEN);
        assert!(one
            .as_str()
            .bytes()
            .all(|byte| TASK_ID_ALPHABET.contains(&byte)));
        assert_ne!(one, other);
        assert_eq!(
            CaseRef::parse(&format!(" {} ", one.as_str().to_ascii_uppercase())),
            Some(one.clone())
        );
        assert_eq!(CaseRef::parse(&one.as_str()[1..]), None);
        assert_eq!(CaseRef::parse("0123456789abcdefghijklmnop"), None);

        // Every character draws on the whole alphabet: the UUID's version is no part of it.
        let mut high = [false; CASE_REF_LEN];
        for _ in 0..200 {
            for (at, byte) in CaseRef::draw().as_str().bytes().enumerate() {
                let index = TASK_ID_ALPHABET
                    .iter()
                    .position(|letter| *letter == byte)
                    .expect("of the alphabet");
                high[at] |= index >= 16;
            }
        }
        assert!(high.iter().all(|seen| *seen), "{high:?}");

        // What travels between EDs (§4.2).
        let reference = CaseReference {
            reference: one.clone(),
            root: other.clone(),
        };
        let value = serde_json::to_value(&reference).expect("serialize");
        assert_eq!(value, json!({"ref": one.as_str(), "root": other.as_str()}));
        assert_eq!(
            serde_json::from_value::<CaseReference>(value).expect("deserialize"),
            reference
        );
        assert!(serde_json::from_value::<CaseReference>(
            json!({"ref": "x", "root": other.as_str()})
        )
        .is_err());
    }

    #[test]
    fn the_file_is_the_nodes_alone_and_outlives_its_store() {
        let dir = temp_dir("file");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "whether Carlos can deliver on the 15th", T0);
        let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(store.path()), 0o600);
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = store.path().as_os_str().to_owned();
            sidecar.push(suffix);
            let sidecar = PathBuf::from(sidecar);
            if sidecar.exists() {
                assert_eq!(mode(&sidecar), 0o600, "{suffix}");
            }
        }
        assert_eq!(shape(&store), CASES_SHAPE);
        drop(store);

        let store = CaseStore::open(&dir).expect("open again");
        assert_eq!(
            whole(&store, &id).what,
            "whether Carlos can deliver on the 15th"
        );
        assert_eq!(shape(&store), CASES_SHAPE);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_of_a_newer_shape_is_read_and_keeps_its_shape() {
        let dir = temp_dir("shape");
        drop(CaseStore::open(&dir).expect("open"));
        Connection::open(dir.join(CASES_FILE_NAME))
            .expect("sqlite")
            .pragma_update(None, "user_version", CASES_SHAPE + 1)
            .expect("a newer shape");
        let store = CaseStore::open(&dir).expect("a newer shape opens");
        let id = opened(&store, "still kept", T0);
        assert_eq!(whole(&store, &id).what, "still kept");
        assert_eq!(shape(&store), CASES_SHAPE + 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_case_opens_with_its_person_its_conversation_and_its_names() {
        let dir = temp_dir("open");
        let store = CaseStore::open(&dir).expect("open");
        let mut new = new_case("  whether Carlos\ncan deliver\t on the 15th ");
        new.people = vec![person("ilk:juan", CaseRole::For, "Juan Perez")];
        new.conversations = vec![in_case("thread-a", "ilk:juan", CaseJoin::AskedIn)];
        new.lines = vec!["Opened for Juan Perez.".to_string()];
        let id = store.open_case(&new, T0).expect("store").expect("opened");
        let case = whole(&store, &id);
        assert_eq!(case.what, "whether Carlos can deliver on the 15th");
        assert_eq!(case.parent, None);
        assert_eq!(case.root, case.reference);
        assert_eq!(
            (case.opened_at_ms, case.moved_at_ms, case.closed),
            (T0, T0, None)
        );
        assert_eq!(
            case.people,
            vec![person("ilk:juan", CaseRole::For, "Juan Perez")]
        );
        assert_eq!(
            case.conversations,
            vec![in_case("thread-a", "ilk:juan", CaseJoin::AskedIn)]
        );
        assert_eq!(
            case.log,
            vec![CaseLine {
                at_ms: T0,
                author: CaseAuthor::Software,
                text: "Opened for Juan Perez.".to_string()
            }]
        );
        assert_eq!(case.log_kept, 1);
        assert!(case.alarms.is_empty());

        // Asked within another ED's case: its reference is the parent, its root the root (§4.3).
        let asked = CaseReference {
            reference: CaseRef::draw(),
            root: CaseRef::draw(),
        };
        let mut child = new_case("the stock of part 4471");
        child.asked_within = Some(asked.clone());
        let child = store.open_case(&child, T0).expect("store").expect("opened");
        let child = whole(&store, &child);
        assert_eq!(child.parent, Some(asked.reference));
        assert_eq!(child.root, asked.root);
        assert_ne!(child.reference, child.root);
        assert!(child.log.is_empty());
        assert_ne!(child.id, id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_ed_keeps_at_most_its_open_cases() {
        let dir = temp_dir("bound");
        let store = CaseStore::open(&dir).expect("open");
        let ids: Vec<CaseId> = (0..OPEN_CASES_MAX)
            .map(|n| opened(&store, &format!("case {n}"), T0))
            .collect();
        assert_eq!(
            store.open_case(&new_case("one more"), T0).expect("store"),
            Err(CaseRefusal::TooManyCases)
        );
        store
            .close(&ids[0], "done", T0)
            .expect("store")
            .expect("closed");
        opened(&store, "one more", T0);
        assert_eq!(
            store
                .open_case(&new_case("and another"), T0)
                .expect("store"),
            Err(CaseRefusal::TooManyCases)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn texts_are_one_line_and_bounded() {
        let dir = temp_dir("text");
        let store = CaseStore::open(&dir).expect("open");
        assert_eq!(
            store.open_case(&new_case(" \n\t "), T0).expect("store"),
            Err(CaseRefusal::EmptyText { field: "what" })
        );
        let long = "x".repeat(CASE_WHAT_MAX_CHARS + 1);
        assert_eq!(
            store.open_case(&new_case(&long), T0).expect("store"),
            Err(CaseRefusal::TooLong {
                field: "what",
                chars: CASE_WHAT_MAX_CHARS + 1,
                max: CASE_WHAT_MAX_CHARS
            })
        );
        // Counted in characters, not bytes.
        let id = opened(&store, &"é".repeat(CASE_WHAT_MAX_CHARS), T0);
        assert_eq!(
            store
                .note(&id, &"n".repeat(CASE_LINE_MAX_CHARS + 1), T0)
                .expect("store"),
            Err(CaseRefusal::TooLong {
                field: "note",
                chars: CASE_LINE_MAX_CHARS + 1,
                max: CASE_LINE_MAX_CHARS
            })
        );
        store
            .note(&id, "Carlos\r\nprefers   mail\u{7}", T0 + 1)
            .expect("store")
            .expect("noted");
        assert_eq!(
            store.close(&id, "  ", T0).expect("store"),
            Err(CaseRefusal::EmptyText { field: "outcome" })
        );
        assert_eq!(
            store.log(&id, " \n ", T0).expect("store"),
            Err(CaseRefusal::EmptyText { field: "line" })
        );
        // The software's lines are cut, never refused.
        store
            .log(&id, &"s".repeat(CASE_LINE_MAX_CHARS + 50), T0 + 2)
            .expect("store")
            .expect("logged");
        let case = whole(&store, &id);
        assert_eq!(
            case.log[0],
            CaseLine {
                at_ms: T0 + 1,
                author: CaseAuthor::Ed,
                text: "Carlos prefers mail".to_string()
            }
        );
        assert_eq!(case.log[1].author, CaseAuthor::Software);
        assert_eq!(case.log[1].text.chars().count(), CASE_LINE_MAX_CHARS);
        assert!(case.log[1].text.ends_with('…'));
        assert_eq!(case.moved_at_ms, T0 + 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_refusal_has_its_code_and_says_what_was_done() {
        let refusals = [
            (CaseRefusal::TooManyCases, "too_many_cases"),
            (
                CaseRefusal::CaseFull {
                    holds: "people",
                    max: CASE_PEOPLE_MAX,
                },
                "case_full",
            ),
            (CaseRefusal::NoSuchCase, "no_such_case"),
            (CaseRefusal::CaseClosed, "case_closed"),
            (
                CaseRefusal::TooLong {
                    field: "note",
                    chars: 501,
                    max: CASE_LINE_MAX_CHARS,
                },
                "too_long",
            ),
            (CaseRefusal::EmptyText { field: "what" }, "empty_text"),
        ];
        for (refusal, code) in refusals {
            assert_eq!(refusal.code(), code);
            let message = refusal.message();
            assert!(message.contains("nothing"), "{code}: {message}");
        }
    }

    #[test]
    fn people_and_conversations_join_once_and_up_to_their_bounds() {
        let dir = temp_dir("join");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "a meeting on Thursday", T0);
        let carlos = CaseJoining {
            person: Some(person(
                "ilk:carlos",
                CaseRole::Asked,
                "carlos@proveedor.example",
            )),
            conversation: Some(in_case("thread-b", "ilk:carlos", CaseJoin::Opened)),
            line: Some("You wrote to carlos@proveedor.example.".to_string()),
        };
        assert_eq!(
            store.join(&id, &carlos, T0 + 1).expect("store"),
            Ok(CaseJoined {
                person: true,
                conversation: true,
                reopened: false
            })
        );
        // The same person again: one, with the label given now, and the role kept. A join with no
        // line does not move the case.
        let again = CaseJoining {
            person: Some(person("ilk:carlos", CaseRole::For, "Carlos Medina")),
            ..CaseJoining::default()
        };
        assert_eq!(
            store.join(&id, &again, T0 + 2).expect("store"),
            Ok(CaseJoined::default())
        );
        let case = whole(&store, &id);
        assert_eq!(
            case.people,
            vec![person("ilk:carlos", CaseRole::Asked, "Carlos Medina")]
        );
        assert_eq!(case.moved_at_ms, T0 + 1);

        // Up to its people: the next is refused.
        for n in 1..CASE_PEOPLE_MAX {
            let joining = CaseJoining {
                person: Some(person(&format!("ilk:p{n}"), CaseRole::Asked, "")),
                ..CaseJoining::default()
            };
            store
                .join(&id, &joining, T0 + 3)
                .expect("store")
                .expect("joined");
        }
        let one_more = CaseJoining {
            person: Some(person("ilk:one-more", CaseRole::Asked, "One More")),
            ..CaseJoining::default()
        };
        assert_eq!(
            store.join(&id, &one_more, T0 + 4).expect("store"),
            Err(CaseRefusal::CaseFull {
                holds: "people",
                max: CASE_PEOPLE_MAX
            })
        );
        let case = whole(&store, &id);
        assert_eq!(case.people.len(), CASE_PEOPLE_MAX);
        // A label the software did not give is the ILK.
        assert_eq!(case.people[1].label, "ilk:p1");

        // Up to its conversations: a refused one takes its person and its line back with it.
        let other = opened(&store, "another case", T0);
        for n in 0..CASE_CONVERSATIONS_MAX {
            let joining = CaseJoining {
                conversation: Some(in_case(
                    &format!("thread-{n}"),
                    "ilk:someone",
                    CaseJoin::Opened,
                )),
                ..CaseJoining::default()
            };
            store
                .join(&other, &joining, T0 + 5)
                .expect("store")
                .expect("joined");
        }
        let sofia = CaseJoining {
            person: Some(person("ilk:sofia", CaseRole::Asked, "Sofía")),
            conversation: Some(in_case("thread-sofia", "ilk:sofia", CaseJoin::Opened)),
            line: Some("You wrote to Sofía.".to_string()),
        };
        assert_eq!(
            store.join(&other, &sofia, T0 + 6).expect("store"),
            Err(CaseRefusal::CaseFull {
                holds: "conversations",
                max: CASE_CONVERSATIONS_MAX
            })
        );
        let case = whole(&store, &other);
        assert!(case.people.is_empty());
        assert!(case.log.is_empty());
        assert_eq!(case.conversations.len(), CASE_CONVERSATIONS_MAX);

        // A conversation the case holds is renewed by the one given now, and keeps how it joined.
        let renewed = in_case("thread-b", "ilk:carlos", CaseJoin::AskedIn);
        let joining = CaseJoining {
            conversation: Some(renewed.clone()),
            ..CaseJoining::default()
        };
        assert_eq!(
            store.join(&id, &joining, T0 + 7).expect("store"),
            Ok(CaseJoined::default())
        );
        assert_eq!(
            whole(&store, &id).conversations,
            vec![CaseConversation {
                conversation: renewed.conversation,
                joined: CaseJoin::Opened
            }]
        );

        // Nothing joins a case the ED has not.
        assert_eq!(
            store
                .join(&CaseId::parse("c22222").expect("id"), &carlos, T0)
                .expect("store"),
            Err(CaseRefusal::NoSuchCase)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_conversation_and_a_person_find_their_open_cases() {
        let dir = temp_dir("find");
        let store = CaseStore::open(&dir).expect("open");
        let first = NewCase {
            people: vec![person("ilk:juan", CaseRole::For, "Juan Perez")],
            conversations: vec![in_case("thread-a", "ilk:juan", CaseJoin::AskedIn)],
            ..new_case("whether Carlos can deliver")
        };
        let one = store.open_case(&first, T0).expect("store").expect("one");
        let carlos = CaseJoining {
            person: Some(person("ilk:carlos", CaseRole::Asked, "Carlos Medina")),
            conversation: Some(in_case("thread-b", "ilk:carlos", CaseJoin::Opened)),
            line: None,
        };
        store
            .join(&one, &carlos, T0)
            .expect("store")
            .expect("joined");
        let two = store
            .open_case(
                &NewCase {
                    lines: vec!["Opened.".to_string()],
                    ..first.clone()
                },
                T0 + 10,
            )
            .expect("store")
            .expect("two");
        let three = store
            .open_case(&first, T0 + 20)
            .expect("store")
            .expect("three");
        store
            .close(&three, "done", T0 + 30)
            .expect("store")
            .expect("closed");

        assert_eq!(
            store.of_conversation("thread-a").expect("store"),
            vec![two.clone(), one.clone()]
        );
        assert_eq!(
            store.of_conversation("thread-b").expect("store"),
            vec![one.clone()]
        );
        assert_eq!(
            store.of_person("ilk:juan").expect("store"),
            vec![two.clone(), one.clone()]
        );
        assert_eq!(
            store.of_person("ilk:carlos").expect("store"),
            vec![one.clone()]
        );
        assert!(store.of_person("ilk:nobody").expect("store").is_empty());
        assert!(store.of_conversation("thread-x").expect("store").is_empty());

        store
            .close(&one, "Carlos delivers", T0 + 40)
            .expect("store")
            .expect("closed");
        assert!(store.of_person("ilk:carlos").expect("store").is_empty());
        assert_eq!(store.of_conversation("thread-a").expect("store"), vec![two]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_keeps_its_last_lines() {
        let dir = temp_dir("log");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "a long case", T0);
        let lines = CASE_LOG_KEPT + 5;
        for n in 0..lines {
            store
                .log(&id, &format!("line {n}"), T0 + n as i64)
                .expect("store")
                .expect("logged");
        }
        let case = store
            .case(&id, CASE_LOG_SHOWN)
            .expect("store")
            .expect("the case");
        assert_eq!(case.log_kept, CASE_LOG_KEPT);
        assert_eq!(case.log.len(), CASE_LOG_SHOWN);
        assert_eq!(case.log[0].text, format!("line {}", lines - CASE_LOG_SHOWN));
        assert_eq!(
            case.log[CASE_LOG_SHOWN - 1].text,
            format!("line {}", lines - 1)
        );
        let case = whole(&store, &id);
        assert_eq!(case.log.len(), CASE_LOG_KEPT);
        assert_eq!(case.log[0].text, "line 5");
        assert_eq!(rows(&store, "case_log", &id), CASE_LOG_KEPT as i64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_gives_its_alarms_back_and_closes_it_to_writes() {
        let dir = temp_dir("close");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "whether Carlos can deliver", T0);
        store
            .set_alarm(&id, &task("tlater"), T0 + 2 * DAY_MS, &nothing(), None, T0)
            .expect("store")
            .expect("set");
        store
            .set_alarm(
                &id,
                &task("tsoon2"),
                T0 + DAY_MS,
                &nothing(),
                Some("Alarm tsoon2 set."),
                T0 + 1,
            )
            .expect("store")
            .expect("set");
        assert_eq!(
            store
                .close(&id, "Carlos delivers on the 15th; Juan told", T0 + 5)
                .expect("store"),
            Ok(vec![task("tsoon2"), task("tlater")])
        );
        let case = whole(&store, &id);
        assert_eq!(
            case.closed,
            Some(CaseClosure {
                at_ms: T0 + 5,
                by: CaseCloser::Ed,
                outcome: "Carlos delivers on the 15th; Juan told".to_string()
            })
        );
        assert!(case.alarms.is_empty());
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some("Closed: Carlos delivers on the 15th; Juan told")
        );
        assert_eq!(store.case_of_alarm(&task("tsoon2")).expect("store"), None);

        assert_eq!(
            store.note(&id, "more", T0 + 6).expect("store"),
            Err(CaseRefusal::CaseClosed)
        );
        assert_eq!(
            store.log(&id, "more", T0 + 6).expect("store"),
            Err(CaseRefusal::CaseClosed)
        );
        assert_eq!(
            store.close(&id, "again", T0 + 6).expect("store"),
            Err(CaseRefusal::CaseClosed)
        );
        let nobody = CaseId::parse("c22222").expect("id");
        assert_eq!(
            store.note(&nobody, "more", T0).expect("store"),
            Err(CaseRefusal::NoSuchCase)
        );
        assert_eq!(
            store.close(&nobody, "done", T0).expect("store"),
            Err(CaseRefusal::NoSuchCase)
        );
        assert_eq!(store.case(&nobody, CASE_LOG_SHOWN).expect("store"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    /// §2.3: a closed case opens again with new work in it, in the same write, with all it held: a
    /// message to someone of it, an alarm, someone who joins. Whoever closed it, its outcome goes,
    /// and it may close again.
    #[test]
    fn a_closed_case_opens_again_with_new_work_in_it() {
        let dir = temp_dir("reopen");
        let store = CaseStore::open(&dir).expect("open");
        let new = NewCase {
            people: vec![
                person("ilk:juan", CaseRole::For, "Juan Perez"),
                person("ilk:carlos", CaseRole::Asked, "Carlos Medina"),
            ],
            conversations: vec![
                in_case("thread-a", "ilk:juan", CaseJoin::AskedIn),
                in_case("thread-b", "ilk:carlos", CaseJoin::Opened),
            ],
            ..new_case("whether Carlos can deliver on the 15th")
        };
        let id = store.open_case(&new, T0).expect("store").expect("opened");
        let close = |at: i64| {
            store
                .close(&id, "Carlos delivers", at)
                .expect("store")
                .expect("closed");
        };
        let last_lines = |count: usize| {
            let log = whole(&store, &id).log;
            log[log.len() - count..]
                .iter()
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        };
        // An open one is only written in.
        assert_eq!(
            store
                .told(&id, "You wrote to Carlos Medina.", T0 + 1)
                .expect("store"),
            Ok(false)
        );

        close(T0 + 2);
        assert_eq!(
            store
                .told(&id, "You wrote to Carlos Medina.", T0 + 3)
                .expect("store"),
            Ok(true)
        );
        let case = whole(&store, &id);
        assert_eq!(case.closed, None);
        assert_eq!(case.moved_at_ms, T0 + 3);
        assert_eq!((case.people.len(), case.conversations.len()), (2, 2));
        assert_eq!(
            last_lines(3),
            [
                "Closed: Carlos delivers",
                "Opened again.",
                "You wrote to Carlos Medina."
            ]
        );
        assert_eq!(
            store.of_conversation("thread-b").expect("store"),
            vec![id.clone()]
        );
        assert_eq!(store.open_count().expect("store"), 1);

        close(T0 + 4);
        assert_eq!(
            store
                .set_alarm(
                    &id,
                    &task("tagain"),
                    T0 + DAY_MS,
                    &nothing(),
                    Some("Set."),
                    T0 + 5
                )
                .expect("store"),
            Ok(true)
        );
        assert_eq!(last_lines(2), ["Opened again.", "Set."]);
        assert_eq!(
            store.case_of_alarm(&task("tagain")).expect("store"),
            Some(id.clone())
        );

        close(T0 + 6);
        let sofia = CaseJoining {
            person: Some(person("ilk:sofia", CaseRole::Asked, "Sofía")),
            conversation: Some(in_case("thread-s", "ilk:sofia", CaseJoin::Opened)),
            line: None,
        };
        assert_eq!(
            store.join(&id, &sofia, T0 + 7).expect("store"),
            Ok(CaseJoined {
                person: true,
                conversation: true,
                reopened: true
            })
        );
        assert_eq!(last_lines(1), ["Opened again."]);

        // One the cap closed, before a map named it: no map says it closed once it is open.
        let capped = T0 + 7 + CASE_IDLE_DAYS * DAY_MS;
        assert_eq!(store.sweep(capped).expect("store").expired.len(), 1);
        assert_eq!(
            store
                .told(&id, "You wrote to Carlos Medina.", capped + 1)
                .expect("store"),
            Ok(true)
        );
        assert!(store.map(10, &[]).expect("store").expired.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// §2.3: opening again takes room among the open ones, and a write that is refused leaves the
    /// case closed.
    #[test]
    fn a_refused_write_leaves_the_case_closed() {
        let dir = temp_dir("stays-closed");
        let store = CaseStore::open(&dir).expect("open");
        let full = NewCase {
            conversations: (0..CASE_CONVERSATIONS_MAX)
                .map(|n| in_case(&format!("thread-{n}"), "ilk:someone", CaseJoin::Opened))
                .collect(),
            ..new_case("a long matter")
        };
        let id = store.open_case(&full, T0).expect("store").expect("opened");
        store
            .close(&id, "done", T0 + 1)
            .expect("store")
            .expect("closed");
        let closed = whole(&store, &id);
        let one_more = CaseJoining {
            conversation: Some(in_case("thread-more", "ilk:someone", CaseJoin::Opened)),
            ..CaseJoining::default()
        };
        assert_eq!(
            store.join(&id, &one_more, T0 + 2).expect("store"),
            Err(CaseRefusal::CaseFull {
                holds: "conversations",
                max: CASE_CONVERSATIONS_MAX
            })
        );
        assert_eq!(whole(&store, &id), closed);

        for n in 0..OPEN_CASES_MAX {
            opened(&store, &format!("case {n}"), T0 + 3);
        }
        assert_eq!(
            store.told(&id, "You wrote.", T0 + 4).expect("store"),
            Err(CaseRefusal::TooManyCases)
        );
        assert_eq!(
            store
                .set_alarm(&id, &task("tagain"), T0 + DAY_MS, &nothing(), None, T0 + 4)
                .expect("store"),
            Err(CaseRefusal::TooManyCases)
        );
        assert_eq!(whole(&store, &id), closed);
        let _ = fs::remove_dir_all(&dir);
    }

    /// §3.1: the closed cases a message may go on with: its conversation's first, then its person's,
    /// the last closed first in each; the open ones are not among them.
    #[test]
    fn a_message_finds_the_closed_cases_it_may_go_on_with() {
        let dir = temp_dir("closed-of");
        let store = CaseStore::open(&dir).expect("open");
        let with_juan = |what: &str, thread: &str, closed_at: Option<i64>| {
            let new = NewCase {
                people: vec![person("ilk:juan", CaseRole::For, "Juan Perez")],
                conversations: vec![in_case(thread, "ilk:juan", CaseJoin::AskedIn)],
                ..new_case(what)
            };
            let id = store.open_case(&new, T0).expect("store").expect("opened");
            if let Some(at) = closed_at {
                store
                    .close(&id, "done", at)
                    .expect("store")
                    .expect("closed");
            }
            id
        };
        let elsewhere_last = with_juan("a quote", "thread-x", Some(T0 + 9));
        let here_first = with_juan("the delivery", "thread-a", Some(T0 + 1));
        let here_last = with_juan("the invoice", "thread-a", Some(T0 + 5));
        let elsewhere_first = with_juan("a meeting", "thread-y", Some(T0 + 2));
        with_juan("still open", "thread-a", None);
        let other = opened(&store, "nobody's", T0);
        store
            .close(&other, "done", T0 + 10)
            .expect("store")
            .expect("closed");

        let all = vec![
            here_last.clone(),
            here_first.clone(),
            elsewhere_last.clone(),
            elsewhere_first,
        ];
        assert_eq!(
            store
                .closed_of(Some("thread-a"), Some("ilk:juan"), 10)
                .expect("store"),
            all
        );
        assert_eq!(
            store
                .closed_of(Some("thread-a"), Some("ilk:juan"), 3)
                .expect("store"),
            all[..3]
        );
        // With no person, the conversation's alone; with no conversation, the person's; with
        // neither, none.
        assert_eq!(
            store.closed_of(Some("thread-a"), None, 10).expect("store"),
            vec![here_last, here_first]
        );
        assert_eq!(
            store.closed_of(None, Some("ilk:juan"), 1).expect("store"),
            vec![elsewhere_last]
        );
        assert!(store.closed_of(None, None, 10).expect("store").is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// §5: a case opens with all it holds in one write, its alarm among them; refused, nothing of it
    /// is written.
    #[test]
    fn a_case_opens_whole_in_one_write() {
        let dir = temp_dir("whole");
        let store = CaseStore::open(&dir).expect("open");
        let alarm = CaseAlarm {
            task: task("t7k2qm"),
            due_ms: T0 + DAY_MS,
        };
        let new = NewCase {
            people: vec![
                person("ilk:juan", CaseRole::For, "Juan Perez"),
                person("ilk:carlos", CaseRole::Asked, "Carlos Medina"),
            ],
            conversations: vec![
                in_case("thread-a", "ilk:juan", CaseJoin::AskedIn),
                in_case("thread-b", "ilk:carlos", CaseJoin::Opened),
            ],
            alarm: Some(alarm.clone()),
            lines: vec![
                "Opened in this conversation, for Juan Perez.".to_string(),
                "You wrote to Carlos Medina.".to_string(),
            ],
            ..new_case("whether Carlos can deliver")
        };
        assert_eq!(store.open_count().expect("store"), 0);
        let id = store.open_case(&new, T0).expect("store").expect("opened");
        assert_eq!(store.open_count().expect("store"), 1);
        let case = whole(&store, &id);
        assert_eq!(
            case.people
                .iter()
                .map(|person| person.ilk.as_str())
                .collect::<Vec<_>>(),
            ["ilk:juan", "ilk:carlos"]
        );
        assert_eq!(case.conversations.len(), 2);
        assert_eq!(case.alarms, vec![alarm]);
        assert_eq!(
            case.log
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            [
                "Opened in this conversation, for Juan Perez.",
                "You wrote to Carlos Medina."
            ]
        );
        assert_eq!(
            store.case_of_alarm(&task("t7k2qm")).expect("store"),
            Some(id)
        );
        // Past a case's bounds it is refused whole: no case, no alarm.
        let crowded = NewCase {
            people: (0..=CASE_PEOPLE_MAX)
                .map(|n| person(&format!("ilk:p{n}"), CaseRole::Asked, "someone"))
                .collect(),
            alarm: Some(CaseAlarm {
                task: task("tother"),
                due_ms: T0,
            }),
            ..new_case("too many")
        };
        assert_eq!(
            store.open_case(&crowded, T0).expect("store"),
            Err(CaseRefusal::CaseFull {
                holds: "people",
                max: CASE_PEOPLE_MAX
            })
        );
        assert_eq!(store.open_count().expect("store"), 1);
        assert_eq!(store.case_of_alarm(&task("tother")).expect("store"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    /// §5: the node's handle opens the file at its first use, and keeps it open.
    #[test]
    fn the_cases_open_at_their_first_use() {
        let dir = temp_dir("handle").join("instance");
        let cases = Cases::new(&dir);
        assert!(!dir.join(CASES_FILE_NAME).exists());
        let store = cases.store().expect("open");
        assert!(dir.join(CASES_FILE_NAME).exists());
        assert!(Arc::ptr_eq(&store, &cases.store().expect("kept")));
        let _ = fs::remove_dir_all(dir.parent().expect("its parent"));
    }

    #[test]
    fn alarms_follow_their_tasks() {
        let dir = temp_dir("alarms");
        let store = CaseStore::open(&dir).expect("open");
        let one = opened(&store, "one", T0);
        let two = opened(&store, "two", T0);
        let alarm = task("t7k2qm");
        store
            .set_alarm(&one, &alarm, T0 + DAY_MS, &nothing(), None, T0)
            .expect("store")
            .expect("set");
        assert_eq!(
            store.case_of_alarm(&alarm).expect("store"),
            Some(one.clone())
        );
        assert_eq!(
            store
                .move_alarm(&alarm, T0 + 2 * DAY_MS, Some("The alarm moved."), T0 + 5)
                .expect("store"),
            Some(one.clone())
        );
        assert_eq!(
            whole(&store, &one).alarms,
            vec![CaseAlarm {
                task: alarm.clone(),
                due_ms: T0 + 2 * DAY_MS
            }]
        );
        let case = whole(&store, &one);
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some("The alarm moved.")
        );
        assert_eq!(case.moved_at_ms, T0 + 5);
        // Set for another case, it is that case's now.
        store
            .set_alarm(&two, &alarm, T0 + 3 * DAY_MS, &nothing(), None, T0 + 1)
            .expect("store")
            .expect("set");
        assert_eq!(
            store.case_of_alarm(&alarm).expect("store"),
            Some(two.clone())
        );
        assert!(whole(&store, &one).alarms.is_empty());

        assert_eq!(
            store
                .alarm_gone(&alarm, Some("The alarm t7k2qm came due."), T0 + 3 * DAY_MS)
                .expect("store"),
            Some(two.clone())
        );
        let case = whole(&store, &two);
        assert!(case.alarms.is_empty());
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some("The alarm t7k2qm came due.")
        );
        assert_eq!(case.moved_at_ms, T0 + 3 * DAY_MS);
        assert_eq!(store.alarm_gone(&alarm, None, T0).expect("store"), None);
        assert_eq!(store.move_alarm(&alarm, T0, None, T0).expect("store"), None);
        let _ = fs::remove_dir_all(&dir);
    }

    /// docs/digital-executive-v1-files.md §3: an alarm keeps its files and its message until it
    /// comes due, which gives them to its turn; moving it keeps them; set again, it keeps what it is
    /// given and nothing else; closed, or with its case closed, they go with it.
    #[test]
    fn an_alarm_keeps_its_files_until_it_comes_due() {
        let dir = temp_dir("kept");
        let store = CaseStore::open(&dir).expect("open");
        let kept = AlarmKept {
            files: vec![BlobRef {
                ref_type: "blob_ref".to_string(),
                blob_name: "pedido_0123456789abcdef.pdf".to_string(),
                size: 1_820,
                mime: "application/pdf".to_string(),
                filename_original: "pedido.pdf".to_string(),
                spool_day: "2027-01-15".to_string(),
            }],
            forward: Some(json!({
                "io": {"channel": "email", "message": {"id": "<m1@acme.example>"}},
                "payload": {"type": "text", "content": "Va el pedido."},
                "writer": "Juan Perez"
            })),
        };
        let alarm = task("tfiles");
        let mut new = new_case("send Ana the order on Monday");
        new.alarm = Some(CaseAlarm {
            task: alarm.clone(),
            due_ms: T0 + DAY_MS,
        });
        let id = store
            .open_case_keeping(&new, &kept, T0)
            .expect("store")
            .expect("opened");
        assert_eq!(kept_rows(&store), 1);
        store
            .move_alarm(&alarm, T0 + 2 * DAY_MS, None, T0 + 1)
            .expect("store");
        assert_eq!(
            store
                .alarm_due(&alarm, Some("The alarm tfiles came due."), T0 + 2 * DAY_MS)
                .expect("store"),
            Some((id.clone(), kept.clone()))
        );
        assert_eq!(kept_rows(&store), 0);
        // Set again in its due turn (task_move), with what the turn holds; an alarm with nothing
        // keeps no row, and one set again with nothing keeps nothing.
        let set = |task: &TaskId, kept: &AlarmKept| {
            store
                .set_alarm(&id, task, T0 + 3 * DAY_MS, kept, None, T0 + 2 * DAY_MS)
                .expect("store")
                .expect("set");
        };
        set(&alarm, &kept);
        set(&task("tother"), &nothing());
        assert_eq!(kept_rows(&store), 1);
        set(&alarm, &nothing());
        assert_eq!(kept_rows(&store), 0);
        assert_eq!(
            store
                .alarm_due(&alarm, None, T0 + 3 * DAY_MS)
                .expect("store"),
            Some((id.clone(), nothing()))
        );
        // Closed (task_close), its files go; and with its case closed.
        set(&alarm, &kept);
        assert_eq!(
            store
                .alarm_gone(&alarm, None, T0 + 3 * DAY_MS)
                .expect("store"),
            Some(id.clone())
        );
        assert_eq!(kept_rows(&store), 0);
        set(&alarm, &kept);
        store
            .close(&id, "sent", T0 + 3 * DAY_MS)
            .expect("store")
            .expect("closed");
        assert_eq!(kept_rows(&store), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_map_gives_the_soonest_alarm_first() {
        let dir = temp_dir("map");
        let store = CaseStore::open(&dir).expect("open");
        let first = NewCase {
            people: vec![person("ilk:juan", CaseRole::For, "Juan Perez")],
            ..new_case("a")
        };
        let a = store.open_case(&first, T0).expect("store").expect("a");
        let b = opened(&store, "b", T0);
        let c = opened(&store, "c", T0 + 10);
        let d = opened(&store, "d", T0 + 20);
        let e = opened(&store, "e", T0);
        for (case, alarm, due_ms) in [
            (&a, "taaaaa", T0 + 3 * DAY_MS),
            (&b, "tbbbbb", T0 + DAY_MS),
            (&b, "tbbbb2", T0 + 5 * DAY_MS),
            (&e, "teeeee", T0 + 2 * DAY_MS),
        ] {
            store
                .set_alarm(case, &task(alarm), due_ms, &nothing(), None, T0)
                .expect("store")
                .expect("set");
        }

        let map = store.map(10, &[]).expect("store");
        let order: Vec<&CaseId> = map.open.iter().map(|summary| &summary.id).collect();
        assert_eq!(order, vec![&b, &e, &a, &d, &c]);
        assert_eq!(map.more, 0);
        assert!(map.expired.is_empty());
        assert_eq!(
            map.open[0],
            CaseSummary {
                id: b.clone(),
                what: "b".to_string(),
                for_label: None,
                next_alarm: Some(CaseAlarm {
                    task: task("tbbbbb"),
                    due_ms: T0 + DAY_MS
                }),
                opened_at_ms: T0,
                moved_at_ms: T0,
            }
        );
        assert_eq!(map.open[2].for_label.as_deref(), Some("Juan Perez"));

        let map = store.map(2, std::slice::from_ref(&e)).expect("store");
        let order: Vec<&CaseId> = map.open.iter().map(|summary| &summary.id).collect();
        assert_eq!(order, vec![&b, &a]);
        assert_eq!(map.more, 2);
        let _ = fs::remove_dir_all(&dir);
    }

    /// §2.3: a map names up to `limit` of the cases the cap closed; the next maps, the rest.
    #[test]
    fn a_map_names_the_capped_cases_a_few_at_a_time() {
        let dir = temp_dir("cap-few");
        let store = CaseStore::open(&dir).expect("open");
        let mut capped = vec![
            opened(&store, "first", T0),
            opened(&store, "second", T0 + 1),
        ];
        let swept = store
            .sweep(T0 + 1 + CASE_IDLE_DAYS * DAY_MS)
            .expect("store");
        assert_eq!(swept.expired.len(), 2);
        let mut named = Vec::new();
        for _ in 0..2 {
            let map = store.map(1, &[]).expect("store");
            assert_eq!(map.expired.len(), 1);
            named.push(map.expired[0].id.clone());
        }
        assert!(store.map(1, &[]).expect("store").expired.is_empty());
        named.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        capped.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        assert_eq!(named, capped);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cap_closes_idle_cases_and_deletes_old_ones() {
        let dir = temp_dir("cap");
        let store = CaseStore::open(&dir).expect("open");
        let first = NewCase {
            people: vec![person("ilk:juan", CaseRole::For, "Juan Perez")],
            conversations: vec![in_case("thread-a", "ilk:juan", CaseJoin::AskedIn)],
            ..new_case("idle")
        };
        let idle = store.open_case(&first, T0).expect("store").expect("idle");
        store
            .set_alarm(&idle, &task("tidle2"), T0 + DAY_MS, &nothing(), None, T0)
            .expect("store")
            .expect("set");
        let lively = opened(&store, "lively", T0);
        store
            .note(&lively, "still going", T0 + 10 * DAY_MS)
            .expect("store")
            .expect("noted");

        let cap = CASE_IDLE_DAYS * DAY_MS;
        assert_eq!(
            store.sweep(T0 + cap - 1).expect("store"),
            CasesSwept::default()
        );
        assert_eq!(
            store.sweep(T0 + cap).expect("store"),
            CasesSwept {
                expired: vec![ExpiredCase {
                    id: idle.clone(),
                    alarms: vec![task("tidle2")]
                }],
                deleted: 0
            }
        );
        let case = whole(&store, &idle);
        assert_eq!(
            case.closed,
            Some(CaseClosure {
                at_ms: T0 + cap,
                by: CaseCloser::Cap,
                outcome: CASE_EXPIRED_OUTCOME.to_string()
            })
        );
        assert!(case.alarms.is_empty());
        assert!(store.of_conversation("thread-a").expect("store").is_empty());

        // The next map names it once.
        let map = store.map(10, &[]).expect("store");
        assert_eq!(
            map.expired
                .iter()
                .map(|summary| (&summary.id, summary.for_label.as_deref()))
                .collect::<Vec<_>>(),
            vec![(&idle, Some("Juan Perez"))]
        );
        assert!(store.map(10, &[]).expect("store").expired.is_empty());

        // Closed for its days, it is deleted with all it held.
        let kept = CASE_CLOSED_KEPT_DAYS * DAY_MS;
        let swept = store.sweep(T0 + cap + kept - 1).expect("store");
        assert_eq!(swept.deleted, 0);
        assert_eq!(
            swept
                .expired
                .iter()
                .map(|case| &case.id)
                .collect::<Vec<_>>(),
            vec![&lively]
        );
        assert_eq!(store.sweep(T0 + cap + kept).expect("store").deleted, 1);
        assert_eq!(store.case(&idle, CASE_LOG_SHOWN).expect("store"), None);
        for table in [
            "case_people",
            "case_conversations",
            "case_log",
            "case_alarms",
        ] {
            assert_eq!(rows(&store, table, &idle), 0, "{table}");
        }
        assert!(store
            .case(&lively, CASE_LOG_SHOWN)
            .expect("store")
            .is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_message_renews_its_conversation() {
        let dir = temp_dir("arrived");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "whether Carlos can deliver", T0);
        // The case holds Carlos's conversation from a mail of his that took no answer.
        let mut first = in_case("thread-b", "ilk:carlos", CaseJoin::Opened);
        first.conversation.takes_answer = false;
        let carlos = CaseJoining {
            person: Some(person("ilk:carlos", CaseRole::Asked, "Carlos Medina")),
            conversation: Some(first),
            line: None,
        };
        store
            .join(&id, &carlos, T0)
            .expect("store")
            .expect("joined");

        // His next message takes one: the conversation is renewed.
        let renewed = conversation("thread-b", "ilk:carlos");
        assert_eq!(store.arrived(&renewed).expect("store"), vec![id.clone()]);
        let held = |store: &CaseStore| whole(store, &id).conversations[0].clone();
        assert_eq!(held(&store).conversation, renewed);
        assert_eq!(held(&store).joined, CaseJoin::Opened);

        // His machine's mail (an out-of-office answer) takes no answer: he wrote there, and the
        // case keeps the conversation it has, however it is given.
        let mut machine = conversation("thread-b", "ilk:carlos");
        machine.takes_answer = false;
        assert_eq!(store.arrived(&machine).expect("store"), vec![id.clone()]);
        assert_eq!(held(&store).conversation, renewed);
        let joining = CaseJoining {
            conversation: Some(CaseConversation {
                conversation: machine,
                joined: CaseJoin::AskedIn,
            }),
            ..CaseJoining::default()
        };
        assert_eq!(
            store.join(&id, &joining, T0).expect("store"),
            Ok(CaseJoined::default())
        );
        assert_eq!(held(&store).conversation, renewed);

        // Someone else in the same thread renews nothing: it is Carlos's conversation.
        let ana = conversation("thread-b", "ilk:ana");
        assert!(store.arrived(&ana).expect("store").is_empty());
        assert_eq!(held(&store).conversation, renewed);

        // A closed case takes it too, as it may open again, and stays closed (§2.3).
        store
            .close(&id, "answered", T0 + 1)
            .expect("store")
            .expect("closed");
        let closed = whole(&store, &id).closed;
        let last = conversation("thread-b", "ilk:carlos");
        assert_eq!(store.arrived(&last).expect("store"), vec![id.clone()]);
        assert_eq!(held(&store).conversation, last);
        assert_eq!(whole(&store, &id).closed, closed);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_child_is_recorded_once_and_never_picks_a_case() {
        let dir = temp_dir("child");
        let store = CaseStore::open(&dir).expect("open");
        let asked = CaseReference {
            reference: CaseRef::draw(),
            root: CaseRef::draw(),
        };
        let new = NewCase {
            conversations: vec![in_case("thread-a", "ilk:laura-ed", CaseJoin::AskedIn)],
            asked_within: Some(asked.clone()),
            ..new_case("the stock of part 4471")
        };
        let id = store.open_case(&new, T0).expect("store").expect("opened");
        let own = whole(&store, &id).reference;
        let child = |reference: CaseRef| CaseReference {
            reference,
            root: asked.root.clone(),
        };
        let line = "Who wrote here keeps a case of their own for this one.";

        let sofia = child(CaseRef::draw());
        assert_eq!(
            store
                .record_child("thread-a", &sofia, line, T0 + 1)
                .expect("store"),
            vec![id.clone()]
        );
        assert!(store
            .record_child("thread-a", &sofia, line, T0 + 2)
            .expect("store")
            .is_empty());
        // Its parent's reference, its own, another root's, another conversation's: none is a child.
        for (thread, brought) in [
            ("thread-a", asked.clone()),
            ("thread-a", child(own.clone())),
            (
                "thread-a",
                CaseReference {
                    reference: CaseRef::draw(),
                    root: CaseRef::draw(),
                },
            ),
            ("thread-x", child(CaseRef::draw())),
        ] {
            assert!(store
                .record_child(thread, &brought, line, T0 + 3)
                .expect("store")
                .is_empty());
        }
        // Up to its children; past them none is recorded.
        for _ in 1..CASE_CHILDREN_MAX {
            assert_eq!(
                store
                    .record_child("thread-a", &child(CaseRef::draw()), line, T0 + 4)
                    .expect("store"),
                vec![id.clone()]
            );
        }
        assert!(store
            .record_child("thread-a", &child(CaseRef::draw()), line, T0 + 5)
            .expect("store")
            .is_empty());
        let case = whole(&store, &id);
        assert_eq!(case.log_kept, CASE_CHILDREN_MAX);
        assert_eq!(case.parent, Some(asked.reference.clone()));
        assert_eq!(rows(&store, "case_children", &id), CASE_CHILDREN_MAX as i64);
        // No case was opened or found by a reference.
        assert_eq!(store.map(10, &[]).expect("store").open.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn turns_at_once_each_write_whole() {
        let dir = temp_dir("turns");
        let store = CaseStore::open(&dir).expect("open");
        let id = opened(&store, "a busy case", T0);
        std::thread::scope(|scope| {
            for turn in 0..4 {
                let store = &store;
                let id = &id;
                scope.spawn(move || {
                    for n in 0..40 {
                        store
                            .note(id, &format!("turn {turn}, note {n}"), T0 + 1)
                            .expect("store")
                            .expect("noted");
                    }
                });
            }
        });
        let case = whole(&store, &id);
        assert_eq!(case.log_kept, 160);
        let mut texts: Vec<&str> = case.log.iter().map(|line| line.text.as_str()).collect();
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), 160);
        let _ = fs::remove_dir_all(&dir);
    }

    /// docs/digital-executive-v1-layer-3.md, step 3: a file of shape 2 takes the new columns as it
    /// opens, and shape 3's `case_fuse` goes; a pass closes a case as passed, and one passed already
    /// takes only its line; the messages between EDs are counted by root, with the time of the
    /// first; a passed case is found by its contact and by its parent.
    #[test]
    fn a_case_passed_closes_and_a_matters_messages_are_counted_by_root() {
        let dir = temp_dir("passed");
        {
            fs::create_dir_all(&dir).expect("its directory");
            let conn = Connection::open(dir.join(CASES_FILE_NAME)).expect("a file of shape 2");
            conn.execute_batch(
                "CREATE TABLE cases (id TEXT PRIMARY KEY, case_ref TEXT NOT NULL UNIQUE, \
                 parent TEXT, root TEXT NOT NULL, what TEXT NOT NULL, opened_at_ms INTEGER NOT \
                 NULL, moved_at_ms INTEGER NOT NULL, closed_at_ms INTEGER, closed_by TEXT, \
                 outcome TEXT, cap_seen INTEGER NOT NULL DEFAULT 1); \
                 CREATE TABLE case_fuse (root TEXT PRIMARY KEY, count INTEGER NOT NULL, \
                 moved_at_ms INTEGER NOT NULL); \
                 INSERT INTO case_fuse VALUES ('old-root', 19, 1);",
            )
            .expect("shape 2's cases");
            conn.pragma_update(None, "user_version", 2)
                .expect("shape 2");
        }
        let store = CaseStore::open(&dir).expect("a file of shape 2 opens");
        assert_eq!(shape(&store), CASES_SHAPE);
        let laura_gate = CaseParty {
            ilk: "ilk:laura-gate".to_string(),
            label: "Laura Gate".to_string(),
        };
        let juan = "ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab";
        let parent = CaseRef::draw();
        let reference = CaseRef::draw();
        let passed_in = store
            .open_case(
                &NewCase {
                    what: "a quote for 40 reams".to_string(),
                    people: vec![person(juan, CaseRole::For, "Juan Perez")],
                    asked_within: Some(CaseReference {
                        reference: parent.clone(),
                        root: parent.clone(),
                    }),
                    reference: Some(reference.clone()),
                    passed_by: Some(laura_gate.clone()),
                    ..NewCase::default()
                },
                1_000,
            )
            .expect("store")
            .expect("opened");
        let case = whole(&store, &passed_in);
        assert_eq!(case.reference, reference);
        assert_eq!(case.passed_by, Some(laura_gate.clone()));
        assert_eq!(
            store.passed_cases_of(juan).expect("store"),
            vec![passed_in.clone()]
        );
        assert_eq!(
            store.of_parent(&parent).expect("store"),
            vec![passed_in.clone()]
        );
        // This ED passes it on: it closes as passed.
        let laura_sur = CaseParty {
            ilk: "ilk:laura-sur".to_string(),
            label: "Laura Sur".to_string(),
        };
        store
            .pass(
                &passed_in,
                &laura_sur,
                "You passed it to Laura Sur.",
                None,
                2_000,
            )
            .expect("store")
            .expect("passed");
        let case = whole(&store, &passed_in);
        assert_eq!(case.passed_to, Some(laura_sur.clone()));
        let closure = case.closed.clone().expect("closed");
        assert_eq!(closure.outcome, "passed to Laura Sur");
        assert!(store.passed_cases_of(juan).expect("store").is_empty());
        // Passed again from a new conversation of its contact (FINDINGS A-498): the line, the
        // conversation joined, and it stays closed as it was.
        let new_thread = in_case("thread-juan-again", juan, CaseJoin::AskedIn);
        store
            .pass(
                &passed_in,
                &laura_sur,
                "You sent Juan's new message on.",
                Some(&new_thread),
                3_000,
            )
            .expect("store")
            .expect("its line");
        let again = whole(&store, &passed_in);
        assert_eq!(again.closed, Some(closure));
        assert_eq!(
            again.log.last().map(|line| line.text.as_str()),
            Some("You sent Juan's new message on.")
        );
        assert!(again
            .conversations
            .iter()
            .any(|entry| entry.conversation.thread_id == "thread-juan-again"
                && entry.joined == CaseJoin::AskedIn));
        // The messages between EDs, by root: the first sets the matter's time, the next ones keep
        // it. The old shape's table went with its counts.
        assert_eq!(store.matter_count(&parent).expect("store"), None);
        let first = store.count_between_eds(&parent, 1_000).expect("store");
        assert_eq!((first.count, first.since_ms), (1, 1_000));
        let second = store.count_between_eds(&parent, 5_000).expect("store");
        assert_eq!((second.count, second.since_ms), (2, 1_000));
        assert_eq!(store.matter_count(&parent).expect("store"), Some(second));
        assert_eq!(store.matter_count(&reference).expect("store"), None);
        let old_tables: i64 = store
            .connection()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'case_fuse'",
                [],
                |row| row.get(0),
            )
            .expect("the tables");
        assert_eq!(old_tables, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
