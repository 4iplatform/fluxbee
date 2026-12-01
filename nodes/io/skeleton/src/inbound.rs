//! What comes in (docs/io/io-skeleton-v1.md §4, rows 6 and 7): a channel's arrivals, consolidated per
//! writer and conversation in a fixed window, made one Fluxbee message with its writer's ILK.
//!
//! The operator, 2026-12-01: people write in pieces (a line, ENTER, a line), and an agent answering
//! each piece loops, so a writer's messages in one conversation wait in a window that opens with the
//! first and closes after `io.consolidate_seconds` (60 to 180 s), then go as one. A message the
//! source sends twice is dropped. What waits in a window is lost if the node restarts (a v1 limit).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fluxbee_sdk::blob::{BlobConfig, BlobRef, BlobToolkit, BLOB_DEFAULT_MAX_BYTES};
use fluxbee_sdk::identity::{MSG_ILK_PROVISION, MSG_ILK_PROVISION_RESPONSE};
use fluxbee_sdk::message_trace::TraceNote;
use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
use fluxbee_sdk::{
    compute_thread_id, resolve_ilk_from_hive_id, stable_ich_id, RouterDispatcher, SystemRpcRequest,
    ThreadIdInput,
};
use serde_json::{json, Value};

use crate::contract::CONSOLIDATE_DEFAULT_S;
use crate::message::{Arrival, Conversation, NotTaken, Reply, Writer};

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
    /// `io.consolidate_seconds`.
    pub consolidate: Duration,
}

impl Origin {
    /// The origin of an instance at `address`, started with `config`.
    pub fn of(address: String, config: &Value) -> Self {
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
            consolidate: Duration::from_secs(consolidate_seconds(config)),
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
    /// Takes an arrival from the instance at `origin`: `Ok` once it waits in its window.
    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken>;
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

    /// Remembers `id` as taken now.
    pub fn insert(&mut self, id: String, now: Instant) {
        self.expire(now);
        if self.at.insert(id.clone(), now).is_none() {
            self.order.push_back((id, now));
        }
        while self.order.len() > SEEN_MAX {
            if let Some((old, _)) = self.order.pop_front() {
                self.at.remove(&old);
            }
        }
    }

    fn expire(&mut self, now: Instant) {
        while let Some((id, at)) = self.order.front() {
            if now.duration_since(*at) < SEEN_FOR {
                break;
            }
            self.at.remove(id);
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
            parts: 0,
        }
    }

    /// Adds an arrival's text, files and reply. An arrival whose text the window already holds, with
    /// no files, is the source's repeat: false, and nothing changes.
    pub fn add(
        &mut self,
        text: &str,
        attachments: Vec<BlobRef>,
        left_out: Vec<String>,
        reply: Option<Reply>,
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

/// The key a window is kept under: its writer and its conversation.
fn window_key(writer: &Writer, conversation: &Conversation) -> String {
    let place = match conversation {
        Conversation::Thread { id, thread } => format!("thread\u{1f}{id}\u{1f}{thread}"),
        Conversation::Channel { id } => format!("channel\u{1f}{id}"),
        Conversation::Pair => "pair".to_string(),
    };
    format!("{}\u{1f}{place}", writer.address.trim())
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
    channel: String,
    dispatcher: Arc<RouterDispatcher>,
    blobs: BlobToolkit,
    windows: Mutex<HashMap<String, Window>>,
    seen: Mutex<Seen>,
    provisioned: Mutex<HashMap<String, (String, Instant)>>,
}

/// A shareable inbound: its windows close on their own tasks.
#[derive(Clone)]
pub(crate) struct InboundHandle(pub Arc<Inbound>);

impl Inbound {
    pub fn new(
        node: String,
        tenant: String,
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
            channel,
            dispatcher,
            blobs: BlobToolkit::new(BlobConfig::default())?,
            windows: Mutex::new(HashMap::new()),
            seen: Mutex::new(Seen::default()),
            provisioned: Mutex::new(HashMap::new()),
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
            return Err(NotTaken::new(&format!("identity_refused: {code}")));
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
        let (kind, conversation_id, thread_input) = match &window.conversation {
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
                window.writer.address.clone(),
                ThreadIdInput::DirectPair {
                    channel_type: channel,
                    entrypoint_id: Some(address),
                    party_a: address,
                    party_b: window.writer.address.trim(),
                },
            ),
        };
        let thread_id = compute_thread_id(thread_input)?;
        let mut io = json!({
            "channel": channel,
            "entrypoint": {"kind": "address", "id": address},
            "sender": {"kind": if window.writer.agent { "agent" } else { "user" }, "id": window.writer.address.trim()},
            "conversation": {"kind": kind, "id": conversation_id, "thread_id": thread_id},
            "message": {"id": window.first_id, "parts": window.parts},
        });
        if let Some(name) = window.writer.name.as_deref() {
            io["sender"]["name"] = json!(name);
        }
        if let Some(at) = window.first_at.as_deref() {
            io["message"]["timestamp"] = json!(at);
        }
        if let Some(reply) = window.reply.as_ref() {
            io["reply_target"] =
                json!({"kind": reply.kind, "address": reply.address, "params": reply.params});
        }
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
                ich: Some(format!("{channel}://{address}")),
                thread_id: Some(thread_id),
                context: Some(json!({"io": io})),
                ..Meta::default()
            },
            payload,
        })
    }

    /// Closes the window `key`: its message goes to Fluxbee. With the router's link down it waits up
    /// to a minute; then the message is lost, and the log says so (a v1 limit).
    async fn close(&self, key: String, origin: Origin) {
        let Some(window) = lock(&self.windows).remove(&key) else {
            return;
        };
        let message = match self.message(&window, &origin) {
            Ok(message) => message,
            Err(error) => {
                tracing::error!(node_name = %self.node, error = %format!("{error:#}"),
                    parts = window.parts, "a window's message was not built: it is lost");
                return;
            }
        };
        let sender = self.dispatcher.sender_snapshot();
        if !sender.is_connected()
            && tokio::time::timeout(ROUTER_WAIT, sender.wait_connected())
                .await
                .is_err()
        {
            tracing::error!(node_name = %self.node, parts = window.parts,
                "the router's link stayed down a minute: a window's message is lost");
            return;
        }
        let mut act = vec!["message".to_string()];
        if window.parts > 1 {
            act.push(format!("{}_parts", window.parts));
        }
        let note = TraceNote { to: None, act };
        match sender.send_traced(message, note).await {
            Ok(()) => {
                tracing::info!(node_name = %self.node, parts = window.parts, "a message went to Fluxbee")
            }
            Err(error) => {
                tracing::error!(node_name = %self.node, error = %error, parts = window.parts,
                "a window's message was not sent: it is lost")
            }
        }
    }
}

