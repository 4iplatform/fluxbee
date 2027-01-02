//! What comes in (docs/io/io-skeleton-v1.md §4, rows 6 and 7): a channel's arrivals, joined per
//! writer and conversation in a window, made one Fluxbee message with its writer's ILK.
//!
//! The operator, 2026-12-01: people write in pieces (a line, ENTER, a line), and an agent answering
//! each piece loops, so a writer's messages in one conversation wait in a window that opens with the
//! first, then go as one. Since 2026-12-16 the window closes when its writer stops writing: after
//! `io.silence_seconds` (5 to 30 s, 10 by default) with no other message of theirs in that
//! conversation, and 60 s from the first at most. A message the source sends twice is dropped.
//!
//! When a window's message went, its channel is told which arrivals it joined and whether the
//! message reached its node (`Went`): a channel that marks what it took marks them then. One that
//! did not reach it is forgotten here, and its channel brings its arrivals again. A node that
//! stops closes its windows at once, and they go; one that crashes loses what waits in them, which
//! its channel reads again from its mark.
//!
//! A channel whose messages arrive whole, as a mail, has no window (stage 2 §2): each arrival goes
//! alone, at once, and is taken only once its message reached its node (FINDINGS A-454).

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fluxbee_sdk::blob::{BlobConfig, BlobError, BlobRef, BlobToolkit, BLOB_DEFAULT_MAX_BYTES};
use fluxbee_sdk::delivery::{Undelivered, FIRST_WORD};
use fluxbee_sdk::identity::{
    find_ilk_by_id_from_hive_id, MSG_ILK_ADD_CHANNEL, MSG_ILK_PROVISION, MSG_ILK_PROVISION_RESPONSE,
};
use fluxbee_sdk::message_trace::TraceNote;
use fluxbee_sdk::payload::PayloadError;
use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
use fluxbee_sdk::stop::Stop;
use fluxbee_sdk::{
    compute_thread_id, stable_ich_id, who_writes_from_hive_id, IdentityIlkOption, NodeError,
    RouterDispatcher, SystemRpcRequest, ThreadIdInput,
};
use serde_json::{json, Map, Value};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;

use crate::contract::{Arrives, SILENCE_DEFAULT_S, WINDOW_MAX_S};
use crate::conversations::{now_ms, Conversations};
use crate::listen::{Login, WentQueue};
use crate::message::{
    one_line, Arrival, Conversation, NotTaken, Others, Reply, Went, Writer, STOPPED,
};
use crate::open::{refused, OpenRefused, NOT_REGISTERED};
use crate::outbound::AnsweredError;
use crate::sent::{SentAction, SentEntry, SentMemory};

/// How long a message's id is remembered, so the source's second delivery of it is dropped.
const SEEN_FOR: Duration = Duration::from_secs(10 * 60);
/// How many ids are remembered at most.
const SEEN_MAX: usize = 50_000;
/// How long a writer just provisioned is remembered, while identity's shared memory catches up.
const PROVISIONED_FOR: Duration = Duration::from_secs(60);
/// The largest file an arrival may carry: the SDK's blob limit.
pub(crate) const FILE_MAX_BYTES: u64 = BLOB_DEFAULT_MAX_BYTES;
/// How long identity is waited for when the config sets nothing.
const IDENTITY_TIMEOUT_DEFAULT: Duration = Duration::from_secs(10);
/// How long a closed window waits for the router when its link is down.
const ROUTER_WAIT: Duration = Duration::from_secs(60);
/// Who provisions an ILK.
const IDENTITY_TARGET: &str = "SY.identity@motherbee";
/// `ILK_ADD_CHANNEL`'s answer, as SY.identity names it (the SDK names only the request).
const MSG_ILK_ADD_CHANNEL_RESPONSE: &str = "ILK_ADD_CHANNEL_RESPONSE";
/// How long a channel has to mark an arrival the skeleton took, or the arrivals of a window whose
/// message went, before the node stops.
const MARK_WAIT: Duration = Duration::from_millis(500);
/// The longest a window stays open from its first message.
const WINDOW_MAX: Duration = Duration::from_secs(WINDOW_MAX_S);
/// How often the person an IO works for is checked against identity until it is confirmed. SY.deploy
/// names it once the IO runs, and waits for the IO to say so (FINDINGS A-453).
const PERSON_CHECK_UNCONFIRMED: Duration = Duration::from_secs(1);
/// How often it is checked once confirmed.
const PERSON_CHECK_CONFIRMED: Duration = Duration::from_secs(10);
/// How long an identity request for the node's channel waits.
const PERSON_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// How long an IO that works for nobody waits before it asks identity for its channel again, when
/// identity did not answer.
const OWN_CHANNEL_RETRY: Duration = Duration::from_secs(10);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the inbound reads of a channel's running instance: its address and its config's keys.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Origin {
    /// The node's own address in its channel.
    pub address: String,
    /// `io.dst_node`, when the config names one; otherwise the router resolves.
    pub dst_node: Option<String>,
    /// `identity.timeout_ms`.
    pub identity_timeout: Duration,
    /// `io.silence_seconds`, for a channel whose messages arrive in pieces: how long its writer is
    /// silent before a window closes. None for one whose messages arrive whole.
    pub silence: Option<Duration>,
    /// `io.person_ilk`: the ED this IO works for (row 10).
    pub person: Option<String>,
}

impl Origin {
    /// The origin of an instance at `address`, started with `config`, of a channel whose messages
    /// arrive as `arrives` says.
    pub fn of(address: String, config: &Value, arrives: Arrives) -> Self {
        let io = config.get("io");
        Self {
            address,
            dst_node: io
                .and_then(|io| io.get("dst_node"))
                .and_then(Value::as_str)
                .map(str::to_string),
            identity_timeout: identity_timeout(config),
            silence: match arrives {
                Arrives::InPieces => Some(Duration::from_secs(silence_seconds(config))),
                Arrives::Whole => None,
            },
            person: io
                .and_then(|io| io.get("person_ilk"))
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }
}

/// `identity.timeout_ms`, or its default: how long a request to SY.identity waits.
pub(crate) fn identity_timeout(config: &Value) -> Duration {
    config
        .pointer("/identity/timeout_ms")
        .and_then(Value::as_u64)
        .map(Duration::from_millis)
        .unwrap_or(IDENTITY_TIMEOUT_DEFAULT)
}

/// `io.silence_seconds`, or its default.
pub(crate) fn silence_seconds(config: &Value) -> u64 {
    config
        .pointer("/io/silence_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(SILENCE_DEFAULT_S)
}

/// When a window closes: `silence` after its writer's last message, and `WINDOW_MAX` after the
/// first at most, however the writer goes on writing.
fn closes_at(
    opened: tokio::time::Instant,
    last: tokio::time::Instant,
    silence: Duration,
) -> tokio::time::Instant {
    (last + silence).min(opened + WINDOW_MAX)
}

/// Where a channel's arrivals go.
#[async_trait]
pub(crate) trait ArrivalSink: Send + Sync {
    /// Takes an arrival from the instance at `origin`: `Ok` once it waits in its window, or, for a
    /// channel whose messages arrive whole, once its message went.
    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken>;

    /// The node's queue of its windows' words (`Went`): what became of the arrivals each window
    /// joined, for whichever instance of the channel reads it.
    fn went(&self) -> Arc<WentQueue>;

    /// Starts an instance's task in identity (row 10): the node's channel is written there once the
    /// channel told the node's address (`address`) and its server took its login (`login`), which
    /// proves that address, on the ILK that speaks through it (docs/ich-and-identifiers-v1.md §5).
    /// With a person named by the instance's config, the person is checked and, once identity
    /// confirms it, the channel is written on it; with none, on the node's own ILK. The task runs
    /// until the instance is replaced, or ends when identity refuses the channel
    /// (`address_refused`), which cuts the instance.
    fn start_channel(
        &self,
        origin: &Origin,
        address: watch::Receiver<Option<String>>,
        login: Login,
    ) -> Option<JoinHandle<()>>;

    /// `extensions.person_ilk` of the status: `{ilk, confirmed, reason}`, for an IO with a person.
    fn person_status(&self) -> Option<Value>;

    /// `extensions.ich` of the status: the node's ICH, once identity holds its channel. It stands
    /// for the node's address, which no status carries.
    fn ich(&self) -> Option<String>;

    /// The person's name as identity has it, once confirmed, for every `Outbound` (FINDINGS A-444).
    fn person_name(&self) -> Option<String>;

    /// Identity's code when it refused the node's channel, as when another ILK already holds it
    /// (FINDINGS A-512): nothing is taken or sent until a new config or credential.
    fn address_refused(&self) -> Option<String>;

    /// The name identity has for `person` when it confirms it as the IO's person, read once in its
    /// shared memory: for what a person has to do while no instance runs (row 5).
    fn person_name_of(&self, person: &str) -> Option<String>;
}

/// The person an IO works for, as identity confirms it or not.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PersonView {
    pub ilk: String,
    pub confirmed: bool,
    pub reason: Option<String>,
    /// Its name as identity has it, once confirmed (FINDINGS A-444).
    pub name: Option<String>,
}

/// The node's channel in identity (docs/ich-and-identifiers-v1.md §5), of the person the IO works
/// for or, when it works for nobody, of the node's own ILK.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ChannelView {
    /// Its ICH, once identity holds it: what the status says of the node's address.
    pub ich: Option<String>,
    /// Identity's code when it refused it (FINDINGS A-512).
    pub refused: Option<String>,
}

