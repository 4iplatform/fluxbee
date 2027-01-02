//! What crosses between a channel and the skeleton: an arrival, a message for the channel, and how
//! a send went (docs/io/io-skeleton-v1.md §3).

use std::time::Duration;

use fluxbee_sdk::delivery::retry_delay;
use serde_json::{Map, Value};

/// The longest address identity keeps: its shared memory holds an address in 256 bytes.
pub const ADDRESS_MAX_BYTES: usize = 255;

/// The most an arrival's own data takes, serialized (stage 2 §3).
pub const DATA_MAX_BYTES: usize = 8 * 1024;

/// The most addresses a message for the channel asks to copy (stage 2 §11).
pub const CC_MAX: usize = 5;

/// The names the skeleton writes in `meta.context.io` (docs/ich-and-identifiers-v1.md §6.1), and
/// `in_reply_to`, `cc` and `forward`, which it reads on a message for the channel (§6.2; stage 2
/// §10, §11): an arrival's own data never uses them.
pub const SKELETON_IO_NAMES: [&str; 7] = [
    "channel",
    "sender",
    "conversation",
    "message",
    "in_reply_to",
    "cc",
    "forward",
];

/// Why an arrival is not taken while the node, or its instance, stops.
pub(crate) const STOPPED: &str = "stopped";

/// The most people a conversation's other readers are named by (`Others`).
pub const OTHERS_NAMED_MAX: usize = 10;

/// The longest name a message shows of one of them, in characters.
const SHOWN_NAME_MAX_CHARS: usize = 80;

/// Who wrote, in the channel's terms. Its address names who, never where: one person writing in two
/// conversations of a channel has one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writer {
    pub address: String,
    /// The name the channel gives, when it gives one.
    pub name: Option<String>,
    /// An agent (a program) rather than a person.
    pub agent: bool,
    /// One more identifier of theirs, which the channel proved.
    pub proven: Option<Proven>,
}

/// One more identifier of a writer, which their channel proved and answers for: the email Slack
/// confirmed for a member of its workspace. SY.identity takes it as writing from it, the first time
/// it meets the writer (docs/io/io-slack-v1.md §9): who a mail from it would be is who writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proven {
    /// Its type, as SY.identity names a medium: `email`.
    pub kind: String,
    /// The identifier, as the channel gives it.
    pub identifier: String,
}

impl Writer {
    /// A person, by their address in the channel.
    pub fn person(address: &str) -> Self {
        Self {
            address: address.to_string(),
            name: None,
            agent: false,
            proven: None,
        }
    }

    /// An agent, by its address in the channel.
    pub fn agent(address: &str) -> Self {
        Self {
            address: address.to_string(),
            name: None,
            agent: true,
            proven: None,
        }
    }

    /// The name the channel gives.
    pub fn named(mut self, name: &str) -> Self {
        self.name = Some(name.to_string());
        self
    }

    /// One more identifier of theirs that the channel proved, by its type (`email`). Only what the
    /// channel itself answers for: never what the writer typed.
    pub fn proven(mut self, kind: &str, identifier: &str) -> Self {
        self.proven = Some(Proven {
            kind: kind.to_string(),
            identifier: identifier.to_string(),
        });
        self
    }
}

/// Who else reads a conversation, besides who writes and the node's own person: a fact of the
/// conversation its channel says with an arrival (docs/io/io-slack-v1.md §12.17, details 8 and 9).
/// The skeleton writes it in the message (`meta.context.io.conversation.others`) and, once for a
/// window, in the head of its text. Names as the medium shows them; never an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Others {
    /// How many they are.
    pub count: u32,
    /// Up to `OTHERS_NAMED_MAX` of them, by the name the medium shows.
    pub names: Vec<String>,
}

impl Others {
    /// `count` other readers, named by `names` as far as the medium names them: each on one line,
    /// the empty ones left, the first `OTHERS_NAMED_MAX` kept. They are never fewer than the ones
    /// named. None when nobody else reads.
    pub fn new(count: u32, names: &[String]) -> Option<Self> {
        let names: Vec<String> = names
            .iter()
            .map(|name| one_line(name.as_str()))
            .filter(|name| !name.is_empty())
            .take(OTHERS_NAMED_MAX)
            .collect();
        let count = count.max(names.len() as u32);
        (count > 0).then_some(Self { count, names })
    }
}

