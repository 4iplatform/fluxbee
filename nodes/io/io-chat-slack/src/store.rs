//! What the node must find again after a restart (docs/io/io-slack-v1.md §2 item 11, §9), in a
//! SQLite file of its own directory, as io.email.imap keeps its index: each DM with its writer,
//! each group DM (which has several writers, and none of its own: §12.17), each with its progress
//! (its mark, and the messages owed or done beyond it), the messages the skeleton
//! took, each with the window it went in and whether it still carries the `eyes` reaction, the
//! DMs it knows to be another account's of its workspace (§12.14: the channel's door brings every
//! node every call), and up to when every DM of the account was read. It goes with the node; a
//! node made anew starts with none, and reads nothing older than its first login. Two instances
//! of the channel, the one a new credential starts and the one before, share it: a DM's progress
//! is read, changed and kept in one step.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use io_skeleton::anyhow::Result;
use rusqlite::{
    params, Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior,
};

use crate::mark::Progress;
use crate::ts::Ts;

/// The file, in the node's own directory.
const FILE: &str = "slack.db";
/// The shape of its tables. A file of another shape is emptied: no data is carried over.
const SHAPE: i64 = 3;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS dms (
    channel  TEXT PRIMARY KEY,
    writer   TEXT NOT NULL,
    mark     TEXT,
    is_group INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS dms_by_writer ON dms (writer);
CREATE TABLE IF NOT EXISTS pending (
    channel TEXT NOT NULL,
    ts      TEXT NOT NULL,
    done    INTEGER NOT NULL,
    PRIMARY KEY (channel, ts)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS eyes (
    channel TEXT NOT NULL,
    ts      TEXT NOT NULL,
    secs    INTEGER NOT NULL,
    window  TEXT,
    off     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (channel, ts)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS others (
    channel TEXT PRIMARY KEY
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS node (
    name  TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
";
const DROP_ALL: &str = "
DROP TABLE IF EXISTS dms;
DROP TABLE IF EXISTS pending;
DROP TABLE IF EXISTS eyes;
DROP TABLE IF EXISTS others;
DROP TABLE IF EXISTS node;
";
/// The name, in `node`, of the time up to which every DM of the account was read.
const WHOLE_UNTIL: &str = "whole_until";

/// The node's store. One that cannot be opened is said once, and the node goes on with what it has
/// in memory: after a restart it reads nothing older than its login.
pub struct Store {
    state: Mutex<State>,
}

struct State {
    conn: Option<Connection>,
    /// What the file does not hold: everything while it cannot be opened, and the progress of a DM
    /// the node took no message of.
    memory: HashMap<String, Progress>,
    /// Each writer's DM, as met by this instance: found here when the file cannot say.
    writers: HashMap<String, String>,
    /// The DMs of other accounts this instance noted or read from the file.
    others: HashSet<String>,
}

impl Store {
    /// The store kept in `dir`, the node's own directory.
    pub fn open(dir: &Path) -> Self {
        let conn = match open(dir) {
            Ok(conn) => Some(conn),
            Err(error) => {
                tracing::warn!(error = %format!("{error:#}"),
                    "the node's store of its conversations cannot be opened: their marks are kept in memory alone");
                None
            }
        };
        Self {
            state: Mutex::new(State {
                conn,
                memory: HashMap::new(),
                writers: HashMap::new(),
                others: HashSet::new(),
            }),
        }
    }

    /// Whether the file is open.
    pub fn available(&self) -> bool {
        self.lock().conn.is_some()
    }

    /// How many conversations are kept: DMs and group DMs.
    pub fn count(&self) -> u64 {
        self.read("its DMs", |conn| {
            conn.query_row("SELECT COUNT(*) FROM dms", [], |row| row.get::<_, i64>(0))
        })
        .map_or(0, |count| u64::try_from(count).unwrap_or(0))
    }

    /// How many of them are group DMs.
    pub fn groups(&self) -> u64 {
        self.read("its group DMs", |conn| {
            conn.query_row("SELECT COUNT(*) FROM dms WHERE is_group = 1", [], |row| {
                row.get::<_, i64>(0)
            })
        })
        .map_or(0, |count| u64::try_from(count).unwrap_or(0))
    }

    /// A group DM: kept once, with no writer of its own, its progress untouched.
    pub fn group(&self, channel: &str) {
        self.write("a group DM", |conn| {
            conn.execute(
                "INSERT INTO dms (channel, writer, is_group) VALUES (?1, '', 1)
                 ON CONFLICT (channel) DO UPDATE SET writer = '', is_group = 1",
                params![channel],
            )
        });
    }

    /// Whether the file keeps a conversation as a group DM.
    pub fn is_group(&self, channel: &str) -> bool {
        self.read("a group DM", |conn| {
            conn.query_row(
                "SELECT 1 FROM dms WHERE channel = ?1 AND is_group = 1",
                params![channel],
                |_| Ok(()),
            )
            .optional()
        })
        .flatten()
        .is_some()
    }

    /// A DM whose writer is not known yet: kept, so its progress is. One already kept stays as it
    /// is.
    pub fn know(&self, channel: &str) {
        self.write("a DM", |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO dms (channel, writer) VALUES (?1, '')",
                params![channel],
            )
        });
    }

    /// A DM and its writer: kept once, its progress untouched.
    pub fn dm(&self, channel: &str, writer: &str) {
        self.lock()
            .writers
            .insert(writer.to_string(), channel.to_string());
        self.write("a DM", |conn| {
            conn.execute(
                "INSERT INTO dms (channel, writer) VALUES (?1, ?2)
                 ON CONFLICT (channel) DO UPDATE SET writer = excluded.writer",
                params![channel, writer],
            )
        });
    }

    /// Whether the file keeps a DM: the node took a message of it or opened it, so it is the
    /// account's.
    pub fn holds(&self, channel: &str) -> bool {
        self.read("a DM", |conn| {
            conn.query_row(
                "SELECT 1 FROM dms WHERE channel = ?1",
                params![channel],
                |_| Ok(()),
            )
            .optional()
        })
        .flatten()
        .is_some()
    }

    /// A DM of another account of the workspace: noted, so what the door brings of it is dropped
    /// with no call to Slack.
    pub fn other(&self, channel: &str) {
        self.lock().others.insert(channel.to_string());
        self.write("another account's DM", |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO others (channel) VALUES (?1)",
                params![channel],
            )
        });
    }

    /// Whether a DM was noted as another account's, by this instance or one before it.
    pub fn is_other(&self, channel: &str) -> bool {
        if self.lock().others.contains(channel) {
            return true;
        }
        let kept = self
            .read("another account's DM", |conn| {
                conn.query_row(
                    "SELECT 1 FROM others WHERE channel = ?1",
                    params![channel],
                    |_| Ok(()),
                )
                .optional()
            })
            .flatten()
            .is_some();
        if kept {
            self.lock().others.insert(channel.to_string());
        }
        kept
    }

    /// The DM of a writer, by their address in the channel. A group DM is nobody's: the word of
    /// a window of one names the group DM itself.
    pub fn channel_of(&self, writer: &str) -> Option<String> {
        self.read("a writer's DM", |conn| {
            conn.query_row(
                "SELECT channel FROM dms WHERE writer = ?1 AND is_group = 0",
                params![writer],
                |row| row.get::<_, String>(0),
            )
            .optional()
        })
        .flatten()
        .or_else(|| self.lock().writers.get(writer).cloned())
    }

    /// A DM's progress, read, changed by `change` and kept, in one step for every instance of the
    /// channel. That of a DM the file does not have, or while the file cannot be used, is this
    /// instance's alone.
    pub fn progress<T>(&self, channel: &str, change: impl FnOnce(&mut Progress) -> T) -> T {
        let mut guard = self.lock();
        let state = &mut *guard;
        let kept = state
            .conn
            .as_ref()
            .and_then(|conn| match begin(conn, channel) {
                Ok(kept) => kept,
                Err(error) => {
                    tracing::warn!(error = %error, "a DM's progress could not be read");
                    None
                }
            });
        match kept {
            Some((step, mut progress)) => {
                let before = progress.clone();
                let made = change(&mut progress);
                let saved = if progress == before {
                    Ok(())
                } else {
                    keep(&step, channel, &progress)
                };
                if let Err(error) = saved.and_then(|()| step.commit()) {
                    tracing::warn!(error = %error, "a DM's progress could not be kept");
                }
                made
            }
            None => change(state.memory.entry(channel.to_string()).or_default()),
        }
    }

    /// Up to when every DM of the account was read, as last written: when the node's last whole
    /// reading of them began, and before the first one its first login.
    pub fn whole_until(&self) -> Option<Ts> {
        self.read("up to when its DMs were read", |conn| {
            conn.query_row(
                "SELECT value FROM node WHERE name = ?1",
                params![WHOLE_UNTIL],
                |row| row.get::<_, String>(0),
            )
            .optional()
        })
        .flatten()
        .and_then(|value| Ts::read(&value))
    }

    /// Every DM of the account was read up to `at`.
    pub fn whole(&self, at: &Ts) {
        self.write("up to when its DMs were read", |conn| {
            conn.execute(
                "INSERT INTO node (name, value) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
                params![WHOLE_UNTIL, at.as_str()],
            )
        });
    }

    /// The skeleton took a message, and it gets the reaction.
    pub fn eyes(&self, channel: &str, ts: &Ts) {
        self.write("a reaction", |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO eyes (channel, ts, secs) VALUES (?1, ?2, ?3)",
                params![channel, ts.as_str(), secs(ts)],
            )
        });
    }

    /// Whether the skeleton took a message from this node before, with its reaction on or off
    /// since: one it meets again is no new message.
    pub fn met(&self, channel: &str, ts: &Ts) -> bool {
        self.read("a reaction", |conn| {
            conn.query_row(
                "SELECT 1 FROM eyes WHERE channel = ?1 AND ts = ?2",
                params![channel, ts.as_str()],
                |_| Ok(()),
            )
            .optional()
        })
        .flatten()
        .is_some()
    }

    /// The messages a window joined went to the ED as one, which carries the id of the first.
    pub fn window(&self, channel: &str, joined: &[Ts], first: &Ts) {
        self.write("a window's reactions", |conn| {
            let mut changed = 0;
            for ts in joined {
                changed += conn.execute(
                    "UPDATE eyes SET window = ?3 WHERE channel = ?1 AND ts = ?2",
                    params![channel, ts.as_str(), first.as_str()],
                )?;
            }
            Ok(changed)
        });
    }

    /// The messages that still carry the reaction and went in the window whose message has this
    /// id.
    pub fn eyes_of(&self, channel: &str, window: &str) -> Vec<Ts> {
        self.read("a window's reactions", |conn| {
            let mut rows =
                conn.prepare("SELECT ts FROM eyes WHERE channel = ?1 AND window = ?2 AND off = 0")?;
            let found = rows
                .query_map(params![channel, window], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(found)
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|ts| Ts::read(ts))
        .collect()
    }

    /// A message carries the reaction no more. It stays met.
    pub fn no_eyes(&self, channel: &str, ts: &Ts) {
        self.write("a reaction", |conn| {
            conn.execute(
                "UPDATE eyes SET off = 1 WHERE channel = ?1 AND ts = ?2",
                params![channel, ts.as_str()],
            )
        });
    }

    /// Forgets the messages met that are older than `before`: a reaction one still carries stays
    /// in Slack, as "seen".
    pub fn forget_eyes(&self, before: &Ts) {
        self.write("old reactions", |conn| {
            conn.execute("DELETE FROM eyes WHERE secs < ?1", params![secs(before)])
        });
    }

    fn read<T>(
        &self,
        what: &str,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let state = self.lock();
        let conn = state.conn.as_ref()?;
        match read(conn) {
            Ok(found) => Some(found),
            Err(error) => {
                tracing::warn!(error = %error, what, "the node's store could not be read");
                None
            }
        }
    }

    fn write(&self, what: &str, write: impl FnOnce(&Connection) -> rusqlite::Result<usize>) {
        let state = self.lock();
        let Some(conn) = state.conn.as_ref() else {
            return;
        };
        if let Err(error) = write(conn) {
            tracing::warn!(error = %error, what, "the node's store could not be written");
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Begins a step on a DM's progress: the step, and the progress as kept. None for a DM the file
/// does not have.
fn begin<'conn>(
    conn: &'conn Connection,
    channel: &str,
) -> rusqlite::Result<Option<(Transaction<'conn>, Progress)>> {
    let step = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let mark = step
        .query_row(
            "SELECT mark FROM dms WHERE channel = ?1",
            params![channel],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(mark) = mark else {
        return Ok(None);
    };
    let mut progress = Progress::at(mark.and_then(|mark| Ts::read(&mark)));
    {
        let mut rows = step.prepare("SELECT ts, done FROM pending WHERE channel = ?1")?;
        let pending = rows.query_map(params![channel], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })?;
        for row in pending {
            let (ts, done) = row?;
            if let Some(ts) = Ts::read(&ts) {
                progress.restore(ts, done);
            }
        }
    }
    Ok(Some((step, progress)))
}

/// Keeps a DM's progress, within its step.
fn keep(step: &Transaction, channel: &str, progress: &Progress) -> rusqlite::Result<()> {
    step.execute("DELETE FROM pending WHERE channel = ?1", params![channel])?;
    for (ts, done) in progress.pending() {
        step.execute(
            "INSERT INTO pending (channel, ts, done) VALUES (?1, ?2, ?3)",
            params![channel, ts.as_str(), done],
        )?;
    }
    step.execute(
        "UPDATE dms SET mark = ?2 WHERE channel = ?1",
        params![channel, progress.mark().map(Ts::as_str)],
    )?;
    Ok(())
}

/// A ts's second, as SQLite keeps a number.
fn secs(ts: &Ts) -> i64 {
    i64::try_from(ts.secs()).unwrap_or(i64::MAX)
}

/// The file open, made when it is not there. One that is no SQLite file, or a broken one, is removed
/// and made again.
fn open(dir: &Path) -> Result<Connection> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    match open_file(&path) {
        Err(error) if error.downcast_ref().is_some_and(is_broken) => {
            tracing::warn!(error = %error,
                "the node's store of its conversations cannot be read: it is made again, empty");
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("io-chat-slack-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ts(raw: &str) -> Ts {
        Ts::read(raw).expect("a ts")
    }

    fn mark(store: &Store, channel: &str) -> Option<Ts> {
        store.progress(channel, |dm| dm.mark().cloned())
    }

    #[test]
    fn a_dm_keeps_its_writer_and_its_mark_across_a_restart() {
        let dir = dir("marks");
        {
            let store = Store::open(&dir);
            assert!(store.available());
            assert_eq!(store.count(), 0);
            store.dm("D1", "T1/U1");
            store.dm("D2", "T1/U2");
            store.progress("D1", |dm| dm.settle(&ts("1700000000.000100")));
            store.progress("D1", |dm| dm.settle(&ts("1700000000.000300")));
            // Its writer met again leaves its mark.
            store.dm("D1", "T1/U1");
            // The progress of a DM the store does not have stays in memory.
            store.progress("D9", |dm| dm.settle(&ts("1700000000.000100")));
            assert_eq!(mark(&store, "D9"), Some(ts("1700000000.000100")));
        }
        let store = Store::open(&dir);
        assert_eq!(store.count(), 2);
        assert_eq!(mark(&store, "D1"), Some(ts("1700000000.000300")));
        assert_eq!(mark(&store, "D2"), None);
        assert_eq!(mark(&store, "D9"), None);
        assert_eq!(store.channel_of("T1/U1").as_deref(), Some("D1"));
        assert_eq!(store.channel_of("T1/U2").as_deref(), Some("D2"));
        assert_eq!(store.channel_of("T1/U9"), None);
    }

    #[test]
    fn a_dms_progress_is_one_for_two_instances_and_across_a_restart() {
        let dir = dir("progress");
        let (m1, m2, m3) = (
            ts("1700000000.000100"),
            ts("1700000004.000100"),
            ts("1700000060.000100"),
        );
        {
            let before = Store::open(&dir);
            let new = Store::open(&dir);
            before.dm("D1", "T1/U1");
            before.progress("D1", |dm| {
                dm.owe(&m1);
                dm.owe(&m2);
                dm.owe(&m3);
            });
            // The other instance reads the word of the later window, then of the first.
            new.progress("D1", |dm| dm.settle(&m3));
            assert_eq!(mark(&before, "D1"), None);
            assert!(before.progress("D1", |dm| dm.settled(&m3)));
            new.progress("D1", |dm| dm.settle(&m1));
            assert_eq!(mark(&before, "D1"), Some(m1.clone()));
        }
        // After a restart the message still owed is owed, and the one done is not handed again.
        let store = Store::open(&dir);
        assert_eq!(
            store.progress("D1", |dm| dm.owed().cloned().collect::<Vec<_>>()),
            vec![m2.clone()]
        );
        assert!(store.progress("D1", |dm| dm.settled(&m3)));
        store.progress("D1", |dm| dm.settle(&m2));
        assert_eq!(mark(&store, "D1"), Some(m3));
    }

    #[test]
    fn up_to_when_its_dms_were_read_is_kept() {
        let dir = dir("whole");
        let store = Store::open(&dir);
        assert_eq!(
            store.whole_until(),
            None,
            "a node made anew read nothing yet"
        );
        store.whole(&Ts::at_second(1_700_000_000));
        store.whole(&Ts::at_second(1_700_003_600));
        assert_eq!(
            Store::open(&dir).whole_until(),
            Some(Ts::at_second(1_700_003_600))
        );
    }

    #[test]
    fn a_dm_of_another_account_stays_noted_and_one_the_node_took_is_held() {
        let dir = dir("others");
        {
            let store = Store::open(&dir);
            assert!(!store.holds("D1") && !store.is_other("D1"));
            store.dm("D1", "T1/U1");
            store.know("D2");
            store.other("D8");
            store.other("D8");
            assert!(store.holds("D1") && store.holds("D2"));
            assert!(store.is_other("D8"));
            assert!(!store.is_other("D1") && !store.holds("D8"));
        }
        // After a restart the file says both, and a DM never met is neither.
        let store = Store::open(&dir);
        assert!(store.holds("D1") && store.holds("D2"));
        assert!(store.is_other("D8"));
        assert!(!store.holds("D9") && !store.is_other("D9"));
        assert_eq!(
            store.count(),
            2,
            "another account's DM is none of the node's"
        );
    }

    /// docs/io/io-slack-v1.md §12.17, details 3, 6 and 7: a group DM is kept with no writer of its
    /// own, counted apart, and never found as a writer's DM.
    #[test]
    fn a_group_dm_is_kept_with_no_writer_and_counted_apart() {
        let dir = dir("groups");
        {
            let store = Store::open(&dir);
            store.dm("D1", "T1/U1");
            assert!(!store.is_group("G1") && !store.holds("G1"));
            // Known before its kind was kept, as a message whose writer Slack could not say yet.
            store.know("G1");
            store.progress("G1", |dm| dm.owe(&ts("1700000000.000100")));
            assert!(!store.is_group("G1"));
            store.group("G1");
            store.group("G1");
            store.group("G2");
            assert!(store.is_group("G1") && store.holds("G1"));
            assert!(!store.is_group("D1"));
            assert_eq!((store.count(), store.groups()), (3, 2));
            // One of its writers has a DM of their own: the DM is theirs, the group DM nobody's.
            assert_eq!(store.channel_of("T1/U1").as_deref(), Some("D1"));
            assert_eq!(store.channel_of(""), None);
        }
        let store = Store::open(&dir);
        assert!(store.is_group("G1") && store.is_group("G2"));
        assert_eq!((store.count(), store.groups()), (3, 2));
        assert_eq!(
            store.progress("G1", |dm| dm.owed().cloned().collect::<Vec<_>>()),
            vec![ts("1700000000.000100")],
            "what it owed stays owed"
        );
        assert_eq!(store.channel_of(""), None);
    }

    #[test]
    fn a_file_of_another_shape_is_emptied() {
        let dir = dir("shape");
        {
            let store = Store::open(&dir);
            store.dm("D1", "T1/U1");
            store.other("D8");
            store.whole(&Ts::at_second(1_700_000_000));
        }
        // As the file of the node's account before: another shape's.
        let conn = Connection::open(dir.join(FILE)).unwrap();
        conn.pragma_update(None, "user_version", SHAPE - 1).unwrap();
        drop(conn);
        let store = Store::open(&dir);
        assert!(store.available());
        assert_eq!(store.count(), 0);
        assert!(!store.is_other("D8"));
        assert_eq!(store.whole_until(), None);
    }

    #[test]
    fn the_reactions_are_found_by_the_window_they_went_in() {
        let dir = dir("eyes");
        let store = Store::open(&dir);
        let (m1, m2, m3) = (
            ts("1700000000.000100"),
            ts("1700000004.000100"),
            ts("1700000060.000100"),
        );
        for message in [&m1, &m2, &m3] {
            store.eyes("D1", message);
        }
        store.eyes("D1", &m1);
        assert!(store.met("D1", &m2));
        assert!(!store.met("D2", &m2));
        assert!(store.eyes_of("D1", m1.as_str()).is_empty(), "no window yet");

        store.window("D1", &[m1.clone(), m2.clone()], &m1);
        let mut found = store.eyes_of("D1", m1.as_str());
        found.sort();
        assert_eq!(found, vec![m1.clone(), m2.clone()]);
        assert!(store.eyes_of("D1", m3.as_str()).is_empty());
        assert!(store.eyes_of("D2", m1.as_str()).is_empty());

        store.no_eyes("D1", &m1);
        assert_eq!(store.eyes_of("D1", m1.as_str()), vec![m2.clone()]);
        assert!(store.met("D1", &m1), "met still, with its reaction off");
        store.forget_eyes(&Ts::at_second(1_700_000_050));
        assert!(!store.met("D1", &m2), "an old one is forgotten");
        assert!(store.met("D1", &m3));
    }

    #[test]
    fn a_dm_is_kept_before_its_writer_is_known() {
        let dir = dir("know");
        let store = Store::open(&dir);
        assert_eq!(store.count(), 0);
        store.know("D1");
        store.progress("D1", |dm| dm.owe(&ts("1700000000.000100")));
        assert_eq!(store.count(), 1);
        store.dm("D1", "T1/U1");
        // Known again, it keeps its writer and what it owes.
        store.know("D1");
        assert_eq!(store.count(), 1);
        assert_eq!(store.channel_of("T1/U1").as_deref(), Some("D1"));
        assert_eq!(
            Store::open(&dir).progress("D1", |dm| dm.owed().cloned().collect::<Vec<_>>()),
            vec![ts("1700000000.000100")]
        );
    }

    #[test]
    fn the_file_is_the_nodes_alone_and_a_broken_one_is_made_again() {
        let dir = dir("file");
        let path = dir.join(FILE);
        fs::write(&path, "this is no database\n".repeat(500)).unwrap();
        let store = Store::open(&dir);
        assert!(store.available());
        store.dm("D1", "T1/U1");
        assert_eq!(store.count(), 1);
        for file in with_sidecars(&path) {
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
    }

    #[test]
    fn a_store_that_cannot_be_opened_keeps_nothing_and_breaks_nothing() {
        let taken = dir("none").join("a-file");
        fs::write(&taken, "").unwrap();
        let store = Store::open(&taken);
        assert!(!store.available());
        store.dm("D1", "T1/U1");
        store.progress("D1", |dm| dm.settle(&ts("1700000000.000100")));
        store.eyes("D1", &ts("1700000000.000100"));
        store.other("D8");
        assert_eq!(store.whole_until(), None);
        assert!(!store.holds("D1"), "the file says nothing");
        assert!(!store.met("D1", &ts("1700000000.000100")));
        assert_eq!(store.count(), 0);
        // What it has in memory still serves this instance.
        assert!(store.is_other("D8"));
        assert_eq!(store.channel_of("T1/U1").as_deref(), Some("D1"));
        assert_eq!(mark(&store, "D1"), Some(ts("1700000000.000100")));
    }
}
