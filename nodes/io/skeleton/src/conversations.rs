//! The node's conversations, by Fluxbee's thread id (docs/ich-and-identifiers-v1.md §6.2, §11.3):
//! how each goes on from its last message, and how each message that came is answered.
//!
//! The way back is the node's datum and lives here alone: no message carries it. A message for the
//! channel names its thread and, when it answers a message, that message's id; the skeleton reads
//! here how it goes and hands the channel the `Reply` the channel itself gave.
//!
//! One SQLite file, `conversations.db`, in the node's own directory, the same for every IO. It
//! holds thread ids, message ids and each channel's own `Reply`, never a message's text. A
//! conversation is kept 400 days after its last message. When the file cannot be opened the node
//! keeps its conversations in memory, until its stop.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{params, Connection, ErrorCode, OptionalExtension};
use serde_json::{json, Value};

use crate::message::Reply;

const FILE: &str = "conversations.db";
/// The file's shape, its `user_version`. A file of another is emptied: what it held is the old
/// shape's, and nothing reads it.
const SHAPE: i64 = 1;
const DAY_MS: i64 = 24 * 60 * 60 * 1_000;
/// How long a conversation is kept after its last message: a task is due in 366 days at most.
const KEPT_MS: i64 = 400 * DAY_MS;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS conversations (
    thread_id  TEXT PRIMARY KEY,
    last_reply TEXT,
    last_at_ms INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS idx_conversations_last ON conversations (last_at_ms);
CREATE TABLE IF NOT EXISTS messages (
    thread_id TEXT NOT NULL REFERENCES conversations (thread_id) ON DELETE CASCADE,
    id        TEXT NOT NULL,
    reply     TEXT NOT NULL,
    PRIMARY KEY (thread_id, id)
) WITHOUT ROWID;
";

const DROP_ALL: &str = "
DROP TABLE IF EXISTS messages;
DROP TABLE IF EXISTS conversations;
";

/// How a message for the channel goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// It answers a message the index has: by that message's reply.
    Answer(Reply),
    /// It goes on in its conversation: by the reply of its last message that took an answer, or of
    /// its opening.
    GoesOn(Reply),
    /// The node has no such conversation: it never came by this node, or it is older than 400 days.
    Unknown,
    /// The node has the conversation, and nothing goes to it: no message of it took an answer.
    NoAnswer,
    /// The index could not be read, and why.
    Unread(String),
}

/// The index of one node.
pub(crate) struct Conversations {
    conn: Mutex<Connection>,
    /// When `tend` last did its work.
    tended_ms: Mutex<Option<i64>>,
}

/// Now, in ms since 1970.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text_of(reply: &Reply) -> String {
    json!({"kind": reply.kind, "address": reply.address, "params": reply.params}).to_string()
}

fn reply_of(text: &str) -> Option<Reply> {
    let value: Value = serde_json::from_str(text).ok()?;
    Some(Reply {
        kind: value.get("kind")?.as_str()?.to_string(),
        address: value.get("address")?.as_str()?.to_string(),
        params: value.get("params").cloned().unwrap_or(Value::Null),
    })
}

impl Conversations {
    /// The index kept in `dir`, the node's own directory; in memory when there is no directory, or
    /// its file cannot be opened.
    pub fn open(dir: Option<&Path>) -> Self {
        let on_disk = dir.map(open).and_then(|opened| {
            opened
                .inspect_err(|error| {
                    tracing::warn!(error = %format!("{error:#}"),
                        "the index of conversations cannot be opened: they are kept in memory, \
                         until the node stops");
                })
                .ok()
        });
        let conn = match on_disk {
            Some(conn) => conn,
            None => in_memory(),
        };
        Self {
            conn: Mutex::new(conn),
            tended_ms: Mutex::new(None),
        }
    }