/// A name as one line of a message's head: its spaces single, no bracket (the head's own marks),
/// within `SHOWN_NAME_MAX_CHARS`.
pub(crate) fn one_line(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words
        .join(" ")
        .chars()
        .filter(|c| !matches!(c, '[' | ']'))
        .take(SHOWN_NAME_MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Where a message was written: one of the SDK's three kinds of thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conversation {
    /// A thread inside a conversation.
    Thread { id: String, thread: String },
    /// A conversation, as one thread.
    Channel { id: String },
    /// The pair of the writer and the node.
    Pair,
}

impl Conversation {
    pub fn thread(id: &str, thread: &str) -> Self {
        Self::Thread {
            id: id.to_string(),
            thread: thread.to_string(),
        }
    }

    pub fn channel(id: &str) -> Self {
        Self::Channel { id: id.to_string() }
    }

    pub fn pair() -> Self {
        Self::Pair
    }
}

/// How to answer a message, in the channel's own terms. The skeleton keeps it in the node's index
/// of conversations and gives it back with the message that goes by it: it never leaves the node
/// (docs/ich-and-identifiers-v1.md §6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub kind: String,
    pub address: String,
    pub params: Value,
}

/// A conversation a channel opened so its IO can write first (stage 2 §4): the conversation, as the
/// person's answers will arrive in it, and how to write in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub conversation: Conversation,
    pub reply: Reply,
}

/// What a channel says of its own work (docs/io/io-skeleton-v1.md §4, row 4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelStatus {
    /// The status's `extensions.channel`, left out when empty.
    pub data: Map<String, Value>,
    /// What of it does not work while the channel goes on: the node reads `DEGRADED` with it.
    pub problem: Option<ChannelProblem>,
}

/// Something of a channel's own that does not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelProblem {
    /// Its name, the status's `last_error.code`: lowercase words joined by `_`.
    pub code: String,
    pub detail: String,
}

/// A file that came in, or goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    /// Its media type, when known.
    pub mime: Option<String>,
    pub bytes: Vec<u8>,
}

/// A message that came in from the channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrival {
    pub from: Writer,
    pub conversation: Conversation,
    /// The message's id in the channel, for duplicates.
    pub id: String,
    /// Its time, as the channel gives it.
    pub at: Option<String>,
    pub text: String,
    pub files: Vec<File>,
    /// How to answer it, and how its conversation goes on from it. Without one it takes no answer
    /// (the message says so, `message.takes_answer`), and its conversation goes on as before it.
    pub reply: Option<Reply>,
    /// The IO's own data, at the top of `meta.context.io` (stage 2 §3).
    pub data: Map<String, Value>,
    /// Who else reads its conversation, when others do (`Others`).
    pub others: Option<Others>,
}

impl Arrival {
    pub fn new(from: Writer, conversation: Conversation, id: &str, text: &str) -> Self {
        Self {
            from,
            conversation,
            id: id.to_string(),
            at: None,
            text: text.to_string(),
            files: Vec::new(),
            reply: None,
            data: Map::new(),
            others: None,
        }
    }

    /// Who else reads its conversation: how many, and the names the medium shows of them
    /// (`Others::new`). With nobody else, nothing is said.
    pub fn read_by(mut self, count: u32, names: &[String]) -> Self {
        self.others = Others::new(count, names);
        self
    }

    /// How to answer it: a kind and an address of the channel's.
    pub fn reply(mut self, kind: &str, address: &str) -> Self {
        self.reply = Some(Reply {
            kind: kind.to_string(),
            address: address.to_string(),
            params: Value::Object(Default::default()),
        });
        self
    }

    /// The channel's own parameters for the answer.
    pub fn reply_params(mut self, params: Value) -> Self {
        if let Some(reply) = self.reply.as_mut() {
            reply.params = params;
        }
        self
    }

    pub fn at(mut self, at: &str) -> Self {
        self.at = Some(at.to_string());
        self
    }

    pub fn file(mut self, file: File) -> Self {
        self.files.push(file);
        self
    }

    /// One name of the IO's own data, which goes at the top of `meta.context.io` beside the
    /// skeleton's names and is never read by it (stage 2 §3). The same name again replaces it.
    pub fn data(mut self, name: &str, value: Value) -> Self {
        self.data.insert(name.to_string(), value);
        self
    }

    /// What makes it unfit to take, if anything: an empty id or address, an address longer than
    /// identity keeps, or its own data under a skeleton's name or past 8 KiB. Each is the IO's bug.
    pub fn problem(&self) -> Option<String> {
        if self.id.trim().is_empty() {
            return Some("the arrival has no id".to_string());
        }
        let address = self.from.address.trim();
        if address.is_empty() {
            return Some("the arrival names no writer".to_string());
        }
        if address.len() > ADDRESS_MAX_BYTES {
            return Some(format!(
                "the writer's address is longer than {ADDRESS_MAX_BYTES} bytes"
            ));
        }
        if let Some(name) = self
            .data
            .keys()
            .find(|name| SKELETON_IO_NAMES.contains(&name.as_str()))
        {
            return Some(format!("'{name}' is a name of the skeleton"));
        }
        let size = serde_json::to_vec(&self.data).map_or(usize::MAX, |bytes| bytes.len());
        if size > DATA_MAX_BYTES {
            return Some(format!(
                "the arrival's data is {size} bytes, past {DATA_MAX_BYTES}"
            ));
        }
        None
    }
}

