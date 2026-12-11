//! The mailbox's conversations, by the id of each of its mails (docs/io/io-email-threads-v1.md §2,
//! §3): which conversation a mail is in, whatever part of its thread its writer's client names.
//!
//! One SQLite file, `threads.db`, in the node's own directory. It holds ids and conversations, never
//! a mail's text: the mail stays in the mailbox, and an index that is lost is read from there again.
//! Each call is one transaction, short and local, made where it is called.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use io_email::Mail;
use io_skeleton::anyhow::Result;
use io_skeleton::serde_json::json;
use io_skeleton::{ChannelProblem, ChannelStatus};
use rusqlite::{
    params, Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior,
};

use crate::mailbox::lock;

const FILE: &str = "threads.db";
/// The file's shape, its `user_version`. A file of another is made again from the mailbox.
const SHAPE: i64 = 1;
const DAY_MS: i64 = 24 * 60 * 60 * 1_000;
/// How long a conversation is kept after its last mail (§2.3).
const KEPT_MS: i64 = 400 * DAY_MS;
/// The longest id kept: a mail's longest line (RFC 5322 §2.1.1).
const ID_MAX_BYTES: usize = 998;
/// The times an instance reads the mailbox for what the index misses before it goes on without it.
const CATCH_UP_TRIES: u32 = 3;

/// What the index knows of an id, in `ids.holds`; it only grows.
/// A mail named it, and the mailbox never had it.
const NAMED: i64 = 0;
/// A mail of the mailbox that is no turn of the ED's: one from before its connection, or one the
/// skeleton has not taken.
const HELD: i64 = 1;
/// A mail the ED's memory has: one it was given, or one it sent.
const TURN: i64 = 2;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS mailbox (
    one        INTEGER PRIMARY KEY CHECK (one = 1),
    address    TEXT NOT NULL,
    read_to_ms INTEGER
);
CREATE TABLE IF NOT EXISTS conversations (
    id         INTEGER PRIMARY KEY,
    key        TEXT NOT NULL UNIQUE,
    last_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_conversations_last ON conversations (last_at_ms);
CREATE TABLE IF NOT EXISTS ids (
    message_id   TEXT PRIMARY KEY,
    conversation INTEGER NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
    holds        INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_ids_conversation ON ids (conversation);
";

const DROP_ALL: &str = "
DROP TABLE IF EXISTS ids;
DROP TABLE IF EXISTS conversations;
DROP TABLE IF EXISTS mailbox;
";

/// A mail to place in its conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    /// The ids it names, the nearest first.
    pub named: Vec<String>,
    /// Its thread's root, as the mail alone says it: the key of its conversation when the index knows
    /// none of its ids.
    pub root: String,
    /// When the mailbox took it, or the ED sent it.
    pub at_ms: i64,
    /// Whether the ED's memory has it.
    pub turn: bool,
}

impl Entry {
    pub(crate) fn of(mail: &Mail, id: &str, at_ms: i64, turn: bool) -> Self {
        Self {
            id: id.to_string(),
            named: mail.named(),
            root: mail.root().unwrap_or(id).to_string(),
            at_ms,
            turn,
        }
    }
}

/// Where a mail was placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// Its conversation's key, which never changes: the root its first mail gave.
    pub key: String,
    /// Whether it names a mail of that conversation the ED's memory has.
    pub remembered: bool,
}

/// The index of one mailbox.
pub(crate) struct Index {
    store: Mutex<Store>,
    catch_up: Mutex<CatchUp>,
    /// When `tend` last did its work.
    tended_ms: Mutex<Option<i64>>,
}

enum Store {
    Open(Connection),
    /// The file cannot be made or written, and why: each mail is placed by its root alone, until an
    /// instance that can open it (§2.5).
    Unavailable(String),
}

/// Whether this instance read in the mailbox what the index misses.
enum CatchUp {
    /// Not yet, after so many tries.
    Due(u32),
    Done,
    /// It could not, and why: the index goes on with what it has.
    GivenUp(String),
}

impl Index {
    /// The index kept in `dir`, the node's own directory.
    pub(crate) fn open(dir: &Path) -> Self {
        let store = match open(dir) {
            Ok(conn) => Store::Open(conn),
            Err(error) => {
                tracing::warn!(error = %format!("{error:#}"),
                    "the index of the mailbox's conversations cannot be opened: each mail is placed by its thread's root alone");
                Store::Unavailable(format!("{error:#}"))
            }
        };
        Self {
            store: Mutex::new(store),
            catch_up: Mutex::new(CatchUp::Due(0)),
            tended_ms: Mutex::new(None),
        }
    }