#[async_trait]
impl ArrivalSink for InboundHandle {
    async fn take(&self, arrival: Arrival, origin: &Origin) -> Result<(), NotTaken> {
        let inbound = &self.0;
        if !inbound.dispatcher.sender_snapshot().is_connected() {
            return Err(NotTaken::new("router_down"));
        }
        let seen = seen_key(&arrival);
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
                    if !window.add(&arrival.text, stored, left_out, arrival.reply.clone()) {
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
                tokio::time::sleep(origin.consolidate).await;
                handle.0.close(key, origin).await;
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_joins_a_writers_pieces_and_drops_a_repeat() {
        let arrival = Arrival::new(
            Writer::person("+5491100000000"),
            Conversation::channel("chat-1"),
            "m-1",
            "hola",
        );
        let mut window = Window::new(&arrival, "ilk:ana".to_string());
        assert!(window.add("hola", vec![], vec![], None));
        assert!(window.add("quiero cambiar mi turno", vec![], vec![], None));
        assert!(
            !window.add("hola", vec![], vec![], None),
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
            })
        ));
        assert_eq!(window.parts, 3);
        assert_eq!(
            window.text(),
            "hola\nquiero cambiar mi turno\n[The file 'video.mp4' was left out: it is larger than 100 MB.]"
        );
        assert_eq!(window.reply.as_ref().unwrap().address, "chat-1");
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
        );
        assert_eq!(origin.dst_node.as_deref(), Some("AI.a@motherbee"));
        assert_eq!(origin.consolidate, Duration::from_secs(120));
        assert_eq!(origin.identity_timeout, Duration::from_millis(3000));
        let bare = Origin::of("room-1".to_string(), &json!({}));
        assert_eq!(bare.dst_node, None);
        assert_eq!(bare.consolidate, Duration::from_secs(CONSOLIDATE_DEFAULT_S));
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