    /// A message that came: `id`, in `thread_id`, at `now_ms`. With a `reply` it takes an answer,
    /// by it, and the conversation goes on from it. Without one nothing goes to it: the
    /// conversation is kept, and goes on as before.
    pub fn came(&self, thread_id: &str, id: &str, reply: Option<&Reply>, now_ms: i64) {
        self.tend(now_ms);
        let reply = reply.map(text_of);
        self.write("a message that came", |conn| {
            touch(conn, thread_id, reply.as_deref(), now_ms)?;
            if let Some(reply) = &reply {
                conn.execute(
                    "INSERT INTO messages (thread_id, id, reply) VALUES (?1, ?2, ?3)
                     ON CONFLICT (thread_id, id) DO UPDATE SET reply = excluded.reply",
                    params![thread_id, id, reply],
                )?;
            }
            Ok(())
        });
    }

    /// A conversation opened to write first: its first message goes by `reply`, which its channel
    /// gave.
    pub fn opened(&self, thread_id: &str, reply: &Reply, now_ms: i64) {
        self.tend(now_ms);
        let reply = text_of(reply);
        self.write("a conversation opened", |conn| {
            touch(conn, thread_id, Some(&reply), now_ms)
        });
    }

    /// A message went in `thread_id`: the conversation is kept 400 days more, and goes on as it did.
    pub fn went(&self, thread_id: &str, now_ms: i64) {
        self.tend(now_ms);
        self.write("a message that went", |conn| {
            touch(conn, thread_id, None, now_ms)
        });
    }