/// Whether identity confirms `person_ilk` as the IO's person: the IO's own ILK (`own`) works for it
/// as a channel, and the person (`person`) is of the IO's `tenant` (docs/digital-executive-v1-stage-4.md
/// §1.2). Confirmed, it gives the person's name as identity has it, when it has one (FINDINGS A-444).
pub(crate) fn person_rule(
    own: Option<&IdentityIlkOption>,
    person: Option<&IdentityIlkOption>,
    person_ilk: &str,
    tenant: &str,
) -> Result<Option<String>, String> {
    let own = own.ok_or("identity holds no record of this IO's own ILK")?;
    if own.works_for.as_deref() != Some(person_ilk) {
        return Err(format!("this IO's ILK does not work for {person_ilk}"));
    }
    if own.work_role.as_deref() != Some("channel") {
        return Err("this IO's ILK does not work for the person as its channel".to_string());
    }
    let person = person.ok_or("identity holds no record of the person")?;
    if person.tenant_id != tenant {
        return Err("the person is not of this IO's tenant".to_string());
    }
    Ok(person
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string))
}

/// `extensions.person_ilk` of the status for `view`.
pub(crate) fn person_view_status(view: &PersonView) -> Value {
    let mut status = json!({"ilk": view.ilk, "confirmed": view.confirmed});
    if let Some(reason) = view.reason.as_deref() {
        status["reason"] = json!(reason);
    }
    status
}

/// How writing the node's channel in identity went.
enum Registration {
    /// Registered, with its ICH.
    Done(String),
    /// Identity refused it: not tried again until the config changes.
    Refused(String),
    /// No answer: tried again at the next check.
    Unanswered(String),
}

/// The ids of the messages taken lately, so a source's second delivery is dropped.
#[derive(Default)]
pub(crate) struct Seen {
    at: HashMap<String, Instant>,
    order: VecDeque<(String, Instant)>,
}

impl Seen {
    /// Whether `id` was taken in the last 10 minutes.
    pub fn contains(&mut self, id: &str, now: Instant) -> bool {
        self.expire(now);
        self.at.contains_key(id)
    }

    /// Remembers `id` as taken now, unless it was taken in the last 10 minutes: whether it was not.
    /// One step, so two deliveries of one message at once never both pass.
    pub fn claim(&mut self, id: String, now: Instant) -> bool {
        if self.contains(&id, now) {
            return false;
        }
        self.insert(id, now);
        true
    }

    /// Forgets `id`: a message that was claimed and did not go, so its next delivery is taken.
    pub fn forget(&mut self, id: &str) {
        self.at.remove(id);
    }

    /// Remembers `id` as taken now. Each mark keeps its own place in the order, so an id taken again
    /// is dropped from memory only when its newest mark expires.
    pub fn insert(&mut self, id: String, now: Instant) {
        self.expire(now);
        self.at.insert(id.clone(), now);
        self.order.push_back((id, now));
        while self.order.len() > SEEN_MAX {
            if let Some((old, at)) = self.order.pop_front() {
                if self.at.get(&old) == Some(&at) {
                    self.at.remove(&old);
                }
            }
        }
    }

    fn expire(&mut self, now: Instant) {
        while let Some((id, at)) = self.order.front() {
            if now.duration_since(*at) < SEEN_FOR {
                break;
            }
            // An id forgotten and taken again since has a newer mark, which stays.
            if self.at.get(id) == Some(at) {
                self.at.remove(id);
            }
            self.order.pop_front();
        }
    }
}

/// One writer's messages in one conversation, waiting for their window to close.
#[derive(Debug, Clone)]
pub(crate) struct Window {
    pub writer: Writer,
    pub writer_ilk: String,
    pub conversation: Conversation,
    pub first_id: String,
    pub first_at: Option<String>,
    /// The id of each arrival it joined, in the order they were taken: what its channel is told of
    /// once its message went.
    pub ids: Vec<String>,
    /// When it opened, and when its writer's last message came: what closes it.
    opened: tokio::time::Instant,
    last: tokio::time::Instant,
    pub texts: Vec<String>,
    pub attachments: Vec<BlobRef>,
    pub left_out: Vec<String>,
    /// The last message's reply: where the answer goes.
    pub reply: Option<Reply>,
    /// The IO's own data the last arrival that brought any brought (stage 2 §3).
    pub data: Map<String, Value>,
    /// Who else reads its conversation, as the last arrival that said so said it (`Others`).
    pub others: Option<Others>,
    pub parts: usize,
}

impl Window {
    pub fn new(arrival: &Arrival, writer_ilk: String) -> Self {
        let now = tokio::time::Instant::now();
        Self {
            writer: arrival.from.clone(),
            writer_ilk,
            conversation: arrival.conversation.clone(),
            first_id: arrival.id.clone(),
            first_at: arrival.at.clone(),
            ids: Vec::new(),
            opened: now,
            last: now,
            texts: Vec::new(),
            attachments: Vec::new(),
            left_out: Vec::new(),
            reply: None,
            data: Map::new(),
            others: arrival.others.clone(),
            parts: 0,
        }
    }

    /// Who else reads the conversation, as an arrival that joined says it: the last word stays,
    /// and one that says nothing changes nothing.
    pub fn read_by(&mut self, others: &Option<Others>) {
        if others.is_some() {
            self.others = others.clone();
        }
    }

    /// Adds the arrival `id`: its text, files, reply and own data. Its writer wrote now, so the
    /// window's silence starts again, and its id is one the window joined. An arrival whose text
    /// the window already holds, with no files, is the source's repeat: false, and nothing else
    /// changes.
    pub fn add(
        &mut self,
        id: &str,
        text: &str,
        attachments: Vec<BlobRef>,
        left_out: Vec<String>,
        reply: Option<Reply>,
        data: &Map<String, Value>,
    ) -> bool {
        self.ids.push(id.trim().to_string());
        self.last = tokio::time::Instant::now();
        let text = text.trim();
        if attachments.is_empty()
            && left_out.is_empty()
            && !text.is_empty()
            && self.texts.iter().any(|held| held == text)
        {
            return false;
        }
        if !text.is_empty() {
            self.texts.push(text.to_string());
        }
        self.attachments.extend(attachments);
        self.left_out.extend(left_out);
        if reply.is_some() {
            self.reply = reply;
        }
        if !data.is_empty() {
            self.data = data.clone();
        }
        self.parts += 1;
        true
    }

    /// When it closes, its writer silent for `silence`.
    fn closes_at(&self, silence: Duration) -> tokio::time::Instant {
        closes_at(self.opened, self.last, silence)
    }

    /// The window's text: in a conversation others read, its head (`head`), once; then its
    /// messages in order, a line each, then a line for each file left out.
    pub fn text(&self) -> String {
        let mut lines = Vec::with_capacity(self.texts.len() + self.left_out.len() + 1);
        if let Some(others) = &self.others {
            lines.push(head(&self.writer, others));
        }
        lines.extend(self.texts.iter().cloned());
        lines.extend(self.left_out.iter().cloned());
        lines.join("\n")
    }
}