    /// Places a mail (§3.1): in the conversation the index has its id in, else in that of the first
    /// id it names that the index knows, else in its root's. None while the index is unavailable.
    pub(crate) fn place(&self, entry: &Entry) -> Option<Found> {
        self.write("a mail's place", |tx| put(tx, entry))
    }

    /// The key of the conversation `entry` falls in, with nothing written.
    pub(crate) fn key(&self, entry: &Entry) -> String {
        self.write("a mail's conversation", |tx| match find(tx, entry)? {
            Some(conversation) => key_of(tx, conversation).map(Some),
            None => Ok(None),
        })
        .flatten()
        .unwrap_or_else(|| entry.root.clone())
    }

    /// The ED was given the mail `id`.
    pub(crate) fn taken(&self, id: &str) {
        self.write("a mail taken", |tx| {
            tx.execute(
                "UPDATE ids SET holds = ?2 WHERE message_id = ?1",
                params![id, TURN],
            )
        });
    }

    /// Whether the mailbox is still to be read for what the index misses (§2.4).
    pub(crate) fn wants_catch_up(&self) -> bool {
        matches!(*lock(&self.catch_up), CatchUp::Due(_))
    }

    /// Since when the mailbox `address` is to be read (§2.4): a day before the last time the index
    /// had it all, and never past what it keeps. An index of another mailbox is emptied first. None
    /// while the index is unavailable.
    pub(crate) fn since(&self, address: &str, now_ms: i64) -> Option<i64> {
        self.write("its mailbox", |tx| {
            let kept: Option<(String, Option<i64>)> = tx
                .query_row("SELECT address, read_to_ms FROM mailbox", [], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .optional()?;
            let read_to = match kept {
                Some((of, read_to)) if of == address => read_to,
                other => {
                    if other.is_some() {
                        tx.execute("DELETE FROM conversations", [])?;
                    }
                    tx.execute(
                        "INSERT OR REPLACE INTO mailbox (one, address) VALUES (1, ?1)",
                        [address],
                    )?;
                    None
                }
            };
            let oldest = now_ms - KEPT_MS;
            Ok(read_to.map_or(oldest, |at| (at - DAY_MS).max(oldest)))
        })
    }

    /// Places the mails read from the mailbox, the oldest first. With them the index has all of it
    /// up to `read_to_ms`: a reading cut there goes on from there.
    pub(crate) fn place_all(&self, entries: &[Entry], read_to_ms: i64) {
        self.write("the mailbox's mails", |tx| {
            for entry in entries {
                put(tx, entry)?;
            }
            read_to(tx, read_to_ms)
        });
    }

    /// The mailbox was read: the index has all of it up to `read_to_ms`. The mails and the
    /// conversations it holds.
    pub(crate) fn caught_up(&self, read_to_ms: i64) -> (i64, i64) {
        *lock(&self.catch_up) = CatchUp::Done;
        self.write("the mailbox read", |tx| {
            read_to(tx, read_to_ms)?;
            counts(tx)
        })
        .unwrap_or_default()
    }

    /// The mailbox could not be read for what the index misses: it is tried again with the next
    /// session, and after three tries the index goes on with what it has.
    pub(crate) fn catch_up_failed(&self, why: &str) {
        let mut catch_up = lock(&self.catch_up);
        let CatchUp::Due(tries) = *catch_up else {
            return;
        };
        *catch_up = if tries + 1 < CATCH_UP_TRIES {
            CatchUp::Due(tries + 1)
        } else {
            tracing::warn!(error = %why, tries = CATCH_UP_TRIES,
                "the mailbox could not be read for the index of its conversations: it goes on with what it has");
            CatchUp::GivenUp(why.to_string())
        };
    }

    /// Once a day (§2.3): the conversations quiet for too long leave, and an index that has all the
    /// mailbox says up to when.
    pub(crate) fn tend(&self, now_ms: i64) {
        {
            let mut tended = lock(&self.tended_ms);
            if tended.is_some_and(|at| now_ms - at < DAY_MS) {
                return;
            }
            *tended = Some(now_ms);
        }
        let complete = matches!(*lock(&self.catch_up), CatchUp::Done);
        let left = self.write("its daily care", |tx| {
            if complete {
                read_to(tx, now_ms)?;
            }
            tx.execute(
                "DELETE FROM conversations WHERE last_at_ms < ?1",
                [now_ms - KEPT_MS],
            )
        });
        if let Some(left @ 1..) = left {
            tracing::info!(
                conversations = left,
                "conversations with no mail for 400 days left the index"
            );
        }
    }

    /// What the node's status says of it.
    pub(crate) fn status(&self) -> ChannelStatus {
        let held = self.write("its counts", counts);
        let (state, problem) = match (&*lock(&self.store), &*lock(&self.catch_up)) {
            (Store::Unavailable(why), _) => {
                ("unavailable", Some(("index_unavailable", why.clone())))
            }
            (_, CatchUp::Due(_)) => ("building", None),
            (_, CatchUp::Done) => ("ready", None),
            (_, CatchUp::GivenUp(why)) => ("incomplete", Some(("index_incomplete", why.clone()))),
        };
        let mut threads = json!({ "state": state });
        if let Some((mails, conversations)) = held {
            threads["mails"] = json!(mails);
            threads["conversations"] = json!(conversations);
        }
        let mut status = ChannelStatus::default();
        status.data.insert("threads".to_string(), threads);
        status.problem = problem.map(|(code, why)| ChannelProblem {
            code: code.to_string(),
            detail: format!("the index of the mailbox's conversations: {why}"),
        });
        status
    }

    /// One transaction. A failure leaves the index unavailable for this instance: what it could not
    /// write is missing, and the next instance reads it in the mailbox.
    fn write<T>(
        &self,
        what: &str,
        work: impl FnOnce(&Transaction) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let mut store = lock(&self.store);
        let Store::Open(conn) = &mut *store else {
            return None;
        };
        let done = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .and_then(|tx| {
                let value = work(&tx)?;
                tx.commit()?;
                Ok(value)
            });
        match done {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!(what, error = %error,
                    "the index of the mailbox's conversations failed: from now on each mail is placed by its thread's root alone");
                *store = Store::Unavailable(format!("{what}: {error}"));
                None
            }
        }
    }
}