    /// How a message for `thread_id` goes: by the reply of the message `answers`, when the index
    /// has it; else by the one the conversation goes on by.
    pub fn route(&self, thread_id: &str, answers: Option<&str>) -> Route {
        let conn = lock(&self.conn);
        let read = || -> rusqlite::Result<Route> {
            if let Some(id) = answers {
                let reply: Option<String> = conn
                    .query_row(
                        "SELECT reply FROM messages WHERE thread_id = ?1 AND id = ?2",
                        params![thread_id, id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(reply) = reply.as_deref().and_then(reply_of) {
                    return Ok(Route::Answer(reply));
                }
            }
            let last: Option<Option<String>> = conn
                .query_row(
                    "SELECT last_reply FROM conversations WHERE thread_id = ?1",
                    params![thread_id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(match last {
                None => Route::Unknown,
                Some(None) => Route::NoAnswer,
                Some(Some(reply)) => reply_of(&reply).map_or(Route::NoAnswer, Route::GoesOn),
            })
        };
        read().unwrap_or_else(|error| Route::Unread(error.to_string()))
    }

    /// Forgets the conversations whose last message is older than 400 days, once a day.
    fn tend(&self, now_ms: i64) {
        {
            let mut tended = lock(&self.tended_ms);
            if tended.is_some_and(|at| now_ms - at < DAY_MS) {
                return;
            }
            *tended = Some(now_ms);
        }
        self.write("the daily tending", |conn| {
            conn.execute(
                "DELETE FROM conversations WHERE last_at_ms < ?1",
                params![now_ms - KEPT_MS],
            )
            .map(|_| ())
        });
    }

    /// One write. A failure is logged and the write is lost: a message for that conversation is
    /// then refused, and its sender told.
    fn write(&self, what: &str, work: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
        let conn = lock(&self.conn);
        if let Err(error) = work(&conn) {
            tracing::warn!(what, error = %error, "the index of conversations was not written");
        }
    }
}

/// The conversation's row, made or renewed: its last message is at `now_ms`, and it goes on by
/// `reply` when there is one, else as it did.
fn touch(
    conn: &Connection,
    thread_id: &str,
    reply: Option<&str>,
    now_ms: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO conversations (thread_id, last_reply, last_at_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT (thread_id) DO UPDATE SET
             last_reply = COALESCE(excluded.last_reply, last_reply),
             last_at_ms = MAX(excluded.last_at_ms, last_at_ms)",
        params![thread_id, reply, now_ms],
    )
    .map(|_| ())
}

fn in_memory() -> Connection {
    // An in-memory database opens unless the process has no memory left, which nothing survives.
    let conn = Connection::open_in_memory().expect("an in-memory SQLite database");
    let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
    let _ = conn.execute_batch(SCHEMA);
    conn
}

/// The file open, made when it is not there. One that is no SQLite file, or a broken one, is removed
/// and made again, empty.
fn open(dir: &Path) -> anyhow::Result<Connection> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    match open_file(&path) {
        Err(error) if error.downcast_ref().is_some_and(is_broken) => {
            tracing::warn!(error = %error,
                "the index of conversations cannot be read: it is made again, empty");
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

fn open_file(path: &Path) -> anyhow::Result<Connection> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(kind: &str, address: &str) -> Reply {
        Reply {
            kind: kind.to_string(),
            address: address.to_string(),
            params: json!({"n": 1}),
        }
    }

    /// The answer to a message goes by that message's reply; anything else goes on from the
    /// conversation's last message that took an answer, which a message that takes none does not
    /// move (docs/ich-and-identifiers-v1.md §6.2).
    #[test]
    fn an_answer_goes_by_its_message_and_the_rest_by_the_conversations_last() {
        let index = Conversations::open(None);
        assert_eq!(index.route("thread:1", None), Route::Unknown);

        index.came("thread:1", "monday", Some(&reply("post", "ana")), 1);
        index.came(
            "thread:1",
            "wednesday",
            Some(&reply("post", "ana+marta")),
            2,
        );
        assert_eq!(
            index.route("thread:1", Some("monday")),
            Route::Answer(reply("post", "ana"))
        );
        assert_eq!(
            index.route("thread:1", None),
            Route::GoesOn(reply("post", "ana+marta"))
        );
        // A message the index does not have is answered from the conversation's last.
        assert_eq!(
            index.route("thread:1", Some("lost")),
            Route::GoesOn(reply("post", "ana+marta"))
        );

        // A machine's mail takes no answer and moves nothing; nor does a message that went.
        index.came("thread:1", "machine", None, 3);
        index.went("thread:1", 4);
        assert_eq!(
            index.route("thread:1", None),
            Route::GoesOn(reply("post", "ana+marta"))
        );
        assert_eq!(
            index.route("thread:1", Some("machine")),
            Route::GoesOn(reply("post", "ana+marta"))
        );

        // A conversation whose only message takes none is known, and nothing goes to it.
        index.came("thread:2", "bounce", None, 5);
        assert_eq!(index.route("thread:2", None), Route::NoAnswer);
    }

    /// A conversation opened to write first goes by what its channel gave, until a message that
    /// takes an answer comes in it.
    #[test]
    fn an_opened_conversation_goes_by_its_opening() {
        let index = Conversations::open(None);
        index.opened("thread:new", &reply("new", "juan"), 1);
        index.went("thread:new", 2);
        assert_eq!(
            index.route("thread:new", None),
            Route::GoesOn(reply("new", "juan"))
        );
        index.came("thread:new", "his-answer", Some(&reply("post", "juan")), 3);
        assert_eq!(
            index.route("thread:new", None),
            Route::GoesOn(reply("post", "juan"))
        );
    }

    /// A conversation goes 400 days after its last message, with its messages; the file keeps what
    /// it holds across instances, 0600.
    #[test]
    fn a_conversation_is_kept_400_days_in_the_nodes_own_file() {
        let dir = std::env::temp_dir().join(format!("io-skeleton-conv-{}", uuid::Uuid::new_v4()));
        {
            let index = Conversations::open(Some(&dir));
            index.came("thread:old", "a", Some(&reply("post", "ana")), 0);
            index.came("thread:new", "b", Some(&reply("post", "leo")), 399 * DAY_MS);
        }
        let mode = fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let index = Conversations::open(Some(&dir));
        assert_eq!(
            index.route("thread:old", Some("a")),
            Route::Answer(reply("post", "ana"))
        );
        // The daily tending runs with a write.
        index.came("thread:other", "c", None, 401 * DAY_MS);
        assert_eq!(index.route("thread:old", Some("a")), Route::Unknown);
        assert_eq!(
            index.route("thread:new", None),
            Route::GoesOn(reply("post", "leo"))
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