/// The head of a window's text in a conversation others read (docs/io/io-slack-v1.md §12.17,
/// detail 9): who writes, by the name their message shows, and who else reads it, by the names
/// their medium shows or by how many they are. One line, once for the window: a message a turn
/// answers names its writer nowhere else, and a writer's pieces in a row would repeat a line their
/// channel wrote on each. It holds no address.
fn head(writer: &Writer, others: &Others) -> String {
    let who = shown_name(writer)
        .map(|name| one_line(&name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Someone".to_string());
    let named = others.names.len() as u32;
    let readers = match (named, others.count.saturating_sub(named)) {
        (0, 1) => "1 other person reads this conversation".to_string(),
        (0, unnamed) => format!("{unnamed} other people read this conversation"),
        (_, 0) => format!("Others in this conversation: {}", others.names.join(", ")),
        (_, more) => format!(
            "Others in this conversation: {} and {more} more",
            others.names.join(", ")
        ),
    };
    format!("[{who} writes. {readers}.]")
}

/// A conversation's kind, id and thread id, for the IO at `address` and the other party `other`: the
/// writer, or the person a conversation is opened with to write first. Both use it, so the person's
/// answers fall in the thread an open made (stage 2 §4).
pub(crate) fn conversation_ids(
    conversation: &Conversation,
    channel: &str,
    address: &str,
    other: &str,
) -> anyhow::Result<(&'static str, String, String)> {
    let (kind, conversation_id, thread_input) = match conversation {
        Conversation::Thread { id, thread } => (
            "thread",
            id.clone(),
            ThreadIdInput::NativeThread {
                channel_type: channel,
                entrypoint_id: Some(address),
                conversation_id: id,
                native_thread_id: thread,
            },
        ),
        Conversation::Channel { id } => (
            "channel",
            id.clone(),
            ThreadIdInput::PersistentChannel {
                channel_type: channel,
                entrypoint_id: Some(address),
                conversation_id: id,
            },
        ),
        Conversation::Pair => (
            "pair",
            other.to_string(),
            ThreadIdInput::DirectPair {
                channel_type: channel,
                entrypoint_id: Some(address),
                party_a: address,
                party_b: other.trim(),
            },
        ),
    };
    Ok((kind, conversation_id, compute_thread_id(thread_input)?))
}

/// The name a message's `sender` shows (docs/ich-and-identifiers-v1.md §6.3): the one the channel
/// gave, as its medium showed it, unverified; for a writer with none, the part of their address
/// before its `@`, as a mail with no name shows. None for an address with no `@` and no name: no
/// address is written in a message.
pub(crate) fn shown_name(writer: &Writer) -> Option<String> {
    let given = writer
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    given
        .or_else(|| {
            writer
                .address
                .trim()
                .split_once('@')
                .map(|(local, _)| local.trim())
                .filter(|local| !local.is_empty())
        })
        .map(str::to_string)
}

/// A window's `meta.context.io` (docs/ich-and-identifiers-v1.md §6.1): the medium's type, who wrote
/// by kind and name, the conversation's kind and, when others read it, how many they are and the
/// names their medium shows (`conversation.others`), and the message, with whether it takes an
/// answer; and the IO's own data at the top beside them, the last an arrival brought (stage 2 §3). It
/// holds no address and no id of the medium's but the message's own: who wrote is `meta.src_ilk`,
/// where it came by is `meta.ich`, and the way back stays in the node's index. An arrival whose
/// data uses a skeleton's name is not taken, so it never reaches here; were it to, the skeleton's
/// would stay.
fn io_context(window: &Window, channel: &str, kind: &str) -> Value {
    let mut io = json!({
        "channel": channel,
        "conversation": {"kind": kind},
        "sender": {"kind": if window.writer.agent { "agent" } else { "user" }},
        "message": {
            "id": window.first_id,
            "parts": window.parts,
            "takes_answer": window.reply.is_some(),
        },
    });
    if let Some(name) = shown_name(&window.writer) {
        io["sender"]["name"] = json!(name);
    }
    if let Some(at) = window.first_at.as_deref() {
        io["message"]["timestamp"] = json!(at);
    }
    if let Some(others) = &window.others {
        io["conversation"]["others"] = json!({"count": others.count, "names": others.names});
    }
    if let Some(names) = io.as_object_mut() {
        for (name, value) in &window.data {
            names.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }
    io
}

/// The key a window is kept under: its writer and its conversation.
fn window_key(writer: &Writer, conversation: &Conversation) -> String {
    let place = match conversation {
        Conversation::Thread { id, thread } => format!("thread\u{1f}{id}\u{1f}{thread}"),
        Conversation::Channel { id } => format!("channel\u{1f}{id}"),
        Conversation::Pair => "pair".to_string(),
    };
    format!("{}\u{1f}{place}", writer.address.trim())
}

/// Identity's refusal of a writer's provision (A-442): lasting only when it is surely the arrival's,
/// a writer that is a deleted person (`ILK_DELETED`). Every other refusal (`TENANT_DELETED`, a
/// request identity does not take) refuses every arrival alike, so it is the node's, for the moment.
fn identity_refusal(code: &str) -> NotTaken {
    let reason = format!("identity_refused: {code}");
    if code == "ILK_DELETED" {
        NotTaken::lasting(&reason)
    } else {
        NotTaken::new(&reason)
    }
}

/// Whether a message was not built because a blob could not be written (a text too long for the
/// message, written as one): for the moment, as a file's blob. A text past the blobs' own limit is
/// the arrival's.
fn blob_write_failed(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<PayloadError>(),
        Some(PayloadError::Blob(blob)) if !matches!(blob, BlobError::TooLarge { .. })
    )
}

/// The id a message is remembered by: its conversation and its id in the channel. `from` is its
/// writer's address, which names a conversation between two.
fn seen_key(from: &str, conversation: &Conversation, id: &str) -> String {
    let place = match conversation {
        Conversation::Thread { id, thread } => format!("{id}/{thread}"),
        Conversation::Channel { id } => id.clone(),
        Conversation::Pair => from.trim().to_string(),
    };
    format!("{place}\u{1f}{}", id.trim())
}

/// The line that names a file left out.
fn left_out_line(name: &str) -> String {
    format!(
        "[The file '{name}' was left out: it is larger than {} MB.]",
        FILE_MAX_BYTES / (1024 * 1024)
    )
}

/// The inbound of a node.
pub(crate) struct Inbound {
    node: String,
    hive: String,
    tenant: String,
    /// The IO's own ILK.
    own_ilk: String,
    channel: String,
    dispatcher: Arc<RouterDispatcher>,
    blobs: BlobToolkit,
    windows: Mutex<HashMap<String, Window>>,
    /// What became of each window that closed, for the channel (`Listen::went`).
    went: Arc<WentQueue>,
    seen: Mutex<Seen>,
    provisioned: Mutex<HashMap<String, (String, Instant)>>,
    sent: Mutex<SentMemory>,
    /// The node's index of conversations: the way back of each (§6.2).
    conversations: Conversations,
    person: Mutex<Option<PersonView>>,
    /// The running instance's channel in identity.
    in_identity: Mutex<ChannelView>,
    /// Held while an arrival is taken: they are taken one at a time, whichever instance brought them.
    taking: tokio::sync::Mutex<()>,
    stop: Stop,
}

/// A shareable inbound: its windows close on their own tasks.
#[derive(Clone)]
pub(crate) struct InboundHandle(pub Arc<Inbound>);

impl Inbound {
    pub fn new(
        node: String,
        tenant: String,
        own_ilk: String,
        channel: String,
        dispatcher: Arc<RouterDispatcher>,
        stop: Stop,
        dir: Option<&Path>,
    ) -> anyhow::Result<Self> {
        let hive = node
            .split_once('@')
            .map(|(_, hive)| hive.to_string())
            .unwrap_or_default();
        Ok(Self {
            node,
            hive,
            tenant,
            own_ilk,
            channel,
            dispatcher,
            blobs: BlobToolkit::new(BlobConfig::default())?,
            windows: Mutex::new(HashMap::new()),
            went: Arc::new(WentQueue::default()),
            seen: Mutex::new(Seen::default()),
            provisioned: Mutex::new(HashMap::new()),
            sent: Mutex::new(SentMemory::default()),
            conversations: Conversations::open(dir),
            person: Mutex::new(None),
            in_identity: Mutex::new(ChannelView::default()),
            taking: tokio::sync::Mutex::new(()),
            stop,
        })
    }

    /// The node's index of conversations.
    pub(crate) fn conversations(&self) -> &Conversations {
        &self.conversations
    }

    /// The hive whose identity's shared memory the node reads.
    pub(crate) fn hive(&self) -> &str {
        &self.hive
    }

    /// The writer's ILK: identity's shared memory, a writer provisioned in the last minute, or a new
    /// provision by SY.identity, waited for `identity_timeout`. Without an answer, the arrival is not
    /// taken (the operator, 2026-12-01: a message never goes with no writer).
    ///
    /// The shared memory is read by the one rule of docs/ich-and-identifiers-v1.md §3.2, the SDK's
    /// `who_writes_from_hive_id`: the ILK the installation answers for (an ED's own identifier, a
    /// Fluxbee Cloud account's verified email), else the one this IO's tenant knows the writer as.
    /// SY.identity's provision follows the same rule, and makes a temporary ILK in the tenant when
    /// nobody holds the identifier. The identifier is the writer's address as the channel gave it,
    /// and its type is the channel's. The provision carries the name the message shows, which the
    /// temporary ILK is born with, and what the channel proved of the writer (`Writer::proven`),
    /// by which SY.identity finds someone it knows already.
    async fn writer_ilk(
        &self,
        writer: &Writer,
        identity_timeout: Duration,
    ) -> Result<String, NotTaken> {
        let address = writer.address.trim();
        match who_writes_from_hive_id(&self.hive, &self.channel, address, &self.tenant) {
            Ok(Some(ilk)) => return Ok(ilk.ilk_id),
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(node_name = %self.node, error = %error,
                    "identity's shared memory not read; the writer is provisioned");
            }
        }
        let cache_key = format!("{}\u{1f}{address}", self.channel);
        {
            let mut provisioned = lock(&self.provisioned);
            provisioned.retain(|_, (_, at)| at.elapsed() < PROVISIONED_FOR);
            if let Some((ilk, _)) = provisioned.get(&cache_key) {
                return Ok(ilk.clone());
            }
        }
        let payload = provision_payload(&self.channel, writer, &self.tenant);
        let answer = self
            .dispatcher
            .send_system_rpc(SystemRpcRequest {
                target: IDENTITY_TARGET,
                request_msg: MSG_ILK_PROVISION,
                response_msg: MSG_ILK_PROVISION_RESPONSE,
                payload,
                timeout: identity_timeout,
            })
            .await
            .map_err(|error| {
                tracing::warn!(node_name = %self.node, error = %error, "identity did not answer a provision");
                NotTaken::new("identity_unavailable")
            })?;
        let Some(ilk) = answer.payload.get("ilk_id").and_then(Value::as_str) else {
            let code = answer.payload["error_code"].as_str().unwrap_or("no ilk_id");
            tracing::warn!(node_name = %self.node, code = %code, "identity refused a provision");
            return Err(identity_refusal(code));
        };
        lock(&self.provisioned).insert(cache_key, (ilk.to_string(), Instant::now()));
        Ok(ilk.to_string())
    }

    /// An arrival's files as blobs. A file over the limit is left out and named; a blob that cannot
    /// be written makes the arrival not taken.
    fn store_files(&self, arrival: &Arrival) -> Result<(Vec<BlobRef>, Vec<String>), NotTaken> {
        let mut stored = Vec::new();
        let mut left_out = Vec::new();
        for file in &arrival.files {
            if file.bytes.len() as u64 > FILE_MAX_BYTES {
                left_out.push(left_out_line(&file.name));
                continue;
            }
            let mime = file.mime.as_deref().unwrap_or("application/octet-stream");
            let blob = self
                .blobs
                .put_bytes(&file.bytes, &file.name, mime)
                .and_then(|blob| self.blobs.promote(&blob).map(|()| blob))
                .map_err(|error| {
                    tracing::warn!(node_name = %self.node, file = %file.name, error = %error, "a file was not stored");
                    NotTaken::new("blob_failed")
                })?;
            stored.push(blob);
        }
        Ok((stored, left_out))
    }

    /// The message a closed window makes.
    fn message(&self, window: &Window, origin: &Origin) -> anyhow::Result<Message> {
        let channel = self.channel.as_str();
        let address = origin.address.as_str();
        let (kind, _, thread_id) = conversation_ids(
            &window.conversation,
            channel,
            address,
            &window.writer.address,
        )?;
        let io = io_context(window, channel, kind);
        let payload = self
            .blobs
            .build_text_v1_payload(&window.text(), window.attachments.clone())?
            .to_value()?;
        Ok(Message {
            routing: Routing {
                src: self.dispatcher.sender_snapshot().uuid().to_string(),
                src_l2_name: None,
                dst: match origin.dst_node.as_deref() {
                    Some(node) => Destination::Unicast(node.to_string()),
                    None => Destination::Resolve,
                },
                ttl: 16,
                trace_id: uuid::Uuid::new_v4().to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                src_ilk: Some(window.writer_ilk.clone()),
                dst_ilk: origin.person.clone(),
                ich: Some(stable_ich_id(channel, address)?),
                thread_id: Some(thread_id),
                context: Some(json!({"io": io})),
                ..Meta::default()
            },
            payload,
        })
    }

    /// The channel this node connects, written on the ILK that speaks through it (`ILK_ADD_CHANNEL`,
    /// docs/ich-and-identifiers-v1.md §5), in that one message: a channel has no switch, and
    /// exists while its node connects it (§5.7). Another channel this node held on that ILK ends
    /// with it, as when the app was made again outside. `ilk` is
    /// the person the node works for, or the node's own ILK when it works for nobody. Its id comes
    /// from the channel's type and its address, what names it outside, so the same mailbox or app
    /// keeps its ICH when its node is made again. For a person, the address goes with it as the
    /// person's own identifier (`own_identifier`), which this node's login proved: identity writes
    /// it in the installation's scope, keeps one the ED holds already (the email it was born with),
    /// and refuses one that is somebody else's. A node's own ILK is no person and takes none.
    async fn register_channel(
        &self,
        ilk: &str,
        address: &str,
        own_identifier: bool,
    ) -> Registration {
        let ich_id = match stable_ich_id(&self.channel, address) {
            Ok(ich_id) => ich_id,
            Err(error) => return Registration::Refused(format!("no channel id: {error}")),
        };
        let identifier = own_identifier.then_some(address);
        let added = self
            .dispatcher
            .send_system_rpc(SystemRpcRequest {
                target: IDENTITY_TARGET,
                request_msg: MSG_ILK_ADD_CHANNEL,
                response_msg: MSG_ILK_ADD_CHANNEL_RESPONSE,
                payload: add_channel_payload(ilk, &ich_id, &self.channel, identifier),
                timeout: PERSON_REQUEST_TIMEOUT,
            })
            .await;
        let answer = match added {
            Ok(answer) => answer.payload,
            Err(error) => return Registration::Unanswered(error.to_string()),
        };
        if answer.get("status").and_then(Value::as_str) != Some("ok") {
            let code = answer["error_code"]
                .as_str()
                .unwrap_or("no status")
                .to_string();
            return Registration::Refused(code);
        }
        let ich_id = answer["ich_id"].as_str().unwrap_or(&ich_id).to_string();
        if let Some(ended) = answer.get("ended").filter(|ended| !ended.is_null()) {
            tracing::info!(
                ich_id = %ich_id,
                ended = %ended,
                "this node connects another channel: the one it held on the ILK ended"
            );
        }
        Registration::Done(ich_id)
    }

    /// Checks the person against identity's shared memory, every second until it is confirmed and
    /// every 10 s from then on, and once it is confirmed, the channel told the node's address and
    /// its server took its login (FINDINGS A-539: a login proves the address, and nothing is
    /// written before), writes the node's channel on the person, once: at once when the last of
    /// the three comes. A memory that was not read, as while SY.identity writes it, says nothing: a
    /// confirmed person stays, and is checked again in a second (FINDINGS A-467). A refusal ends it
    /// (FINDINGS A-512): the skeleton then cuts the instance, and the refusal stays until a new
    /// one.
    async fn watch_person(
        self: Arc<Self>,
        person: String,
        mut address: watch::Receiver<Option<String>>,
        mut login: Login,
    ) {
        let mut registered = false;
        // Until the instance's `Listen` is gone, which ends this task too.
        let mut address_open = true;
        let mut wait = Duration::ZERO;
        loop {
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                changed = address.changed(), if address_open => address_open = changed.is_ok(),
                () = login.changed() => {}
            }
            let own = find_ilk_by_id_from_hive_id(&self.hive, &self.own_ilk);
            let held = find_ilk_by_id_from_hive_id(&self.hive, &person);
            let verdict = match (own, held) {
                (Ok(own), Ok(held)) => {
                    person_rule(own.as_ref(), held.as_ref(), &person, &self.tenant)
                }
                (Err(error), _) | (_, Err(error)) => {
                    if lock(&self.person)
                        .as_ref()
                        .is_some_and(|view| view.confirmed)
                    {
                        wait = PERSON_CHECK_UNCONFIRMED;
                        continue;
                    }
                    Err(format!("identity's shared memory was not read: {error}"))
                }
            };
            let confirmed = verdict.is_ok();
            wait = if confirmed {
                PERSON_CHECK_CONFIRMED
            } else {
                PERSON_CHECK_UNCONFIRMED
            };
            {
                let mut view = lock(&self.person);
                let changed = view.as_ref().map(|view| view.confirmed) != Some(confirmed);
                *view = Some(PersonView {
                    ilk: person.clone(),
                    confirmed,
                    reason: verdict.as_ref().err().cloned(),
                    name: verdict.as_ref().ok().cloned().flatten(),
                });
                if changed {
                    tracing::info!(node_name = %self.node, person = %person, confirmed,
                        reason = ?verdict.as_ref().err(), "the person the IO works for");
                }
            }
            if !confirmed || registered {
                continue;
            }
            // Its login proves its address: until its server took it, nothing is written.
            if !login.taken() {
                continue;
            }
            // The channel tells it once connected; until then there is nothing to register.
            let Some(told_address) = address.borrow_and_update().clone() else {
                continue;
            };
            match self.register_channel(&person, &told_address, true).await {
                Registration::Done(ich) => {
                    registered = true;
                    tracing::info!(node_name = %self.node, person = %person, ich = %ich,
                        "the IO's channel is written on its person");
                    lock(&self.in_identity).ich = Some(ich);
                }
                Registration::Refused(code) => {
                    tracing::warn!(node_name = %self.node, person = %person, code = %code,
                        "identity refused the IO's channel on its person; nothing is taken or sent until a new config or credential");
                    lock(&self.in_identity).refused = Some(code);
                    return;
                }
                Registration::Unanswered(error) => {
                    tracing::warn!(node_name = %self.node, error = %error,
                        "identity did not answer for the IO's channel; tried again");
                }
            }
        }
    }

    /// For an IO that works for nobody: writes its channel on its own ILK, which speaks through it
    /// (docs/ich-and-identifiers-v1.md §5), once the channel told the node's address and its server
    /// took its login (FINDINGS A-539). Tried again every 10 s while identity does not answer. A
    /// refusal ends it, as a person's does (another ILK holds that channel, FINDINGS A-512): the
    /// skeleton then cuts the instance, and the refusal stays until a new one. Written, the task
    /// waits for the instance to be replaced.
    async fn watch_own_channel(
        self: Arc<Self>,
        mut address: watch::Receiver<Option<String>>,
        mut login: Login,
    ) {
        // Until the instance's `Listen` is gone, which ends this task too.
        let mut address_open = true;
        loop {
            let told_address = address.borrow_and_update().clone();
            if let Some(told_address) = told_address.filter(|_| login.taken()) {
                match self
                    .register_channel(&self.own_ilk, &told_address, false)
                    .await
                {
                    Registration::Done(ich) => {
                        tracing::info!(node_name = %self.node, ich = %ich,
                            "the IO's channel is written on its own ILK");
                        lock(&self.in_identity).ich = Some(ich);
                        std::future::pending::<()>().await;
                        return;
                    }
                    Registration::Refused(code) => {
                        tracing::warn!(node_name = %self.node, code = %code,
                            "identity refused the IO's channel on its own ILK; nothing is taken or sent until a new config or credential");
                        lock(&self.in_identity).refused = Some(code);
                        return;
                    }
                    Registration::Unanswered(error) => {
                        tracing::warn!(node_name = %self.node, error = %error,
                            "identity did not answer for the IO's channel; tried again");
                        tokio::time::sleep(OWN_CHANNEL_RETRY).await;
                        continue;
                    }
                }
            }
            // Until the channel tells its address and its server took its login. An instance
            // whose `Listen` is gone is being replaced, and this task ends with it.
            tokio::select! {
                changed = address.changed(), if address_open => address_open = changed.is_ok(),
                () = login.changed() => {}
            }
        }
    }

    /// What to do on word that a message this node sent did not reach its node.
    pub fn undelivered(&self, word: &Undelivered) -> Option<SentAction> {
        lock(&self.sent).undelivered(word, Instant::now())
    }

    /// What to do on an error this node got for an answer.
    pub fn failed(&self, msg: &Message, error: &AnsweredError) -> Option<SentAction> {
        lock(&self.sent).failed(msg, error, Instant::now())
    }

    /// Sends `message` again after `wait`, with the router's link up. A node that stops waits for it as
    /// for anything in hand; past its time the message is lost, and the log says so.
    pub fn resend_later(self: &Arc<Self>, message: Message, wait: Duration) {
        let inbound = Arc::clone(self);
        let held = self.stop.hold();
        tokio::spawn(async move {
            let trace_id = message.routing.trace_id.clone();
            tokio::select! {
                () = inbound.resend(message, wait) => {}
                () = inbound.stop.over() => tracing::error!(node_name = %inbound.node,
                    trace_id = %trace_id, "a message is lost: the node stopped before it went again"),
            }
            drop(held);
        });
    }

    async fn resend(&self, message: Message, wait: Duration) {
        tokio::time::sleep(wait).await;
        let sender = self.dispatcher.sender_snapshot();
        sender.wait_connected().await;
        let note = TraceNote {
            to: None,
            act: vec!["message".to_string(), "resent".to_string()],
        };
        match sender.send_traced(message, note).await {
            // Still in hand while word of this try may come.
            Ok(()) => tokio::time::sleep(FIRST_WORD).await,
            Err(error) => {
                tracing::error!(node_name = %self.node, error = %error, "a message was not sent again");
            }
        }
    }

    /// Waits until the window `key` closes: its writer silent for `silence`, the window's longest
    /// time over, or the node stopping. Each message of its writer starts the silence again.
    async fn quiet(&self, key: &str, silence: Duration) {
        loop {
            let at = {
                let windows = lock(&self.windows);
                windows.get(key).map(|window| window.closes_at(silence))
            };
            let Some(at) = at else { return };
            if tokio::time::Instant::now() >= at {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep_until(at) => {}
                () = self.stop.begun() => return,
            }
        }
    }

    /// Closes the window `key`: its message goes to Fluxbee, and its channel is told which
    /// arrivals it joined and whether the message reached its node (`Went`). With the router's
    /// link down it waits up to a minute. One that did not reach its node is not lost: its
    /// arrivals are forgotten, so the channel's next delivery of them is taken.
    async fn close(&self, key: String, origin: Origin) {
        let Some(window) = lock(&self.windows).remove(&key) else {
            return;
        };
        let reached = self.send(&window, &origin).await;
        if let Err(not_taken) = &reached {
            tracing::warn!(node_name = %self.node, parts = window.parts, reason = %not_taken.reason,
                "a window's message did not reach its node: its channel is told");
            let mut seen = lock(&self.seen);
            for id in &window.ids {
                seen.forget(&seen_key(&window.writer.address, &window.conversation, id));
            }
        }
        self.went.push(Went {
            from: window.writer.address.trim().to_string(),
            conversation: window.conversation,
            ids: window.ids,
            reached,
        });
    }

    /// Sends a window's message to Fluxbee, waiting up to a minute while the router's link is down.
    /// What did not go is logged, and answered as not taken: `not_built`, or `router_down`. One
    /// that did not reach its node in its first moment is not taken either (`first_word`).
    async fn send(&self, window: &Window, origin: &Origin) -> Result<(), NotTaken> {
        let message = self.message(window, origin).map_err(|error| {
            if blob_write_failed(&error) {
                tracing::warn!(node_name = %self.node, error = %format!("{error:#}"),
                    parts = window.parts, "a long text was not written as a blob");
                return NotTaken::new("blob_failed");
            }
            tracing::error!(node_name = %self.node, error = %format!("{error:#}"),
                parts = window.parts, "a message was not built");
            NotTaken::lasting("not_built")
        })?;
        let sender = self.dispatcher.sender_snapshot();
        if !sender.is_connected()
            && tokio::time::timeout(ROUTER_WAIT, sender.wait_connected())
                .await
                .is_err()
        {
            tracing::error!(node_name = %self.node, parts = window.parts,
                "the router's link stayed down a minute: a message did not go");
            return Err(NotTaken::new("router_down"));
        }
        let mut act = vec!["message".to_string()];
        if window.parts > 1 {
            act.push(format!("{}_parts", window.parts));
        }
        let note = TraceNote { to: None, act };
        let trace_id = message.routing.trace_id.clone();
        let (first_word, heard) = oneshot::channel();
        // Its way back is kept before it goes: its answer may come at once.
        if let Some(thread_id) = message.meta.thread_id.as_deref() {
            self.conversations
                .came(thread_id, &window.first_id, window.reply.as_ref(), now_ms());
        }
        let whole = origin.silence.is_none();
        let entry = SentEntry::new(
            message.clone(),
            window.reply.clone(),
            whole,
            Some(first_word),
        );
        lock(&self.sent).remember(entry, Instant::now());
        if let Err(error) = sender.send_traced(message, note).await {
            lock(&self.sent).forget(&trace_id);
            tracing::error!(node_name = %self.node, error = %error, parts = window.parts,
                "a message was not sent");
            return Err(match error {
                NodeError::MessageTooLarge { .. } => NotTaken::lasting("not_built"),
                _ => NotTaken::new("router_down"),
            });
        }
        self.first_word(&trace_id, heard).await?;
        tracing::info!(node_name = %self.node, trace_id = %trace_id, parts = window.parts,
            "a message went to Fluxbee");
        Ok(())
    }

    /// Waits for the first word of a message that went: an error when it did not reach its node, so
    /// its channel keeps it, or reads its pieces again. With none in 300 ms it reached it, and word
    /// that comes later is acted on from the memory of what was sent.
    async fn first_word(
        &self,
        trace_id: &str,
        mut heard: oneshot::Receiver<NotTaken>,
    ) -> Result<(), NotTaken> {
        match tokio::time::timeout(FIRST_WORD, &mut heard).await {
            Ok(Ok(refusal)) => return Err(refusal),
            // Its node refused it for good: it is taken, and its writer is told.
            Ok(Err(_)) => return Ok(()),
            Err(_) => {}
        }
        heard.close();
        // Word that came right before the close.
        if let Ok(refusal) = heard.try_recv() {
            return Err(refusal);
        }
        if !self.dispatcher.sender_snapshot().is_connected() {
            // The router went down with it, or before it could say anything of it.
            lock(&self.sent).forget(trace_id);
            return Err(NotTaken::new("router_down"));
        }
        Ok(())
    }
}