/// The file open, made when it is not there. One that is no SQLite file, or a broken one, is removed
/// and made again: the mailbox has what it held.
fn open(dir: &Path) -> Result<Connection> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    match open_file(&path) {
        Err(error) if error.downcast_ref().is_some_and(is_broken) => {
            tracing::warn!(error = %error,
                "the index of the mailbox's conversations cannot be read: it is made again from the mailbox");
            for file in with_sidecars(&path) {
                match fs::remove_file(&file) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into())
                    }
                    _ => {}
                }
            }
            open_file(&path)
        }
        opened => opened,
    }
}

fn open_file(path: &Path) -> Result<Connection> {
    // Made 0600 before SQLite opens it, which gives its sidecars the same mode.
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    let shape: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if shape != SHAPE {
        conn.execute_batch(DROP_ALL)?;
    }
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", SHAPE)?;
    Ok(conn)
}

fn is_broken(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
    )
}

fn with_sidecars(path: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|suffix| {
        let mut file = path.as_os_str().to_os_string();
        file.push(suffix);
        PathBuf::from(file)
    })
}

/// Places `entry`, and what it names, in its conversation.
fn put(tx: &Transaction, entry: &Entry) -> rusqlite::Result<Found> {
    let conversation = match find(tx, entry)? {
        Some(conversation) => {
            tx.execute(
                "UPDATE conversations SET last_at_ms = max(last_at_ms, ?2) WHERE id = ?1",
                params![conversation, entry.at_ms],
            )?;
            conversation
        }
        None => {
            tx.execute(
                "INSERT INTO conversations (key, last_at_ms) VALUES (?1, ?2)",
                params![entry.root, entry.at_ms],
            )?;
            tx.last_insert_rowid()
        }
    };
    let mut remembered = false;
    for id in &entry.named {
        remembered = remembered || is_turn(tx, id, conversation)?;
        add(tx, id, conversation, NAMED)?;
    }
    add(tx, &entry.root, conversation, NAMED)?;
    let holds = if entry.turn { TURN } else { HELD };
    add(tx, &entry.id, conversation, holds)?;
    Ok(Found {
        key: key_of(tx, conversation)?,
        remembered,
    })
}

/// The conversation `entry` is in, when the index knows one.
fn find(tx: &Transaction, entry: &Entry) -> rusqlite::Result<Option<i64>> {
    let mut by_id = tx.prepare_cached("SELECT conversation FROM ids WHERE message_id = ?1")?;
    for id in std::iter::once(&entry.id).chain(&entry.named) {
        if let Some(conversation) = by_id.query_row([id], |row| row.get(0)).optional()? {
            return Ok(Some(conversation));
        }
    }
    tx.prepare_cached("SELECT id FROM conversations WHERE key = ?1")?
        .query_row([&entry.root], |row| row.get(0))
        .optional()
}

