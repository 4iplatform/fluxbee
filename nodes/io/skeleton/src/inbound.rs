//! What comes in (docs/io/io-skeleton-v1.md §4, rows 6 and 7): a channel's arrivals, consolidated per
//! writer and conversation in a fixed window, made one Fluxbee message with its writer's ILK.
//!
//! The operator, 2026-12-01: people write in pieces (a line, ENTER, a line), and an agent answering
//! each piece loops, so a writer's messages in one conversation wait in a window that opens with the
//! first and closes after `io.consolidate_seconds` (60 to 180 s), then go as one. A message the
//! source sends twice is dropped. What waits in a window is lost if the node restarts (a v1 limit).
//!
//! A channel whose messages arrive whole, as a mail, has no window (stage 2 §2): each arrival goes
//! alone, at once, and is taken only once its message went.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fluxbee_sdk::blob::{BlobConfig, BlobError, BlobRef, BlobToolkit, BLOB_DEFAULT_MAX_BYTES};
use fluxbee_sdk::identity::{
    find_ilk_by_id_from_hive_id, MSG_ICH_SET_ENABLED, MSG_ICH_SET_ENABLED_RESPONSE,
    MSG_ILK_ADD_CHANNEL, MSG_ILK_PROVISION, MSG_ILK_PROVISION_RESPONSE,
};
use fluxbee_sdk::message_trace::TraceNote;
use fluxbee_sdk::payload::PayloadError;
use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
use fluxbee_sdk::{
    compute_thread_id, resolve_ilk_from_hive_id, stable_ich_id, IdentityIlkOption,
    RouterDispatcher, SystemRpcRequest, ThreadIdInput, DEFAULT_ROOT_TENANT_ID,
};
use serde_json::{json, Map, Value};
use tokio::task::JoinHandle;

use crate::contract::{Arrives, CONSOLIDATE_DEFAULT_S};
use crate::message::{Arrival, Conversation, NotTaken, Notice, Outbound, Reply, Writer};
use crate::outbound::notice_text;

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
/// How long a message sent to Fluxbee is remembered, for a `NOT_TAKEN` of it.
const SENT_FOR: Duration = Duration::from_secs(15 * 60);
/// How many sent messages are remembered at most.
const SENT_MAX: usize = 10_000;
/// How many times a message a busy node refused is sent again.
const RESENDS_MAX: u32 = 2;
/// How often the person an IO works for is checked against identity until it is confirmed. SY.deploy
/// names it once the IO runs, and waits for the IO to say so (FINDINGS A-453).
const PERSON_CHECK_UNCONFIRMED: Duration = Duration::from_secs(1);
/// How often it is checked once confirmed.
const PERSON_CHECK_CONFIRMED: Duration = Duration::from_secs(10);
/// How long an identity request for the person's address waits.
const PERSON_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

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
    /// `io.consolidate_seconds`, for a channel whose messages arrive in pieces; None for one whose
    /// messages arrive whole.
    pub consolidate: Option<Duration>,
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
            identity_timeout: config
                .pointer("/identity/timeout_ms")
                .and_then(Value::as_u64)
                .map(Duration::from_millis)
                .unwrap_or(IDENTITY_TIMEOUT_DEFAULT),
            consolidate: match arrives {
                Arrives::InPieces => Some(Duration::from_secs(consolidate_seconds(config))),
                Arrives::Whole => None,
            },
            person: io
                .and_then(|io| io.get("person_ilk"))
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }
}