#[async_trait]
impl ArrivalSink for InboundHandle {
    fn start_channel(
        &self,
        origin: &Origin,
        address: watch::Receiver<Option<String>>,
        login: Login,
    ) -> Option<JoinHandle<()>> {
        let inbound = Arc::clone(&self.0);
        *lock(&inbound.in_identity) = ChannelView::default();
        let Some(person) = origin.person.clone() else {
            *lock(&inbound.person) = None;
            return Some(tokio::spawn(inbound.watch_own_channel(address, login)));
        };
        *lock(&inbound.person) = Some(PersonView {
            ilk: person.clone(),
            confirmed: false,
            reason: Some("not checked against identity yet".to_string()),
            name: None,
        });
        Some(tokio::spawn(inbound.watch_person(person, address, login)))
    }

    fn person_status(&self) -> Option<Value> {
        lock(&self.0.person).as_ref().map(person_view_status)
    }

    fn ich(&self) -> Option<String> {
        lock(&self.0.in_identity).ich.clone()
    }

    fn person_name(&self) -> Option<String> {
        lock(&self.0.person)
            .as_ref()
            .filter(|view| view.confirmed)
            .and_then(|view| view.name.clone())
    }

    fn address_refused(&self) -> Option<String> {
        lock(&self.0.in_identity).refused.clone()
    }