/// Adds an id to a conversation. One the index has keeps its conversation.
fn add(tx: &Transaction, id: &str, conversation: i64, holds: i64) -> rusqlite::Result<()> {
    if id.len() > ID_MAX_BYTES {
        return Ok(());
    }
    tx.prepare_cached(
        "INSERT INTO ids (message_id, conversation, holds) VALUES (?1, ?2, ?3) \
         ON CONFLICT (message_id) DO UPDATE SET holds = max(holds, excluded.holds)",
    )?
    .execute(params![id, conversation, holds])?;
    Ok(())
}

fn is_turn(tx: &Transaction, id: &str, conversation: i64) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM ids WHERE message_id = ?1 AND conversation = ?2 AND holds = ?3",
    )?
    .exists(params![id, conversation, TURN])
}

fn key_of(tx: &Transaction, conversation: i64) -> rusqlite::Result<String> {
    tx.prepare_cached("SELECT key FROM conversations WHERE id = ?1")?
        .query_row([conversation], |row| row.get(0))
}

fn read_to(tx: &Transaction, at_ms: i64) -> rusqlite::Result<()> {
    tx.execute("UPDATE mailbox SET read_to_ms = ?1", [at_ms])?;
    Ok(())
}

/// The mails and the conversations held.
fn counts(tx: &Transaction) -> rusqlite::Result<(i64, i64)> {
    tx.query_row(
        "SELECT (SELECT COUNT(*) FROM ids WHERE holds > ?1), (SELECT COUNT(*) FROM conversations)",
        [NAMED],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const ED: &str = "laura@lab.test";
    const NOW: i64 = 1_796_900_000_000;

    /// An empty directory of the test's own.
    pub(crate) fn dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("io-email-imap-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn mail(id: &str, named: &[&str], root: &str) -> Entry {
        Entry {
            id: id.to_string(),
            named: named.iter().map(|id| id.to_string()).collect(),
            root: root.to_string(),
            at_ms: NOW,
            turn: false,
        }
    }

    fn turn(id: &str, named: &[&str], root: &str) -> Entry {
        Entry {
            turn: true,
            ..mail(id, named, root)
        }
    }

    fn key(found: Option<Found>) -> String {
        found.unwrap().key
    }

    #[test]
    fn a_mail_falls_in_its_conversation_whatever_part_of_the_thread_it_names() {
        let index = Index::open(&dir("place"));
        // The ED opens a conversation: its mail names a root no mail carries.
        assert_eq!(key(index.place(&turn("ed-1", &["k"], "k"))), "k");
        // The whole chain, the mail it answers alone, and an id only another mail named.
        for (id, named, root) in [
            ("ana-1", &["ed-1", "k"][..], "k"),
            ("ana-2", &["ed-1"], "ed-1"),
            ("ana-3", &["lost", "ana-2"], "ana-2"),
            ("ana-4", &["lost"], "lost"),
        ] {
            assert_eq!(key(index.place(&mail(id, named, root))), "k", "{id}");
        }
        // The nearest mail it names decides, and a conversation's key stays.
        assert_eq!(key(index.place(&mail("juan-1", &[], "juan-1"))), "juan-1");
        let both = mail("juan-2", &["juan-1", "ed-1"], "ed-1");
        assert_eq!(index.key(&both), "juan-1");
        assert_eq!(key(index.place(&both)), "juan-1");
        // One taken again stays where it is, whatever it names.
        assert_eq!(key(index.place(&mail("ana-2", &["juan-1"], "x"))), "k");
        // One that comes after a mail that answers it is in that mail's conversation.
        index.place(&mail("late-answer", &["late"], "late"));
        assert_eq!(key(index.place(&mail("late", &["old"], "old"))), "late");
        assert_eq!(index.key(&mail("new", &["unknown"], "unknown")), "unknown");
    }

    #[test]
    fn the_history_is_the_memorys_when_the_mail_names_a_turn_of_its_conversation() {
        let index = Index::open(&dir("remembered"));
        let remembered = |entry: &Entry| index.place(entry).unwrap().remembered;
        // A mail from before the ED's connection is no turn of it.
        assert!(!remembered(&mail("old", &[], "old")));
        assert!(!remembered(&mail("m1", &["old"], "old")));
        // Once the ED was given it, the next one's history is in its memory.
        index.taken("m1");
        assert!(remembered(&mail("m2", &["m1", "old"], "old")));
        // A turn of another conversation is none of this one's.
        assert!(!remembered(&mail("other", &[], "other")));
        assert!(!remembered(&mail("other-2", &["other", "m1"], "other")));
        // A mail placed again by the reading of the mailbox stays a turn.
        index.place_all(&[mail("m1", &["old"], "old")], NOW);
        assert!(remembered(&mail("m3", &["m1"], "m1")));
    }

    #[test]
    fn a_conversation_leaves_400_days_after_its_last_mail() {
        let index = Index::open(&dir("kept"));
        index.since(ED, NOW);
        let mut old = mail("old-1", &["old"], "old");
        old.at_ms = NOW - KEPT_MS - 1;
        index.place(&old);
        let mut quiet = mail("quiet-1", &["quiet"], "quiet");
        quiet.at_ms = NOW - KEPT_MS + DAY_MS / 2;
        index.place(&quiet);
        index.tend(NOW);
        assert_eq!(index.status().data["threads"]["conversations"], 1);
        assert_eq!(index.status().data["threads"]["mails"], 1);
        // Once a day.
        index.tend(NOW + DAY_MS / 2 + 1);
        assert_eq!(index.status().data["threads"]["conversations"], 1);
        index.tend(NOW + DAY_MS);
        assert_eq!(index.status().data["threads"]["conversations"], 0);
        // Its root alone places a mail of a conversation that left.
        assert_eq!(key(index.place(&mail("old-2", &["old-1"], "old"))), "old");
    }

    #[test]
    fn the_mailbox_is_read_from_where_the_index_had_it_all() {
        let dir = dir("since");
        {
            let index = Index::open(&dir);
            assert!(index.wants_catch_up());
            assert_eq!(index.since(ED, NOW), Some(NOW - KEPT_MS));
            // A reading cut goes on from there; a mail sent meanwhile does not hide the gap.
            index.place_all(&[mail("m1", &[], "m1")], NOW - 300 * DAY_MS);
            index.place(&turn("ed-1", &["k"], "k"));
            index.tend(NOW);
        }
        let index = Index::open(&dir);
        assert_eq!(index.since(ED, NOW), Some(NOW - 301 * DAY_MS));
        assert_eq!(index.caught_up(NOW), (2, 2));
        assert!(!index.wants_catch_up());
        index.tend(NOW + 5 * DAY_MS);
        assert_eq!(
            index.since(ED, NOW + 6 * DAY_MS),
            Some(NOW + 4 * DAY_MS),
            "each day it says up to when it has it all"
        );
        // Another mailbox's index is emptied.
        assert_eq!(index.since("ana@lab.test", NOW), Some(NOW - KEPT_MS));
        assert_eq!(index.status().data["threads"]["mails"], 0);
    }

    #[test]
    fn the_file_is_the_nodes_alone_and_a_broken_one_is_made_again() {
        let dir = dir("file");
        let path = dir.join(FILE);
        fs::write(&path, "this is no database\n".repeat(500)).unwrap();
        let index = Index::open(&dir);
        assert_eq!(key(index.place(&mail("m1", &[], "m1"))), "m1");
        for file in with_sidecars(&path) {
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
    }

    #[test]
    fn an_index_that_cannot_be_opened_leaves_each_mail_to_its_root() {
        let taken = dir("none").join("a-file");
        fs::write(&taken, "").unwrap();
        let index = Index::open(&taken);
        let entry = mail("m1", &["k"], "k");
        assert_eq!(index.place(&entry), None);
        assert_eq!(index.key(&entry), "k");
        assert_eq!(index.since(ED, NOW), None);
        let status = index.status();
        assert_eq!(status.data["threads"], json!({"state": "unavailable"}));
        assert_eq!(status.problem.unwrap().code, "index_unavailable");
    }

    #[test]
    fn a_mailbox_that_cannot_be_read_three_times_leaves_the_index_with_what_it_has() {
        let index = Index::open(&dir("tries"));
        for _ in 0..CATCH_UP_TRIES {
            assert!(index.wants_catch_up());
            assert_eq!(index.status().data["threads"]["state"], "building");
            index.catch_up_failed("the dates: no answer within 15 s");
        }
        assert!(!index.wants_catch_up());
        let status = index.status();
        assert_eq!(status.data["threads"]["state"], "incomplete");
        assert_eq!(status.problem.unwrap().code, "index_incomplete");
    }
}