/// Why a message for the channel is a notice, when it is one: a fixed text the skeleton writes for
/// a message nothing took, or one answered with an error (row 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The reason it carries: as `NOT_TAKEN` named it, or an error's, `failed` or `unavailable`.
    pub reason: String,
}

/// A message for the channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Outbound {
    pub text: String,
    /// Its files, with the blobs already read.
    pub files: Vec<File>,
    /// How it goes, as the channel gave it, read from the node's index of conversations: the reply
    /// of the message it answers (`answers`), else that of the conversation's last message that
    /// took an answer, or of its opening.
    pub reply: Reply,
    /// The id of the message it answers, as its arrival gave it, when `reply` is that message's.
    /// None for one that goes on in its conversation and answers no message in particular: a task
    /// that is due, a result that comes later, a message written first. A channel that knows its
    /// conversation's last message better than the last that came (a mailbox, which also holds
    /// what went from it) goes on from that one.
    pub answers: Option<String>,
    /// Fluxbee's thread id of the conversation.
    pub thread_id: Option<String>,
    /// `Some` when it is the skeleton's notice rather than an answer.
    pub notice: Option<Notice>,
    /// The name of the person the IO works for, as identity has it, once confirmed (row 10;
    /// FINDINGS A-444): for a channel that shows a name with each message, as a mail's `From`.
    /// The skeleton sets it at the send.
    pub person_name: Option<String>,
    /// The message it forwards, below its text (stage 2 §10): only for a channel that makes forwards
    /// of its own (`Channel::forwards`). Another gets it folded into `text` and `files`.
    pub forward: Option<Forward>,
    /// The addresses of the people the agent asks to copy, in the channel's terms (stage 2 §11):
    /// `meta.context.io.cc` names each by ILK and the skeleton finds their address
    /// (docs/ich-and-identifiers-v1.md §7.2), each once, at most `CC_MAX`. A channel with copies of
    /// its own writes them, as a mail's `Cc`; another ignores them.
    pub cc: Vec<String>,
}

/// A message forwarded with a message for the channel (stage 2 §10;
/// docs/digital-executive-v1-forwards.md §3): the one the ED was answering, as it reached the ED,
/// by this node or by another, of any channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Forward {
    /// Its writer's name, as its medium showed it; none when its node gave none.
    pub writer_name: Option<String>,
    /// When it was written, as RFC 3339, when its channel said.
    pub at: Option<String>,
    /// The medium it came by: `email`, `slack`.
    pub channel: String,
    /// Its id in that channel, as its arrival gave it.
    pub id: String,
    /// Whether it came by this very node, told by the ICH it came by, so the channel may take the
    /// original from its own source (a mailbox, its mail whole).
    pub own: bool,
    /// Its text, as the ED got it.
    pub text: String,
    /// Its files, with the blobs already read.
    pub files: Vec<File>,
}

impl Forward {
    /// Its writer as a line shows them, by name alone (docs/ich-and-identifiers-v1.md §7.2):
    /// `Juan Perez`, or `someone` when its node gave no name.
    pub fn writer_line(&self) -> String {
        match self.writer_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => "someone".to_string(),
        }
    }
}

/// How a send went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// Sent, with the channel's id for it when there is one.
    Done(Option<String>),
    /// Not sent now; try again, after this wait when the channel asked for one.
    Retry(Option<Duration>),
    /// Not sent, and trying again now would not help, but the same message may go once a person
    /// fixes the channel: a login its server refused, until a new credential comes or the node's
    /// config is given again; a server it does not trust, until that is mended (FINDINGS A-459). It
    /// is given back to its sender at once, to be sent again later, with no tries of the skeleton's.
    Later(String),
    /// Not sent, and trying again would not help.
    Failed(String),
}

/// Why an arrival was not taken, and whether that lasts (docs/io/io-skeleton-v1.md §4, rows 6 and 7;
/// FINDINGS A-442). For the moment, the channel keeps it, and brings it again after `wait`. Lasting,
/// the arrival's own: as it is it will never be taken, so the channel goes on without it, leaving it
/// where a person can see it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not taken: {reason}")]
pub struct NotTaken {
    pub reason: String,
    /// The arrival's own: it will never be taken as it is.
    pub lasting: bool,
    /// For the moment: how long to wait before it is brought again, 5 s at first and longer while
    /// nothing is taken, a minute at most (FINDINGS A-454). Zero when lasting.
    pub wait: Duration,
}

impl NotTaken {
    /// Not taken for the moment: tried again, it may be taken.
    pub fn new(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
            lasting: false,
            wait: retry_delay(1),
        }
    }

    /// Not taken for good: the arrival as it is will never be taken. Only for what is surely the
    /// arrival's, never the node's.
    pub fn lasting(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
            lasting: true,
            wait: Duration::ZERO,
        }
    }
}