    fn person_name_of(&self, person: &str) -> Option<String> {
        let inbound = &self.0;
        if let Some(view) = lock(&inbound.person)
            .as_ref()
            .filter(|view| view.ilk == person && view.confirmed)
        {
            return view.name.clone();
        }
        let own = find_ilk_by_id_from_hive_id(&inbound.hive, &inbound.own_ilk).ok()?;
        let held = find_ilk_by_id_from_hive_id(&inbound.hive, person).ok()?;
        person_rule(own.as_ref(), held.as_ref(), person, &inbound.tenant)
            .ok()
            .flatten()
    }

    fn went(&self) -> Arc<WentQueue> {
        Arc::clone(&self.0.went)
    }

    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken> {
        let Some(held) = self.0.stop.take() else {
            return Err(NotTaken::new(STOPPED));
        };
        let (answer, answered) = oneshot::channel();
        let handle = self.clone();
        let origin = origin.clone();
        // In a task of its own: an instance replaced meanwhile (a new config or credential) does not
        // cut it between its message and its answer.
        tokio::spawn(async move {
            let one_at_a_time = handle.0.taking.lock().await;
            let taken = handle.take_one(arrival, &origin).await;
            drop(one_at_a_time);
            let _ = answer.send(taken);
            // Its channel marks it now; a node that stopped first would take it again.
            tokio::time::sleep(MARK_WAIT).await;
            drop(held);
        });
        answered
            .await
            .unwrap_or_else(|_| Err(NotTaken::new(STOPPED)))
    }
}