/// `io.consolidate_seconds`, or its default.
pub(crate) fn consolidate_seconds(config: &Value) -> u64 {
    config
        .pointer("/io/consolidate_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(CONSOLIDATE_DEFAULT_S)
}

/// Where a channel's arrivals go.
#[async_trait]
pub(crate) trait ArrivalSink: Send + Sync {
    /// Takes an arrival from the instance at `origin`: `Ok` once it waits in its window, or, for a
    /// channel whose messages arrive whole, once its message went.
    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken>;

    /// Starts checking the person an instance's config names, if any (row 10). The task runs until
    /// the instance is replaced.
    fn start_person(&self, origin: &Origin) -> Option<JoinHandle<()>>;

    /// `extensions.person_ilk` of the status: `{ilk, confirmed, reason}`, for an IO with a person.
    fn person_status(&self) -> Option<Value>;

    /// The person's name as identity has it, once confirmed, for every `Outbound` (FINDINGS A-444).
    fn person_name(&self) -> Option<String>;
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

/// How the person's address registration went.
enum Registration {
    Done,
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
    pub texts: Vec<String>,
    pub attachments: Vec<BlobRef>,
    pub left_out: Vec<String>,
    /// The last message's reply: where the answer goes.
    pub reply: Option<Reply>,
    /// The IO's own data the last arrival that brought any brought (stage 2 §3).
    pub data: Map<String, Value>,
    pub parts: usize,
}

impl Window {
    pub fn new(arrival: &Arrival, writer_ilk: String) -> Self {
        Self {
            writer: arrival.from.clone(),
            writer_ilk,
            conversation: arrival.conversation.clone(),
            first_id: arrival.id.clone(),
            first_at: arrival.at.clone(),
            texts: Vec::new(),
            attachments: Vec::new(),
            left_out: Vec::new(),
            reply: None,
            data: Map::new(),
            parts: 0,
        }
    }

    /// Adds an arrival's text, files, reply and own data. An arrival whose text the window already
    /// holds, with no files, is the source's repeat: false, and nothing changes.
    pub fn add(
        &mut self,
        text: &str,
        attachments: Vec<BlobRef>,
        left_out: Vec<String>,
        reply: Option<Reply>,
        data: &Map<String, Value>,
    ) -> bool {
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

    /// The window's text: its messages in order, a line each, then a line for each file left out.
    pub fn text(&self) -> String {
        let mut lines = self.texts.clone();
        lines.extend(self.left_out.iter().cloned());
        lines.join("\n")
    }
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

/// The names of `meta.context.io` that place a message in its conversation, which an answer carries
/// back: the channel, the IO's own address, the conversation, and how to answer in it.
pub(crate) fn conversation_context(
    channel: &str,
    address: &str,
    kind: &str,
    conversation_id: &str,
    thread_id: &str,
    reply: Option<&Reply>,
) -> Value {
    let mut io = json!({
        "channel": channel,
        "entrypoint": {"kind": "address", "id": address},
        "conversation": {"kind": kind, "id": conversation_id, "thread_id": thread_id},
    });
    if let Some(reply) = reply {
        io["reply_target"] =
            json!({"kind": reply.kind, "address": reply.address, "params": reply.params});
    }
    io
}

/// A window's `meta.context.io`: the skeleton's names, and the IO's own data at the top beside them,
/// the last an arrival brought (stage 2 §3). An arrival whose data uses a skeleton's name is not
/// taken, so it never reaches here; were it to, the skeleton's would stay.
fn io_context(
    window: &Window,
    channel: &str,
    address: &str,
    kind: &str,
    conversation_id: &str,
    thread_id: &str,
) -> Value {
    let mut io = conversation_context(
        channel,
        address,
        kind,
        conversation_id,
        thread_id,
        window.reply.as_ref(),
    );
    io["sender"] = json!({"kind": if window.writer.agent { "agent" } else { "user" }, "id": window.writer.address.trim()});
    io["message"] = json!({"id": window.first_id, "parts": window.parts});
    if let Some(name) = window.writer.name.as_deref() {
        io["sender"]["name"] = json!(name);
    }
    if let Some(at) = window.first_at.as_deref() {
        io["message"]["timestamp"] = json!(at);
    }
    if let Some(names) = io.as_object_mut() {
        for (name, value) in &window.data {
            names.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }
    io
}

/// A message sent to Fluxbee, remembered for a `NOT_TAKEN` of it, or an error that answers it.
#[derive(Debug, Clone)]
pub(crate) struct SentEntry {
    pub message: Message,
    pub reply: Option<Reply>,
    pub thread_id: Option<String>,
    /// The node it went to, when the config named one.
    pub dst: Option<String>,
    pub resends: u32,
}

impl SentEntry {
    /// Whether `msg` comes from the node the message went to (any node when the router resolved it).
    fn went_to_the_sender_of(&self, msg: &Message) -> bool {
        self.dst
            .as_deref()
            .is_none_or(|dst| msg.routing.src_l2_name.as_deref() == Some(dst))
    }

    /// The notice that tells its writer, with `reason`'s fixed text; none when its arrival gave no
    /// way to answer it.
    fn notice(self, reason: &str) -> Option<Outbound> {
        Some(Outbound {
            text: notice_text(reason).to_string(),
            files: Vec::new(),
            reply: self.reply?,
            thread_id: self.thread_id,
            notice: Some(Notice {
                reason: reason.to_string(),
            }),
            person_name: None,
        })
    }
}

/// What a `NOT_TAKEN` of a sent message makes the skeleton do.
#[derive(Debug)]
pub(crate) enum NotTakenAction {
    /// A busy node refused it: send it again, after a wait.
    Resend(Message),
    /// Tell its writer, as the channel allows.
    Notice(Outbound),
}

/// The messages sent to Fluxbee lately, by their trace.
#[derive(Default)]
pub(crate) struct SentMemory {
    entries: HashMap<String, (SentEntry, Instant)>,
    order: VecDeque<(String, Instant)>,
}

impl SentMemory {
    pub fn remember(&mut self, trace_id: String, entry: SentEntry, now: Instant) {
        self.expire(now);
        if self
            .entries
            .insert(trace_id.clone(), (entry, now))
            .is_none()
        {
            self.order.push_back((trace_id, now));
        }
        while self.order.len() > SENT_MAX {
            if let Some((old, _)) = self.order.pop_front() {
                self.entries.remove(&old);
            }
        }
    }

    /// What to do with `msg`, a `NOT_TAKEN`: nothing unless it is about a message sent lately, from
    /// the node it went to (any node when the router resolved it). The router's own notices never
    /// reach here (the operator, 2026-12-01: what was not delivered is the interlocutors' matter).
    pub fn not_taken(&mut self, msg: &Message, now: Instant) -> Option<NotTakenAction> {
        self.expire(now);
        let trace_id = msg.routing.trace_id.as_str();
        let (entry, _) = self.entries.get_mut(trace_id)?;
        if !entry.went_to_the_sender_of(msg) {
            return None;
        }
        let reason = msg
            .payload
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("not_taken")
            .to_string();
        let retryable = msg
            .payload
            .get("retryable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if retryable && entry.resends < RESENDS_MAX {
            entry.resends += 1;
            return Some(NotTakenAction::Resend(entry.message.clone()));
        }
        let (entry, _) = self.entries.remove(trace_id)?;
        entry.notice(&reason).map(NotTakenAction::Notice)
    }

    /// What to do with `msg`, an error (`outbound::error_of`) with the notice's `reason`: `None`
    /// when it answers no message sent lately to its sender, or one already told; otherwise the
    /// notice to the writer, none when nothing answers the arrival (FINDINGS A-452).
    pub fn failed(
        &mut self,
        msg: &Message,
        reason: &str,
        now: Instant,
    ) -> Option<Option<Outbound>> {
        self.expire(now);
        let trace_id = msg.routing.trace_id.as_str();
        let (entry, _) = self.entries.get(trace_id)?;
        if !entry.went_to_the_sender_of(msg) {
            return None;
        }
        let (entry, _) = self.entries.remove(trace_id)?;
        Some(entry.notice(reason))
    }

    fn expire(&mut self, now: Instant) {
        while let Some((id, at)) = self.order.front() {
            if now.duration_since(*at) < SENT_FOR {
                break;
            }
            self.entries.remove(id);
            self.order.pop_front();
        }
    }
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
/// scope's) refuses every arrival alike, so it is the node's, for the moment.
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

/// The id a message is remembered by: its conversation and its id in the channel.
fn seen_key(arrival: &Arrival) -> String {
    let place = match &arrival.conversation {
        Conversation::Thread { id, thread } => format!("{id}/{thread}"),
        Conversation::Channel { id } => id.clone(),
        Conversation::Pair => arrival.from.address.trim().to_string(),
    };
    format!("{place}\u{1f}{}", arrival.id.trim())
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
    seen: Mutex<Seen>,
    provisioned: Mutex<HashMap<String, (String, Instant)>>,
    sent: Mutex<SentMemory>,
    person: Mutex<Option<PersonView>>,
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
            seen: Mutex::new(Seen::default()),
            provisioned: Mutex::new(HashMap::new()),
            sent: Mutex::new(SentMemory::default()),
            person: Mutex::new(None),
        })
    }

    /// The writer's ILK: identity's shared memory, a writer provisioned in the last minute, or a new
    /// provision by SY.identity. Without an answer, the arrival is not taken (the operator,
    /// 2026-12-01: a message never goes with no writer).
    async fn writer_ilk(&self, writer: &Writer, origin: &Origin) -> Result<String, NotTaken> {
        let address = writer.address.trim();
        let cache_key = format!("{}\u{1f}{address}", self.channel);
        {
            let mut provisioned = lock(&self.provisioned);
            provisioned.retain(|_, (_, at)| at.elapsed() < PROVISIONED_FOR);
            if let Some((ilk, _)) = provisioned.get(&cache_key) {
                return Ok(ilk.clone());
            }
        }
        match resolve_ilk_from_hive_id(&self.hive, &self.channel, address, &self.tenant) {
            Ok(Some(ilk)) => return Ok(ilk),
            Ok(None) => {}
            Err(error) => {
                tracing::debug!(node_name = %self.node, error = %error,
                    "identity's shared memory not read; the writer is provisioned");
            }
        }
        let ich_id = stable_ich_id(&self.channel, address, &self.tenant)
            .map_err(|error| NotTaken::new(&format!("identity_refused: {error}")))?;
        let payload = json!({
            "ich_id": ich_id,
            "channel_type": self.channel,
            "address": address,
            "tenant_id": self.tenant,
            "ilk_type": if writer.agent { "agent" } else { "human" },
        });
        let answer = self
            .dispatcher
            .send_system_rpc(SystemRpcRequest {
                target: IDENTITY_TARGET,
                request_msg: MSG_ILK_PROVISION,
                response_msg: MSG_ILK_PROVISION_RESPONSE,
                payload,
                timeout: origin.identity_timeout,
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
        let (kind, conversation_id, thread_id) = conversation_ids(
            &window.conversation,
            channel,
            address,
            &window.writer.address,
        )?;
        let io = io_context(window, channel, address, kind, &conversation_id, &thread_id);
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
                ich: Some(format!("{channel}://{address}")),
                thread_id: Some(thread_id),
                context: Some(json!({"io": io})),
                ..Meta::default()
            },
            payload,
        })
    }

    /// The person's address registered with identity (`ILK_ADD_CHANNEL`, in the installation's
    /// scope), and enabled when it is not (`ICH_SET_ENABLED`). If the ED already holds that address
    /// (its identifying email), identity makes this IO its owner, with no second record.
    async fn register_address(&self, person: &str, address: &str) -> Registration {
        let ich_id = match stable_ich_id(&self.channel, address, DEFAULT_ROOT_TENANT_ID) {
            Ok(ich_id) => ich_id,
            Err(error) => return Registration::Refused(format!("no channel id: {error}")),
        };
        let added = self
            .dispatcher
            .send_system_rpc(SystemRpcRequest {
                target: IDENTITY_TARGET,
                request_msg: MSG_ILK_ADD_CHANNEL,
                response_msg: MSG_ILK_ADD_CHANNEL_RESPONSE,
                payload: add_channel_payload(person, &ich_id, &self.channel, address),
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
        if answer.get("enabled").and_then(Value::as_bool) == Some(true) {
            return Registration::Done;
        }
        let ich_id = answer["ich_id"].as_str().unwrap_or(&ich_id).to_string();
        let enabled = self
            .dispatcher
            .send_system_rpc(SystemRpcRequest {
                target: IDENTITY_TARGET,
                request_msg: MSG_ICH_SET_ENABLED,
                response_msg: MSG_ICH_SET_ENABLED_RESPONSE,
                payload: json!({"ich_id": ich_id, "enabled": true}),
                timeout: PERSON_REQUEST_TIMEOUT,
            })
            .await;
        match enabled {
            Ok(answer) if answer.payload.get("status").and_then(Value::as_str) == Some("ok") => {
                Registration::Done
            }
            Ok(answer) => Registration::Refused(
                answer.payload["error_code"]
                    .as_str()
                    .unwrap_or("no status")
                    .to_string(),
            ),
            Err(error) => Registration::Unanswered(error.to_string()),
        }
    }

    /// Checks the person against identity's shared memory, every second until it is confirmed and
    /// every 10 s from then on, and once it is confirmed, registers the node's address on it, once.
    async fn watch_person(self: Arc<Self>, person: String, address: String) {
        let mut registered = false;
        let mut refused = false;
        let mut wait = Duration::ZERO;
        loop {
            tokio::time::sleep(wait).await;
            let own = find_ilk_by_id_from_hive_id(&self.hive, &self.own_ilk);
            let held = find_ilk_by_id_from_hive_id(&self.hive, &person);
            let verdict = match (own, held) {
                (Ok(own), Ok(held)) => {
                    person_rule(own.as_ref(), held.as_ref(), &person, &self.tenant)
                }
                (Err(error), _) | (_, Err(error)) => {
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
            if !confirmed || registered || refused {
                continue;
            }
            match self.register_address(&person, &address).await {
                Registration::Done => {
                    registered = true;
                    tracing::info!(node_name = %self.node, person = %person, address = %address,
                        "the IO's address is registered on its person");
                }
                Registration::Refused(code) => {
                    refused = true;
                    tracing::warn!(node_name = %self.node, person = %person, code = %code,
                        "identity refused the IO's address on its person; not tried again until the config changes");
                }
                Registration::Unanswered(error) => {
                    tracing::warn!(node_name = %self.node, error = %error,
                        "identity did not answer the address registration; tried again");
                }
            }
        }
    }

    /// What to do with a `NOT_TAKEN` the node got.
    pub fn not_taken(&self, msg: &Message) -> Option<NotTakenAction> {
        lock(&self.sent).not_taken(msg, Instant::now())
    }

    /// What to do with an error the node got for an answer.
    pub fn failed(&self, msg: &Message, reason: &str) -> Option<Option<Outbound>> {
        lock(&self.sent).failed(msg, reason, Instant::now())
    }

    /// Sends again a message a busy node refused.
    pub async fn resend(&self, message: Message) {
        let note = TraceNote {
            to: None,
            act: vec!["message".to_string(), "resent".to_string()],
        };
        if let Err(error) = self
            .dispatcher
            .sender_snapshot()
            .send_traced(message, note)
            .await
        {
            tracing::warn!(node_name = %self.node, error = %error, "a message was not sent again");
        }
    }

    /// Closes the window `key`: its message goes to Fluxbee. With the router's link down it waits up
    /// to a minute; then the message is lost, and the log says so (a v1 limit).
    async fn close(&self, key: String, origin: Origin) {
        let Some(window) = lock(&self.windows).remove(&key) else {
            return;
        };
        if self.send(&window, &origin).await.is_err() {
            tracing::error!(node_name = %self.node, parts = window.parts,
                "a window's message is lost");
        }
    }

    /// Sends a window's message to Fluxbee, waiting up to a minute while the router's link is down.
    /// What did not go is logged, and answered as not taken: `not_built`, or `router_down`.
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
        let remembered = SentEntry {
            message: message.clone(),
            reply: window.reply.clone(),
            thread_id: message.meta.thread_id.clone(),
            dst: origin.dst_node.clone(),
            resends: 0,
        };
        let trace_id = message.routing.trace_id.clone();
        match sender.send_traced(message, note).await {
            Ok(()) => {
                lock(&self.sent).remember(trace_id, remembered, Instant::now());
                tracing::info!(node_name = %self.node, parts = window.parts, "a message went to Fluxbee");
                Ok(())
            }
            Err(error) => {
                tracing::error!(node_name = %self.node, error = %error, parts = window.parts,
                    "a message was not sent");
                Err(NotTaken::new("router_down"))
            }
        }
    }
}

#[async_trait]
impl ArrivalSink for InboundHandle {
    fn start_person(&self, origin: &Origin) -> Option<JoinHandle<()>> {
        let Some(person) = origin.person.clone() else {
            *lock(&self.0.person) = None;
            return None;
        };
        *lock(&self.0.person) = Some(PersonView {
            ilk: person.clone(),
            confirmed: false,
            reason: Some("not checked against identity yet".to_string()),
            name: None,
        });
        let inbound = Arc::clone(&self.0);
        Some(tokio::spawn(
            inbound.watch_person(person, origin.address.clone()),
        ))
    }

    fn person_status(&self) -> Option<Value> {
        lock(&self.0.person).as_ref().map(|view| {
            let mut status = json!({"ilk": view.ilk, "confirmed": view.confirmed});
            if let Some(reason) = view.reason.as_deref() {
                status["reason"] = json!(reason);
            }
            status
        })
    }

    fn person_name(&self) -> Option<String> {
        lock(&self.0.person)
            .as_ref()
            .filter(|view| view.confirmed)
            .and_then(|view| view.name.clone())
    }

    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken> {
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
        let seen = seen_key(&arrival);
        let Some(consolidate) = origin.consolidate else {
            return self.take_whole(arrival, origin, seen).await;
        };
        if lock(&inbound.seen).contains(&seen, Instant::now()) {
            tracing::debug!(node_name = %inbound.node, id = %arrival.id, "the source sent a message again: dropped");
            return Ok(());
        }
        let key = window_key(&arrival.from, &arrival.conversation);
        let open = lock(&inbound.windows).contains_key(&key);
        let writer_ilk = if open {
            None
        } else {
            Some(inbound.writer_ilk(&arrival.from, origin).await?)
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
                        &arrival.text,
                        stored,
                        left_out,
                        arrival.reply.clone(),
                        &arrival.data,
                    ) {
                        tracing::debug!(node_name = %inbound.node, id = %arrival.id,
                            "the same text again in the window: dropped");
                    }
                    Some(!exists)
                }
            }
        };
        let Some(opened) = opened else {
            return self.take(arrival, origin).await;
        };
        lock(&inbound.seen).insert(seen, Instant::now());
        if opened {
            let handle = self.clone();
            let origin = origin.clone();
            tokio::spawn(async move {
                tokio::time::sleep(consolidate).await;
                handle.0.close(key, origin).await;
            });
        }
        Ok(())
    }
}

impl InboundHandle {
    /// A whole message (stage 2 §2): it goes alone and at once, as a window of one part. Unlike a
    /// window's arrivals, it is taken only once its message went: one that did not go is not taken,
    /// so the channel brings it again, and its id is forgotten for that. An instance's arrivals are
    /// taken one at a time, so a delivery again waits for the first one's outcome.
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
        let writer_ilk = inbound.writer_ilk(&arrival.from, origin).await?;
        let (stored, left_out) = inbound.store_files(arrival)?;
        let mut window = Window::new(arrival, writer_ilk);
        window.add(
            &arrival.text,
            stored,
            left_out,
            arrival.reply.clone(),
            &arrival.data,
        );
        inbound.send(&window, origin).await
    }
}

/// `ILK_ADD_CHANNEL`'s payload. Its channel's type is `type`, where `ILK_PROVISION` has
/// `channel_type`, and identity refuses a field it does not know (FINDINGS A-448). With no `scope`, a
/// virtual person's channel takes the installation's.
fn add_channel_payload(person: &str, ich_id: &str, channel: &str, address: &str) -> Value {
    json!({
        "ilk_id": person,
        "channel": {"ich_id": ich_id, "type": channel, "address": address},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_added_in_the_shape_identity_reads() {
        assert_eq!(
            add_channel_payload("ilk:laura", "ich:1", "email", "laura@lab.test"),
            json!({"ilk_id": "ilk:laura",
                   "channel": {"ich_id": "ich:1", "type": "email", "address": "laura@lab.test"}})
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
        assert!(window.add("hola", vec![], vec![], None, &none));
        assert!(window.add("quiero cambiar mi turno", vec![], vec![], None, &none));
        assert!(
            !window.add("hola", vec![], vec![], None, &none),
            "the same text again"
        );
        assert!(window.add(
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
        assert!(window.add("hola", vec![], vec![], None, &data("copy")));
        assert!(window.add("otra", vec![], vec![], None, &data("bounce")));
        assert!(!window.add("hola", vec![], vec![], None, &data("copy")));
        assert!(window.add("y otra", vec![], vec![], None, &Map::new()));
        let io = io_context(
            &window,
            "email",
            "laura@acme.example",
            "pair",
            "ana@acme.example",
            "thread:1",
        );
        assert_eq!(io["notice"]["kind"], "bounce", "the last data brought");
        assert_eq!(io["channel"], "email");
        assert_eq!(io["message"]["parts"], 3);

        window
            .data
            .insert("channel".to_string(), json!("someone else's"));
        let io = io_context(&window, "email", "laura@acme.example", "pair", "a", "t");
        assert_eq!(io["channel"], "email", "the skeleton's name stays");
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
            &json!({"io": {"dst_node": "AI.a@motherbee", "consolidate_seconds": 120},
                    "identity": {"timeout_ms": 3000}}),
            Arrives::InPieces,
        );
        assert_eq!(origin.dst_node.as_deref(), Some("AI.a@motherbee"));
        assert_eq!(origin.consolidate, Some(Duration::from_secs(120)));
        assert_eq!(origin.identity_timeout, Duration::from_millis(3000));
        let bare = Origin::of("room-1".to_string(), &json!({}), Arrives::InPieces);
        assert_eq!(bare.dst_node, None);
        assert_eq!(
            bare.consolidate,
            Some(Duration::from_secs(CONSOLIDATE_DEFAULT_S))
        );
        let whole = Origin::of(
            "box@example.com".to_string(),
            &json!({"io": {"dst_node": "AI.a@motherbee"}}),
            Arrives::Whole,
        );
        assert_eq!(whole.consolidate, None);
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

    fn sent(dst: Option<&str>) -> SentEntry {
        SentEntry {
            message: Message {
                routing: Routing {
                    src: "uuid-io".to_string(),
                    src_l2_name: None,
                    dst: Destination::Resolve,
                    ttl: 16,
                    trace_id: "trace-9".to_string(),
                },
                meta: Meta::default(),
                payload: json!({"type": "text", "content": "hola"}),
            },
            reply: Some(Reply {
                kind: "chat".to_string(),
                address: "c-1".to_string(),
                params: Value::Null,
            }),
            thread_id: Some("thread:1".to_string()),
            dst: dst.map(str::to_string),
            resends: 0,
        }
    }

    fn not_taken(from: &str, reason: &str, retryable: bool) -> Message {
        Message {
            routing: Routing {
                src: "uuid-wf".to_string(),
                src_l2_name: Some(from.to_string()),
                dst: Destination::Unicast("uuid-io".to_string()),
                ttl: 16,
                trace_id: "trace-9".to_string(),
            },
            meta: Meta::default(),
            payload: json!({"ok": false, "error": "not_taken", "reason": reason, "retryable": retryable}),
        }
    }

    #[test]
    fn a_busy_node_gets_the_message_twice_more_then_the_writer_a_notice() {
        let now = Instant::now();
        let mut memory = SentMemory::default();
        memory.remember("trace-9".to_string(), sent(Some("AI.sales@motherbee")), now);
        let busy = not_taken("AI.sales@motherbee", "node_busy", true);
        assert!(matches!(
            memory.not_taken(&busy, now),
            Some(NotTakenAction::Resend(_))
        ));
        assert!(matches!(
            memory.not_taken(&busy, now),
            Some(NotTakenAction::Resend(_))
        ));
        let Some(NotTakenAction::Notice(notice)) = memory.not_taken(&busy, now) else {
            panic!("a notice after two resends");
        };
        assert_eq!(notice.reply.address, "c-1");
        assert_eq!(notice.notice.as_ref().unwrap().reason, "node_busy");
        assert!(memory.not_taken(&busy, now).is_none(), "told once");
    }

    #[test]
    fn an_error_for_an_answer_is_told_to_the_writer_once() {
        let now = Instant::now();
        let error = |from: &str| {
            let mut msg = not_taken(from, "", false);
            msg.payload = json!({"type": "error", "code": "invalid_payload", "message": "inner"});
            msg
        };
        let mut memory = SentMemory::default();
        memory.remember("trace-9".to_string(), sent(Some("AI.sales@motherbee")), now);
        assert!(memory
            .failed(&error("AI.other@motherbee"), "failed", now)
            .is_none());
        let Some(Some(notice)) = memory.failed(&error("AI.sales@motherbee"), "failed", now) else {
            panic!("a notice");
        };
        assert_eq!(notice.text, "I couldn't take your message.");
        assert_eq!(notice.reply.address, "c-1");
        assert!(
            memory
                .failed(&error("AI.sales@motherbee"), "failed", now)
                .is_none(),
            "told once"
        );

        // A machine's mail: nothing answers it, so nobody is told.
        let unanswerable = SentEntry {
            reply: None,
            ..sent(Some("AI.sales@motherbee"))
        };
        memory.remember("trace-9".to_string(), unanswerable, now);
        assert_eq!(
            memory.failed(&error("AI.sales@motherbee"), "failed", now),
            Some(None)
        );
    }

    #[test]
    fn a_not_taken_is_heard_only_from_the_node_the_message_went_to() {
        let now = Instant::now();
        let mut memory = SentMemory::default();
        memory.remember("trace-9".to_string(), sent(Some("AI.sales@motherbee")), now);
        assert!(memory
            .not_taken(&not_taken("WF.other@motherbee", "not_expected", false), now)
            .is_none());
        let Some(NotTakenAction::Notice(notice)) =
            memory.not_taken(&not_taken("AI.sales@motherbee", "not_expected", false), now)
        else {
            panic!("a notice");
        };
        assert!(notice.text.starts_with("I wasn't"));

        let mut resolved = SentMemory::default();
        resolved.remember("trace-9".to_string(), sent(None), now);
        assert!(matches!(
            resolved.not_taken(&not_taken("WF.any@motherbee", "unavailable", false), now),
            Some(NotTakenAction::Notice(_))
        ));
        let mut old = SentMemory::default();
        old.remember("trace-9".to_string(), sent(None), now);
        assert!(old
            .not_taken(
                &not_taken("WF.any@motherbee", "unavailable", false),
                now + SENT_FOR
            )
            .is_none());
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