/// Word of a window that closed, for a channel whose messages arrive in pieces
/// (docs/io/io-skeleton-v1.md §4, rows 6 and 7): the arrivals it joined, and whether the one
/// message they made reached its node. A channel that marks what it took marks these only on
/// `Ok`, so what waited in a window when its node crashed is read again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Went {
    /// Who wrote them: the writer's address in the channel, as its arrivals gave it.
    pub from: String,
    /// Where they were written.
    pub conversation: Conversation,
    /// The ids of the arrivals the window joined, in the order they were taken.
    pub ids: Vec<String>,
    /// `Ok` once their message reached its node: it went, and nothing said in the first moment
    /// that it did not arrive. `NotTaken` says why it did not, and whether that lasts. For the
    /// moment, the skeleton forgot those arrivals, and the channel brings them again after its
    /// `wait`; lasting, the channel goes on without them.
    pub reached: Result<(), NotTaken>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// docs/io/io-slack-v1.md §12.17, detail 8: who else reads a conversation is a count and up to
    /// ten names on one line each; nobody else is nothing said.
    #[test]
    fn who_else_reads_a_conversation_is_a_count_and_a_few_names() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        let others = Others::new(2, &names(&[" Pedro  Gómez ", "", "Tania\nAcuerdo"])).unwrap();
        assert_eq!(others.count, 2);
        assert_eq!(others.names, ["Pedro Gómez", "Tania Acuerdo"]);
        // Never fewer than the ones named; the first ten are named.
        let many: Vec<String> = (1..=12).map(|n| format!("P{n}")).collect();
        let others = Others::new(3, &many).unwrap();
        assert_eq!(others.count, OTHERS_NAMED_MAX as u32);
        assert_eq!(others.names.len(), OTHERS_NAMED_MAX);
        let others = Others::new(214, &many).unwrap();
        assert_eq!((others.count, others.names.len()), (214, OTHERS_NAMED_MAX));
        assert_eq!(Others::new(0, &[]), None);
        assert_eq!(Others::new(0, &names(&[" ", "[]"])), None);
        // A name is one line, with no mark of the head's, within its length.
        assert_eq!(one_line(" [Ana]\t Pérez\n"), "Ana Pérez");
        assert_eq!(one_line(&"x".repeat(200)).chars().count(), 80);

        let arrival = Arrival::new(
            Writer::person("u-1"),
            Conversation::channel("g-1"),
            "m-1",
            "hi",
        );
        assert!(arrival.others.is_none());
        let arrival = arrival.read_by(1, &names(&["Pedro"]));
        assert_eq!(
            arrival.others.map(|others| others.names),
            Some(names(&["Pedro"]))
        );
    }

    #[test]
    fn an_arrival_is_built_with_its_reply() {
        let arrival = Arrival::new(
            Writer::person("u-1").named("Ana"),
            Conversation::thread("room-1", "t-9"),
            "m-1",
            "hello",
        )
        .reply("chat_post", "room-1")
        .reply_params(json!({"thread": "t-9"}))
        .at("2026-12-01T10:00:00Z")
        .file(File {
            name: "a.txt".to_string(),
            mime: Some("text/plain".to_string()),
            bytes: b"a".to_vec(),
        });
        assert_eq!(arrival.from.name.as_deref(), Some("Ana"));
        assert_eq!(arrival.reply.as_ref().unwrap().params["thread"], "t-9");
        assert_eq!(arrival.files.len(), 1);
        assert!(arrival.problem().is_none());
    }

    #[test]
    fn an_arrival_unfit_to_take_says_why() {
        let base = || Arrival::new(Writer::person("u-1"), Conversation::pair(), "m-1", "hi");
        let mut no_id = base();
        no_id.id = " ".to_string();
        assert!(no_id.problem().unwrap().contains("no id"));
        let mut no_writer = base();
        no_writer.from = Writer::agent("");
        assert!(no_writer.problem().unwrap().contains("no writer"));
        let mut long = base();
        long.from = Writer::person(&"x".repeat(ADDRESS_MAX_BYTES + 1));
        assert!(long.problem().unwrap().contains("longer"));
        let notice = || base().data("notice", json!({"kind": "copy"}));
        assert!(notice().problem().is_none());
        let reserved = notice().data("sender", json!("someone"));
        assert!(reserved.problem().unwrap().contains("'sender'"));
        for read in ["cc", "forward"] {
            let read_back = notice().data(read, json!({}));
            assert!(read_back.problem().unwrap().contains(&format!("'{read}'")));
        }
        let large = notice().data("body", json!("x".repeat(DATA_MAX_BYTES)));
        assert!(large.problem().unwrap().contains("past"));
    }
}