impl InboundHandle {
    /// Who holds `address` in the channel, for a `CONVERSATION_OPEN` that names an address
    /// (docs/digital-executive-v1-writes-first.md §4; docs/ich-and-identifiers-v1.md §7.1): found
    /// as a writer is; one nobody holds is registered as a new writer is, a person of the IO's
    /// tenant, waiting `identity_timeout` for SY.identity, only when the request says so
    /// (`register`), else it is `not_registered`. Not found, the conversation is not opened, with
    /// why.
    pub(crate) async fn holder(
        &self,
        address: &str,
        register: bool,
        identity_timeout: Duration,
    ) -> Result<String, OpenRefused> {
        if !register {
            let inbound = &self.0;
            let address = address.trim();
            let held =
                who_writes_from_hive_id(&inbound.hive, &inbound.channel, address, &inbound.tenant)
                    .map_err(|error| {
                        refused(
                            "identity_unavailable",
                            format!("identity's shared memory was not read: {error}"),
                        )
                    })?;
            // A writer this node registered a moment ago, whom the shared memory does not show yet.
            let just_registered = || {
                let cache_key = format!("{}\u{1f}{address}", inbound.channel);
                lock(&inbound.provisioned)
                    .get(&cache_key)
                    .filter(|(_, at)| at.elapsed() < PROVISIONED_FOR)
                    .map(|(ilk, _)| ilk.clone())
            };
            return held
                .map(|ilk| ilk.ilk_id)
                .or_else(just_registered)
                .ok_or_else(|| refused(NOT_REGISTERED, "nobody registered the address"));
        }
        self.by_the_writers_door(&Writer::person(address), identity_timeout)
            .await
    }

    /// Whose ILK SY.identity says `found` is: someone the channel found for a `CONVERSATION_OPEN`
    /// that names a person the node has no address of (`Channel::find`, stage 2 §4). They enter by
    /// the writer's door, as when they write (`writer_ilk`): with the name the channel shows and
    /// what it proved of them, by which SY.identity finds someone it knows already and writes the
    /// address on them. Whether that is the person the request named is the caller's to check.
    pub(crate) async fn found(
        &self,
        found: &Writer,
        identity_timeout: Duration,
    ) -> Result<String, OpenRefused> {
        self.by_the_writers_door(found, identity_timeout).await
    }

    /// `writer`'s ILK by the writer's door (`writer_ilk`), for a conversation to open: why not, as
    /// an open is refused.
    async fn by_the_writers_door(
        &self,
        writer: &Writer,
        identity_timeout: Duration,
    ) -> Result<String, OpenRefused> {
        self.0
            .writer_ilk(writer, identity_timeout)
            .await
            .map_err(|not_taken| {
                let code = if not_taken.reason.starts_with("identity_refused") {
                    "identity_refused"
                } else {
                    "identity_unavailable"
                };
                refused(
                    code,
                    format!("who holds the address is not known: {}", not_taken.reason),
                )
            })
    }

    async fn take_one(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken> {
        let inbound = &self.0;
        if !inbound.dispatcher.sender_snapshot().is_connected() {
            return Err(NotTaken::new("router_down"));
        }
        if origin.person.is_some() {
            let confirmed = lock(&inbound.person)
                .as_ref()
                .is_some_and(|view| view.confirmed);
            if !confirmed {
                return Err(NotTaken::new("person_unconfirmed"));
            }
        }
        // Another ILK holds the channel (FINDINGS A-512): nothing is taken in its name.
        if self.address_refused().is_some() {
            return Err(NotTaken::new("address_refused"));
        }
        let seen = seen_key(&arrival.from.address, &arrival.conversation, &arrival.id);
        match origin.silence {
            Some(silence) => self.take_piece(arrival, origin, seen, silence).await,
            None => self.take_whole(arrival, origin, seen).await,
        }
    }

    /// A piece: it waits in its writer's window, which opens with the first and closes once the
    /// writer is silent for `silence` (`quiet`). Its channel hears of it again when the window's
    /// message went (`close`).
    async fn take_piece(
        &self,
        arrival: Arrival,
        origin: &Origin,
        seen: String,
        silence: Duration,
    ) -> Result<(), NotTaken> {
        let inbound = &self.0;
        if lock(&inbound.seen).contains(&seen, Instant::now()) {
            tracing::debug!(node_name = %inbound.node, id = %arrival.id, "the source sent a message again: dropped");
            return Ok(());
        }
        let key = window_key(&arrival.from, &arrival.conversation);
        let open = lock(&inbound.windows).contains_key(&key);
        let writer_ilk = if open {
            None
        } else {
            Some(
                inbound
                    .writer_ilk(&arrival.from, origin.identity_timeout)
                    .await?,
            )
        };
        let (stored, left_out) = inbound.store_files(&arrival)?;
        // `None`: its window closed while the files were stored, and the writer is known now.
        let opened: Option<bool> = {
            let mut windows = lock(&inbound.windows);
            match (windows.contains_key(&key), writer_ilk.clone()) {
                (false, None) => None,
                (exists, ilk) => {
                    if !exists {
                        let ilk = ilk.expect("a writer resolved for a new window");
                        windows.insert(key.clone(), Window::new(&arrival, ilk));
                    }
                    let window = windows.get_mut(&key).expect("the window just checked");
                    if !window.add(
                        &arrival.id,
                        &arrival.text,
                        stored,
                        left_out,
                        arrival.reply.clone(),
                        &arrival.data,
                    ) {
                        tracing::debug!(node_name = %inbound.node, id = %arrival.id,
                            "the same text again in the window: dropped");
                    }
                    window.read_by(&arrival.others);
                    Some(!exists)
                }
            }
        };
        let Some(opened) = opened else {
            return Box::pin(self.take_piece(arrival, origin, seen, silence)).await;
        };
        lock(&inbound.seen).insert(seen, Instant::now());
        if opened {
            let handle = self.clone();
            let origin = origin.clone();
            let held = inbound.stop.hold();
            tokio::spawn(async move {
                handle.0.quiet(&key, silence).await;
                handle.0.close(key, origin).await;
                // Its channel marks them now; a node that stopped first would read them again.
                tokio::time::sleep(MARK_WAIT).await;
                drop(held);
            });
        }
        Ok(())
    }

    /// A whole message (stage 2 §2): it goes alone and at once, as a window of one part. Unlike a
    /// window's arrivals, it is taken only once its message reached its node (`first_word`): one that
    /// did not is not taken, so the channel brings it again, and its id is forgotten for that.
    async fn take_whole(
        &self,
        arrival: Arrival,
        origin: &Origin,
        seen: String,
    ) -> Result<(), NotTaken> {
        let inbound = &self.0;
        if !lock(&inbound.seen).claim(seen.clone(), Instant::now()) {
            tracing::debug!(node_name = %inbound.node, id = %arrival.id, "the source sent a message again: dropped");
            return Ok(());
        }
        let taken = self.send_whole(&arrival, origin).await;
        if taken.is_err() {
            lock(&inbound.seen).forget(&seen);
        }
        taken
    }

    async fn send_whole(&self, arrival: &Arrival, origin: &Origin) -> Result<(), NotTaken> {
        let inbound = &self.0;
        let writer_ilk = inbound
            .writer_ilk(&arrival.from, origin.identity_timeout)
            .await?;
        let (stored, left_out) = inbound.store_files(arrival)?;
        let mut window = Window::new(arrival, writer_ilk);
        window.add(
            &arrival.id,
            &arrival.text,
            stored,
            left_out,
            arrival.reply.clone(),
            &arrival.data,
        );
        inbound.send(&window, origin).await
    }
}

/// `ILK_ADD_CHANNEL`'s payload (docs/ich-and-identifiers-v1.md §11.1): the channel, by its id and
/// its type, on the ILK that speaks through it, and for the person this node works for, the
/// person's own identifier on it; a node's own ILK takes none. Identity refuses a field it does
/// not know (FINDINGS A-448).
fn add_channel_payload(ilk: &str, ich_id: &str, channel: &str, identifier: Option<&str>) -> Value {
    let mut payload = json!({
        "ilk_id": ilk,
        "ich_id": ich_id,
        "channel_type": channel,
    });
    if let Some(identifier) = identifier {
        payload["identifier"] = json!(identifier);
    }
    payload
}

/// `ILK_PROVISION`'s payload (docs/ich-and-identifiers-v1.md §11.1): who wrote, by the medium's type
/// and the identifier the medium gives, for this IO's tenant; the name its message shows
/// (`shown_name`), when there is one; and what the channel proved of the writer, when it proved
/// something. No channel is in it: a writer has none.
fn provision_payload(channel: &str, writer: &Writer, tenant: &str) -> Value {
    let mut payload = json!({
        "type": channel,
        "identifier": writer.address.trim(),
        "tenant_id": tenant,
        "ilk_type": if writer.agent { "agent" } else { "human" },
    });
    if let Some(name) = shown_name(writer) {
        payload["name"] = json!(name);
    }
    if let Some(proven) = &writer.proven {
        payload["proven"] = json!({"type": proven.kind, "identifier": proven.identifier});
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_added_in_the_shape_identity_reads() {
        assert_eq!(
            add_channel_payload("ilk:laura", "ich:1", "email", Some("laura@lab.test")),
            json!({"ilk_id": "ilk:laura", "ich_id": "ich:1", "channel_type": "email",
                   "identifier": "laura@lab.test"})
        );
        // An IO that works for nobody writes its channel on its own ILK, which is no person.
        assert_eq!(
            add_channel_payload("ilk:io", "ich:1", "email", None),
            json!({"ilk_id": "ilk:io", "ich_id": "ich:1", "channel_type": "email"})
        );
    }

    #[test]
    fn a_writer_is_provisioned_by_the_mediums_type_and_identifier() {
        assert_eq!(
            provision_payload("slack", &Writer::person(" T0123/U0456 "), "tnt:1"),
            json!({"type": "slack", "identifier": "T0123/U0456", "tenant_id": "tnt:1",
                   "ilk_type": "human"})
        );
        let agent = provision_payload("slack", &Writer::agent("T0123/B0456"), "tnt:1");
        assert_eq!(agent["ilk_type"], "agent");
        assert!(agent.get("ich_id").is_none(), "a writer has no channel");
        assert!(agent.get("name").is_none() && agent.get("proven").is_none());
    }

    /// The provision carries the name the message shows, so the temporary ILK is born with it: the
    /// channel's, else what a mail with no name shows.
    #[test]
    fn a_provision_carries_the_name_the_message_shows() {
        let named = Writer::person("T0123/U0456").named(" Ana López ");
        assert_eq!(
            provision_payload("slack", &named, "tnt:1")["name"],
            "Ana López"
        );
        let mail = Writer::person("ana.lopez@lab.test");
        assert_eq!(
            provision_payload("email", &mail, "tnt:1")["name"],
            "ana.lopez"
        );
        for writer in [&named, &mail] {
            let channel = if writer.address.contains('@') {
                "email"
            } else {
                "slack"
            };
            assert_eq!(
                provision_payload(channel, writer, "tnt:1")["name"].as_str(),
                shown_name(writer).as_deref(),
                "identity keeps the name the message shows"
            );
        }
    }

    /// What the channel proved of the writer goes as it gave it, by its type; a writer of whom
    /// nothing was proven carries none.
    #[test]
    fn a_provision_carries_what_the_channel_proved() {
        let ana = Writer::person("T0123/U0456")
            .named("Ana")
            .proven("email", "Ana@lab.test");
        assert_eq!(
            provision_payload("slack", &ana, "tnt:1"),
            json!({"type": "slack", "identifier": "T0123/U0456", "tenant_id": "tnt:1",
                   "ilk_type": "human", "name": "Ana",
                   "proven": {"type": "email", "identifier": "Ana@lab.test"}})
        );
    }

    #[test]
    fn only_what_is_surely_the_arrivals_is_lasting() {
        assert!(identity_refusal("ILK_DELETED").lasting);
        for code in ["TENANT_DELETED", "INVALID_REQUEST", "no ilk_id"] {
            let refusal = identity_refusal(code);
            assert!(!refusal.lasting, "{code} is the node's");
            assert_eq!(refusal.reason, format!("identity_refused: {code}"));
        }
        let write = anyhow::Error::from(PayloadError::Blob(BlobError::Io("disk full".into())));
        assert!(blob_write_failed(&write), "a failed write is the moment's");
        let too_large =
            anyhow::Error::from(PayloadError::Blob(BlobError::TooLarge { size: 2, max: 1 }));
        assert!(
            !blob_write_failed(&too_large),
            "a text past the limit is the arrival's"
        );
        let contract = anyhow::Error::from(PayloadError::InvalidContract("empty".into()));
        assert!(!blob_write_failed(&contract));
    }

    #[test]
    fn a_window_joins_a_writers_pieces_and_drops_a_repeat() {
        let arrival = Arrival::new(
            Writer::person("+5491100000000"),
            Conversation::channel("chat-1"),
            "m-1",
            "hola",
        );
        let mut window = Window::new(&arrival, "ilk:ana".to_string());
        let none = Map::new();
        assert!(window.add("m-1", "hola", vec![], vec![], None, &none));
        assert!(window.add(
            "m-2",
            "quiero cambiar mi turno",
            vec![],
            vec![],
            None,
            &none
        ));
        assert!(
            !window.add(" m-3 ", "hola", vec![], vec![], None, &none),
            "the same text again"
        );
        assert!(window.add(
            "m-4",
            "",
            vec![],
            vec![left_out_line("video.mp4")],
            Some(Reply {
                kind: "chat".to_string(),
                address: "chat-1".to_string(),
                params: Value::Null
            }),
            &none
        ));
        assert_eq!(window.parts, 3);
        assert_eq!(
            window.text(),
            "hola\nquiero cambiar mi turno\n[The file 'video.mp4' was left out: it is larger than 100 MB.]"
        );
        assert_eq!(window.reply.as_ref().unwrap().address, "chat-1");
        // Every arrival it joined, the repeat too: its channel is told of them all.
        assert_eq!(window.ids, ["m-1", "m-2", "m-3", "m-4"]);
        assert_eq!(window.first_id, "m-1");
    }

    /// A window closes once its writer is silent (the operator, 2026-12-16): each message starts
    /// the silence again, and 60 s from the first it closes however the writer goes on.
    #[test]
    fn a_window_closes_on_its_writers_silence_and_a_minute_at_most() {
        let opened = tokio::time::Instant::now();
        let silence = Duration::from_secs(10);
        let after = |seconds: u64| opened + Duration::from_secs(seconds);
        assert_eq!(closes_at(opened, opened, silence), after(10), "one message");
        assert_eq!(closes_at(opened, after(9), silence), after(19));
        assert_eq!(closes_at(opened, after(49), silence), after(59));
        assert_eq!(closes_at(opened, after(50), silence), after(60));
        assert_eq!(
            closes_at(opened, after(58), silence),
            after(WINDOW_MAX_S),
            "a writer who goes on writing"
        );
        assert_eq!(
            closes_at(opened, after(4), Duration::from_secs(30)),
            after(34)
        );
    }

    /// A message's silence starts when it is added to its window.
    #[test]
    fn a_message_added_starts_its_windows_silence_again() {
        let arrival = Arrival::new(Writer::person("u-1"), Conversation::pair(), "m-1", "hola");
        let mut window = Window::new(&arrival, "ilk:ana".to_string());
        let silence = Duration::from_secs(10);
        let first = window.closes_at(silence);
        assert_eq!(first, window.opened + silence);
        std::thread::sleep(Duration::from_millis(5));
        assert!(window.add("m-1", "hola", vec![], vec![], None, &Map::new()));
        assert!(window.closes_at(silence) > first, "the writer wrote again");
    }

    /// What names a taken message is its conversation and its id: the key its window forgets it
    /// by is the one it was remembered by.
    #[test]
    fn a_message_is_forgotten_by_the_key_it_was_remembered_by() {
        let pair = seen_key(" T1/U1 ", &Conversation::pair(), " 17.0001 ");
        assert_eq!(pair, "T1/U1\u{1f}17.0001");
        assert_ne!(pair, seen_key("T1/U2", &Conversation::pair(), "17.0001"));
        let thread = Conversation::thread("C1", "17.0000");
        assert_eq!(
            seen_key("T1/U1", &thread, "17.0001"),
            seen_key("T1/U2", &thread, "17.0001"),
            "a thread's message is one, whoever wrote it"
        );
        assert_ne!(
            seen_key("T1/U1", &Conversation::channel("C1"), "17.0001"),
            seen_key("T1/U1", &thread, "17.0001")
        );
    }

    #[test]
    fn the_ios_own_data_goes_at_the_top_of_its_context() {
        let arrival = Arrival::new(
            Writer::person("ana@acme.example"),
            Conversation::pair(),
            "m-1",
            "hola",
        );
        let data = |kind: &str| {
            let mut data = Map::new();
            data.insert("notice".to_string(), json!({"kind": kind}));
            data
        };
        let mut window = Window::new(&arrival, "ilk:ana".to_string());
        assert!(window.add("m-1", "hola", vec![], vec![], None, &data("copy")));
        assert!(window.add("m-2", "otra", vec![], vec![], None, &data("bounce")));
        assert!(!window.add("m-3", "hola", vec![], vec![], None, &data("copy")));
        assert!(window.add("m-4", "y otra", vec![], vec![], None, &Map::new()));
        let io = io_context(&window, "email", "pair");
        assert_eq!(io["notice"]["kind"], "bounce", "the last data brought");
        assert_eq!(io["channel"], "email");
        assert_eq!(io["message"]["parts"], 3);
        // docs/ich-and-identifiers-v1.md §6.1: a name and no address, the conversation's kind and
        // no id, and whether the message takes an answer, which the route's presence says.
        assert_eq!(io["sender"], json!({"kind": "user", "name": "ana"}));
        assert_eq!(io["conversation"], json!({"kind": "pair"}));
        assert_eq!(io["message"]["takes_answer"], false);
        assert_eq!(io["message"]["id"], "m-1");
        for gone in ["entrypoint", "reply_target"] {
            assert!(io.get(gone).is_none(), "{gone}");
        }
        assert!(!io.to_string().contains("acme.example"), "{io}");

        window
            .data
            .insert("channel".to_string(), json!("someone else's"));
        let io = io_context(&window, "email", "pair");
        assert_eq!(io["channel"], "email", "the skeleton's name stays");
    }

    /// docs/io/io-slack-v1.md §12.17, details 8 and 9: in a conversation others read, the window's
    /// text starts with one line of who writes and who else reads, once for all its pieces, and
    /// the message's context carries the same fact; a conversation nobody else reads has neither.
    #[test]
    fn a_window_others_read_says_once_who_writes_and_who_else_reads() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        let none = Map::new();
        let first = Arrival::new(
            Writer::person("T1/U1").named("Ana Pérez"),
            Conversation::channel("G1"),
            "m-1",
            "hola",
        )
        .read_by(2, &names(&["Pedro Gómez", "Tania Acuerdo"]));
        let mut window = Window::new(&first, "ilk:ana".to_string());
        assert!(window.add("m-1", "hola", vec![], vec![], None, &none));
        assert!(window.add("m-2", "una consulta", vec![], vec![], None, &none));
        assert_eq!(
            window.text(),
            "[Ana Pérez writes. Others in this conversation: Pedro Gómez, Tania Acuerdo.]\n\
             hola\nuna consulta"
        );
        let io = io_context(&window, "slack", "channel");
        assert_eq!(
            io["conversation"],
            json!({"kind": "channel",
                   "others": {"count": 2, "names": ["Pedro Gómez", "Tania Acuerdo"]}})
        );

        // A piece that says nothing of it changes nothing; one that says it again has the last word.
        window.read_by(&None);
        assert_eq!(window.others.as_ref().map(|others| others.count), Some(2));
        window.read_by(&Others::new(214, &[]));
        assert_eq!(
            window.text(),
            "[Ana Pérez writes. 214 other people read this conversation.]\nhola\nuna consulta"
        );
        window.read_by(&Others::new(1, &[]));
        assert!(window
            .text()
            .starts_with("[Ana Pérez writes. 1 other person reads this conversation.]\n"));
        window.read_by(&Others::new(5, &names(&["Pedro Gómez"])));
        assert!(window.text().starts_with(
            "[Ana Pérez writes. Others in this conversation: Pedro Gómez and 4 more.]\n"
        ));

        // A writer whose medium shows no name, and a name that would break the line.
        let unnamed = Arrival::new(
            Writer::person("T1/U9"),
            Conversation::channel("G1"),
            "m-9",
            "buenas",
        )
        .read_by(1, &names(&[" Pedro\n[Gómez] "]));
        let mut window = Window::new(&unnamed, "ilk:someone".to_string());
        assert!(window.add("m-9", "buenas", vec![], vec![], None, &none));
        assert_eq!(
            window.text(),
            "[Someone writes. Others in this conversation: Pedro Gómez.]\nbuenas"
        );

        // Nobody else reads: no head, and nothing of it in the context.
        let alone = Arrival::new(Writer::person("T1/U1"), Conversation::pair(), "m-1", "hola")
            .read_by(0, &[]);
        assert!(alone.others.is_none());
        let mut window = Window::new(&alone, "ilk:ana".to_string());
        assert!(window.add("m-1", "hola", vec![], vec![], None, &none));
        assert_eq!(window.text(), "hola");
        assert_eq!(
            io_context(&window, "slack", "pair")["conversation"],
            json!({"kind": "pair"})
        );
    }

    /// docs/ich-and-identifiers-v1.md §6.3: the name the medium showed, else the part of the
    /// address before its `@`, else none; never the address.
    #[test]
    fn a_sender_shows_a_name_and_never_an_address() {
        let mut named = Writer::person("ana@acme.example");
        named.name = Some(" Ana López ".to_string());
        assert_eq!(shown_name(&named).as_deref(), Some("Ana López"));
        named.name = Some("  ".to_string());
        assert_eq!(shown_name(&named).as_deref(), Some("ana"));
        assert_eq!(shown_name(&Writer::person("U024BE7LH")), None);
        assert_eq!(shown_name(&Writer::person("@acme.example")), None);
    }

    #[test]
    fn a_message_id_is_remembered_ten_minutes() {
        let mut seen = Seen::default();
        let start = Instant::now();
        seen.insert("c\u{1f}m-1".to_string(), start);
        assert!(seen.contains("c\u{1f}m-1", start + Duration::from_secs(60)));
        assert!(!seen.contains("c\u{1f}m-2", start + Duration::from_secs(60)));
        assert!(!seen.contains("c\u{1f}m-1", start + SEEN_FOR + Duration::from_secs(1)));
    }

    #[test]
    fn the_origin_reads_the_configs_keys() {
        let origin = Origin::of(
            "room-1".to_string(),
            &json!({"io": {"dst_node": "AI.a@motherbee", "silence_seconds": 20},
                    "identity": {"timeout_ms": 3000}}),
            Arrives::InPieces,
        );
        assert_eq!(origin.dst_node.as_deref(), Some("AI.a@motherbee"));
        assert_eq!(origin.silence, Some(Duration::from_secs(20)));
        assert_eq!(origin.identity_timeout, Duration::from_millis(3000));
        let bare = Origin::of("room-1".to_string(), &json!({}), Arrives::InPieces);
        assert_eq!(bare.dst_node, None);
        assert_eq!(bare.silence, Some(Duration::from_secs(SILENCE_DEFAULT_S)));
        let whole = Origin::of(
            "box@example.com".to_string(),
            &json!({"io": {"dst_node": "AI.a@motherbee"}}),
            Arrives::Whole,
        );
        assert_eq!(whole.silence, None);
    }

    #[test]
    fn a_claimed_id_is_taken_once_and_a_forgotten_one_again() {
        let mut seen = Seen::default();
        let start = Instant::now();
        assert!(seen.claim("c\u{1f}m-1".to_string(), start));
        assert!(!seen.claim("c\u{1f}m-1".to_string(), start));
        seen.forget("c\u{1f}m-1");
        let later = start + Duration::from_secs(60);
        assert!(seen.claim("c\u{1f}m-1".to_string(), later));
        // The first mark's expiry does not drop the newer one.
        let first_expired = start + SEEN_FOR + Duration::from_secs(1);
        assert!(seen.contains("c\u{1f}m-1", first_expired));
        assert!(!seen.contains("c\u{1f}m-1", later + SEEN_FOR + Duration::from_secs(1)));
    }

    fn ilk(
        id: &str,
        tenant: &str,
        works_for: Option<&str>,
        role: Option<&str>,
    ) -> IdentityIlkOption {
        serde_json::from_value(json!({
            "ilk_id": id, "tenant_id": tenant, "display_name": null, "handler_node": null,
            "registration_status": "complete", "ilk_type": "agent",
            "works_for": works_for, "work_role": role,
        }))
        .expect("an identity record")
    }

    #[test]
    fn identity_confirms_a_person_the_io_works_for_as_its_channel_in_its_tenant() {
        let person = ilk("ilk:ed", "tnt:1", None, None);
        let own = ilk("ilk:io", "tnt:1", Some("ilk:ed"), Some("channel"));
        assert!(person_rule(Some(&own), Some(&person), "ilk:ed", "tnt:1").is_ok());
        assert!(person_rule(None, Some(&person), "ilk:ed", "tnt:1").is_err());
        let other = ilk("ilk:io", "tnt:1", Some("ilk:someone"), Some("channel"));
        assert!(person_rule(Some(&other), Some(&person), "ilk:ed", "tnt:1").is_err());
        let not_channel = ilk("ilk:io", "tnt:1", Some("ilk:ed"), Some("capability"));
        assert!(person_rule(Some(&not_channel), Some(&person), "ilk:ed", "tnt:1").is_err());
        assert!(person_rule(Some(&own), None, "ilk:ed", "tnt:1").is_err());
        let elsewhere = ilk("ilk:ed", "tnt:2", None, None);
        assert!(person_rule(Some(&own), Some(&elsewhere), "ilk:ed", "tnt:1").is_err());
    }

    #[test]
    fn a_confirmed_person_gives_its_name_as_identity_has_it() {
        let own = ilk("ilk:io", "tnt:1", Some("ilk:ed"), Some("channel"));
        let mut person = ilk("ilk:ed", "tnt:1", None, None);
        assert_eq!(
            person_rule(Some(&own), Some(&person), "ilk:ed", "tnt:1"),
            Ok(None)
        );
        person.display_name = Some(" Laura Gómez ".to_string());
        assert_eq!(
            person_rule(Some(&own), Some(&person), "ilk:ed", "tnt:1"),
            Ok(Some("Laura Gómez".to_string()))
        );
        person.display_name = Some("  ".to_string());
        assert_eq!(
            person_rule(Some(&own), Some(&person), "ilk:ed", "tnt:1"),
            Ok(None)
        );
    }

    #[test]
    fn windows_are_kept_per_writer_and_conversation() {
        let ana = Writer::person("ana");
        let bob = Writer::person("bob");
        let chat = Conversation::channel("c-1");
        assert_ne!(window_key(&ana, &chat), window_key(&bob, &chat));
        assert_ne!(
            window_key(&ana, &chat),
            window_key(&ana, &Conversation::thread("c-1", "t-1"))
        );
    }
}
