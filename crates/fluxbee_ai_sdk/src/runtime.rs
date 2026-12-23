use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use fluxbee_sdk::delivery::{Undelivered, CODE_AI_RUNTIME_BUSY, FIRST_WORD};
use fluxbee_sdk::message_trace::TraceNote;
use fluxbee_sdk::message_writer::{self, Writer};
use fluxbee_sdk::node_client::NodeError;
use fluxbee_sdk::protocol::{
    is_solution_kind, is_system_kind, Destination, Meta, Routing, MSG_NOT_TAKEN,
    NOT_TAKEN_REASON_NODE_BUSY, SYSTEM_KIND,
};
use fluxbee_sdk::stop::{Held, Stop, STOP_LIMIT};
use fluxbee_sdk::{NodeSender, RouterDispatcher, RpcCommandReceiver, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tokio::task::{JoinError, JoinHandle, JoinSet};
use tokio::time::sleep;
use tokio::time::timeout;
use tokio::time::Instant;

use crate::between_eds::{says_between_eds, BetweenEds, BETWEEN_EDS_KEY, CASE_KEY};
use crate::capabilities::{
    address_to_conversation, identity_of_node, result_conversation, screen_capability_result,
    CapabilityConversation, IdentityRead, ResultScreen,
};
use crate::cases::CaseReference;
use crate::errors::AiSdkError;
use crate::errors::Result;
use crate::function_calling::DEFAULT_MAX_TURNS;
use crate::llm::MODEL_CALL_TIMEOUT;
use crate::message::{
    apply_error_reply_msg_suffix, build_reply_message_runtime_src, set_reply_act, take_reply_act,
    Message,
};
use crate::node_trait::AiNode;
use crate::refusal_log::RefusalLog;
use crate::registration::{
    registration_result_message, screen_registration_result, RegistrationResult, RegistrationScreen,
};
use crate::sent_answers::{SentAnswer, SentAnswers};
use crate::speaks_as::{configured_person, own_entry_in_shm, SpeaksAsCheck, SpeaksAsStatus};
use crate::tasks::{is_task_answer, task_fire_of, Task};

/// The code of the error that goes in place of a reply over the frame limit (FINDINGS A-294,
/// `reply_too_large_stand_in`), and the word its trace entry adds.
pub const AI_RUNTIME_REPLY_TOO_LARGE: &str = "ai_runtime_reply_too_large";
const REPLY_TOO_LARGE_ACT: &str = "reply_too_large";

/// The code of the error a turn gets that the runtime's stop cut (FINDINGS A-454).
pub const AI_RUNTIME_STOPPED: &str = "ai_runtime_stopped";

/// How long a message a turn's tool writes waits to go (`Outbox::send_into`): with the router's link
/// down past it, the tool says nothing went rather than hold the turn.
const OUTBOX_WAIT: Duration = Duration::from_secs(30);

/// How old a task's fire may be for SY.timer to take its `NOT_TAKEN`, with room for the way back:
/// SY.timer takes one with no answer within 30 s as delivered.
const FIRE_GIVEN_BACK_WITHIN: Duration = Duration::from_secs(25);

/// The `last_error.code` of a node whose AI runtime turned work away within its last window
/// (FINDINGS A-290, `RuntimeLoadSnapshot::add_to_status`).
pub const AI_RUNTIME_SATURATED: &str = "ai_runtime_saturated";

/// Command channel the AI runtime drains. Binary callers must declare a
/// matching `command_channel` + `post_pending_rule` in the dispatcher
/// profile they hand to the runtime.
pub const AI_RUNTIME_CHANNEL: &str = "incoming";

/// Room for the tools a message's tool loop runs between its model turns: a `publish_html_page`
/// waits up to 2 min on SY.admin.
const TOOL_TIME_ALLOWANCE: Duration = Duration::from_secs(120);

/// How long a message's handler may run by default: a whole tool loop, that is
/// `DEFAULT_MAX_TURNS` model turns plus one for a loop that ended without text (ai.generic asks its
/// model once more, SY.frontdesk.gov makes a plain call), each bounded by `MODEL_CALL_TIMEOUT`, and the
/// tools between them. It is a backstop: a stuck model call fails on its own bound first, as a provider
/// error the node answers.
pub const DEFAULT_HANDLER_TIMEOUT: Duration = Duration::from_secs(
    MODEL_CALL_TIMEOUT.as_secs() * (DEFAULT_MAX_TURNS as u64 + 1) + TOOL_TIME_ALLOWANCE.as_secs(),
);

/// How many tasks the direct lane runs at once by default, beside the workers: the messages that
/// run without the model (`runs_without_model`) and the answers `ai_runtime_busy`. A status or
/// config request takes milliseconds, a frontdesk handoff at most its registration's 8 s.
pub const DEFAULT_DIRECT_CAPACITY: usize = 64;

/// How many of the direct lane's places its `user` messages may take at once by default: the
/// frontdesk's handoffs and the answers `ai_runtime_busy`. The other places stay for the `system`
/// and `admin` messages, so a burst of handoffs never stops a status or config request. It is
/// twice the 4 workers the handoffs ran on before (FINDINGS A-257), so SY.identity gets the
/// registrations of at most twice as many handoffs at once as it did then.
pub const DEFAULT_DIRECT_USER_CAPACITY: usize = 8;

// By default the direct lane keeps places its `user` messages never take.
const _: () = assert!(DEFAULT_DIRECT_USER_CAPACITY < DEFAULT_DIRECT_CAPACITY);

/// How long a message that runs without the model may run by default, in place of the 47 min of an
/// LLM turn (`DEFAULT_HANDLER_TIMEOUT`). No sender of one waits longer for its answer: SY.admin
/// waits 25 s for a node's `CONFIG_RESPONSE`, within the 30 s of its action; SY.cloud 20 s and
/// io.api 10 s for a handoff, which registers within 8 s. So the deadline never cuts a message
/// whose sender still waits for it, and one that reaches it has no sender left waiting.
pub const DEFAULT_DIRECT_HANDLER_TIMEOUT: Duration = Duration::from_secs(30);

/// The channel that hands what the reader takes to the dispatch loop. The loop never waits for a
/// worker (FINDINGS A-257), so it only holds what arrives between two of the loop's turns.
const DISPATCH_CHANNEL_CAPACITY: usize = 64;

/// What an IO node marks a frontdesk handoff with: its `meta.msg` and its payload's `type`
/// (`FRONTDESK_HANDOFF_MSG` and `FRONTDESK_HANDOFF_PAYLOAD_TYPE` of gov-common and io-common).
const FRONTDESK_HANDOFF: &str = "frontdesk_handoff";

/// The notices that run the model of a conscious whose ED identity confirms, with nothing sent
/// (docs/digital-executive-v1-memory.md §7): a mail the ED was only copied on, a machine's mail and
/// a bounce, so the ED notes what matters. Any other kind, `loop_bound` among them, is kept and
/// never run (`kept_notice`).
const NOTICES_THAT_RUN: [&str; 3] = [COPY_NOTICE, "machine", "bounce"];

/// The kind of the notice of a mail the ED was only copied on.
pub(crate) const COPY_NOTICE: &str = "copy";

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub read_timeout: Duration,
    /// How long one LLM turn's handler may run. The handler runs once: when it fails or runs out of
    /// time, the sender gets an error and the message is never run again.
    pub handler_timeout: Duration,
    /// How long the handler of a message that runs without the model (`runs_without_model`) may
    /// run, on the same terms as `handler_timeout`.
    pub direct_handler_timeout: Duration,
    pub write_timeout: Duration,
    /// How many LLM turns may wait for a worker, in the order they came (FINDINGS A-257). A turn
    /// that finds every worker busy and this queue full is answered `ai_runtime_busy` and never
    /// run.
    pub queue_capacity: usize,
    /// The model workers: how many LLM turns, the messages that may need the model, run at once.
    pub worker_pool_size: usize,
    /// How many tasks the direct lane runs at once beside the workers: the messages that run
    /// without the model (`runs_without_model`) and the answers `ai_runtime_busy`. A `system` or
    /// `admin` message may take any place; one that finds them all taken is dropped: nothing runs
    /// or answers it.
    pub direct_capacity: usize,
    /// How many of the `direct_capacity` places the direct lane's `user` messages may take at
    /// once: the frontdesk's handoffs and the answers `ai_runtime_busy`. The rest stay for the
    /// `system` and `admin` messages. A handoff that finds these places taken is dropped like
    /// them, and a busy answer is not sent.
    pub direct_user_capacity: usize,
    /// Retries of the write of a reply, the only step the runtime retries.
    pub write_retry: RetryPolicy,
    /// How often the `ai runtime metrics` line is logged, and how long the runtime's load reads
    /// `saturated` after it last turned work away (`RuntimeLoad`, FINDINGS A-290).
    pub metrics_log_interval: Duration,
    /// The agent's own ILK, stamped as the sender of its replies (docs/router-stream-v1.md §6.2:
    /// cognition reads who says what). None leaves a reply without `src_ilk`, never the human's.
    pub self_ilk_id: Option<String>,
    /// The person this agent speaks as, an `ilk:<uuid>`: a Digital Executive, for its conscious
    /// (docs/digital-executive-v1-stage-2.md §6.1). The node sets it at boot from its config. While
    /// identity confirms it (the agent's own ILK works for that person, as its `conscious`), a
    /// solution reply with no `src_ilk` carries it in place of `self_ilk_id`; otherwise nothing
    /// changes (`crate::speaks_as`). None, or blank, reads nothing and changes nothing.
    pub speaks_as: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RetryPolicy {
    pub max_attempts: usize,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            read_timeout: Duration::from_secs(30),
            handler_timeout: DEFAULT_HANDLER_TIMEOUT,
            direct_handler_timeout: DEFAULT_DIRECT_HANDLER_TIMEOUT,
            write_timeout: Duration::from_secs(10),
            queue_capacity: 128,
            worker_pool_size: 4,
            direct_capacity: DEFAULT_DIRECT_CAPACITY,
            direct_user_capacity: DEFAULT_DIRECT_USER_CAPACITY,
            write_retry: RetryPolicy::default(),
            metrics_log_interval: Duration::from_secs(30),
            self_ilk_id: fluxbee_sdk::read_self_ilk_from_env(),
            speaks_as: None,
        }
    }
}

impl RuntimeConfig {
    /// The bounds the runtime runs on: a worker, a place on the direct lane, and one of its places
    /// for `user` messages, never more of those than the lane has.
    fn check(&self) -> Result<()> {
        let refuse = |reason: &str| Err(AiSdkError::Protocol(reason.to_string()));
        if self.worker_pool_size == 0 {
            return refuse("worker_pool_size must be >= 1");
        }
        if self.direct_capacity == 0 {
            return refuse("direct_capacity must be >= 1");
        }
        if self.direct_user_capacity == 0 || self.direct_user_capacity > self.direct_capacity {
            return refuse("direct_user_capacity must be >= 1 and <= direct_capacity");
        }
        if self.metrics_log_interval.is_zero() {
            return refuse("metrics_log_interval must be > 0");
        }
        Ok(())
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_backoff: Duration::from_millis(200),
            max_backoff: Duration::from_secs(2),
        }
    }
}

pub struct NodeRuntime<N: AiNode> {
    dispatcher: Arc<RouterDispatcher>,
    node: N,
    /// What the runtime counts, which a node reads for its status (`with_load`).
    load: RuntimeLoad,
}

/// The AI runtime's load, read-only, for the node's own status (FINDINGS A-290): its lanes' places
/// and what they turned away. A node makes one, keeps a clone and hands it to its runtime
/// (`NodeRuntime::with_load`); the runtime counts into it while it runs. Since A-257 (0.1.136) a
/// node answers `NODE_STATUS_GET` at once however busy, so its status no longer times out when its
/// workers are taken: `add_to_status` is how a saturated runtime reaches it.
#[derive(Debug, Clone, Default)]
pub struct RuntimeLoad {
    metrics: Arc<RuntimeMetrics>,
}

impl RuntimeLoad {
    pub fn new() -> Self {
        Self::default()
    }

    /// The load now, or None until the runtime this handle was given to runs.
    pub fn snapshot(&self) -> Option<RuntimeLoadSnapshot> {
        self.metrics.load_snapshot(Instant::now())
    }

    /// What the runtime knows now of the person its config says it speaks as
    /// (`RuntimeConfig::speaks_as`): whether identity confirms it, and why not. None while its
    /// config names no person, and until the runtime runs.
    pub fn speaks_as(&self) -> Option<SpeaksAsStatus> {
        self.metrics.speaks_as.status()
    }

    /// The person the agent speaks as now, as identity names it: Some only while identity confirms
    /// the one its config names, the ED whose capabilities `ask_capability` reaches
    /// (`crate::capabilities`).
    pub fn speaks_as_person(&self) -> Option<String> {
        self.metrics.speaks_as.confirmed()
    }

    /// `RuntimeLoadSnapshot::add_to_status` with the load now, and, when the config names a person
    /// the agent speaks as, `SpeaksAsStatus::add_to_status`; nothing until the runtime runs.
    pub fn add_to_status(&self, payload: &mut Value) {
        if let Some(load) = self.snapshot() {
            load.add_to_status(payload);
        }
        if let Some(speaks_as) = self.speaks_as() {
            speaks_as.add_to_status(payload);
        }
    }

    /// Where the node's tools send a message into a conversation, beside a turn's answer
    /// (`Outbox`): through the runtime this handle was given to, once it runs.
    pub fn outbox(&self) -> Outbox {
        Outbox {
            metrics: self.metrics.clone(),
        }
    }
}

/// What a turn's tools write into a conversation, beside the turn's answer
/// (docs/digital-executive-v1-cases.md §3.3): `case_write` and `case_tell`. Each message goes as a
/// turn's answer goes (`send_reply`): to the conversation's IO, for its person, in its thread, with
/// its route, stamped as the ED while identity confirms it, with the node's entry in its trace, and
/// kept to go again for an hour if the IO does not take it (FINDINGS A-454, A-459). Each is a cycle
/// of its own, on a new trace, so word of one names it alone. A node takes one from its
/// `RuntimeLoad` and hands it to its tools.
#[derive(Debug, Clone)]
pub struct Outbox {
    metrics: Arc<RuntimeMetrics>,
}

impl Outbox {
    /// Sends `payload` now into `conversation`, a `user` message on a trace of its own, and gives
    /// that trace's id once the router took it. An error, with nothing sent, while the runtime does
    /// not run, when the router's link stays down past `OUTBOX_WAIT`, and when the router refuses it
    /// (one past the frame limit).
    pub async fn send_into(
        &self,
        conversation: &CapabilityConversation,
        payload: Value,
    ) -> Result<String> {
        self.send_forwarding(conversation, payload, None, &[]).await
    }

    /// `send_into`, with the message it forwards (docs/digital-executive-v1-forwards.md §2): its
    /// `meta.context.io.forward`, which the IO makes its channel's forward of; and the addresses
    /// its IO copies it to (`meta.context.io.cc`, docs/digital-executive-v1-layer-3.md, step 3). An
    /// error, with nothing sent, when the conversation takes no answer and either is given.
    pub async fn send_forwarding(
        &self,
        conversation: &CapabilityConversation,
        payload: Value,
        forward: Option<Value>,
        cc: &[String],
    ) -> Result<String> {
        let send = self.metrics.tool_send.get().ok_or_else(|| {
            AiSdkError::Protocol("the AI runtime does not run: nothing was sent".to_string())
        })?;
        let trace_id = uuid::Uuid::new_v4().to_string();
        let mut message = Message {
            routing: Routing {
                src: String::new(),
                src_l2_name: None,
                dst: Destination::Unicast(conversation.io_node.clone()),
                ttl: 16,
                trace_id: trace_id.clone(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                ..Meta::default()
            },
            payload,
        };
        address_to_conversation(&mut message, conversation);
        if forward.is_some() || !cc.is_empty() {
            if !conversation.takes_answer {
                return Err(AiSdkError::Protocol(
                    "the conversation takes no answer: nothing was sent".to_string(),
                ));
            }
            let mut io = Map::new();
            if let Some(forward) = forward {
                io.insert("forward".to_string(), forward);
            }
            if !cc.is_empty() {
                io.insert("cc".to_string(), json!(cc));
            }
            match message.meta.context.as_mut().and_then(Value::as_object_mut) {
                Some(context) => {
                    context.insert("io".to_string(), Value::Object(io));
                }
                None => message.meta.context = Some(json!({ "io": io })),
            }
        }
        let to = conversation.io_node.clone();
        self.send_now(send, to, message, trace_id).await
    }

    /// Sends `payload` now to the conscious of another ED of the legal entity, as a message between
    /// EDs (docs/digital-executive-v1-layer-3.md, step 3): a `user` message to the node of
    /// `conversation` (an internal one, `crate::between_eds::internal_conversation`), for its ED,
    /// in its thread, with what it is (`between`) and the case it is for (`case`), on a trace of
    /// its own, stamped with the ED as its writer. Its trace's id once the router took it; an error
    /// as `send_into` gives one.
    pub async fn send_between_eds(
        &self,
        conversation: &CapabilityConversation,
        payload: Value,
        between: &BetweenEds,
        case: &CaseReference,
    ) -> Result<String> {
        let send = self.metrics.tool_send.get().ok_or_else(|| {
            AiSdkError::Protocol("the AI runtime does not run: nothing was sent".to_string())
        })?;
        let trace_id = uuid::Uuid::new_v4().to_string();
        let message = Message {
            routing: Routing {
                src: String::new(),
                src_l2_name: None,
                dst: Destination::Unicast(conversation.io_node.clone()),
                ttl: 16,
                trace_id: trace_id.clone(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                thread_id: Some(conversation.thread_id.clone()),
                dst_ilk: conversation.person_ilk.clone(),
                context: Some(json!({
                    BETWEEN_EDS_KEY: between.to_value(),
                    CASE_KEY: case,
                })),
                ..Meta::default()
            },
            payload,
        };
        let to = conversation.io_node.clone();
        self.send_now(send, to, message, trace_id).await
    }

    /// Tells the conscious `ed_node` how a registration it asked for ended
    /// (docs/registration-by-capability-v1.md §6): a `user` message to that node, for its ED, in
    /// the thread of the conversation it asked from, with `result` in its context and `payload` as
    /// its payload, on a trace of its own, kept to go again as any message of the outbox. Its
    /// trace's id once the router took it; an error as `send_into` gives one.
    pub async fn send_registration_result(
        &self,
        ed_node: &str,
        result: &RegistrationResult,
        payload: Value,
    ) -> Result<String> {
        let send = self.metrics.tool_send.get().ok_or_else(|| {
            AiSdkError::Protocol("the AI runtime does not run: nothing was sent".to_string())
        })?;
        let trace_id = uuid::Uuid::new_v4().to_string();
        let message = registration_result_message(ed_node, result, payload, &trace_id);
        self.send_now(send, ed_node.to_string(), message, trace_id)
            .await
    }

    async fn send_now(
        &self,
        send: Arc<dyn ToolSend>,
        to: String,
        message: Message,
        trace_id: String,
    ) -> Result<String> {
        match timeout(OUTBOX_WAIT, send.send(to, message, self.metrics.clone())).await {
            Ok(sent) => sent.map(|()| trace_id),
            Err(_) => Err(AiSdkError::Timeout(format!(
                "the router's link stayed down for {} s: nothing was sent",
                OUTBOX_WAIT.as_secs()
            ))),
        }
    }

    /// A test's outbox: each message, addressed as `send_into` addresses it, goes to `sent` as it
    /// is, with no runtime to stamp it.
    #[cfg(test)]
    pub(crate) fn into_channel(sent: mpsc::UnboundedSender<Message>) -> Self {
        let outbox = RuntimeLoad::new().outbox();
        outbox.metrics.tool_send.set(Arc::new(ChannelSend(sent)));
        outbox
    }
}

/// `ToolSend` for a test: the message goes to its channel.
#[cfg(test)]
struct ChannelSend(mpsc::UnboundedSender<Message>);

#[cfg(test)]
#[async_trait]
impl ToolSend for ChannelSend {
    async fn send(
        &self,
        _to: String,
        message: Message,
        _metrics: Arc<RuntimeMetrics>,
    ) -> Result<()> {
        self.0
            .send(message)
            .map_err(|_| AiSdkError::Protocol("the test's channel is closed".to_string()))
    }
}

/// What the AI runtime's load says of its node (FINDINGS A-290).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeLoadState {
    /// The runtime turned no work away in its last window.
    Serving,
    /// The runtime turned work away in its last window: an LLM turn refused `ai_runtime_busy`
    /// (every model worker busy and the queue for them full), a message dropped from its direct
    /// lane, or a refused turn's busy answer not sent.
    Saturated,
}

/// The AI runtime's load at one moment (`RuntimeLoad::snapshot`), as a node reports it in its
/// status: `extensions.ai_runtime` of its `NODE_STATUS_GET` answer. The counts of what was turned
/// away are the runtime's since it started, as in its `ai runtime metrics` line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeLoadSnapshot {
    pub state: RuntimeLoadState,
    /// How long the runtime stays `saturated` after it last turned work away, in seconds: its
    /// `metrics_log_interval` (30 s by default).
    pub window_s: u64,
    /// How long ago the runtime last turned work away, in milliseconds; None if it never did.
    pub last_turned_away_ms_ago: Option<u64>,
    /// The model workers (`worker_pool_size`), and how many run an LLM turn now.
    pub model_workers: usize,
    pub model_workers_busy: u64,
    /// The LLM turns waiting for a worker now, of at most `queue_capacity`.
    pub turns_waiting: u64,
    pub queue_capacity: usize,
    /// The direct lane's places (`direct_capacity`), and how many run now.
    pub direct_capacity: usize,
    pub direct_running: u64,
    pub turns_refused: u64,
    pub direct_dropped: u64,
    pub busy_answers_dropped: u64,
    /// Replies over the frame limit, each of which failed its message alone (FINDINGS A-294).
    pub replies_too_large: u64,
}

impl RuntimeLoadSnapshot {
    /// Puts the load in `payload`, a `NODE_STATUS_GET` answer (the managed answer of fluxbee-sdk's
    /// `build_node_status_response_payload`): as `extensions.ai_runtime`, beside any other
    /// extension; and while it is `saturated`, a `HEALTHY` node reads `DEGRADED`, with
    /// `last_error` `{code: "ai_runtime_saturated", message}`, as io.web reports its port. A node
    /// already `DEGRADED` by its config keeps its config's `last_error`. The orchestrator's
    /// `get_node_status` passes `health_state`, `last_error` and `extensions` on.
    pub fn add_to_status(&self, payload: &mut Value) {
        let Some(fields) = payload.as_object_mut() else {
            return;
        };
        if self.state == RuntimeLoadState::Saturated
            && fields.get("health_state").and_then(Value::as_str) == Some("HEALTHY")
        {
            fields.insert("health_state".to_string(), json!("DEGRADED"));
            fields.insert(
                "last_error".to_string(),
                json!({"code": AI_RUNTIME_SATURATED, "message": self.saturation_message()}),
            );
        }
        let extensions = fields
            .entry("extensions".to_string())
            .or_insert_with(|| json!({}));
        if !extensions.is_object() {
            *extensions = json!({});
        }
        extensions["ai_runtime"] = serde_json::to_value(self).unwrap_or_default();
    }

    /// What `last_error.message` says of a saturated runtime.
    fn saturation_message(&self) -> String {
        let ago_s = self.last_turned_away_ms_ago.unwrap_or_default() as f64 / 1000.0;
        format!(
            "The AI runtime turned work away {ago_s:.1} s ago: an LLM turn refused \
             ai_runtime_busy (its {} model workers busy and its queue of {} full), a message \
             dropped from its direct lane ({} places), or a busy answer not sent. It reports \
             DEGRADED until {} s pass without one. Now {} workers are busy and {} turns wait. \
             Since it started: {} turns refused, {} messages dropped, {} busy answers not sent.",
            self.model_workers,
            self.queue_capacity,
            self.direct_capacity,
            self.window_s,
            self.model_workers_busy,
            self.turns_waiting,
            self.turns_refused,
            self.direct_dropped,
            self.busy_answers_dropped
        )
    }
}

/// The bounds a runtime runs on, which its load is read against.
#[derive(Debug, Clone, Copy)]
struct LoadBounds {
    model_workers: usize,
    queue_capacity: usize,
    direct_capacity: usize,
    window: Duration,
}

impl LoadBounds {
    fn of(config: &RuntimeConfig) -> Self {
        Self {
            model_workers: config.worker_pool_size,
            queue_capacity: config.queue_capacity,
            direct_capacity: config.direct_capacity,
            window: config.metrics_log_interval,
        }
    }
}

#[derive(Debug, Default)]
struct RuntimeMetrics {
    read_messages: AtomicU64,
    idle_read_timeouts: AtomicU64,
    reconnect_events: AtomicU64,
    reconnect_wait_cycles: AtomicU64,
    enqueued_messages: AtomicU64,
    processed_messages: AtomicU64,
    responses_sent: AtomicU64,
    handler_failures: AtomicU64,
    handler_timeouts: AtomicU64,
    recoverable_exhausted: AtomicU64,
    fatal_errors: AtomicU64,
    retry_attempts: AtomicU64,
    /// Tap copies the runtime took to no handler (`ignored_tap_copy`, FINDINGS A-248). Each one is
    /// a debug line, and the nodes log at info: this count, in the periodic metrics line, is where
    /// the journal shows them.
    tap_copies_ignored: AtomicU64,
    /// LLM turns that waited for a worker (FINDINGS A-257).
    turns_queued: AtomicU64,
    /// LLM turns waiting for a worker now.
    turns_waiting: AtomicU64,
    /// LLM turns running now, one on each busy worker (FINDINGS A-290).
    turns_running: AtomicU64,
    /// Tasks the direct lane runs now: messages that run without the model and busy answers.
    direct_running: AtomicU64,
    /// LLM turns refused and never run: every worker busy and the queue full. Each is answered
    /// `ai_runtime_busy`, unless its answer counts in `busy_answers_dropped`.
    turns_refused: AtomicU64,
    /// Messages nothing ran or answered: every place of the direct lane they may take was taken.
    direct_dropped: AtomicU64,
    /// Refused turns whose answer `ai_runtime_busy` was not sent: every place of the direct lane
    /// for its `user` messages was taken.
    busy_answers_dropped: AtomicU64,
    /// Replies over the frame limit (FINDINGS A-294): each failed its message alone.
    replies_too_large: AtomicU64,
    /// When the journal names what the lanes turned away (`RefusalLogs`).
    refusal_logs: Mutex<RefusalLogs>,
    /// The bounds the runtime runs on, set as it starts: its load is read against them
    /// (`load_snapshot`).
    bounds: Mutex<Option<LoadBounds>>,
    /// The person the runtime speaks as, while identity confirms it, which each reply reads
    /// (`send_reply`), and its status (`crate::speaks_as`). Empty while the config names none.
    speaks_as: SpeaksAsCheck,
    /// The answers sent lately, kept for word that one did not reach its node (FINDINGS A-454).
    sent: SentAnswers,
    /// Where a turn's tools send (`Outbox`), set as the runtime starts.
    tool_send: ToolSendSlot,
    /// The runtime's stop, and what it has in hand (`NodeRuntime::run_until`).
    stop: Stop,
}

/// What the lanes turn away, by kind (FINDINGS A-257), and the replies too large to send
/// (FINDINGS A-294).
#[derive(Debug, Clone, Copy)]
enum Refusal {
    /// An LLM turn refused (`turns_refused`).
    Turn,
    /// A message of the direct lane dropped (`direct_dropped`).
    Dropped,
    /// A refused turn's answer `ai_runtime_busy` not sent (`busy_answers_dropped`).
    BusyAnswer,
    /// A reply over the frame limit, not sent (`replies_too_large`). It turns no work away: the
    /// message ran.
    ReplyTooLarge,
}

impl Refusal {
    /// Whether the runtime turned work away, which makes its load `saturated` (FINDINGS A-290).
    fn turns_work_away(self) -> bool {
        !matches!(self, Refusal::ReplyTooLarge)
    }
}

/// One `RefusalLog` for each kind of refusal: the dispatch loop names a refusal as it turns it
/// away, when its line is due, and the metrics loop names the end of a burst, which no later
/// refusal would name. It also keeps when the lanes last turned work away (FINDINGS A-290).
#[derive(Debug, Default)]
struct RefusalLogs {
    turns: RefusalLog,
    dropped: RefusalLog,
    busy_answers: RefusalLog,
    replies_too_large: RefusalLog,
    last_turned_away: Option<Instant>,
}

impl RefusalLogs {
    fn of(&mut self, kind: Refusal) -> &mut RefusalLog {
        match kind {
            Refusal::Turn => &mut self.turns,
            Refusal::Dropped => &mut self.dropped,
            Refusal::BusyAnswer => &mut self.busy_answers,
            Refusal::ReplyTooLarge => &mut self.replies_too_large,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct RuntimeMetricsSnapshot {
    read_messages: u64,
    idle_read_timeouts: u64,
    reconnect_events: u64,
    reconnect_wait_cycles: u64,
    enqueued_messages: u64,
    processed_messages: u64,
    responses_sent: u64,
    handler_failures: u64,
    handler_timeouts: u64,
    recoverable_exhausted: u64,
    fatal_errors: u64,
    retry_attempts: u64,
    tap_copies_ignored: u64,
    turns_queued: u64,
    turns_waiting: u64,
    turns_running: u64,
    direct_running: u64,
    turns_refused: u64,
    direct_dropped: u64,
    busy_answers_dropped: u64,
    replies_too_large: u64,
}

impl RuntimeMetrics {
    /// Counts one refusal of `kind` in its log: when its line is due, how many to name in it. One
    /// that turns work away is the lanes' last (FINDINGS A-290).
    fn note_refusal(&self, kind: Refusal) -> Option<u64> {
        let now = Instant::now();
        let mut logs = self
            .refusal_logs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if kind.turns_work_away() {
            logs.last_turned_away = Some(now);
        }
        logs.of(kind).note(now)
    }

    /// The load at `now` (FINDINGS A-290): None until the runtime runs.
    fn load_snapshot(&self, now: Instant) -> Option<RuntimeLoadSnapshot> {
        let bounds = (*self.bounds.lock().unwrap_or_else(PoisonError::into_inner))?;
        let last_turned_away = self
            .refusal_logs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_turned_away;
        let ago = last_turned_away.map(|at| now.saturating_duration_since(at));
        let state = if ago.is_some_and(|ago| ago < bounds.window) {
            RuntimeLoadState::Saturated
        } else {
            RuntimeLoadState::Serving
        };
        let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        Some(RuntimeLoadSnapshot {
            state,
            window_s: bounds.window.as_secs(),
            last_turned_away_ms_ago: ago.map(|ago| ago.as_millis() as u64),
            model_workers: bounds.model_workers,
            model_workers_busy: count(&self.turns_running),
            turns_waiting: count(&self.turns_waiting),
            queue_capacity: bounds.queue_capacity,
            direct_capacity: bounds.direct_capacity,
            direct_running: count(&self.direct_running),
            turns_refused: count(&self.turns_refused),
            direct_dropped: count(&self.direct_dropped),
            busy_answers_dropped: count(&self.busy_answers_dropped),
            replies_too_large: count(&self.replies_too_large),
        })
    }

    /// Names, for each kind, what the lanes turned away after its last line, once that line is
    /// due: the end of a burst.
    fn log_refusals_since_last_line(&self) {
        let now = Instant::now();
        let flushed = {
            let mut logs = self
                .refusal_logs
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            [
                Refusal::Turn,
                Refusal::Dropped,
                Refusal::BusyAnswer,
                Refusal::ReplyTooLarge,
            ]
            .map(|kind| (kind, logs.of(kind).flush(now)))
        };
        for (kind, count) in flushed {
            let Some(count) = count else {
                continue;
            };
            match kind {
                Refusal::Turn => tracing::warn!(
                    refused = count,
                    turns_refused = self.turns_refused.load(Ordering::Relaxed),
                    "ai runtime refused more LLM turns since its last line, without running them: \
                     every model worker was busy and the queue for them full"
                ),
                Refusal::Dropped => tracing::warn!(
                    dropped = count,
                    direct_dropped = self.direct_dropped.load(Ordering::Relaxed),
                    "ai runtime dropped more messages since its last line, neither run nor \
                     answered: every place of the direct lane they may take was taken"
                ),
                Refusal::BusyAnswer => tracing::warn!(
                    dropped = count,
                    busy_answers_dropped = self.busy_answers_dropped.load(Ordering::Relaxed),
                    "ai runtime sent no ai_runtime_busy answer to more refused LLM turns since its \
                     last line: every place of the direct lane for user messages was taken"
                ),
                Refusal::ReplyTooLarge => tracing::warn!(
                    replies = count,
                    replies_too_large = self.replies_too_large.load(Ordering::Relaxed),
                    "ai runtime could not send more replies since its last line, each larger than \
                     a message may carry; each failed its message alone"
                ),
            }
        }
    }

    fn snapshot(&self) -> RuntimeMetricsSnapshot {
        RuntimeMetricsSnapshot {
            read_messages: self.read_messages.load(Ordering::Relaxed),
            idle_read_timeouts: self.idle_read_timeouts.load(Ordering::Relaxed),
            reconnect_events: self.reconnect_events.load(Ordering::Relaxed),
            reconnect_wait_cycles: self.reconnect_wait_cycles.load(Ordering::Relaxed),
            enqueued_messages: self.enqueued_messages.load(Ordering::Relaxed),
            processed_messages: self.processed_messages.load(Ordering::Relaxed),
            responses_sent: self.responses_sent.load(Ordering::Relaxed),
            handler_failures: self.handler_failures.load(Ordering::Relaxed),
            handler_timeouts: self.handler_timeouts.load(Ordering::Relaxed),
            recoverable_exhausted: self.recoverable_exhausted.load(Ordering::Relaxed),
            fatal_errors: self.fatal_errors.load(Ordering::Relaxed),
            retry_attempts: self.retry_attempts.load(Ordering::Relaxed),
            tap_copies_ignored: self.tap_copies_ignored.load(Ordering::Relaxed),
            turns_queued: self.turns_queued.load(Ordering::Relaxed),
            turns_waiting: self.turns_waiting.load(Ordering::Relaxed),
            turns_running: self.turns_running.load(Ordering::Relaxed),
            direct_running: self.direct_running.load(Ordering::Relaxed),
            turns_refused: self.turns_refused.load(Ordering::Relaxed),
            direct_dropped: self.direct_dropped.load(Ordering::Relaxed),
            busy_answers_dropped: self.busy_answers_dropped.load(Ordering::Relaxed),
            replies_too_large: self.replies_too_large.load(Ordering::Relaxed),
        }
    }
}

impl<N: AiNode + 'static> NodeRuntime<N> {
    pub fn new(dispatcher: Arc<RouterDispatcher>, node: N) -> Self {
        Self {
            dispatcher,
            node,
            load: RuntimeLoad::default(),
        }
    }

    /// Counts the runtime's load into `load`, a handle the node keeps for its status (FINDINGS
    /// A-290): `RuntimeLoad::add_to_status` in its `NODE_STATUS_GET` answer.
    pub fn with_load(mut self, load: RuntimeLoad) -> Self {
        self.load = load;
        self
    }

    pub async fn run_forever(self) -> Result<()> {
        self.run_with_config(RuntimeConfig::default()).await
    }

    pub async fn run_with_config(self, config: RuntimeConfig) -> Result<()> {
        self.run_until(config, std::future::pending()).await
    }

    /// Runs the node until its stop is asked for, when `asked` ends (`fluxbee_sdk::stop::asked`,
    /// FINDINGS A-454). It takes no new turn, and what it has in hand ends first, 20 s at most
    /// (`STOP_LIMIT`):
    ///
    /// - **The turns that run end and are answered,** and those that wait take the workers that free
    ///   up. Control traffic and the frontdesk's handoffs are served as ever.
    /// - **A new turn is given back** to be sent again: `ai_runtime_busy` to its sender, a notice's
    ///   too; `NOT_TAKEN` to SY.timer for a task's fire, and to its door for a capability's result.
    /// - **Past the 20 s** the turns that wait are given back the same way. One that runs is cut: its
    ///   sender gets `ai_runtime_stopped`, not `retryable`, since it may have acted. An answer that
    ///   waits to go again is lost, with an ERROR.
    ///
    /// Then it says goodbye to the router, and returns once the router has read all it sent.
    pub async fn run_until(
        self,
        config: RuntimeConfig,
        asked: impl Future<Output = ()>,
    ) -> Result<()> {
        config.check()?;

        tracing::info!(
            worker_pool_size = config.worker_pool_size,
            queue_capacity = config.queue_capacity,
            direct_capacity = config.direct_capacity,
            direct_user_capacity = config.direct_user_capacity,
            read_timeout_ms = config.read_timeout.as_millis() as u64,
            handler_timeout_ms = config.handler_timeout.as_millis() as u64,
            direct_handler_timeout_ms = config.direct_handler_timeout.as_millis() as u64,
            write_timeout_ms = config.write_timeout.as_millis() as u64,
            write_retry_max_attempts = config.write_retry.max_attempts,
            write_retry_initial_backoff_ms = config.write_retry.initial_backoff.as_millis() as u64,
            write_retry_max_backoff_ms = config.write_retry.max_backoff.as_millis() as u64,
            metrics_log_interval_s = config.metrics_log_interval.as_secs(),
            "ai runtime started"
        );

        let reader = self
            .dispatcher
            .take_command_receiver(AI_RUNTIME_CHANNEL)
            .await
            .map_err(map_rpc_err)?;
        let writer = self.dispatcher.sender_snapshot();
        let (tx, mut rx) = mpsc::channel(DISPATCH_CHANNEL_CAPACITY);
        let metrics = self.load.metrics.clone();

        let read_timeout = config.read_timeout;
        let dispatcher_for_reader = self.dispatcher.clone();
        let mut reader_task = tokio::spawn(reader_loop(
            reader,
            dispatcher_for_reader,
            tx,
            read_timeout,
            metrics.clone(),
        ));
        let metrics_task = tokio::spawn(metrics_loop(metrics.clone(), config.metrics_log_interval));
        let speaks_as_task = start_speaks_as_check(&config, writer.full_name(), metrics.clone());
        let mut lanes = Lanes::new(Arc::new(self.node), writer, config, metrics.clone());

        let ended = match dispatch(&mut lanes, &mut rx, &mut reader_task, asked).await {
            Ok(Ended::ReaderEnded) => lanes.finish().await,
            Ok(Ended::Stopped { left }) => {
                if left > 0 {
                    tracing::warn!(
                        left,
                        limit_s = STOP_LIMIT.as_secs(),
                        "ai runtime stopped with work in hand: the turns that waited were given \
                         back, and those that ran were cut"
                    );
                }
                if let Err(err) = self.dispatcher.sender_snapshot().close().await {
                    tracing::warn!(error = %err, "the router did not end the connection");
                }
                reader_task.abort();
                Ok(())
            }
            Err(err) => Err(err),
        };
        metrics_task.abort();
        if let Some(task) = speaks_as_task {
            task.abort();
        }
        if let Err(err) = ended {
            metrics.fatal_errors.fetch_add(1, Ordering::Relaxed);
            return Err(err);
        }

        let final_metrics = metrics.snapshot();
        tracing::info!(
            read_messages = final_metrics.read_messages,
            idle_read_timeouts = final_metrics.idle_read_timeouts,
            reconnect_events = final_metrics.reconnect_events,
            reconnect_wait_cycles = final_metrics.reconnect_wait_cycles,
            enqueued_messages = final_metrics.enqueued_messages,
            processed_messages = final_metrics.processed_messages,
            responses_sent = final_metrics.responses_sent,
            handler_failures = final_metrics.handler_failures,
            handler_timeouts = final_metrics.handler_timeouts,
            recoverable_exhausted = final_metrics.recoverable_exhausted,
            fatal_errors = final_metrics.fatal_errors,
            retry_attempts = final_metrics.retry_attempts,
            tap_copies_ignored = final_metrics.tap_copies_ignored,
            turns_queued = final_metrics.turns_queued,
            turns_waiting = final_metrics.turns_waiting,
            turns_running = final_metrics.turns_running,
            direct_running = final_metrics.direct_running,
            turns_refused = final_metrics.turns_refused,
            direct_dropped = final_metrics.direct_dropped,
            busy_answers_dropped = final_metrics.busy_answers_dropped,
            replies_too_large = final_metrics.replies_too_large,
            "ai runtime stopped"
        );

        Ok(())
    }
}

/// Whether the runtime runs `msg` as soon as it reads it, beside the model workers, rather than as
/// an LLM turn that waits for one (FINDINGS A-257). It is a message the AI nodes on this runtime
/// (ai.generic, SY.frontdesk.gov) answer without their model, the handoff the frontdesk alone:
///
/// - **Control traffic** (`is_control_traffic`): any `system` or `admin` message, in any case.
///   Both nodes take it to their control plane, never to the model (`is_control_plane` in each):
///   the verbs it runs (`NODE_STATUS_GET`, `NODE_HELP`, `CONFIG_GET`, `CONFIG_SET`, `PING`,
///   `STATUS`) or refuses, `VAULT_SECRET_CHANGED`, and the notices and replies it leaves unanswered
///   (`is_infrastructure_message`).
/// - **The frontdesk's handoff** (`is_frontdesk_handoff`): a `user` message an IO node sends marked
///   as one, whose payload parses as one. SY.frontdesk.gov runs it in code
///   (`handle_frontdesk_handoff`: an `ILK_REGISTER` to SY.identity, every attempt within 8 s) while
///   the sender waits for the answer, 10 s for io.api and 20 s for SY.cloud.
///   - A known limit: the rule is the runtime's, the same for every node on it. ai.generic, which
///     has no handoff path, runs its model for a handoff with a thread, on the direct lane, at
///     most `direct_user_capacity` at once and each cut at `direct_handler_timeout`. No IO node
///     sends an agent one unless it is set to (io.api's `frontdesk_target` may name any node).
///     FINDINGS A-257 plans an `AiNode` method by which each node says what it answers without its
///     model, ai.generic only its control traffic.
///
/// Anything else may need the model and waits for a worker: a conversation's turn, a WF's message,
/// and the few `user` messages a node answers in code that the runtime cannot tell apart (the
/// frontdesk's case of the root tenant, a turn to an agent that is not configured, a handoff the
/// frontdesk refuses because no IO node sent it).
///
/// One `system` message is the exception, which this function does not see, since it depends on
/// the node: a task's fire to a node whose config names the person it speaks as, an LLM turn
/// (`task_fire_taken`, docs/digital-executive-v1-tasks.md §3.4).
pub fn runs_without_model(msg: &Message) -> bool {
    is_control_traffic(msg) || is_frontdesk_handoff(msg)
}

/// A `system` or `admin` message, in any case: the AI nodes take it to their control plane.
fn is_control_traffic(msg: &Message) -> bool {
    let kind = msg.meta.msg_type.as_str();
    is_system_kind(kind) || kind.eq_ignore_ascii_case("admin")
}

/// A handoff SY.frontdesk.gov runs in code: a `user` message from an IO node or Fluxbee Cloud's door
/// (SY.cloud), which alone hand a person over (`frontdesk_handoff_sender_allowed` of gov-common), marked as one (`meta.msg` and the
/// payload's `type` both `frontdesk_handoff`), whose payload has the handoff's shape
/// (`parse_frontdesk_handoff` of gov-common). A marked message whose payload does not parse is a
/// conversation's turn there, which calls the model once the frontdesk is configured, so it is an
/// LLM turn here too: a sender relays a payload someone else wrote (SY.cloud, Cloud's
/// `register_human`), and a field of the wrong type must not run the model on the direct lane.
fn is_frontdesk_handoff(msg: &Message) -> bool {
    msg.meta.msg_type.eq_ignore_ascii_case("user")
        && msg.meta.msg.as_deref() == Some(FRONTDESK_HANDOFF)
        && msg.payload.get("type").and_then(Value::as_str) == Some(FRONTDESK_HANDOFF)
        && msg
            .routing
            .src_l2_name
            .as_deref()
            .map(str::trim)
            .is_some_and(|sender| {
                sender.starts_with("IO.") || fluxbee_sdk::cloud::is_cloud_door_node(sender)
            })
        && FrontdeskHandoffShape::deserialize(&msg.payload).is_ok()
}

/// A frontdesk handoff's payload as SY.frontdesk.gov parses it: gov-common's
/// `FrontdeskHandoffPayload`, field for field, with the same types and defaults. The runtime reads
/// none of it, only whether it parses; tests/frontdesk_handoff_contract.rs holds it to gov-common's.
#[derive(Deserialize)]
#[allow(dead_code)]
struct FrontdeskHandoffShape {
    #[serde(rename = "type")]
    payload_type: String,
    schema_version: u32,
    operation: String,
    #[serde(default)]
    subject: FrontdeskHandoffSubjectShape,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    context: Option<Value>,
}

/// gov-common's `FrontdeskHandoffSubject`, for `FrontdeskHandoffShape`.
#[derive(Default, Deserialize)]
#[allow(dead_code)]
struct FrontdeskHandoffSubjectShape {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    phone: Option<String>,
    #[serde(default)]
    company_name: Option<String>,
    #[serde(default)]
    attributes: Option<Map<String, Value>>,
}

/// Where a turn's tools send (`Outbox`), set as the runtime starts (`Lanes::new`).
#[derive(Default)]
struct ToolSendSlot(std::sync::OnceLock<Arc<dyn ToolSend>>);

impl ToolSendSlot {
    fn get(&self) -> Option<Arc<dyn ToolSend>> {
        self.0.get().cloned()
    }

    /// Set once: a second runtime on the same handle keeps the first one's.
    fn set(&self, send: Arc<dyn ToolSend>) {
        let _ = self.0.set(send);
    }
}

impl std::fmt::Debug for ToolSendSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = if self.0.get().is_some() {
            "set"
        } else {
            "unset"
        };
        write!(f, "ToolSendSlot({state})")
    }
}

/// How a message a turn's tool writes goes: as an answer goes (`send_reply`), but with no stand-in
/// for one too large, since no one asked for it: the tool says it did not go.
#[async_trait]
trait ToolSend: Send + Sync {
    async fn send(&self, to: String, message: Message, metrics: Arc<RuntimeMetrics>) -> Result<()>;
}

/// `ToolSend` over the runtime's writer and config.
struct WriterSend<W: ReplyWriter> {
    writer: W,
    config: RuntimeConfig,
}

#[async_trait]
impl<W: ReplyWriter> ToolSend for WriterSend<W> {
    async fn send(
        &self,
        to: String,
        mut message: Message,
        metrics: Arc<RuntimeMetrics>,
    ) -> Result<()> {
        stamp_reply(
            &mut message,
            self.writer.uuid(),
            &self.writer.full_name(),
            self.config.self_ilk_id.as_deref(),
            metrics.speaks_as.confirmed().as_deref(),
        );
        let note = reply_trace_note(Some(to.as_str()), &mut message);
        write_reply(&self.writer, &message, &note, &self.config, &metrics).await
    }
}

/// Where the runtime sends the answers: the node's connection to its router, or a test's.
#[async_trait]
trait ReplyWriter: Clone + Send + Sync + 'static {
    fn uuid(&self) -> &str;
    fn full_name(&self) -> Arc<str>;
    fn is_connected(&self) -> bool;
    async fn wait_connected(&self);
    async fn send_traced(
        &self,
        msg: Message,
        note: TraceNote,
    ) -> std::result::Result<(), NodeError>;
}

#[async_trait]
impl ReplyWriter for NodeSender {
    fn uuid(&self) -> &str {
        NodeSender::uuid(self)
    }

    fn full_name(&self) -> Arc<str> {
        NodeSender::full_name(self)
    }

    fn is_connected(&self) -> bool {
        NodeSender::is_connected(self)
    }

    async fn wait_connected(&self) {
        NodeSender::wait_connected(self).await;
    }

    async fn send_traced(
        &self,
        msg: Message,
        note: TraceNote,
    ) -> std::result::Result<(), NodeError> {
        NodeSender::send_traced(self, msg, note).await
    }
}

/// How a task of a lane ended.
type TaskEnd = std::result::Result<Result<()>, JoinError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    /// The model workers, which run the LLM turns.
    Worker,
    /// What runs without the model, as it is read, and the answers `ai_runtime_busy`.
    Direct,
}

impl Lane {
    fn name(self) -> &'static str {
        match self {
            Lane::Worker => "model worker",
            Lane::Direct => "direct lane",
        }
    }
}

/// Which places of the direct lane a task may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DirectPlace {
    /// A `system` or `admin` message: any free place.
    Control,
    /// A `user` message, a frontdesk handoff or an answer `ai_runtime_busy`: one of the
    /// `direct_user_capacity` places.
    User,
}

/// How the dispatch loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// Nothing more comes: the node's connection is gone.
    ReaderEnded,
    /// The runtime stopped, as it was asked, with `left` things still in hand past its time.
    Stopped { left: usize },
}

/// Runs `work` with `held` in hand: the runtime's stop waits for it.
async fn holding<T>(held: Held, work: impl Future<Output = T>) -> T {
    let ended = work.await;
    drop(held);
    ended
}

/// Takes each message the reader hands on into `lanes` as it comes, while their tasks run, and
/// settles each task as it ends, until the reader stops, or the runtime does, once its stop is
/// `asked` for (`NodeRuntime::run_until`). It never waits for a worker: a status request or a handoff
/// that arrives while every worker runs an LLM turn starts at once.
async fn dispatch<N: AiNode + 'static, W: ReplyWriter>(
    lanes: &mut Lanes<N, W>,
    rx: &mut mpsc::Receiver<Message>,
    reader_task: &mut JoinHandle<Result<()>>,
    asked: impl Future<Output = ()>,
) -> Result<Ended> {
    let stop = lanes.metrics.stop.clone();
    let mut begun = pin!(stop.begun());
    let mut over = pin!(stop.over());
    let mut stopped = pin!(async {
        asked.await;
        stop.run(STOP_LIMIT).await
    });
    let (mut stopping, mut past) = (false, false);
    loop {
        tokio::select! {
            () = &mut begun, if !stopping => {
                stopping = true;
                lanes.begin_stop();
            }
            () = &mut over, if !past => {
                past = true;
                lanes.give_back_waiting();
            }
            left = &mut stopped, if rx.is_empty() => return Ok(Ended::Stopped { left }),
            read_result = &mut *reader_task => {
                return match read_result {
                    Ok(Ok(())) => Ok(Ended::ReaderEnded),
                    Ok(Err(err)) => Err(err),
                    Err(err) => Err(AiSdkError::Protocol(format!("reader task join error: {err}"))),
                };
            }
            ended = lanes.join_next(), if lanes.is_running() => {
                if let Some(ended) = ended {
                    lanes.settle(ended)?;
                }
            }
            maybe_msg = rx.recv() => {
                let Some(msg) = maybe_msg else {
                    return Ok(Ended::ReaderEnded);
                };
                lanes.take(msg)?;
            }
        }
    }
}

/// The runtime's two lanes (FINDINGS A-257).
///
/// - **Direct:** a message that runs without the model (`runs_without_model`) starts as it is
///   read, under `direct_handler_timeout`, up to `direct_capacity` at once. A `system` or `admin`
///   message may take any of those places; the lane's `user` messages, a frontdesk handoff and an
///   answer `ai_runtime_busy`, at most `direct_user_capacity` of them, so they never take the
///   places a status or config request needs. A message that finds every place it may take taken
///   is dropped: no handler runs and nothing answers it, as for a handler that fails on a `system`
///   request; a busy answer that finds them taken is not sent.
/// - **Workers:** every other message is an LLM turn. It takes a free worker, of
///   `worker_pool_size`, or waits for one in the order turns came, up to `queue_capacity`; the next
///   one is refused and never run, and answered `ai_runtime_busy` (retryable: it never ran) from
///   the direct lane.
///
/// So turns start in the order they came, at most `worker_pool_size` at once, as before; nothing
/// waits without a bound; and a node with a free worker runs each message as it comes, as before.
///
/// Beside them, the answers that did not reach their node wait to go again (`hear`).
struct Lanes<N, W> {
    node: Arc<N>,
    writer: W,
    config: RuntimeConfig,
    metrics: Arc<RuntimeMetrics>,
    /// The LLM turns that run, one per worker.
    workers: JoinSet<Result<()>>,
    /// The LLM turns that wait for a worker, in the order they came.
    waiting: VecDeque<WaitingTurn>,
    /// The direct lane's `system` and `admin` messages.
    direct_control: JoinSet<Result<()>>,
    /// The direct lane's `user` messages: the frontdesk's handoffs and the answers
    /// `ai_runtime_busy`.
    direct_user: JoinSet<Result<()>>,
    /// The answers that did not reach their node, each waiting to go again.
    resends: JoinSet<()>,
    /// The identity of the node's hive, which a capability's result is checked against
    /// (`screen_capability_result`): its SHM.
    identity: IdentityRead,
}

/// An LLM turn that waits for a worker.
struct WaitingTurn {
    msg: Message,
    since: Instant,
    held: Held,
}

impl<N: AiNode + 'static, W: ReplyWriter> Lanes<N, W> {
    fn new(node: Arc<N>, writer: W, config: RuntimeConfig, metrics: Arc<RuntimeMetrics>) -> Self {
        *metrics
            .bounds
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(LoadBounds::of(&config));
        let identity = identity_of_node(&writer.full_name());
        metrics.tool_send.set(Arc::new(WriterSend {
            writer: writer.clone(),
            config: config.clone(),
        }));
        Self {
            node,
            writer,
            config,
            metrics,
            workers: JoinSet::new(),
            waiting: VecDeque::new(),
            direct_control: JoinSet::new(),
            direct_user: JoinSet::new(),
            resends: JoinSet::new(),
            identity,
        }
    }

    fn is_running(&self) -> bool {
        !self.workers.is_empty() || !self.direct_control.is_empty() || !self.direct_user.is_empty()
    }

    /// Places a message the reader handed on: a tap copy nowhere, a notice nowhere unless it runs
    /// (it is kept, and never run nor answered: `kept_notice`), a message that runs without the
    /// model on the direct lane, an LLM turn on a free worker, at the end of the queue, or, with
    /// the queue full, nowhere but its answer `ai_runtime_busy`. A notice that runs (a copy, a
    /// machine's mail or a bounce, to a conscious whose ED identity confirms) is an LLM turn whose
    /// answer is never sent (`process_one`), unless its node's screen keeps it or takes it as its
    /// writer's message, and with the queue full it is dropped with an INFO line, never answered
    /// (docs/digital-executive-v1-memory.md §7). A task's fire to a node whose
    /// config names the person it speaks as is an LLM turn too, or answered `NOT_TAKEN`
    /// (`take_task_fire`, docs/digital-executive-v1-tasks.md §3.4). A message that carries a
    /// capability's result is screened first (`screen_capability`), and so is a registration's
    /// (`screen_registration`). Word that an answer did not reach its node makes it go again
    /// (`hear`). While the runtime stops, a turn is given back
    /// (`give_back`). A task that ended first gives back its place.
    fn take(&mut self, mut msg: Message) -> Result<()> {
        self.settle_ended()?;
        if ignored_tap_copy(&msg, &self.metrics) || self.hear(&msg) {
            return Ok(());
        }
        let ed_confirmed = self.metrics.speaks_as.confirmed().is_some();
        if kept_notice(&msg, ed_confirmed) {
            return Ok(());
        }
        if let Some(task) = task_fire_taken(&msg, &self.config, &self.writer.full_name()) {
            self.take_task_fire(msg, &task, ed_confirmed);
            self.note_load();
            return Ok(());
        }
        if !is_control_traffic(&msg) {
            let goes_on = self.screen_capability(&mut msg) && self.screen_registration(&mut msg);
            if !goes_on {
                return Ok(());
            }
        }
        if is_control_traffic(&msg) {
            self.run_direct_message(DirectPlace::Control, msg);
        } else if is_frontdesk_handoff(&msg) {
            self.run_direct_message(DirectPlace::User, msg);
        } else if let Some(held) = self.metrics.stop.take() {
            self.take_turn(msg, held);
        } else {
            self.give_back(vec![msg]);
        }
        self.note_load();
        Ok(())
    }

    /// Places an LLM turn: on a free worker, at the end of the queue, or, with the queue full,
    /// nowhere.
    fn take_turn(&mut self, msg: Message, held: Held) {
        if self.has_free_worker() {
            self.start_turn(msg, held);
        } else if self.waiting.len() < self.config.queue_capacity {
            tracing::debug!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                thread_id = ?msg.meta.thread_id,
                waiting = self.waiting.len() + 1,
                "LLM turn waits for a model worker"
            );
            self.wait_for_a_worker(msg, held);
        } else if let Some(kind) = running_notice_kind(&msg) {
            tracing::info!(
                trace_id = %msg.routing.trace_id,
                kind = %kind,
                thread_id = ?msg.meta.thread_id,
                worker_pool_size = self.config.worker_pool_size,
                queue_capacity = self.config.queue_capacity,
                "a notice dropped without running: every model worker is busy and the queue for \
                 them is full; it is kept in its thread's history, and nothing answers it"
            );
        } else {
            self.refuse_turn(msg);
        }
    }

    /// A worker is free, and no turn came before that waits for it.
    fn has_free_worker(&self) -> bool {
        self.waiting.is_empty() && self.workers.len() < self.config.worker_pool_size
    }

    fn wait_for_a_worker(&mut self, msg: Message, held: Held) {
        self.waiting.push_back(WaitingTurn {
            msg,
            since: Instant::now(),
            held,
        });
        self.metrics.turns_queued.fetch_add(1, Ordering::Relaxed);
    }

    /// Acts on `msg` when it is word that an answer of this agent's did not reach its node
    /// (FINDINGS A-454): the answer goes again after 5, 10, 20 and 40 s, then each minute, for an
    /// hour. So does one its IO gives back because the channel's server does not take it for the moment
    /// (`not_sent`, retryable; FINDINGS A-459). False for any other message, and for word of something
    /// that does not pass, as an IO's `not_sent` of what was refused for good or may have gone: the
    /// node's control plane logs it (`note_infrastructure_message`). An answer that will not go
    /// again, refused for good or not taken for the hour, is the node's to know (`tell_lost`).
    fn hear(&mut self, msg: &Message) -> bool {
        let Some(word) = Undelivered::of(msg) else {
            return false;
        };
        let Some(answer) = self.metrics.sent.undelivered(&word) else {
            return false;
        };
        if !word.passing {
            self.tell_lost(answer, word.reason.clone());
            return false;
        }
        let Some(wait) = answer.goes_again() else {
            let why = format!("{} for an hour", word.reason);
            answer_lost(&answer, &why);
            self.tell_lost(answer, why);
            return true;
        };
        tracing::warn!(
            trace_id = %word.trace_id,
            to = ?answer.note.to,
            thread_id = ?answer.reply.meta.thread_id,
            reason = %word.reason,
            said_by = %word.from.as_deref().unwrap_or("the router"),
            tries = answer.tries,
            wait_s = wait.as_secs(),
            "an answer did not reach its node: it goes again"
        );
        self.resends.spawn(holding(
            self.metrics.stop.hold(),
            resend(
                self.writer.clone(),
                answer.again(),
                wait,
                self.config.clone(),
                self.metrics.clone(),
            ),
        ));
        true
    }

    /// Tells the node that `answer`, a message it sent, reaches no one (`AiNode::on_lost`), in a
    /// task of its own that the runtime's stop waits for.
    fn tell_lost(&mut self, answer: SentAnswer, why: String) {
        let node = self.node.clone();
        self.resends
            .spawn(holding(self.metrics.stop.hold(), async move {
                node.on_lost(answer.reply, &why).await;
            }));
    }

    /// The runtime's stop begins (`NodeRuntime::run_until`). A task's fire that waits for a worker
    /// goes back to SY.timer now, while SY.timer still takes it: it sends the fire again for an hour.
    fn begin_stop(&mut self) {
        tracing::info!(
            turns_running = self.workers.len(),
            turns_waiting = self.waiting.len(),
            limit_s = STOP_LIMIT.as_secs(),
            "ai runtime stopping: it takes no new turn, and what it has in hand ends first"
        );
        let node_name = self.writer.full_name();
        for turn in std::mem::take(&mut self.waiting) {
            let young = turn.since.elapsed() < FIRE_GIVEN_BACK_WITHIN;
            match task_fire_taken(&turn.msg, &self.config, &node_name).filter(|_| young) {
                Some(task) => self.answer_not_taken(&turn.msg, &task, "the agent is stopping"),
                None => self.waiting.push_back(turn),
            }
        }
        self.note_load();
    }

    /// The stop's time is over: the turns that wait are given back, and those that run are cut
    /// (`run_handler`).
    fn give_back_waiting(&mut self) {
        let (fires, turns): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|turn| {
                task_fire_taken(&turn.msg, &self.config, &self.writer.full_name()).is_some()
            });
        self.warn_waiting_tasks_lost(fires.iter().map(|fire| &fire.msg));
        self.give_back(turns.into_iter().map(|turn| turn.msg).collect());
        self.note_load();
    }

    /// Gives `turns` back, which the runtime does not run because it stops, each to be sent again
    /// (`turned_away`). However many they are, one task answers them all: the direct lane's places
    /// are for a runtime that goes on.
    fn give_back(&mut self, turns: Vec<Message>) {
        let refusals: Vec<_> = turns
            .iter()
            .filter_map(|msg| turned_away(msg, "stopping"))
            .collect();
        if refusals.is_empty() {
            return;
        }
        tracing::info!(
            turns = refusals.len(),
            trace_id = %turns[0].routing.trace_id,
            "ai runtime gives turns back without running them: it is stopping, and their senders \
             send them again"
        );
        let (writer, config, metrics) = (
            self.writer.clone(),
            self.config.clone(),
            self.metrics.clone(),
        );
        self.spawn_direct(DirectPlace::Control, async move {
            for (sender, refusal) in refusals {
                let trace_id = refusal.routing.trace_id.clone();
                let sent = send_reply(
                    writer.clone(),
                    sender,
                    refusal,
                    config.clone(),
                    metrics.clone(),
                );
                if let Err(err) = sent.await {
                    tracing::warn!(trace_id = %trace_id, error = %err, "a turn was not given back");
                }
            }
            Ok(())
        });
    }

    /// Screens a message that carries a capability's result (docs/digital-executive-v1-stage-3.md
    /// §6.1, `screen_capability_result`) against the ED the agent speaks as now and its hive's
    /// identity: one from the ED's capabilities runs in the person's conversation and its answer
    /// goes to the person's IO node (`process_one`); from any other sender the result is taken out
    /// and the message runs as any other. False for one that does not run: from one of the ED's
    /// capabilities but not as the contract says, which is not answered either, since a capability's
    /// door never gets an answer; or whose sender cannot be checked now, which goes back to it with
    /// `NOT_TAKEN`, as a task's fire does (FINDINGS A-454).
    fn screen_capability(&mut self, msg: &mut Message) -> bool {
        let ed = self.metrics.speaks_as.confirmed();
        let identity = self.identity.clone();
        let screen = screen_capability_result(
            msg,
            configured_person(self.config.speaks_as.as_deref()).is_some(),
            ed.as_deref(),
            self.config.self_ilk_id.as_deref(),
            || identity(),
        );
        match screen {
            ResultScreen::Absent => true,
            ResultScreen::Accepted {
                capability,
                request_id,
            } => {
                tracing::info!(
                    trace_id = %msg.routing.trace_id,
                    capability = %capability,
                    request_id = %request_id,
                    thread_id = ?msg.meta.thread_id,
                    "a capability's result runs as a turn in its person's conversation; the \
                     answer goes to the person's IO node"
                );
                true
            }
            ResultScreen::Ignored(reason) => {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    reason = %reason,
                    "a message carries a capability's result from no capability of this agent's \
                     ED: the result is taken out, and the message runs as any other"
                );
                true
            }
            ResultScreen::NotNow(reason) => {
                tracing::info!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    reason = %reason,
                    "a capability's result is not taken now, and its sender sends it again"
                );
                if !self.send_not_taken(msg, &reason) {
                    tracing::warn!(
                        trace_id = %msg.routing.trace_id,
                        direct_capacity = self.config.direct_capacity,
                        "a capability's result is lost: its NOT_TAKEN could not be sent, every place \
                         of the direct lane taken"
                    );
                }
                false
            }
            ResultScreen::Dropped(reason) => {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    reason = %reason,
                    "a capability's result is neither run nor answered"
                );
                false
            }
        }
    }

    /// Screens a message that says it is a registration's result
    /// (docs/registration-by-capability-v1.md §5.5, `screen_registration_result`) against the ED the
    /// agent speaks as now: the frontdesk's, for that ED, runs as a turn in the conversation it
    /// names, and its answer goes to that conversation's IO node (`process_one`); from any other
    /// sender what says so is taken out and the message runs as any other. False for one that does
    /// not run: kept with no turn (the person wrote in another conversation than the one they were
    /// asked in), which stays in its conversation's history as the router's copy of it; not as the
    /// contract says or for another ED, which is not answered either; or one whose ED identity does
    /// not confirm yet, which goes back to the frontdesk with `NOT_TAKEN`, so it sends it again.
    fn screen_registration(&mut self, msg: &mut Message) -> bool {
        let ed = self.metrics.speaks_as.confirmed();
        let screen = screen_registration_result(
            msg,
            configured_person(self.config.speaks_as.as_deref()).is_some(),
            ed.as_deref(),
        );
        match screen {
            RegistrationScreen::Absent => true,
            RegistrationScreen::Runs { request_id, status } => {
                tracing::info!(
                    trace_id = %msg.routing.trace_id,
                    request_id = %request_id,
                    status = %status,
                    thread_id = ?msg.meta.thread_id,
                    "a registration's result runs as a turn in its person's conversation; the \
                     answer goes to the person's IO node"
                );
                true
            }
            RegistrationScreen::Kept { request_id } => {
                tracing::info!(
                    trace_id = %msg.routing.trace_id,
                    request_id = %request_id,
                    thread_id = ?msg.meta.thread_id,
                    "a registration's result is kept with no turn: its person wrote in another \
                     conversation than the one they were asked in; it stays in this one's history"
                );
                false
            }
            RegistrationScreen::Ignored(reason) => {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    reason = %reason,
                    "a message says it is a registration's result and is not the frontdesk's: \
                     that is taken out, and the message runs as any other"
                );
                true
            }
            RegistrationScreen::NotNow(reason) => {
                tracing::info!(
                    trace_id = %msg.routing.trace_id,
                    reason = %reason,
                    "a registration's result is not taken now, and the frontdesk sends it again"
                );
                if !self.send_not_taken(msg, &reason) {
                    tracing::warn!(
                        trace_id = %msg.routing.trace_id,
                        direct_capacity = self.config.direct_capacity,
                        "a registration's result is lost: its NOT_TAKEN could not be sent, every \
                         place of the direct lane taken"
                    );
                }
                false
            }
            RegistrationScreen::Dropped(reason) => {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    reason = %reason,
                    "a registration's result from the frontdesk is neither run nor answered"
                );
                false
            }
        }
    }

    /// Places a task's fire (docs/digital-executive-v1-tasks.md §3.4), on a node whose config names
    /// the person it speaks as: on a confirmed ED's conscious it is an LLM turn, on a free worker
    /// or at the end of the queue like any turn, and its answer goes into the task's conversation
    /// (`process_one`). With the queue full, with the runtime stopping, or with the ED not confirmed
    /// yet (as in the seconds after a restart), it is answered `NOT_TAKEN` (`node_busy`, retryable),
    /// so SY.timer sends the fire again: after 5, 10, 20 and 40 s, then each minute, for up to an
    /// hour.
    fn take_task_fire(&mut self, msg: Message, task: &Task, ed_confirmed: bool) {
        if !ed_confirmed {
            tracing::info!(
                trace_id = %msg.routing.trace_id,
                task = %task.id,
                "a task is due while identity does not confirm the ED this agent speaks as: not \
                 taken, and SY.timer sends it again"
            );
            self.answer_not_taken(
                &msg,
                task,
                "identity does not confirm yet the executive this agent speaks as",
            );
            return;
        }
        let Some(held) = self.metrics.stop.take() else {
            tracing::info!(
                trace_id = %msg.routing.trace_id,
                task = %task.id,
                "a task is due while the agent is stopping: not taken, and SY.timer sends it again"
            );
            self.answer_not_taken(&msg, task, "the agent is stopping");
            return;
        };
        if self.has_free_worker() {
            tracing::info!(
                trace_id = %msg.routing.trace_id,
                task = %task.id,
                conversation = task.payload.conversation.is_some(),
                "a task is due: its turn runs"
            );
            self.start_turn(msg, held);
        } else if self.waiting.len() < self.config.queue_capacity {
            tracing::info!(
                trace_id = %msg.routing.trace_id,
                task = %task.id,
                conversation = task.payload.conversation.is_some(),
                waiting = self.waiting.len() + 1,
                "a task is due: its turn waits for a model worker"
            );
            self.wait_for_a_worker(msg, held);
        } else {
            let refused_total = self.metrics.turns_refused.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(refused) = self.metrics.note_refusal(Refusal::Turn) {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    task = %task.id,
                    worker_pool_size = self.config.worker_pool_size,
                    queue_capacity = self.config.queue_capacity,
                    refused,
                    turns_refused = refused_total,
                    "ai runtime did not take a task that is due: every model worker is busy and \
                     the queue for them is full; SY.timer sends it again"
                );
            }
            self.answer_not_taken(
                &msg,
                task,
                "every model worker is busy and the queue for them is full",
            );
        }
    }

    /// Answers `fire`, the fire of `task` not taken, `NOT_TAKEN` (`node_busy`, retryable) on its
    /// trace, from the direct lane, so SY.timer sends it again. With every place of the lane taken
    /// it is not sent, and SY.timer, which takes no answer within 30 s as the fire delivered, loses
    /// the task: a promise not kept, which a WARN names (`warn_task_lost`).
    fn answer_not_taken(&mut self, fire: &Message, task: &Task, detail: &str) {
        if !self.send_not_taken(fire, detail) {
            warn_task_lost(
                configured_person(self.config.speaks_as.as_deref()),
                &fire.routing.trace_id,
                task,
                None,
                &format!(
                    "it was not taken ({detail}), and its NOT_TAKEN could not be sent: every one of \
                     the {} places of the direct lane was taken, so SY.timer takes the fire as \
                     delivered",
                    self.config.direct_capacity
                ),
            );
        }
    }

    /// Tells the sender of `msg` that it was not taken now (`not_taken_node_busy`), from the direct
    /// lane. False when every one of its places is taken, and the sender is not told.
    fn send_not_taken(&mut self, msg: &Message, detail: &str) -> bool {
        if !self.has_direct_place(DirectPlace::Control) {
            return false;
        }
        let answer = send_reply(
            self.writer.clone(),
            msg.routing.src_l2_name.clone(),
            not_taken_node_busy(msg, detail),
            self.config.clone(),
            self.metrics.clone(),
        );
        self.spawn_direct(DirectPlace::Control, answer);
        true
    }

    /// The next task of either lane to end, once one does; None when none runs.
    async fn join_next(&mut self) -> Option<(Lane, TaskEnd)> {
        tokio::select! {
            Some(ended) = self.workers.join_next() => Some((Lane::Worker, ended)),
            Some(ended) = self.direct_control.join_next() => Some((Lane::Direct, ended)),
            Some(ended) = self.direct_user.join_next() => Some((Lane::Direct, ended)),
            else => None,
        }
    }

    /// Settles every task that has ended, so the places counted are those of tasks that run.
    fn settle_ended(&mut self) -> Result<()> {
        while let Some(ended) = self.workers.try_join_next() {
            self.settle((Lane::Worker, ended))?;
        }
        while let Some(ended) = self.direct_control.try_join_next() {
            self.settle((Lane::Direct, ended))?;
        }
        while let Some(ended) = self.direct_user.try_join_next() {
            self.settle((Lane::Direct, ended))?;
        }
        while self.resends.try_join_next().is_some() {}
        Ok(())
    }

    /// A task's error is the runtime's, as it was: a write that failed after its retries counts in
    /// `recoverable_exhausted` and the runtime goes on, and the worker a turn gives back takes the
    /// next waiting turn; any other error, or a task that panicked, stops the runtime, and no
    /// waiting turn starts, since it would be cut off as the runtime stops, after it may have
    /// called its model. A reply over the frame limit is no such error: `send_reply` settles it
    /// within its message (FINDINGS A-294).
    fn settle(&mut self, (lane, ended): (Lane, TaskEnd)) -> Result<()> {
        match ended {
            Ok(Ok(())) => {}
            Ok(Err(AiSdkError::RecoverableExhausted(_))) => {
                self.metrics
                    .recoverable_exhausted
                    .fetch_add(1, Ordering::Relaxed);
            }
            Ok(Err(err)) => return Err(err),
            Err(err) => {
                return Err(AiSdkError::Protocol(format!(
                    "{} task join error: {err}",
                    lane.name()
                )))
            }
        }
        if lane == Lane::Worker {
            self.start_waiting_turns();
        }
        self.note_load();
        Ok(())
    }

    fn start_turn(&mut self, msg: Message, held: Held) {
        let turn = process_one(
            self.node.clone(),
            self.writer.clone(),
            msg,
            self.config.handler_timeout,
            self.config.clone(),
            self.metrics.clone(),
        );
        self.workers.spawn(holding(held, turn));
    }

    /// Past the time of the runtime's stop no turn starts: it would be cut at once.
    fn start_waiting_turns(&mut self) {
        while self.workers.len() < self.config.worker_pool_size && !self.metrics.stop.is_over() {
            let Some(turn) = self.waiting.pop_front() else {
                break;
            };
            self.start_turn(turn.msg, turn.held);
        }
    }

    /// The lanes' load now, for the metrics line and the node's status (FINDINGS A-290): the turns
    /// waiting, the turns running and what runs on the direct lane.
    fn note_load(&self) {
        let store = |counter: &AtomicU64, value: usize| {
            counter.store(value as u64, Ordering::Relaxed);
        };
        store(&self.metrics.turns_waiting, self.waiting.len());
        store(&self.metrics.turns_running, self.workers.len());
        store(
            &self.metrics.direct_running,
            self.direct_control.len() + self.direct_user.len(),
        );
    }

    /// Whether the direct lane has a place a task of `place` may take: any free one for a `system`
    /// or `admin` message, and for a `user` one only while fewer than `direct_user_capacity` run.
    fn has_direct_place(&self, place: DirectPlace) -> bool {
        let running = self.direct_control.len() + self.direct_user.len();
        running < self.config.direct_capacity
            && (place == DirectPlace::Control
                || self.direct_user.len() < self.config.direct_user_capacity)
    }

    fn spawn_direct<F>(&mut self, place: DirectPlace, task: F)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let task = holding(self.metrics.stop.hold(), task);
        match place {
            DirectPlace::Control => self.direct_control.spawn(task),
            DirectPlace::User => self.direct_user.spawn(task),
        };
    }

    /// Runs `msg`, which runs without the model, on the direct lane under its own deadline
    /// (`direct_handler_timeout`), or drops it when every place it may take is taken: nothing runs
    /// or answers it, and its sender's own timeout reports it. A handoff is dropped too rather than
    /// answered: an IO.cloud before 0.1.137 takes any error answer to it for the frontdesk's
    /// refusal (`FRONTDESK_REJECTED`), and its timeout for the frontdesk being unavailable. From
    /// 0.1.137 IO.cloud answers `FRONTDESK_UNAVAILABLE` for an error marked `retryable` (FINDINGS
    /// A-293), so once every motherbee runs it, an `ai_runtime_busy` answer here would reach
    /// Fluxbee Cloud as that code at once; that change is the AI SDK's next (FINDINGS A-257).
    fn run_direct_message(&mut self, place: DirectPlace, msg: Message) {
        if self.has_direct_place(place) {
            let task = process_one(
                self.node.clone(),
                self.writer.clone(),
                msg,
                self.config.direct_handler_timeout,
                self.config.clone(),
                self.metrics.clone(),
            );
            self.spawn_direct(place, task);
            return;
        }
        let dropped_total = self.metrics.direct_dropped.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(dropped) = self.metrics.note_refusal(Refusal::Dropped) {
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                msg = ?msg.meta.msg,
                src_l2_name = ?msg.routing.src_l2_name,
                direct_capacity = self.config.direct_capacity,
                direct_user_capacity = self.config.direct_user_capacity,
                direct_running = self.direct_control.len() + self.direct_user.len(),
                direct_user_running = self.direct_user.len(),
                dropped,
                direct_dropped = dropped_total,
                "ai runtime dropped a message, neither run nor answered: every place of the direct \
                 lane it may take is taken"
            );
        }
    }

    /// An LLM turn that finds every worker busy and the queue full is refused and never run. Its
    /// sender is told at once (`turned_away`), from the direct lane, while a place for its `user`
    /// messages is free; when none is, the answer is not sent.
    fn refuse_turn(&mut self, msg: Message) {
        let refused_total = self.metrics.turns_refused.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(refused) = self.metrics.note_refusal(Refusal::Turn) {
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                src_l2_name = ?msg.routing.src_l2_name,
                thread_id = ?msg.meta.thread_id,
                worker_pool_size = self.config.worker_pool_size,
                queue_capacity = self.config.queue_capacity,
                refused,
                turns_refused = refused_total,
                "ai runtime refused an LLM turn without running it: every model worker is busy and \
                 the queue for them is full"
            );
        }
        let Some((sender, refusal)) = turned_away(&msg, &no_room(&self.config)) else {
            return;
        };
        if !self.has_direct_place(DirectPlace::User) {
            let dropped_total = self
                .metrics
                .busy_answers_dropped
                .fetch_add(1, Ordering::Relaxed)
                + 1;
            if let Some(dropped) = self.metrics.note_refusal(Refusal::BusyAnswer) {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    thread_id = ?msg.meta.thread_id,
                    direct_user_capacity = self.config.direct_user_capacity,
                    dropped,
                    busy_answers_dropped = dropped_total,
                    "ai runtime sent no ai_runtime_busy answer to a refused LLM turn: every place \
                     of the direct lane for user messages is taken"
                );
            }
            return;
        }
        let task = send_reply(
            self.writer.clone(),
            sender,
            refusal,
            self.config.clone(),
            self.metrics.clone(),
        );
        self.spawn_direct(DirectPlace::User, task);
    }

    /// Names each task's fire among `waiting`, turns the runtime stops without running: a promise
    /// lost, since SY.timer took its fire as delivered.
    fn warn_waiting_tasks_lost<'a>(&self, waiting: impl IntoIterator<Item = &'a Message>) {
        let node_name = self.writer.full_name();
        for msg in waiting {
            if let Some(task) = task_fire_taken(msg, &self.config, &node_name) {
                warn_task_lost(
                    configured_person(self.config.speaks_as.as_deref()),
                    &msg.routing.trace_id,
                    &task,
                    task.payload.conversation.as_ref(),
                    "the AI runtime stopped while its turn waited for a model worker: it is not \
                     run, and SY.timer took its fire as delivered",
                );
            }
        }
    }

    /// The node's connection is gone, and nothing can be answered: the turns still waiting are
    /// dropped, as the messages not handed on yet were before, with the answers that wait to go
    /// again, and the tasks that run end first.
    async fn finish(&mut self) -> Result<()> {
        self.resends.abort_all();
        if !self.waiting.is_empty() {
            self.warn_waiting_tasks_lost(self.waiting.iter().map(|turn| &turn.msg));
            tracing::warn!(
                turns = self.waiting.len(),
                "ai runtime stopped with LLM turns waiting for a worker; they are not run"
            );
            self.waiting.clear();
            self.note_load();
        }
        while let Some(ended) = self.join_next().await {
            self.settle(ended)?;
        }
        Ok(())
    }
}

async fn reader_loop(
    mut reader: RpcCommandReceiver,
    dispatcher: Arc<RouterDispatcher>,
    tx: mpsc::Sender<Message>,
    read_timeout: Duration,
    metrics: Arc<RuntimeMetrics>,
) -> Result<()> {
    let reconnect_initial_backoff = Duration::from_millis(200);
    let reconnect_max_backoff = Duration::from_secs(5);

    loop {
        let recv = timeout(read_timeout, reader.recv()).await;
        let msg = match recv {
            Ok(Some(msg)) => msg,
            Ok(None) => {
                // Channel closed (dispatcher dropped). Clean shutdown.
                tracing::warn!("ai runtime command channel closed");
                return Ok(());
            }
            Err(_) => {
                // Idle window elapsed: keep process alive and continue
                // waiting. If the underlying connection has dropped, the
                // dispatcher's sender_snapshot().is_connected() reports it
                // and we enter the reconnect wait.
                let sender = dispatcher.sender_snapshot();
                if !sender.is_connected() {
                    metrics.reconnect_events.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!("ai runtime disconnected from router; entering reconnect wait");
                    wait_for_reconnect(
                        &sender,
                        reconnect_initial_backoff,
                        reconnect_max_backoff,
                        metrics.clone(),
                    )
                    .await;
                    continue;
                }
                metrics.idle_read_timeouts.fetch_add(1, Ordering::Relaxed);
                tracing::debug!(
                    read_timeout_ms = read_timeout.as_millis() as u64,
                    "ai runtime read timeout (idle)"
                );
                continue;
            }
        };
        metrics.read_messages.fetch_add(1, Ordering::Relaxed);
        if tx.send(msg).await.is_err() {
            return Ok(());
        }
        metrics.enqueued_messages.fetch_add(1, Ordering::Relaxed);
    }
}

async fn wait_for_reconnect(
    sender: &NodeSender,
    initial_backoff: Duration,
    max_backoff: Duration,
    metrics: Arc<RuntimeMetrics>,
) {
    let mut attempt: u64 = 0;
    let mut backoff = initial_backoff;

    loop {
        if sender.is_connected() {
            tracing::info!(attempt, "ai runtime reconnected to router");
            return;
        }

        attempt = attempt.saturating_add(1);
        let wait_for = with_jitter(backoff);
        metrics
            .reconnect_wait_cycles
            .fetch_add(1, Ordering::Relaxed);
        tracing::info!(
            attempt,
            backoff_ms = backoff.as_millis() as u64,
            wait_ms = wait_for.as_millis() as u64,
            "ai runtime reconnecting to router"
        );

        let _ = timeout(wait_for, sender.wait_connected()).await;
        backoff = std::cmp::min(backoff.saturating_mul(2), max_backoff);
    }
}

fn with_jitter(base: Duration) -> Duration {
    // Simple bounded jitter (+0%..+24%) to reduce synchronized reconnect waits.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.subsec_nanos() as u64)
        .unwrap_or(0);
    let jitter_factor_percent = nanos % 25;
    let jitter = base
        .as_millis()
        .saturating_mul(jitter_factor_percent as u128)
        / 100;
    let total = base.as_millis().saturating_add(jitter);
    Duration::from_millis(total as u64)
}

/// Runs `msg`'s handler once, within `handler_timeout` (its lane's), and sends its answer: to the
/// requester, or, for a capability's result the runtime let through (`Lanes::screen_capability`),
/// into the person's conversation it carries, never to its door (docs/digital-executive-v1-stage-3.md
/// §6.1); a registration's result the same way, never to the frontdesk
/// (`Lanes::screen_registration`, docs/registration-by-capability-v1.md §5.5). A notice that runs sends nothing (docs/digital-executive-v1-memory.md §7): its answer, an
/// error one too, is dropped with an INFO line, so it reaches no one and no trace has an entry of
/// it. A task's answer goes into the task's conversation, or nowhere (`send_task_answer`).
async fn process_one<N: AiNode, W: ReplyWriter>(
    node: Arc<N>,
    writer: W,
    msg: Message,
    handler_timeout: Duration,
    config: RuntimeConfig,
    metrics: Arc<RuntimeMetrics>,
) -> Result<()> {
    if let Some(task) = task_fire_taken(&msg, &config, &writer.full_name()) {
        let trace_id = msg.routing.trace_id.clone();
        let answer = run_handler(node.as_ref(), msg, handler_timeout, &metrics).await;
        send_task_answer(writer, &trace_id, task, answer, config, metrics.clone()).await?;
        metrics.processed_messages.fetch_add(1, Ordering::Relaxed);
        return Ok(());
    }
    // The node's screen comes first (`AiNode::screen`): it may drop the message, or change what it
    // is, as a copy it answers (docs/digital-executive-v1-layer-3.md, step 3).
    let trace_id = msg.routing.trace_id.clone();
    let Some(msg) = node.screen(msg).await else {
        tracing::debug!(trace_id = %trace_id, "the node's screen dropped a message: not run");
        metrics.processed_messages.fetch_add(1, Ordering::Relaxed);
        return Ok(());
    };
    // The reply goes to the requester's UUID: its entry in the cycle's trace names the requester by
    // the name the router stamped on the request. A capability's result, or a registration's, is
    // answered to the person's IO node, which the entry names.
    let conversation = result_conversation(&msg);
    let requester = match &conversation {
        Some(conversation) => Some(conversation.io_node.clone()),
        None => msg.routing.src_l2_name.clone(),
    };
    let notice = running_notice_kind(&msg).map(|kind| {
        (
            kind,
            msg.routing.trace_id.clone(),
            msg.meta.thread_id.clone(),
        )
    });
    let maybe_response = run_handler(node.as_ref(), msg, handler_timeout, &metrics).await;

    if let Some((kind, trace_id, thread_id)) = notice {
        let answer_bytes = maybe_response.as_ref().map(|response| {
            serde_json::to_vec(&response.payload).map_or(0, |payload| payload.len())
        });
        tracing::info!(
            trace_id = %trace_id,
            kind = %kind,
            thread_id = ?thread_id,
            answer_bytes = answer_bytes.unwrap_or(0),
            answered = answer_bytes.is_some(),
            "a notice ran the model; its answer is never sent"
        );
    } else if let Some(mut response) = maybe_response {
        if let Some(conversation) = &conversation {
            address_to_conversation(&mut response, conversation);
        }
        send_reply(writer, requester, response, config, metrics.clone()).await?;
    }

    metrics.processed_messages.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// The task `msg` brings due, when the runtime takes it as a task's fire
/// (docs/digital-executive-v1-tasks.md §3.4): one from SY.timer of the node's own hive, marked as a
/// task (`task_fire_of`), to a node whose config names the person it speaks as, a Digital
/// Executive's conscious. Any other `TIMER_FIRED`, and this one on any other node, is control
/// traffic, as before.
fn task_fire_taken(msg: &Message, config: &RuntimeConfig, node_name: &str) -> Option<Task> {
    configured_person(config.speaks_as.as_deref())?;
    task_fire_of(msg, node_name)
}

/// The `NOT_TAKEN` that tells the sender of `msg`, SY.timer of a task's fire or a capability's door
/// of its result, that it was not taken (docs/digital-executive-v1-tasks.md §3.4, §9): a `system`
/// message to that sender (`routing.src`) on its `trace_id`, `ttl` 16, reason `node_busy` and
/// `retryable`, as the SDKs answer a message a full channel refuses (fluxbee-sdk's
/// `not_taken_node_busy`, the Go SDK's `BuildNotTaken`). Its sender takes it from the node it wrote
/// to alone, by the name its router stamps, and sends the message again.
fn not_taken_node_busy(msg: &Message, detail: &str) -> Message {
    Message {
        routing: Routing {
            src: String::new(),
            src_l2_name: None,
            dst: Destination::Unicast(msg.routing.src.clone()),
            ttl: 16,
            trace_id: msg.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(MSG_NOT_TAKEN.to_string()),
            thread_id: msg.meta.thread_id.clone(),
            ..Meta::default()
        },
        payload: json!({
            "ok": false,
            "error": "not_taken",
            "reason": NOT_TAKEN_REASON_NODE_BUSY,
            "retryable": true,
            "detail": detail,
        }),
    }
}

/// A task of the ED's lost, a promise not kept, logged (docs/digital-executive-v1-tasks.md §9: "it
/// loses a promise, and that is logged"): a WARN that names the ED the config names, the task, its
/// due time, its fire's trace, its conversation when it has one, and why.
fn warn_task_lost(
    ed: Option<&str>,
    trace_id: &str,
    task: &Task,
    conversation: Option<&CapabilityConversation>,
    why: &str,
) {
    let due = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(task.due_utc_ms)
        .map(|due| due.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    tracing::warn!(
        ed = ?ed,
        task = %task.id,
        due = %due,
        due_utc_ms = task.due_utc_ms,
        trace_id = %trace_id,
        io_node = ?conversation.map(|conversation| conversation.io_node.as_str()),
        thread_id = ?conversation.map(|conversation| conversation.thread_id.as_str()),
        why = %why,
        "a task of the ED is lost: a promise not kept"
    );
}

/// Sends `answer`, the handler's answer to a task's fire, into the task's conversation
/// (docs/digital-executive-v1-tasks.md §3.4, §9), as a capability's result's
/// (`address_to_conversation`): to its IO node, for its person, by its connection, in its thread,
/// stamped as the ED; the node goes on from the conversation's last message. A task that names no
/// conversation was the ED's own: its
/// answer is dropped with an INFO line. One whose conversation takes no answer, or whose turn
/// gave no answer to send (none, one that is no `user` message, an error), is a promise to a person
/// not kept: dropped with a WARN.
async fn send_task_answer<W: ReplyWriter>(
    writer: W,
    trace_id: &str,
    task: Task,
    answer: Option<Message>,
    config: RuntimeConfig,
    metrics: Arc<RuntimeMetrics>,
) -> Result<()> {
    let answer_bytes = answer
        .as_ref()
        .map(|answer| serde_json::to_vec(&answer.payload).map_or(0, |payload| payload.len()));
    let Some(conversation) = task.payload.conversation.clone() else {
        tracing::info!(
            trace_id = %trace_id,
            task = %task.id,
            answer_bytes = answer_bytes.unwrap_or(0),
            answered = answer_bytes.is_some(),
            "a task's turn ran; it was set in no conversation, so its answer is sent to no one"
        );
        return Ok(());
    };
    let ed = configured_person(config.speaks_as.as_deref());
    if !conversation.takes_answer {
        warn_task_lost(
            ed,
            trace_id,
            &task,
            Some(&conversation),
            "its turn ran, and its answer cannot reach its person: its conversation takes no \
             answer (a copy's does not), so nothing is sent",
        );
        return Ok(());
    }
    let Some(mut answer) = answer.filter(is_task_answer) else {
        warn_task_lost(
            ed,
            trace_id,
            &task,
            Some(&conversation),
            "its turn gave no answer to send (none, or an error): nothing reaches its person",
        );
        return Ok(());
    };
    address_to_conversation(&mut answer, &conversation);
    tracing::info!(
        trace_id = %trace_id,
        task = %task.id,
        io_node = %conversation.io_node,
        thread_id = %conversation.thread_id,
        answer_bytes = answer_bytes.unwrap_or(0),
        "a task's answer goes into its conversation"
    );
    send_reply(writer, Some(conversation.io_node), answer, config, metrics).await
}

/// Sends an answer to `requester`, the name the router stamped on the request: stamped as this
/// node's (`stamp_reply`), with the node's entry in the cycle's trace. A reply over the frame limit
/// fails its message alone (`send_reply_too_large`).
async fn send_reply<W: ReplyWriter>(
    writer: W,
    requester: Option<String>,
    mut response: Message,
    config: RuntimeConfig,
    metrics: Arc<RuntimeMetrics>,
) -> Result<()> {
    stamp_reply(
        &mut response,
        writer.uuid(),
        &writer.full_name(),
        config.self_ilk_id.as_deref(),
        metrics.speaks_as.confirmed().as_deref(),
    );
    let note = reply_trace_note(requester.as_deref(), &mut response);
    match write_reply(&writer, &response, &note, &config, &metrics).await {
        Err(AiSdkError::Node(NodeError::MessageTooLarge { size, max })) => {
            send_reply_too_large(
                &writer,
                requester.as_deref(),
                &response,
                note,
                (size, max),
                &config,
                &metrics,
            )
            .await
        }
        written => written,
    }
}

/// Writes one reply. A solution's answer is kept for word that it did not reach its node
/// (`write_answer`); a control reply is not: its requester reports its own timeout.
async fn write_reply<W: ReplyWriter>(
    writer: &W,
    reply: &Message,
    note: &TraceNote,
    config: &RuntimeConfig,
    metrics: &Arc<RuntimeMetrics>,
) -> Result<()> {
    if is_solution_kind(&reply.meta.msg_type) {
        let answer = SentAnswer::new(reply.clone(), note.clone());
        write_answer(writer, answer, config, metrics).await
    } else {
        write_once(writer, reply, note, config, metrics).await
    }
}

/// Writes one try of an answer, and keeps it for word that it did not reach its node (FINDINGS
/// A-454, `Lanes::hear`). With the router's link down it waits until it is back: the SDK would take
/// the answer, and drop it as it reconnects.
async fn write_answer<W: ReplyWriter>(
    writer: &W,
    answer: SentAnswer,
    config: &RuntimeConfig,
    metrics: &Arc<RuntimeMetrics>,
) -> Result<()> {
    let trace_id = answer.reply.routing.trace_id.clone();
    if !writer.is_connected() {
        tracing::warn!(trace_id = %trace_id, "an answer waits: the router's link is down");
        tokio::select! {
            () = writer.wait_connected() => {}
            () = metrics.stop.over() => {
                answer_lost(&answer, "the agent stopped while the router's link was down");
                return Ok(());
            }
        }
    }
    metrics.sent.keep(answer.clone());
    let written = write_once(writer, &answer.reply, &answer.note, config, metrics).await;
    if written.is_ok() {
        // In hand while word of it may come, so the runtime's stop hears it.
        let held = metrics.stop.hold();
        tokio::spawn(holding(held, sleep(FIRST_WORD)));
    } else {
        metrics.sent.forget(&trace_id);
    }
    written
}

/// Sends an answer again after `wait`. Past the time of the runtime's stop it is lost.
async fn resend<W: ReplyWriter>(
    writer: W,
    answer: SentAnswer,
    wait: Duration,
    config: RuntimeConfig,
    metrics: Arc<RuntimeMetrics>,
) {
    tokio::select! {
        () = sleep(wait) => {}
        () = metrics.stop.over() => {
            answer_lost(&answer, "the agent stopped before it went again");
            return;
        }
    }
    let (trace_id, tries) = (answer.reply.routing.trace_id.clone(), answer.tries);
    match write_answer(&writer, answer, &config, &metrics).await {
        Ok(()) => tracing::info!(trace_id = %trace_id, tries, "an answer went again"),
        Err(err) => {
            tracing::error!(trace_id = %trace_id, tries, error = %err, "an answer is lost");
        }
    }
}

/// An answer that reaches no one, logged: an ERROR that names its trace, whom it went to and why.
fn answer_lost(answer: &SentAnswer, why: &str) {
    tracing::error!(
        trace_id = %answer.reply.routing.trace_id,
        to = ?answer.note.to,
        thread_id = ?answer.reply.meta.thread_id,
        tries = answer.tries,
        age_s = answer.age().as_secs(),
        why = %why,
        "an answer is lost"
    );
}

/// Writes one reply, retried by `write_retry`, and counts it in `responses_sent` once it went.
/// Sending a reply again is safe: a send that timed out or was refused never queued it (the SDK's
/// send is a cancel-safe channel send), so a reply cannot go out twice. A reply over the frame
/// limit is refused before it is queued, `NodeError::MessageTooLarge`, and never retried.
async fn write_once<W: ReplyWriter>(
    writer: &W,
    reply: &Message,
    note: &TraceNote,
    config: &RuntimeConfig,
    metrics: &Arc<RuntimeMetrics>,
) -> Result<()> {
    execute_with_retry(
        || async {
            timeout(
                config.write_timeout,
                writer.send_traced(reply.clone(), note.clone()),
            )
            .await
            .map_err(|_| AiSdkError::Timeout("router write timeout".to_string()))?
            .map_err(AiSdkError::Node)
        },
        &config.write_retry,
        "write",
        metrics.clone(),
    )
    .await?;
    metrics.responses_sent.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// What became of the error that goes in place of a reply too large to send (FINDINGS A-294).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StandIn {
    /// It went to the requester.
    Sent,
    /// None goes for the reply to a `system` or `admin` request (`reply_too_large_stand_in`).
    NotForControl,
    /// It was over the frame limit too, with this size: the request's context, which a reply
    /// carries, is what made the reply too large. Nothing reached the requester.
    TooLarge(usize),
    /// Its write failed after its retries (`recoverable_exhausted`).
    Failed,
}

impl StandIn {
    fn describe(self) -> String {
        match self {
            StandIn::Sent => format!("sent: an error {AI_RUNTIME_REPLY_TOO_LARGE}"),
            StandIn::NotForControl => {
                "none: a control request's sender reports its own timeout".to_string()
            }
            StandIn::TooLarge(size) => format!(
                "not sent: its error answer was {size} bytes too, the request's context it carries \
                 being too large; nothing reached the sender"
            ),
            StandIn::Failed => "not sent: its write failed".to_string(),
        }
    }
}

/// A reply over the frame limit fails its message alone (FINDINGS A-294), as the other nodes treat
/// an answer too large to send (the WF engine, SY.wf-rules, SY.timer, SY.admin's
/// `REPLY_TOO_LARGE`): it counts in `replies_too_large`, its requester gets the error
/// `reply_too_large_stand_in` makes in its place, and the runtime goes on with every other
/// message, as after a write that failed after its retries. Before, the error stopped the
/// runtime, and the node's process with it, cutting every turn in flight. A WARN names it, at once
/// and then at most one every 10 s with how many since (`replies`).
async fn send_reply_too_large<W: ReplyWriter>(
    writer: &W,
    requester: Option<&str>,
    reply: &Message,
    mut note: TraceNote,
    (size, max): (usize, usize),
    config: &RuntimeConfig,
    metrics: &Arc<RuntimeMetrics>,
) -> Result<()> {
    let total = metrics.replies_too_large.fetch_add(1, Ordering::Relaxed) + 1;
    let (stand_in, failed) = match reply_too_large_stand_in(reply, size, max) {
        None => (StandIn::NotForControl, None),
        Some(stand_in) => {
            // Its trace entry says what the node did, and that its answer did not go.
            note.act.push(REPLY_TOO_LARGE_ACT.to_string());
            match write_reply(writer, &stand_in, &note, config, metrics).await {
                Ok(()) => (StandIn::Sent, None),
                Err(AiSdkError::Node(NodeError::MessageTooLarge { size, .. })) => {
                    (StandIn::TooLarge(size), None)
                }
                Err(err) => (StandIn::Failed, Some(err)),
            }
        }
    };
    if let Some(replies) = metrics.note_refusal(Refusal::ReplyTooLarge) {
        tracing::warn!(
            trace_id = %reply.routing.trace_id,
            msg_type = %reply.meta.msg_type,
            msg = ?reply.meta.msg,
            requester = ?requester,
            size,
            max,
            stand_in = %stand_in.describe(),
            replies,
            replies_too_large = total,
            "ai runtime could not send a reply: it is larger than a message may carry; that \
             message alone failed, and the runtime goes on"
        );
    }
    match failed {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// The error that goes in place of `reply`, a reply over the frame limit (FINDINGS A-294): the
/// same reply, to the same requester, under the same trace and thread, with an error payload in
/// place of its own (`ai_runtime_reply_too_large`, not `retryable`: the message ran, and may have
/// done its work), the error's `.error` suffix on its name, and without the evaluation of an answer
/// that did not go. None for the reply to a `system` or `admin` request: its sender waits for its
/// verb's own answer and reports its own timeout, as for a handler that fails (`error_reply`).
fn reply_too_large_stand_in(reply: &Message, size: usize, max: usize) -> Option<Message> {
    if is_control_traffic(reply) {
        return None;
    }
    let mut stand_in = reply.clone();
    stand_in.payload = json!({
        "type": "error",
        "code": AI_RUNTIME_REPLY_TOO_LARGE,
        "message": format!(
            "The AI runtime could not send its answer to this message: it was {size} bytes, more \
             than the {max} a message may carry. The message ran and may have done its work; it \
             is not run again."
        ),
        "retryable": false
    });
    apply_error_reply_msg_suffix(&mut stand_in.meta, &stand_in.payload);
    if let Some(Value::Object(context)) = stand_in.meta.context.as_mut() {
        context.remove("evaluation");
    }
    Some(stand_in)
}

/// What the runtime stamps on an answer as it sends it (docs/digital-executive-v1-stage-2.md §6.1):
///
/// - this node as its sender;
/// - when the answer names no `src_ilk`: on a solution answer, `speaks_as`, the person the config
///   names while identity confirms it, or else the node's own ILK; on a control answer, the node's
///   own ILK. Never an ILK of the request's: a reply's builder clears `src_ilk` and puts the
///   request's `src_ilk` in `dst_ilk`, and none of the request's ILKs reaches this function;
/// - itself as the writer of a solution answer, its own ILK and its node name
///   (docs/cognition-hands-v1.md §5), in place of the request's writer, which the reply's context
///   brought along. The writer stays the node when it speaks as a person, but on a message between
///   EDs (`meta.context.between_eds`, docs/digital-executive-v1-layer-3.md, step 3), whose writer is
///   the ED it speaks as, its name filled from identity as the message goes.
fn stamp_reply(
    response: &mut Message,
    node_uuid: &str,
    node_name: &str,
    self_ilk: Option<&str>,
    speaks_as: Option<&str>,
) {
    response.routing.src = node_uuid.to_string();
    let solution = is_solution_kind(&response.meta.msg_type);
    if response.meta.src_ilk.is_none() {
        let speaker = if solution {
            speaks_as.or(self_ilk)
        } else {
            self_ilk
        };
        response.meta.src_ilk = speaker.map(ToString::to_string);
    }
    if solution {
        let writer = match speaks_as.filter(|_| says_between_eds(response)) {
            Some(ed) => Writer::new(Some(ed), None),
            None => Writer::new(self_ilk, Some(node_name)),
        };
        message_writer::set_writer(&mut response.meta, writer);
    }
}

/// Starts the check of the person the config says the agent speaks as (`crate::speaks_as`): once
/// now, before the first message is taken, and then as often as `SpeaksAsCheck::check` says, reading
/// the agent's own ILK's entry in the identity SHM of its hive. None, and nothing read, while the
/// config names no person.
fn start_speaks_as_check(
    config: &RuntimeConfig,
    node_name: Arc<str>,
    metrics: Arc<RuntimeMetrics>,
) -> Option<JoinHandle<()>> {
    let person = configured_person(config.speaks_as.as_deref())?.to_string();
    let self_ilk = config.self_ilk_id.clone();
    let check = move || {
        metrics.speaks_as.check(
            &node_name,
            &person,
            self_ilk.as_deref(),
            |ilk| own_entry_in_shm(&node_name, ilk),
            Instant::now(),
        )
    };
    let mut wait = check();
    Some(tokio::spawn(async move {
        loop {
            sleep(wait).await;
            wait = check();
        }
    }))
}

/// The agent's entry in its reply's trace (docs/message-trace-v1.md §5): to whoever asked, with what
/// the node noted it did (`set_reply_act`, taken out of the reply) and the option it chose when it
/// answered a menu (`meta.context.evaluation.option`).
fn reply_trace_note(requester: Option<&str>, response: &mut Message) -> TraceNote {
    let mut act = take_reply_act(response);
    let option = response
        .meta
        .context
        .as_ref()
        .and_then(|context| context.pointer("/evaluation/option"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|option| !option.is_empty());
    act.extend(option.map(ToString::to_string));
    TraceNote {
        to: requester.map(ToString::to_string),
        act,
    }
}

/// Whether `msg` is a tap copy (`meta.via_tap`), which never reaches a handler, and which nothing
/// answers (FINDINGS A-248): it is the copy of another node's message that a router sends a tap's
/// target (docs/reference/routing-and-policy.md §8.3), there to be observed. It keeps the original
/// sender, so an answer would go to that sender, under the copy's trace, about a message it never
/// sent this node, and the handler would run a model or a tool for it. Every message the node
/// answers, its control plane's included, is checked here: the dispatch loop takes a copy to no lane
/// (so it never waits for a worker, nor is answered `ai_runtime_busy`), and `run_handler` checks
/// again. Each copy is a debug line and counts in `tap_copies_ignored`, which the periodic metrics
/// line shows.
fn ignored_tap_copy(msg: &Message, metrics: &RuntimeMetrics) -> bool {
    if !msg.meta.via_tap {
        return false;
    }
    metrics.tap_copies_ignored.fetch_add(1, Ordering::Relaxed);
    tracing::debug!(
        trace_id = %msg.routing.trace_id,
        msg_type = %msg.meta.msg_type,
        msg = ?msg.meta.msg,
        src_l2_name = ?msg.routing.src_l2_name,
        "a tap copy, there to be observed: not answered"
    );
    true
}

/// The kind of the notice `msg` carries, read without a line in the log: a `user` message whose
/// `meta.context.io.notice` is an object with a non-empty string `kind`, trimmed. `Err` holds a
/// `notice` of another shape, which makes no notice; `notice: null`, or none, is `Ok(None)`.
pub(crate) fn notice_kind(msg: &Message) -> std::result::Result<Option<&str>, &Value> {
    if !msg.meta.msg_type.eq_ignore_ascii_case("user") {
        return Ok(None);
    }
    let Some(notice) = msg
        .meta
        .context
        .as_ref()
        .and_then(|context| context.pointer("/io/notice"))
        .filter(|notice| !notice.is_null())
    else {
        return Ok(None);
    };
    notice
        .as_object()
        .and_then(|notice| notice.get("kind"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(Some)
        .ok_or(notice)
}

/// The kind of the notice `msg` carries when it is one that runs (`NOTICES_THAT_RUN`): taken to a
/// worker only on a conscious whose ED identity confirms (`kept_notice`), and its answer never
/// sent (`process_one`).
pub(crate) fn running_notice_kind(msg: &Message) -> Option<String> {
    notice_kind(msg)
        .ok()
        .flatten()
        .filter(|kind| NOTICES_THAT_RUN.contains(kind))
        .map(str::to_string)
}

/// Whether `msg` is a notice the agent keeps and does not run, a `user` message an IO node marks
/// as one its agent is not to answer (docs/digital-executive-v1-stage-4.md §3.4, §4):
/// `meta.context.io.notice` is an object whose `kind` is a non-empty string (`copy`, `machine`,
/// `bounce` or `loop_bound`, a mail the ED was only copied on, a machine's, a bounce, or one past
/// the loop bound; any other kind counts too), with an optional `detail`.
///
/// - **Kept** (true): every notice on a node whose ED identity does not confirm now
///   (`ed_confirmed`), any other node among them, and on a confirmed ED's conscious a `loop_bound`
///   (the bound is there to stop a loop) or a kind the runtime does not know. The router copied
///   it to cognition as it delivered it, as it does every turn with a thread, so it is in its
///   thread's history when someone asks the agent there later; the dispatch loop takes it to no
///   lane, so no handler runs, no model is called, and nothing answers it, not even
///   `ai_runtime_busy`. An INFO line names its kind and its thread.
/// - **Handed on** (false): a copy, a machine's mail or a bounce on a conscious whose ED identity
///   confirms (`NOTICES_THAT_RUN`, docs/digital-executive-v1-memory.md §7). It goes to a worker,
///   where the node's screen decides (`AiNode::screen`, in `process_one`): an LLM turn, so the ED
///   notes what matters, whose answer is never sent; no turn at all (a copy another ED of the legal
///   entity wrote); or its writer's message, answered as any other (a copy from the contact of a
///   case passed to this ED). So the INFO line here names its kind and its thread and claims no
///   outcome: the line that says a notice's turn ran is `process_one`'s, after its handler.
///
/// A `notice` that is `null` or absent makes no notice, and the message runs as before; nor does a
/// `notice` of another shape, which a WARN names.
fn kept_notice(msg: &Message, ed_confirmed: bool) -> bool {
    let kind = match notice_kind(msg) {
        Ok(Some(kind)) => kind,
        Ok(None) => return false,
        Err(notice) => {
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                src_l2_name = ?msg.routing.src_l2_name,
                thread_id = ?msg.meta.thread_id,
                notice = %notice,
                "a message carries a meta.context.io.notice that is no notice (an object with a \
                 non-empty kind): it runs as any other"
            );
            return false;
        }
    };
    if ed_confirmed && NOTICES_THAT_RUN.contains(&kind) {
        tracing::info!(
            trace_id = %msg.routing.trace_id,
            kind = %kind,
            thread_id = ?msg.meta.thread_id,
            src_l2_name = ?msg.routing.src_l2_name,
            "a notice to a confirmed ED's conscious goes to a worker: its node says whether it \
             runs a turn whose answer is never sent, is kept, or is taken as its writer's message"
        );
        return false;
    }
    tracing::info!(
        trace_id = %msg.routing.trace_id,
        kind = %kind,
        thread_id = ?msg.meta.thread_id,
        src_l2_name = ?msg.routing.src_l2_name,
        ed_confirmed,
        "a notice, kept in its thread's history: neither run nor answered"
    );
    true
}

/// Runs a message's handler once. When it fails, runs out of time or is cut by the runtime's stop it
/// may already have called a model (billed) or a tool that acts (`publish_html_page`), so it is never
/// run again: the sender gets an error instead, and the runtime goes on with the next message. A tap
/// copy never reaches the handler (`ignored_tap_copy`).
async fn run_handler<N: AiNode>(
    node: &N,
    msg: Message,
    handler_timeout: Duration,
    metrics: &RuntimeMetrics,
) -> Option<Message> {
    if ignored_tap_copy(&msg, metrics) {
        return None;
    }
    let ended = tokio::select! {
        ended = timeout(handler_timeout, node.on_message(msg.clone())) => ended,
        () = metrics.stop.over() => {
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                "the runtime stopped before a handler ended; the sender gets an error and the \
                 message is not run again"
            );
            return error_reply(
                &msg,
                AI_RUNTIME_STOPPED,
                "The AI runtime stopped before it finished this message. It may have done part of \
                 its work."
                    .to_string(),
                false,
            );
        }
    };
    match ended {
        Ok(Ok(response)) => response,
        Ok(Err(err)) => {
            metrics.handler_failures.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                error = %err,
                "handler failed; the sender gets an error and the message is not run again"
            );
            error_reply(
                &msg,
                "ai_runtime_error",
                "The AI runtime failed while processing this message.".to_string(),
                false,
            )
        }
        Err(_) => {
            metrics.handler_timeouts.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                handler_timeout_ms = handler_timeout.as_millis() as u64,
                "handler ran out of time; the sender gets an error and the message is not run again"
            );
            error_reply(
                &msg,
                "ai_runtime_timeout",
                format!(
                    "The AI runtime did not finish this message within {} s. It may have done part \
                     of its work before it stopped.",
                    handler_timeout.as_secs()
                ),
                false,
            )
        }
    }
}

/// Why a runtime with its queue full turns a turn away.
fn no_room(config: &RuntimeConfig) -> String {
    format!(
        "busy: its {} model workers are all taken and {} more messages wait for them",
        config.worker_pool_size, config.queue_capacity
    )
}

/// What tells the sender of `msg`, a turn the runtime turned away without running it, to send it
/// again later, and that sender's name; `state` says what the runtime is. A capability's result goes
/// back to its door with `NOT_TAKEN`, and a registration's to the frontdesk: the sender keeps it,
/// where the person's IO node, which gets the answer to one that runs, knows nothing of it
/// (FINDINGS A-454). Any other turn is answered `ai_runtime_busy` (`busy_reply`).
fn turned_away(msg: &Message, state: &str) -> Option<(Option<String>, Message)> {
    let refusal = if result_conversation(msg).is_some() {
        not_taken_node_busy(msg, &format!("the AI runtime is {state}"))
    } else {
        busy_reply(msg, state)?
    };
    Some((msg.routing.src_l2_name.clone(), refusal))
}

/// The answer to an LLM turn the runtime turned away without running it (FINDINGS A-257): every
/// worker busy and the queue for them full, or the runtime stopping; or, for an ED's conscious, a
/// definition that has not reached its hive yet (FINDINGS A-472, ai.generic). It is `retryable`:
/// nothing was done, and the person's IO brings the message again. The agent's entry in the
/// message's trace says it refused the turn (`busy`, docs/message-trace-v1.md §5), so the trace
/// alone tells a refusal from an answer, and cognition takes the turn out of its thread's history
/// (FINDINGS A-292). `state` completes "The AI runtime is …".
pub fn busy_reply(msg: &Message, state: &str) -> Option<Message> {
    let mut reply = error_reply(
        msg,
        CODE_AI_RUNTIME_BUSY,
        format!("The AI runtime is {state}. This message was not run; send it again later."),
        true,
    )?;
    set_reply_act(&mut reply, ["busy"]);
    Some(reply)
}

/// An AI runtime error the sender gets in place of the handler's answer, in the shape of every one
/// (`type`, `code`, `message`, `retryable`). A message whose handler failed or ran out of time is
/// not `retryable`: the handler may have acted before it stopped. A `system` or `admin` request gets
/// none: its caller waits for a named answer and reports its own timeout, and answering a router
/// notice (`UNREACHABLE`) could bounce.
fn error_reply(msg: &Message, code: &str, message: String, retryable: bool) -> Option<Message> {
    let kind = msg.meta.msg_type.as_str();
    if is_system_kind(kind) || kind.eq_ignore_ascii_case("admin") {
        return None;
    }
    Some(build_reply_message_runtime_src(
        msg,
        json!({
            "type": "error",
            "code": code,
            "message": message,
            "retryable": retryable
        }),
    ))
}

async fn execute_with_retry<T, F, Fut>(
    mut op: F,
    retry_policy: &RetryPolicy,
    stage: &str,
    metrics: Arc<RuntimeMetrics>,
) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let max_attempts = retry_policy.max_attempts.max(1);
    let mut backoff = retry_policy.initial_backoff;

    for attempt in 1..=max_attempts {
        match op().await {
            Ok(value) => return Ok(value),
            Err(err) => {
                let is_last = attempt == max_attempts;
                if !err.is_recoverable() {
                    return Err(err);
                }
                if is_last {
                    tracing::warn!(
                        stage = stage,
                        attempts = max_attempts,
                        error = %err,
                        "recoverable error exhausted retry policy"
                    );
                    return Err(AiSdkError::RecoverableExhausted(format!(
                        "{stage} failed after {max_attempts} attempts: {err}"
                    )));
                }
                tracing::debug!(
                    stage = stage,
                    attempt = attempt,
                    next_backoff_ms = backoff.as_millis() as u64,
                    error = %err,
                    "recoverable error, retrying"
                );
                metrics.retry_attempts.fetch_add(1, Ordering::Relaxed);
                sleep(backoff).await;
                backoff = std::cmp::min(backoff.saturating_mul(2), retry_policy.max_backoff);
            }
        }
    }

    Err(AiSdkError::Protocol(
        "retry loop ended unexpectedly".to_string(),
    ))
}

/// The periodic `ai runtime metrics` line, after the lines that name what the lanes turned away
/// since their last one (`log_refusals_since_last_line`).
async fn metrics_loop(metrics: Arc<RuntimeMetrics>, interval: Duration) {
    let mut ticker = tokio::time::interval(interval);
    loop {
        ticker.tick().await;
        metrics.log_refusals_since_last_line();
        let snapshot = metrics.snapshot();
        tracing::info!(
            read_messages = snapshot.read_messages,
            idle_read_timeouts = snapshot.idle_read_timeouts,
            reconnect_events = snapshot.reconnect_events,
            reconnect_wait_cycles = snapshot.reconnect_wait_cycles,
            enqueued_messages = snapshot.enqueued_messages,
            processed_messages = snapshot.processed_messages,
            responses_sent = snapshot.responses_sent,
            handler_failures = snapshot.handler_failures,
            handler_timeouts = snapshot.handler_timeouts,
            recoverable_exhausted = snapshot.recoverable_exhausted,
            fatal_errors = snapshot.fatal_errors,
            retry_attempts = snapshot.retry_attempts,
            tap_copies_ignored = snapshot.tap_copies_ignored,
            turns_queued = snapshot.turns_queued,
            turns_waiting = snapshot.turns_waiting,
            turns_running = snapshot.turns_running,
            direct_running = snapshot.direct_running,
            turns_refused = snapshot.turns_refused,
            direct_dropped = snapshot.direct_dropped,
            busy_answers_dropped = snapshot.busy_answers_dropped,
            replies_too_large = snapshot.replies_too_large,
            "ai runtime metrics"
        );
    }
}

fn map_rpc_err(err: RpcError) -> AiSdkError {
    match err {
        RpcError::Node(node) => AiSdkError::Node(node),
        RpcError::Disconnected => AiSdkError::Node(NodeError::Disconnected),
        other => AiSdkError::Protocol(format!("router dispatcher error: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use async_trait::async_trait;
    use fluxbee_sdk::protocol::{build_unreachable, Destination, Meta, Routing};
    use fluxbee_sdk::rpc::build_not_taken;
    use serde_json::Value;
    use tokio::sync::{oneshot, watch};

    use super::*;

    enum Outcome {
        TooSlow,
        Fails,
        Answers,
    }

    struct CountingNode {
        outcome: Outcome,
        calls: AtomicUsize,
    }

    impl CountingNode {
        fn new(outcome: Outcome) -> Self {
            Self {
                outcome,
                calls: AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl AiNode for CountingNode {
        async fn on_message(&self, msg: Message) -> Result<Option<Message>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match self.outcome {
                Outcome::TooSlow => {
                    sleep(Duration::from_secs(5)).await;
                    Ok(None)
                }
                // Recoverable: the runtime used to run the message again for it.
                Outcome::Fails => Err(AiSdkError::Node(NodeError::Disconnected)),
                Outcome::Answers => Ok(Some(build_reply_message_runtime_src(
                    &msg,
                    json!({"type": "text", "content": "done"}),
                ))),
            }
        }
    }

    fn message(msg_type: &str) -> Message {
        Message {
            routing: Routing {
                src: "IO.slack.main@motherbee".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast("AI.sales@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-1".to_string(),
            },
            meta: Meta {
                msg_type: msg_type.to_string(),
                thread_id: Some("thread-1".to_string()),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "publish my page"}),
        }
    }

    const SHORT: Duration = Duration::from_millis(50);

    #[test]
    fn a_reply_names_its_requester_and_the_option_the_agent_chose() {
        let mut response = message("user");
        response.meta.context = Some(json!({
            "evaluation": {"reply": "I'm passing you to the team", "option": " handover ", "params": {}}
        }));
        let note = reply_trace_note(Some("WF.ventas@worker1"), &mut response);
        assert_eq!(note.to.as_deref(), Some("WF.ventas@worker1"));
        assert_eq!(note.act, ["handover"]);

        response.meta.context = None;
        let note = reply_trace_note(None, &mut response);
        assert_eq!(note, TraceNote::default());

        // What the node noted it did comes first, and never goes out in the reply.
        crate::message::set_reply_act(&mut response, ["identity_assigned", "registered"]);
        let note = reply_trace_note(Some("IO.slack@motherbee"), &mut response);
        assert_eq!(note.act, ["identity_assigned", "registered"]);
        assert_eq!(response.meta.context, Some(json!({})));
    }

    /// An answer names the agent as its writer, in place of the request's (docs/cognition-hands-v1.md
    /// §5); a control answer names none.
    #[test]
    fn an_answer_names_the_agent_as_its_writer() {
        let mut response = message("user");
        response.meta.context =
            Some(json!({"writer": {"ilk": "ilk:ana", "name": "Ana"}, "trace": []}));
        stamp_reply(
            &mut response,
            "uuid-sales",
            "AI.sales@worker1",
            Some("ilk:sales"),
            None,
        );
        assert_eq!(response.routing.src, "uuid-sales");
        assert_eq!(response.meta.src_ilk.as_deref(), Some("ilk:sales"));
        assert_eq!(
            message_writer::writer_of(response.meta.context.as_ref()),
            Some(Writer::new(Some("ilk:sales"), Some("AI.sales@worker1")))
        );
        assert!(response.meta.context.as_ref().unwrap()["trace"].is_array());

        // With no ILK of its own, the agent names its node.
        let mut response = message("user");
        stamp_reply(&mut response, "uuid-sales", "AI.sales@worker1", None, None);
        assert_eq!(
            message_writer::writer_of(response.meta.context.as_ref()),
            Some(Writer::new(None, Some("AI.sales@worker1")))
        );

        let mut control = message("system");
        stamp_reply(
            &mut control,
            "uuid-sales",
            "AI.sales@worker1",
            Some("ilk:sales"),
            None,
        );
        assert_eq!(control.meta.context, None);

        // A message between EDs is the ED's, which the receiver names
        // (docs/digital-executive-v1-layer-3.md, step 3's build).
        let mut between = message("user");
        between.meta.context = Some(json!({"between_eds": {"kind": "consult"}}));
        stamp_reply(
            &mut between,
            "uuid-sales",
            "AI.sales@worker1",
            Some("ilk:sales"),
            Some("ilk:laura"),
        );
        assert_eq!(between.meta.src_ilk.as_deref(), Some("ilk:laura"));
        assert_eq!(
            message_writer::writer_of(between.meta.context.as_ref()),
            Some(Writer::new(Some("ilk:laura"), None))
        );
    }

    /// The contract, changed on purpose (docs/digital-executive-v1-stage-2.md §6.1): a reply
    /// carries its agent's own ILK, or the person its config names and identity confirms, never
    /// one copied from the message. A person stamps only a solution reply with no `src_ilk`; the
    /// writer stays the agent, and a control reply keeps the agent's own ILK.
    #[test]
    fn a_reply_carries_its_agents_own_ilk_or_the_person_identity_confirms_never_the_messages() {
        // A person's turn to Laura's conscious, through her IO: the person wrote it, and the IO
        // stamped Laura as its `dst_ilk`.
        let mut turn = message("user");
        turn.meta.src_ilk = Some("ilk:writer".to_string());
        turn.meta.dst_ilk = Some("ilk:laura".to_string());
        let reply_to = |turn: &Message| {
            build_reply_message_runtime_src(turn, json!({"type": "text", "content": "hi"}))
        };
        let stamp = |reply: &mut Message, speaks_as: Option<&str>| {
            stamp_reply(
                reply,
                "uuid-conscious",
                "AI.laura@worker1",
                Some("ilk:conscious"),
                speaks_as,
            );
        };

        // No person in the config, or one identity does not confirm: the agent's own ILK, as
        // before, and never the `dst_ilk` the message brought.
        let mut reply = reply_to(&turn);
        stamp(&mut reply, None);
        assert_eq!(reply.meta.src_ilk.as_deref(), Some("ilk:conscious"));
        assert_eq!(reply.meta.dst_ilk.as_deref(), Some("ilk:writer"));

        // Confirmed: the person, with the agent as the writer.
        let mut reply = reply_to(&turn);
        stamp(&mut reply, Some("ilk:laura"));
        assert_eq!(reply.meta.src_ilk.as_deref(), Some("ilk:laura"));
        assert_eq!(reply.meta.dst_ilk.as_deref(), Some("ilk:writer"));
        assert_eq!(
            message_writer::writer_of(reply.meta.context.as_ref()),
            Some(Writer::new(Some("ilk:conscious"), Some("AI.laura@worker1")))
        );

        // A message that names another person as its `dst_ilk` chooses nothing: the reply carries
        // the person identity confirms, or the agent.
        let mut forged = turn.clone();
        forged.meta.dst_ilk = Some("ilk:the-boss".to_string());
        for speaks_as in [None, Some("ilk:laura")] {
            let mut reply = reply_to(&forged);
            stamp(&mut reply, speaks_as);
            assert_ne!(reply.meta.src_ilk.as_deref(), Some("ilk:the-boss"));
            assert_eq!(
                reply.meta.src_ilk.as_deref(),
                Some(speaks_as.unwrap_or("ilk:conscious"))
            );
        }

        // A reply whose node set its `src_ilk` keeps it.
        let mut reply = reply_to(&turn);
        reply.meta.src_ilk = Some("ilk:set-by-the-node".to_string());
        stamp(&mut reply, Some("ilk:laura"));
        assert_eq!(reply.meta.src_ilk.as_deref(), Some("ilk:set-by-the-node"));

        // A control reply keeps the agent's own ILK, and names no writer.
        let mut control = message("system");
        stamp(&mut control, Some("ilk:laura"));
        assert_eq!(control.meta.src_ilk.as_deref(), Some("ilk:conscious"));
        assert_eq!(control.meta.context, None);
    }

    /// What a reply carries follows the runtime's last check (`SpeaksAsCheck`): the person while
    /// identity confirms it, the agent's own ILK before any check (no person in the config) and
    /// once identity stops confirming it.
    #[tokio::test]
    async fn the_reply_reads_the_last_check_of_the_person() {
        let (sent, mut replies) = mpsc::unbounded_channel();
        let writer = TestWriter::new(sent);
        let metrics = Arc::new(RuntimeMetrics::default());
        let config = RuntimeConfig {
            self_ilk_id: Some("ilk:conscious".to_string()),
            speaks_as: Some("ilk:laura".to_string()),
            ..RuntimeConfig::default()
        };
        let mut turn = message("user");
        turn.meta.src_ilk = Some("ilk:writer".to_string());
        async fn reply_src_ilk(
            writer: &TestWriter,
            replies: &mut mpsc::UnboundedReceiver<Message>,
            config: &RuntimeConfig,
            metrics: &Arc<RuntimeMetrics>,
            turn: &Message,
        ) -> Option<String> {
            let reply =
                build_reply_message_runtime_src(turn, json!({"type": "text", "content": "hi"}));
            send_reply(
                writer.clone(),
                Some("IO.wapp.laura@worker1".to_string()),
                reply,
                config.clone(),
                metrics.clone(),
            )
            .await
            .expect("sent");
            replies.recv().await.expect("a reply").meta.src_ilk
        }
        assert_eq!(
            reply_src_ilk(&writer, &mut replies, &config, &metrics, &turn)
                .await
                .as_deref(),
            Some("ilk:conscious")
        );
        let now = Instant::now();
        metrics.speaks_as.record(
            "AI.laura@worker1",
            "ilk:laura",
            Ok("ilk:laura".to_string()),
            now,
        );
        assert_eq!(
            reply_src_ilk(&writer, &mut replies, &config, &metrics, &turn)
                .await
                .as_deref(),
            Some("ilk:laura")
        );
        metrics.speaks_as.record(
            "AI.laura@worker1",
            "ilk:laura",
            Err("the relation was cleared".to_string()),
            now,
        );
        assert_eq!(
            reply_src_ilk(&writer, &mut replies, &config, &metrics, &turn)
                .await
                .as_deref(),
            Some("ilk:conscious")
        );

        // The node's status says why, beside the load.
        let load = RuntimeLoad {
            metrics: metrics.clone(),
        };
        let mut status = json!({"status": "ok", "health_state": "HEALTHY"});
        load.add_to_status(&mut status);
        assert_eq!(status["health_state"], json!("HEALTHY"));
        assert_eq!(
            status["extensions"]["speaks_as"],
            json!({"ilk": "ilk:laura", "confirmed": false, "reason": "the relation was cleared"})
        );
    }

    /// With no person in the config, the runtime reads nothing and starts no check.
    #[tokio::test]
    async fn no_person_in_the_config_starts_no_check() {
        let metrics = Arc::new(RuntimeMetrics::default());
        for speaks_as in [None, Some("  ".to_string())] {
            let config = RuntimeConfig {
                self_ilk_id: Some("ilk:conscious".to_string()),
                speaks_as,
                ..RuntimeConfig::default()
            };
            assert!(
                start_speaks_as_check(&config, Arc::from("AI.laura@worker1"), metrics.clone())
                    .is_none()
            );
        }
        assert_eq!(metrics.speaks_as.status(), None);
        let load = RuntimeLoad { metrics };
        assert_eq!(load.speaks_as(), None);
    }

    #[tokio::test]
    async fn a_handler_out_of_time_is_answered_with_an_error_and_never_run_again() {
        let node = CountingNode::new(Outcome::TooSlow);
        let metrics = RuntimeMetrics::default();

        let reply = run_handler(&node, message("user"), SHORT, &metrics)
            .await
            .expect("the sender gets an answer");

        assert_eq!(node.calls(), 1);
        assert_eq!(metrics.handler_timeouts.load(Ordering::Relaxed), 1);
        assert_eq!(reply.payload["type"], json!("error"));
        assert_eq!(reply.payload["code"], json!("ai_runtime_timeout"));
        assert_eq!(reply.payload["retryable"], json!(false));
        assert!(matches!(
            reply.routing.dst,
            Destination::Unicast(ref dst) if dst == "IO.slack.main@motherbee"
        ));
        assert_eq!(reply.meta.thread_id.as_deref(), Some("thread-1"));
    }

    #[tokio::test]
    async fn a_failed_handler_is_answered_once_even_for_a_recoverable_error() {
        let node = CountingNode::new(Outcome::Fails);
        let metrics = RuntimeMetrics::default();

        let reply = run_handler(&node, message("user"), SHORT, &metrics)
            .await
            .expect("the sender gets an answer");

        assert_eq!(node.calls(), 1);
        assert_eq!(metrics.handler_failures.load(Ordering::Relaxed), 1);
        assert_eq!(reply.payload["code"], json!("ai_runtime_error"));
        assert_eq!(reply.payload["retryable"], json!(false));
    }

    #[tokio::test]
    async fn a_control_request_whose_handler_fails_gets_no_error_answer() {
        for kind in ["system", "admin"] {
            let node = CountingNode::new(Outcome::TooSlow);
            let metrics = RuntimeMetrics::default();
            assert!(run_handler(&node, message(kind), SHORT, &metrics)
                .await
                .is_none());
            assert_eq!(node.calls(), 1);
        }
    }

    /// FINDINGS A-248: a tap copy is there to be observed. Whatever its kind, the handler never runs
    /// for it (no model, no tool, no control verb) and nothing answers it, not even with an error.
    #[tokio::test]
    async fn a_tap_copy_is_neither_handled_nor_answered() {
        for kind in ["user", "system", "admin"] {
            for outcome in [Outcome::Answers, Outcome::Fails] {
                let node = CountingNode::new(outcome);
                let metrics = RuntimeMetrics::default();
                let mut copy = message(kind);
                copy.routing.src_l2_name = Some("IO.slack.main@motherbee".to_string());
                copy.meta.via_tap = true;

                assert!(
                    run_handler(&node, copy, SHORT, &metrics).await.is_none(),
                    "{kind}"
                );
                assert_eq!(node.calls(), 0, "{kind}");
                assert_eq!(metrics.handler_failures.load(Ordering::Relaxed), 0);
            }
        }
        // The same message, not a copy, is answered.
        let node = CountingNode::new(Outcome::Answers);
        let metrics = RuntimeMetrics::default();
        assert!(run_handler(&node, message("user"), SHORT, &metrics)
            .await
            .is_some());
        assert_eq!(node.calls(), 1);
    }

    /// A-248's review: each tap copy the runtime leaves alone counts in `tap_copies_ignored`, which
    /// the periodic metrics line shows (the copy's own line is at debug, below the nodes' level); a
    /// message that is not a copy does not.
    #[tokio::test]
    async fn the_tap_copies_the_runtime_ignores_are_counted() {
        let node = CountingNode::new(Outcome::Answers);
        let metrics = RuntimeMetrics::default();
        for kind in ["user", "system", "user"] {
            let mut copy = message(kind);
            copy.meta.via_tap = true;
            assert!(run_handler(&node, copy, SHORT, &metrics).await.is_none());
        }
        assert!(run_handler(&node, message("user"), SHORT, &metrics)
            .await
            .is_some());

        assert_eq!(metrics.tap_copies_ignored.load(Ordering::Relaxed), 3);
        assert_eq!(metrics.snapshot().tap_copies_ignored, 3);
        assert_eq!(node.calls(), 1);
    }

    #[tokio::test]
    async fn a_handler_answer_goes_out_as_it_is() {
        let node = CountingNode::new(Outcome::Answers);
        let metrics = RuntimeMetrics::default();

        let reply = run_handler(&node, message("user"), SHORT, &metrics)
            .await
            .expect("answer");

        assert_eq!(reply.payload["content"], Value::from("done"));
        assert_eq!(metrics.handler_failures.load(Ordering::Relaxed), 0);
        assert_eq!(metrics.handler_timeouts.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn the_default_handler_timeout_fits_a_whole_tool_loop() {
        let model_calls = DEFAULT_MAX_TURNS as u32 + 1;
        assert!(DEFAULT_HANDLER_TIMEOUT >= MODEL_CALL_TIMEOUT * model_calls + TOOL_TIME_ALLOWANCE);
        assert_eq!(
            RuntimeConfig::default().handler_timeout,
            DEFAULT_HANDLER_TIMEOUT
        );
        // The bounds the docs give: 5 min per model call, 47 min per message.
        assert_eq!(MODEL_CALL_TIMEOUT, Duration::from_secs(5 * 60));
        assert_eq!(DEFAULT_HANDLER_TIMEOUT, Duration::from_secs(47 * 60));
    }

    // FINDINGS A-257: the lanes.

    /// The largest frame the tests' writer takes: as the SDK's `send_traced` refuses one over
    /// `MAX_FRAME_SIZE` (128 KiB), it refuses a reply that serializes to more, before it goes.
    const TEST_FRAME_MAX: usize = 4_096;

    /// The name the runtime's node goes by in the tests (`TestWriter::full_name`).
    const TEST_NODE_NAME: &str = "SY.frontdesk.gov@motherbee";

    /// SY.timer of the test node's hive, and its uuid.
    const TEST_TIMER: &str = "SY.timer@motherbee";
    const TEST_TIMER_UUID: &str = "uuid-of-sy-timer";

    /// The answers the runtime sends, handed to the test, with the trace note each went with. A
    /// reply over `max_frame` is refused as the SDK refuses a frame too large
    /// (`NodeError::MessageTooLarge`), and nothing goes.
    #[derive(Clone)]
    struct TestWriter {
        sent: mpsc::UnboundedSender<Message>,
        notes: Arc<Mutex<Vec<(String, TraceNote)>>>,
        max_frame: usize,
        /// Whether the router's link is up.
        link: Arc<watch::Sender<bool>>,
    }

    impl TestWriter {
        fn new(sent: mpsc::UnboundedSender<Message>) -> Self {
            Self {
                sent,
                notes: Arc::default(),
                max_frame: TEST_FRAME_MAX,
                link: Arc::new(watch::Sender::new(true)),
            }
        }
    }

    #[async_trait]
    impl ReplyWriter for TestWriter {
        fn uuid(&self) -> &str {
            "uuid-of-the-frontdesk"
        }

        fn full_name(&self) -> Arc<str> {
            Arc::from(TEST_NODE_NAME)
        }

        fn is_connected(&self) -> bool {
            *self.link.borrow()
        }

        async fn wait_connected(&self) {
            let mut link = self.link.subscribe();
            let _ = link.wait_for(|up| *up).await;
        }

        async fn send_traced(
            &self,
            msg: Message,
            note: TraceNote,
        ) -> std::result::Result<(), NodeError> {
            let size = serde_json::to_vec(&msg)?.len();
            if size > self.max_frame {
                return Err(NodeError::MessageTooLarge {
                    size,
                    max: self.max_frame,
                });
            }
            self.notes
                .lock()
                .unwrap()
                .push((msg.routing.trace_id.clone(), note));
            let _ = self.sent.send(msg);
            Ok(())
        }
    }

    /// A node as the frontdesk is to its runtime: an LLM turn holds its worker until the test lets
    /// one go (the earliest first), and a status request or a handoff is answered at once, unless
    /// its trace id starts with `held`: that one holds its place until the test lets it go
    /// (`let_held_go`). An answer to a message whose trace id starts with `big` is larger than a
    /// frame (`TEST_FRAME_MAX`), and a turn whose trace id starts with `panic` panics. It notes the
    /// order its handler starts each message in, by trace id. On a node whose config names the
    /// person it speaks as (`conscious`), as on ai.generic, a task's fire is a turn whose answer
    /// (`build_task_answer`) is its trace id, or an error for one whose trace id starts with
    /// `error`.
    struct GatedNode {
        started: std::sync::Mutex<Vec<String>>,
        turns: tokio::sync::Semaphore,
        held: tokio::sync::Semaphore,
        conscious: bool,
        /// What it was told is lost (`on_lost`): each message's trace id and why.
        lost: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl GatedNode {
        fn new() -> Self {
            Self {
                started: std::sync::Mutex::new(Vec::new()),
                turns: tokio::sync::Semaphore::new(0),
                held: tokio::sync::Semaphore::new(0),
                conscious: false,
                lost: std::sync::Mutex::new(Vec::new()),
            }
        }

        /// The node a runtime on `config` runs: a conscious when the config names the person it
        /// speaks as.
        fn for_config(config: &RuntimeConfig) -> Self {
            Self {
                conscious: configured_person(config.speaks_as.as_deref()).is_some(),
                ..Self::new()
            }
        }

        fn started(&self) -> Vec<String> {
            self.started.lock().unwrap().clone()
        }

        fn lost(&self) -> Vec<(String, String)> {
            self.lost.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl AiNode for GatedNode {
        async fn on_lost(&self, lost: Message, why: &str) {
            self.lost
                .lock()
                .unwrap()
                .push((lost.routing.trace_id, why.to_string()));
        }

        async fn on_message(&self, msg: Message) -> Result<Option<Message>> {
            self.started
                .lock()
                .unwrap()
                .push(msg.routing.trace_id.clone());
            let held = msg.routing.trace_id.starts_with("held");
            let big = msg.routing.trace_id.starts_with("big");
            if self.conscious && task_fire_of(&msg, TEST_NODE_NAME).is_some() {
                self.turns.acquire().await.unwrap().forget();
                let payload = if msg.routing.trace_id.starts_with("error") {
                    json!({"type": "error", "code": "ai_runtime_error", "retryable": false})
                } else {
                    json!({"type": "text", "content": msg.routing.trace_id})
                };
                return Ok(Some(crate::tasks::build_task_answer(&msg, payload)));
            }
            if is_system_kind(&msg.meta.msg_type) {
                if held {
                    self.held.acquire().await.unwrap().forget();
                }
                let status = if big {
                    json!({"status": "ok", "catalog": "x".repeat(TEST_FRAME_MAX)})
                } else {
                    json!({"status": "ok"})
                };
                let mut answer = build_reply_message_runtime_src(&msg, status);
                answer.meta.msg = Some("NODE_STATUS_GET_RESPONSE".to_string());
                return Ok(Some(answer));
            }
            if msg.meta.msg.as_deref() == Some(FRONTDESK_HANDOFF) {
                if held {
                    self.held.acquire().await.unwrap().forget();
                }
                return Ok(Some(build_reply_message_runtime_src(
                    &msg,
                    json!({"type": "frontdesk_result", "status": "ok"}),
                )));
            }
            self.turns.acquire().await.unwrap().forget();
            assert!(
                !msg.routing.trace_id.starts_with("panic"),
                "a handler that panics"
            );
            let content = if big {
                "x".repeat(TEST_FRAME_MAX)
            } else {
                msg.routing.trace_id.clone()
            };
            let mut answer =
                build_reply_message_runtime_src(&msg, json!({"type": "text", "content": content}));
            // A WF's menu answer, as `set_reply_evaluation` gives it, and what the node did.
            set_reply_act(&mut answer, ["answered"]);
            let mut context = answer.meta.context.take().unwrap_or_else(|| json!({}));
            context["evaluation"] = json!({"reply": "done", "option": "handover", "params": {}});
            answer.meta.context = Some(context);
            Ok(Some(answer))
        }
    }

    struct Harness {
        node: Arc<GatedNode>,
        metrics: Arc<RuntimeMetrics>,
        to_runtime: mpsc::Sender<Message>,
        answers: mpsc::UnboundedReceiver<Message>,
        notes: Arc<Mutex<Vec<(String, TraceNote)>>>,
        link: Arc<watch::Sender<bool>>,
        /// Asks the runtime to stop.
        stop: Option<oneshot::Sender<()>>,
        /// How the dispatch loop ended, once it did.
        ended: JoinHandle<Result<Ended>>,
    }

    impl Harness {
        /// The dispatch loop of `run_with_config`, on `config`, with the test as its router.
        fn start(config: RuntimeConfig) -> Self {
            Self::start_with_identity(config, None)
        }

        /// `start`, with `identity` as the node's hive's identity in place of its SHM.
        fn start_with_identity(config: RuntimeConfig, identity: Option<IdentityRead>) -> Self {
            let node = Arc::new(GatedNode::for_config(&config));
            let metrics = Arc::new(RuntimeMetrics::default());
            let (sent, answers) = mpsc::unbounded_channel();
            let (to_runtime, mut rx) = mpsc::channel(DISPATCH_CHANNEL_CAPACITY);
            let writer = TestWriter::new(sent);
            let notes = writer.notes.clone();
            let link = writer.link.clone();
            let mut lanes = Lanes::new(node.clone(), writer, config, metrics.clone());
            if let Some(identity) = identity {
                lanes.identity = identity;
            }
            let (stop, asked) = oneshot::channel();
            let ended = tokio::spawn(async move {
                let mut reader = tokio::spawn(std::future::pending::<Result<()>>());
                let asked = async {
                    let _ = asked.await;
                };
                dispatch(&mut lanes, &mut rx, &mut reader, asked).await
            });
            Self {
                node,
                metrics,
                to_runtime,
                answers,
                notes,
                link,
                stop: Some(stop),
                ended,
            }
        }

        /// Asks the runtime to stop, and waits until it has begun.
        async fn ask_to_stop(&mut self) {
            self.stop.take().expect("asked once").send(()).unwrap();
            self.metrics.stop.begun().await;
        }

        /// How the runtime ended, within a minute.
        async fn ended(&mut self) -> Ended {
            timeout(Duration::from_secs(60), &mut self.ended)
                .await
                .expect("the runtime ends")
                .expect("with no panic")
                .expect("with no error")
        }

        /// The load the node reads for its status (FINDINGS A-290).
        fn load(&self) -> RuntimeLoad {
            RuntimeLoad {
                metrics: self.metrics.clone(),
            }
        }

        /// The load once `settled` holds of it: a task that sent its answer is settled by the
        /// dispatch loop just after.
        async fn load_until(
            &self,
            settled: impl Fn(&RuntimeLoadSnapshot) -> bool,
        ) -> RuntimeLoadSnapshot {
            for _ in 0..100 {
                let load = self.load().snapshot().expect("the runtime runs");
                if settled(&load) {
                    return load;
                }
                sleep(Duration::from_millis(10)).await;
            }
            panic!("the load never settled: {:?}", self.load().snapshot());
        }

        /// The note the answer under `trace_id` went with.
        fn note_of(&self, trace_id: &str) -> TraceNote {
            self.notes
                .lock()
                .unwrap()
                .iter()
                .find(|(id, _)| id == trace_id)
                .map(|(_, note)| note.clone())
                .expect("an answer went under that trace")
        }

        async fn send(&self, msg: Message) {
            self.to_runtime.send(msg).await.expect("the runtime reads");
        }

        /// The next answer, which comes at once (paused time moves only when nothing else can).
        async fn answer(&mut self) -> Message {
            timeout(Duration::from_secs(5), self.answers.recv())
                .await
                .expect("an answer at once")
                .expect("the runtime runs")
        }

        async fn no_answer(&mut self) {
            if let Ok(answer) = timeout(Duration::from_secs(5), self.answers.recv()).await {
                panic!("no answer was due, got {answer:?}");
            }
        }

        /// Waits until the node has started `count` messages.
        async fn started(&self, count: usize) -> Vec<String> {
            for _ in 0..100 {
                let started = self.node.started();
                if started.len() >= count {
                    return started;
                }
                sleep(Duration::from_millis(10)).await;
            }
            panic!("the node started {:?}", self.node.started());
        }

        fn let_turns_go(&self, count: usize) {
            self.node.turns.add_permits(count);
        }

        fn let_held_go(&self, count: usize) {
            self.node.held.add_permits(count);
        }
    }

    fn turn(id: &str) -> Message {
        let mut msg = message("user");
        msg.routing.trace_id = id.to_string();
        msg.routing.src_l2_name = Some("IO.slack.main@motherbee".to_string());
        msg.meta.thread_id = Some(format!("thread-{id}"));
        msg.payload = json!({"type": "text", "content": id});
        msg
    }

    fn status_request(id: &str) -> Message {
        let mut msg = message("system");
        msg.routing.trace_id = id.to_string();
        msg.routing.src_l2_name = Some("SY.orchestrator@motherbee".to_string());
        msg.meta.msg = Some("NODE_STATUS_GET".to_string());
        msg.meta.thread_id = None;
        msg.payload = json!({});
        msg
    }

    fn handoff(id: &str) -> Message {
        let mut msg = message("user");
        msg.routing.trace_id = id.to_string();
        msg.routing.src_l2_name = Some("IO.api.shop@motherbee".to_string());
        msg.meta.msg = Some(FRONTDESK_HANDOFF.to_string());
        msg.meta.thread_id = None;
        msg.payload = json!({
            "type": "frontdesk_handoff",
            "schema_version": 1,
            "operation": "complete_registration",
            "subject": {"display_name": "Ana", "email": "ana@example.com"}
        });
        msg
    }

    fn ids(answers: &[Message]) -> Vec<&str> {
        answers
            .iter()
            .map(|answer| answer.routing.trace_id.as_str())
            .collect()
    }

    /// FINDINGS A-257: with all 4 workers on LLM turns, the frontdesk's status request and an IO
    /// node's handoff are answered at once, where they waited for a turn to end.
    #[tokio::test(start_paused = true)]
    async fn a_status_request_and_a_handoff_are_answered_while_every_worker_runs_a_turn() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        for id in ["turn-1", "turn-2", "turn-3", "turn-4"] {
            runtime.send(turn(id)).await;
        }
        // A node with free workers runs each turn as it comes.
        assert_eq!(
            runtime.started(4).await,
            ["turn-1", "turn-2", "turn-3", "turn-4"]
        );

        runtime.send(status_request("status")).await;
        runtime.send(handoff("handoff")).await;
        let answers = [runtime.answer().await, runtime.answer().await];
        let mut answered = ids(&answers);
        answered.sort_unstable();
        assert_eq!(answered, ["handoff", "status"]);
        let status = answers
            .iter()
            .find(|answer| answer.routing.trace_id == "status")
            .unwrap();
        assert_eq!(status.meta.msg.as_deref(), Some("NODE_STATUS_GET_RESPONSE"));
        assert_eq!(status.routing.src, "uuid-of-the-frontdesk");
        let handoff = answers
            .iter()
            .find(|answer| answer.routing.trace_id == "handoff")
            .unwrap();
        assert_eq!(handoff.payload["type"], json!("frontdesk_result"));
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 0);

        // The turns were never held up, and end in their order.
        for id in ["turn-1", "turn-2", "turn-3", "turn-4"] {
            runtime.let_turns_go(1);
            assert_eq!(runtime.answer().await.routing.trace_id, id);
        }
    }

    /// Turns start in the order they came, at most `worker_pool_size` at once, whatever runs
    /// without the model between them.
    #[tokio::test(start_paused = true)]
    async fn turns_start_in_the_order_they_came() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 2,
            queue_capacity: 8,
            ..RuntimeConfig::default()
        });
        for id in ["turn-1", "turn-2", "turn-3"] {
            runtime.send(turn(id)).await;
        }
        runtime.send(status_request("status")).await;
        for id in ["turn-4", "turn-5", "turn-6"] {
            runtime.send(turn(id)).await;
        }
        assert_eq!(runtime.answer().await.routing.trace_id, "status");
        assert_eq!(runtime.started(3).await, ["turn-1", "turn-2", "status"]);
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 4);
        assert_eq!(runtime.metrics.turns_waiting.load(Ordering::Relaxed), 4);

        // Each turn that ends gives its worker to the turn that came first of those that wait.
        for (count, (ended, next)) in [
            ("turn-1", "turn-3"),
            ("turn-2", "turn-4"),
            ("turn-3", "turn-5"),
            ("turn-4", "turn-6"),
        ]
        .into_iter()
        .enumerate()
        {
            runtime.let_turns_go(1);
            assert_eq!(runtime.answer().await.routing.trace_id, ended);
            let started = runtime.started(4 + count).await;
            assert_eq!(started.len(), 4 + count);
            assert_eq!(started.last().map(String::as_str), Some(next));
            runtime.no_answer().await;
        }
        for id in ["turn-5", "turn-6"] {
            runtime.let_turns_go(1);
            assert_eq!(runtime.answer().await.routing.trace_id, id);
        }
        assert_eq!(
            runtime.node.started(),
            ["turn-1", "turn-2", "status", "turn-3", "turn-4", "turn-5", "turn-6"]
        );
        assert_eq!(runtime.metrics.turns_waiting.load(Ordering::Relaxed), 0);
    }

    /// The bound on what waits: with every worker busy and the queue full, a turn is answered
    /// `ai_runtime_busy` at once and never run; those that wait run in their order.
    #[tokio::test(start_paused = true)]
    async fn a_turn_past_the_queue_is_answered_busy_and_never_run() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 2,
            ..RuntimeConfig::default()
        });
        for id in ["turn-1", "turn-2", "turn-3", "turn-4"] {
            runtime.send(turn(id)).await;
        }

        let busy = runtime.answer().await;
        assert_eq!(busy.routing.trace_id, "turn-4");
        assert_eq!(busy.payload["type"], json!("error"));
        assert_eq!(busy.payload["code"], json!("ai_runtime_busy"));
        assert_eq!(busy.payload["retryable"], json!(true));
        assert!(matches!(
            busy.routing.dst,
            Destination::Unicast(ref dst) if dst == "IO.slack.main@motherbee"
        ));
        assert_eq!(busy.meta.thread_id.as_deref(), Some("thread-turn-4"));
        assert_eq!(busy.routing.src, "uuid-of-the-frontdesk");
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 1);
        assert_eq!(runtime.metrics.turns_waiting.load(Ordering::Relaxed), 2);
        runtime.no_answer().await;

        runtime.let_turns_go(3);
        let answers = [
            runtime.answer().await,
            runtime.answer().await,
            runtime.answer().await,
        ];
        assert_eq!(ids(&answers), ["turn-1", "turn-2", "turn-3"]);
        assert_eq!(runtime.node.started(), ["turn-1", "turn-2", "turn-3"]);
        runtime.no_answer().await;

        // As the workers drain, turns are taken again.
        runtime.send(turn("turn-5")).await;
        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-5");
    }

    const ED: &str = "ilk:7a1f0c3e-1111-4c2b-9d3e-0123456789ab";
    const CONSCIOUS: &str = "ilk:7a1f0c3e-3333-4c2b-9d3e-0123456789ab";
    const PERSON: &str = "ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab";
    const ACME: &str = "tnt:00000000-0000-4000-8000-00000000000a";
    const DOOR: &str = "WF.billing.ed4qm7k2xa@worker1";

    /// The identity of the ED's hive: its conscious, and the door of one capability of the ED.
    fn ed_identity() -> IdentityRead {
        let entry =
            |ilk_id: &str, node: &str, work_role: &str| fluxbee_sdk::identity::IdentityIlkOption {
                ilk_id: ilk_id.to_string(),
                tenant_id: ACME.to_string(),
                display_name: Some(node.to_string()),
                handler_node: Some(node.to_string()),
                registration_status: "complete".to_string(),
                ilk_type: "agent".to_string(),
                role_hash: None,
                skill_hashes: Vec::new(),
                handbook_hashes: Vec::new(),
                personality_hash: None,
                is_virtual: false,
                works_for: Some(ED.to_string()),
                work_role: Some(work_role.to_string()),
                document_hash: None,
            };
        Arc::new(move || {
            Ok(fluxbee_sdk::identity::IdentityIlkSnapshot {
                seq: 1,
                ilks: vec![
                    entry(CONSCIOUS, "AI.ed4qm7k2xa@worker1", "conscious"),
                    entry(
                        "ilk:00000000-0000-4000-8000-000000000001",
                        DOOR,
                        "capability",
                    ),
                ],
            })
        })
    }

    /// A door's `notify`: a capability's result for the person's conversation, from `sender`.
    fn result_turn(id: &str, sender: &str, io_node: &str) -> Message {
        let mut msg = turn(id);
        msg.routing.src = format!("uuid-of-{sender}");
        msg.routing.src_l2_name = Some(sender.to_string());
        msg.meta.src_ilk = Some("ilk:00000000-0000-4000-8000-000000000001".to_string());
        msg.meta.context = Some(json!({
            "capability_result": {
                "request_id": format!("req-{id}"),
                "capability": sender,
                "status": "done",
                "result": {"state": "paid"},
                "conversation": {
                    "thread_id": "thread-of-ana",
                    "person_ilk": PERSON,
                    "io_node": io_node,
                    "ich": "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab",
                    "channel": "whatsapp",
                    "takes_answer": true
                }
            }
        }));
        msg
    }

    /// docs/digital-executive-v1-stage-3.md §6.1: a result from one of the ED's capabilities runs in
    /// the person's conversation and its answer goes to the person's IO node as the ED; with the ED not
    /// confirmed yet, or with no room for it, its door is told `NOT_TAKEN`, and sends it again. From any
    /// other sender the result is
    /// taken out and the message is answered as before; one from the door that does not name an IO
    /// node is neither run nor answered.
    #[tokio::test(start_paused = true)]
    async fn a_capabilitys_result_is_answered_in_its_persons_conversation_never_to_its_door() {
        let mut runtime = Harness::start_with_identity(
            RuntimeConfig {
                worker_pool_size: 1,
                queue_capacity: 1,
                self_ilk_id: Some(CONSCIOUS.to_string()),
                speaks_as: Some(ED.to_string()),
                ..RuntimeConfig::default()
            },
            Some(ed_identity()),
        );
        const IO: &str = "IO.wapp.ed4qm7k2xa@worker1";
        runtime.send(result_turn("result-early", DOOR, IO)).await;
        let early = runtime.answer().await;
        assert_not_taken(&early, "result-early", &format!("uuid-of-{DOOR}"));
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        let to_the_persons_io = |answer: &Message| {
            assert!(
                matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == IO),
                "{:?}",
                answer.routing.dst
            );
            assert_eq!(answer.meta.dst_ilk.as_deref(), Some(PERSON));
            assert_eq!(answer.meta.src_ilk.as_deref(), Some(ED));
            assert_eq!(answer.meta.thread_id.as_deref(), Some("thread-of-ana"));
            // By the connection the conversation came by, as the request carried it, and with no
            // way back in it (docs/ich-and-identifiers-v1.md §6.2).
            assert_eq!(
                answer.meta.ich.as_deref(),
                Some("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab")
            );
            let context = answer.meta.context.as_ref().expect("a context");
            assert!(context.get("io").is_none(), "{context}");
            assert!(context.get("capability_result").is_none());
        };

        runtime.send(result_turn("result-1", DOOR, IO)).await;
        runtime.let_turns_go(1);
        let answer = runtime.answer().await;
        to_the_persons_io(&answer);
        assert_eq!(runtime.note_of("result-1").to.as_deref(), Some(IO));

        // One turn runs, one waits, and the result, the third, goes back to its door.
        for id in ["held-turn", "waiting-turn"] {
            runtime.send(turn(id)).await;
        }
        runtime.send(result_turn("result-busy", DOOR, IO)).await;
        let refused = runtime.answer().await;
        assert_not_taken(&refused, "result-busy", &format!("uuid-of-{DOOR}"));
        runtime.let_turns_go(2);
        assert_eq!(
            ids(&[runtime.answer().await, runtime.answer().await]),
            ["held-turn", "waiting-turn"]
        );

        // From no capability of the ED: answered to its sender, without the result.
        runtime
            .send(result_turn("stranger", "WF.stranger@worker1", IO))
            .await;
        runtime.let_turns_go(1);
        let answer = runtime.answer().await;
        assert!(matches!(
            &answer.routing.dst,
            Destination::Unicast(dst) if dst == "uuid-of-WF.stranger@worker1"
        ));
        assert!(answer
            .meta
            .context
            .as_ref()
            .is_some_and(|context| context.get("capability_result").is_none()));

        // From the door, with a conversation that names no IO node: neither run nor answered.
        runtime.send(result_turn("odd", DOOR, DOOR)).await;
        runtime.let_turns_go(1);
        runtime.no_answer().await;
        assert!(!runtime.node.started().contains(&"odd".to_string()));
    }

    /// The frontdesk's word of how a registration ended, for the person's conversation, from
    /// `sender`: registered, or not for `reason`, asked in this conversation or in another.
    fn registration_turn(
        id: &str,
        sender: &str,
        reason: Option<&str>,
        asked_here: bool,
    ) -> Message {
        let mut msg = turn(id);
        msg.routing.src = format!("uuid-of-{sender}");
        msg.routing.src_l2_name = Some(sender.to_string());
        msg.meta.msg = Some("registration_result".to_string());
        msg.meta.dst_ilk = Some(ED.to_string());
        let mut result = json!({
            "request_id": format!("req-{id}"),
            "ed_ilk": ED,
            "capability": DOOR,
            "action": "issue_order",
            "status": if reason.is_some() { "not_registered" } else { "registered" },
            "asked_here": asked_here,
            "carries_message": false,
            "conversation": {
                "thread_id": "thread-of-ana",
                "person_ilk": PERSON,
                "io_node": "IO.wapp.ed4qm7k2xa@worker1",
                "ich": "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab",
                "channel": "whatsapp",
                "takes_answer": true,
                "sender_name": "Ana Lab"
            }
        });
        if let Some(reason) = reason {
            result["reason"] = json!(reason);
        }
        msg.meta.context = Some(json!({ "registration_result": result }));
        msg
    }

    /// docs/registration-by-capability-v1.md §5.5: the frontdesk's word of how a registration ended
    /// runs as a turn in the person's conversation, and its answer goes to the person's IO node as
    /// the ED, never to the frontdesk; with the ED not confirmed yet the frontdesk is told
    /// `NOT_TAKEN`, and sends it again. One whose person, asked here, wrote in another conversation
    /// runs no turn. From any other sender what says it is a result is taken out and the message is
    /// answered as before; the frontdesk's for another ED is neither run nor answered.
    #[tokio::test(start_paused = true)]
    async fn a_registrations_result_is_answered_in_its_persons_conversation_never_to_the_frontdesk()
    {
        let mut runtime = Harness::start_with_identity(
            RuntimeConfig {
                worker_pool_size: 1,
                queue_capacity: 1,
                self_ilk_id: Some(CONSCIOUS.to_string()),
                speaks_as: Some(ED.to_string()),
                ..RuntimeConfig::default()
            },
            Some(ed_identity()),
        );
        const IO: &str = "IO.wapp.ed4qm7k2xa@worker1";
        const FRONTDESK: &str = crate::registration::FRONTDESK_NODE;
        runtime
            .send(registration_turn("early", FRONTDESK, None, true))
            .await;
        let early = runtime.answer().await;
        assert_not_taken(&early, "early", &format!("uuid-of-{FRONTDESK}"));
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );

        for (id, reason, asked_here) in [
            ("registered", None, true),
            ("declined", Some("not_given"), true),
            ("elsewhere-of-another", Some("wrote_elsewhere"), false),
        ] {
            runtime
                .send(registration_turn(id, FRONTDESK, reason, asked_here))
                .await;
            runtime.let_turns_go(1);
            let answer = runtime.answer().await;
            assert!(
                matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == IO),
                "{id}: {:?}",
                answer.routing.dst
            );
            assert_eq!(answer.meta.dst_ilk.as_deref(), Some(PERSON), "{id}");
            assert_eq!(answer.meta.src_ilk.as_deref(), Some(ED), "{id}");
            assert_eq!(answer.meta.thread_id.as_deref(), Some("thread-of-ana"));
            assert_eq!(answer.meta.msg, None, "{id}: it names no result");
            let context = answer.meta.context.as_ref().expect("a context");
            assert!(context.get("registration_result").is_none(), "{context}");
            assert_eq!(runtime.note_of(id).to.as_deref(), Some(IO));
        }

        // Asked here, the person wrote in another conversation: kept, and no turn.
        runtime
            .send(registration_turn(
                "kept",
                FRONTDESK,
                Some("wrote_elsewhere"),
                true,
            ))
            .await;
        runtime.no_answer().await;
        assert!(!runtime.node.started().contains(&"kept".to_string()));

        // With no room for it, it goes back to the frontdesk.
        for id in ["held-turn", "waiting-turn"] {
            runtime.send(turn(id)).await;
        }
        runtime
            .send(registration_turn("busy", FRONTDESK, None, true))
            .await;
        let refused = runtime.answer().await;
        assert_not_taken(&refused, "busy", &format!("uuid-of-{FRONTDESK}"));
        runtime.let_turns_go(2);
        assert_eq!(
            ids(&[runtime.answer().await, runtime.answer().await]),
            ["held-turn", "waiting-turn"]
        );

        // Not the frontdesk's: answered to its sender, as any message, saying nothing of a result.
        runtime
            .send(registration_turn("forged", "AI.other@worker1", None, true))
            .await;
        runtime.let_turns_go(1);
        let answer = runtime.answer().await;
        assert!(matches!(
            &answer.routing.dst,
            Destination::Unicast(dst) if dst == "uuid-of-AI.other@worker1"
        ));
        assert_eq!(answer.meta.msg, None);
        assert!(answer
            .meta
            .context
            .as_ref()
            .is_some_and(|context| context.get("registration_result").is_none()));

        // The frontdesk's, for another ED: neither run nor answered.
        let mut other = registration_turn("other-ed", FRONTDESK, None, true);
        other.meta.context.as_mut().unwrap()["registration_result"]["ed_ilk"] = json!(PERSON);
        runtime.send(other).await;
        runtime.let_turns_go(1);
        runtime.no_answer().await;
        assert!(!runtime.node.started().contains(&"other-ed".to_string()));
    }

    /// The direct lane's bound: past it a message is dropped, neither run nor answered, and the
    /// place a message gives back takes the next one.
    #[tokio::test(start_paused = true)]
    async fn past_the_direct_lane_a_message_is_dropped_unanswered() {
        let mut runtime = Harness::start(RuntimeConfig {
            direct_capacity: 1,
            direct_user_capacity: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(status_request("held")).await;
        assert_eq!(runtime.started(1).await, ["held"]);

        runtime.send(status_request("dropped")).await;
        runtime.send(handoff("dropped-handoff")).await;
        runtime.no_answer().await;
        assert_eq!(runtime.node.started(), ["held"]);
        assert_eq!(runtime.metrics.direct_dropped.load(Ordering::Relaxed), 2);

        runtime.let_held_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "held");
        runtime.send(status_request("status")).await;
        assert_eq!(runtime.answer().await.routing.trace_id, "status");
        assert_eq!(runtime.node.started(), ["held", "status"]);
    }

    /// The review of A-257: a burst of handoffs as large as the whole direct lane, held by a slow
    /// SY.identity, takes only the places of its `user` messages: the first `direct_user_capacity`
    /// run, the rest are dropped unanswered, and so is the busy answer of a turn refused meanwhile.
    /// Status requests are still answered at once, and the place a handoff gives back answers the
    /// next refused turn.
    #[tokio::test(start_paused = true)]
    async fn a_burst_of_handoffs_leaves_the_places_of_the_control_traffic() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 0,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        for n in 1..=DEFAULT_DIRECT_CAPACITY {
            runtime.send(handoff(&format!("held-handoff-{n}"))).await;
        }
        runtime.send(turn("turn-2")).await;
        runtime.no_answer().await;
        let started = runtime.node.started();
        assert_eq!(
            started.len(),
            1 + DEFAULT_DIRECT_USER_CAPACITY,
            "{started:?}"
        );
        assert_eq!(
            started.last().map(String::as_str),
            Some(format!("held-handoff-{DEFAULT_DIRECT_USER_CAPACITY}").as_str())
        );
        assert_eq!(
            runtime.metrics.direct_dropped.load(Ordering::Relaxed),
            (DEFAULT_DIRECT_CAPACITY - DEFAULT_DIRECT_USER_CAPACITY) as u64
        );
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 1);
        assert_eq!(
            runtime.metrics.busy_answers_dropped.load(Ordering::Relaxed),
            1
        );

        // The control traffic keeps its places.
        for id in ["status-1", "status-2"] {
            runtime.send(status_request(id)).await;
            assert_eq!(runtime.answer().await.routing.trace_id, id);
        }
        assert!(!runtime.node.started().iter().any(|id| id == "turn-2"));

        // A handoff that ends gives its place back: the next refused turn is answered busy.
        runtime.let_held_go(1);
        assert_eq!(
            runtime.answer().await.payload["type"],
            json!("frontdesk_result")
        );
        runtime.send(turn("turn-3")).await;
        let busy = runtime.answer().await;
        assert_eq!(busy.routing.trace_id, "turn-3");
        assert_eq!(busy.payload["code"], json!("ai_runtime_busy"));
    }

    /// The review of A-257: what runs without the model has its own deadline,
    /// `direct_handler_timeout`, not an LLM turn's 47 min. A handoff that runs out of it is
    /// answered `ai_runtime_timeout`, a status request gets nothing, and both give their places
    /// back.
    #[tokio::test(start_paused = true)]
    async fn the_direct_lane_cuts_a_message_at_its_own_deadline() {
        let mut runtime = Harness::start(RuntimeConfig {
            direct_capacity: 2,
            direct_user_capacity: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(handoff("held-handoff")).await;
        runtime.send(status_request("held-status")).await;
        assert_eq!(runtime.started(2).await.len(), 2);
        runtime.send(status_request("dropped")).await;
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.direct_dropped.load(Ordering::Relaxed), 1);

        sleep(DEFAULT_DIRECT_HANDLER_TIMEOUT).await;
        let cut = runtime.answer().await;
        assert_eq!(cut.routing.trace_id, "held-handoff");
        assert_eq!(cut.payload["code"], json!("ai_runtime_timeout"));
        assert_eq!(cut.payload["retryable"], json!(false));
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.handler_timeouts.load(Ordering::Relaxed), 2);

        runtime.send(handoff("handoff")).await;
        runtime.send(status_request("status")).await;
        let answers = [runtime.answer().await, runtime.answer().await];
        let mut answered = ids(&answers);
        answered.sort_unstable();
        assert_eq!(answered, ["handoff", "status"]);
    }

    /// The review of A-257: a task that ends with an error that stops the runtime starts no
    /// waiting turn, which the stop would cut off after it may have called its model. Since A-294 a
    /// reply too large to send is no such error: a handler that panics is.
    #[tokio::test]
    async fn a_task_that_stops_the_runtime_starts_no_waiting_turn() {
        let node = Arc::new(GatedNode::new());
        let (sent, _answers) = mpsc::unbounded_channel();
        let config = RuntimeConfig {
            worker_pool_size: 1,
            ..RuntimeConfig::default()
        };
        let mut lanes = Lanes::new(node.clone(), TestWriter::new(sent), config, Arc::default());
        lanes.take(turn("panic-1")).unwrap();
        lanes.take(turn("turn-2")).unwrap();
        assert_eq!(lanes.waiting.len(), 1);

        // panic-1's handler panics.
        node.turns.add_permits(1);
        let ended = timeout(Duration::from_secs(5), lanes.join_next())
            .await
            .expect("panic-1 ends")
            .expect("a task ended");
        let Err(AiSdkError::Protocol(reason)) = lanes.settle(ended) else {
            panic!("a handler that panicked stops the runtime");
        };
        assert!(
            reason.starts_with("model worker task join error"),
            "{reason}"
        );
        assert!(lanes.workers.is_empty(), "turn-2 never started");
        assert_eq!(lanes.waiting.len(), 1);
        assert_eq!(node.started(), ["panic-1"]);

        // A task that did not end on its own (it panicked, or it was cut off) names its lane.
        let task = tokio::spawn(std::future::pending::<Result<()>>());
        task.abort();
        let cut_off = task.await.unwrap_err();
        let Err(AiSdkError::Protocol(reason)) = lanes.settle((Lane::Direct, Err(cut_off))) else {
            panic!("a task that did not end on its own stops the runtime");
        };
        assert!(
            reason.starts_with("direct lane task join error"),
            "{reason}"
        );
    }

    /// The review of A-257: the busy answer's entry in the trace says the agent refused the turn.
    #[test]
    fn a_busy_answer_names_the_refusal_in_the_trace() {
        let mut busy =
            busy_reply(&turn("turn"), &no_room(&RuntimeConfig::default())).expect("an answer");
        assert_eq!(busy.payload["code"], json!("ai_runtime_busy"));
        let note = reply_trace_note(Some("IO.slack.main@motherbee"), &mut busy);
        assert_eq!(note.act, ["busy"]);
    }

    // FINDINGS A-294: a reply over the frame limit fails its message alone.

    /// A WF's message asking the agent (`meta.msg` `ask`), whose answer is larger than a frame.
    fn big_turn(id: &str) -> Message {
        let mut msg = turn(id);
        msg.meta.msg = Some("ask".to_string());
        msg
    }

    /// An answer over the frame limit no longer stops the runtime: its sender gets the error that
    /// goes in its place, to it, under its trace and thread, named as an error (`ask.error`), with
    /// no evaluation of the answer that did not go, and its trace entry says so; the turn that
    /// waited starts and is answered, and the runtime goes on. It turns no work away.
    #[tokio::test(start_paused = true)]
    async fn an_answer_too_large_fails_its_message_alone() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(big_turn("big-1")).await;
        runtime.send(turn("turn-2")).await;
        assert_eq!(runtime.started(1).await, ["big-1"]);

        runtime.let_turns_go(1);
        let stand_in = runtime.answer().await;
        assert_eq!(stand_in.routing.trace_id, "big-1");
        assert_eq!(stand_in.payload["type"], json!("error"));
        assert_eq!(stand_in.payload["code"], json!(AI_RUNTIME_REPLY_TOO_LARGE));
        assert_eq!(stand_in.payload["retryable"], json!(false));
        let message = stand_in.payload["message"].as_str().unwrap();
        assert!(message.contains("more than the 4096"), "{message}");
        assert!(matches!(
            stand_in.routing.dst,
            Destination::Unicast(ref dst) if dst == "IO.slack.main@motherbee"
        ));
        assert_eq!(stand_in.meta.thread_id.as_deref(), Some("thread-big-1"));
        assert_eq!(stand_in.meta.msg.as_deref(), Some("ask.error"));
        assert_eq!(stand_in.routing.src, "uuid-of-the-frontdesk");
        let context = stand_in.meta.context.clone().unwrap_or_default();
        assert_eq!(context.get("evaluation"), None, "{context}");
        assert_eq!(
            runtime.note_of("big-1").act,
            ["answered", "handover", REPLY_TOO_LARGE_ACT]
        );

        // The runtime goes on: the turn that waited starts, and is answered.
        runtime.let_turns_go(1);
        let next = runtime.answer().await;
        assert_eq!(next.routing.trace_id, "turn-2");
        assert_eq!(next.payload["content"], json!("turn-2"));
        assert!(!runtime.ended.is_finished(), "the runtime runs");
        let metrics = runtime.metrics.snapshot();
        assert_eq!(metrics.replies_too_large, 1);
        assert_eq!(
            metrics.responses_sent, 2,
            "the error in its place, and turn-2's"
        );
        assert_eq!(metrics.fatal_errors, 0);
        let load = runtime.load().snapshot().expect("the runtime runs");
        assert_eq!(load.replies_too_large, 1);
        assert_eq!(load.state, RuntimeLoadState::Serving, "no work turned away");
    }

    /// The answer to a `system` request over the frame limit gets nothing in its place: its sender
    /// waits for its verb's own answer and reports its own timeout. The runtime goes on.
    #[tokio::test(start_paused = true)]
    async fn a_control_answer_too_large_fails_alone_with_nothing_in_its_place() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        runtime.send(status_request("big-status")).await;
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.snapshot().replies_too_large, 1);

        runtime.send(status_request("status")).await;
        let answer = runtime.answer().await;
        assert_eq!(answer.routing.trace_id, "status");
        assert_eq!(answer.meta.msg.as_deref(), Some("NODE_STATUS_GET_RESPONSE"));
        assert!(!runtime.ended.is_finished(), "the runtime runs");
    }

    /// A reply is too large because of what it carries of the request's context (here the id of
    /// the message it answers): the error in its place is too large as well, and nothing reaches
    /// the sender. The message alone failed, and the runtime goes on.
    #[tokio::test(start_paused = true)]
    async fn a_context_too_large_for_any_answer_fails_its_message_alone() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        let mut msg = turn("wide-1");
        msg.meta.context = Some(json!({"io": {"message": {"id": "y".repeat(TEST_FRAME_MAX)}}}));
        runtime.send(msg).await;
        runtime.let_turns_go(1);
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.snapshot().replies_too_large, 1);
        assert_eq!(runtime.metrics.snapshot().responses_sent, 0);

        runtime.send(turn("turn-2")).await;
        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-2");
        assert!(!runtime.ended.is_finished(), "the runtime runs");
    }

    #[test]
    fn the_error_in_place_of_a_reply_too_large_is_for_the_conversations_messages() {
        let mut reply =
            build_reply_message_runtime_src(&status_request("status"), json!({"status": "ok"}));
        assert!(reply_too_large_stand_in(&reply, 200_000, 131_072).is_none());
        reply.meta.msg_type = "admin".to_string();
        assert!(reply_too_large_stand_in(&reply, 200_000, 131_072).is_none());

        let reply = build_reply_message_runtime_src(
            &turn("turn"),
            json!({"type": "text", "content": "a long answer"}),
        );
        let stand_in = reply_too_large_stand_in(&reply, 200_000, 131_072).expect("a turn's");
        assert_eq!(stand_in.payload["code"], json!(AI_RUNTIME_REPLY_TOO_LARGE));
        assert_eq!(
            stand_in.payload["message"],
            json!(
                "The AI runtime could not send its answer to this message: it was 200000 bytes, \
                 more than the 131072 a message may carry. The message ran and may have done its \
                 work; it is not run again."
            )
        );
        // A message without a name keeps none.
        assert_eq!(stand_in.meta.msg, None);
    }

    // FINDINGS A-290: the AI runtime's load, for the node's status.

    fn healthy_status() -> Value {
        json!({
            "status": "ok",
            "health_state": "HEALTHY",
            "lifecycle_state": "CONFIGURED",
            "extensions": {"other": {"kept": true}}
        })
    }

    /// The load reads `saturated` from the moment the runtime turns a turn away until its window
    /// (the metrics interval, 30 s) passes without another, and a `HEALTHY` node's status reads
    /// `DEGRADED` meanwhile, with `last_error` `ai_runtime_saturated` and the load in
    /// `extensions.ai_runtime`. A node `DEGRADED` by its config keeps its config's `last_error`.
    #[tokio::test(start_paused = true)]
    async fn a_saturated_runtime_reads_degraded_until_its_window_passes() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 1,
            ..RuntimeConfig::default()
        });
        let load = runtime.load();
        let serving = load.snapshot().expect("the runtime runs");
        assert_eq!(
            serving,
            RuntimeLoadSnapshot {
                state: RuntimeLoadState::Serving,
                window_s: 30,
                last_turned_away_ms_ago: None,
                model_workers: 1,
                model_workers_busy: 0,
                turns_waiting: 0,
                queue_capacity: 1,
                direct_capacity: DEFAULT_DIRECT_CAPACITY,
                direct_running: 0,
                turns_refused: 0,
                direct_dropped: 0,
                busy_answers_dropped: 0,
                replies_too_large: 0,
            }
        );
        let mut status = healthy_status();
        load.add_to_status(&mut status);
        assert_eq!(status["health_state"], json!("HEALTHY"));
        assert_eq!(status.get("last_error"), None);
        assert_eq!(
            status["extensions"]["ai_runtime"]["state"],
            json!("serving")
        );

        for id in ["turn-1", "turn-2", "turn-3"] {
            runtime.send(turn(id)).await;
        }
        assert_eq!(
            runtime.answer().await.payload["code"],
            json!("ai_runtime_busy")
        );
        let saturated = load.snapshot().expect("the runtime runs");
        assert_eq!(saturated.state, RuntimeLoadState::Saturated);
        assert_eq!(saturated.model_workers_busy, 1);
        assert_eq!(saturated.turns_waiting, 1);
        assert_eq!(saturated.turns_refused, 1);
        assert!(saturated
            .last_turned_away_ms_ago
            .is_some_and(|ms| ms < 1_000));

        let mut status = healthy_status();
        load.add_to_status(&mut status);
        assert_eq!(status["health_state"], json!("DEGRADED"));
        assert_eq!(status["last_error"]["code"], json!(AI_RUNTIME_SATURATED));
        let why = status["last_error"]["message"].as_str().unwrap();
        assert!(
            why.contains("its 1 model workers busy and its queue of 1 full"),
            "{why}"
        );
        assert!(why.contains("until 30 s pass without one"), "{why}");
        assert_eq!(status["extensions"]["other"], json!({"kept": true}));
        let ai_runtime = &status["extensions"]["ai_runtime"];
        assert_eq!(ai_runtime["state"], json!("saturated"));
        assert_eq!(ai_runtime["turns_refused"], json!(1));
        assert_eq!(ai_runtime["model_workers_busy"], json!(1));
        assert_eq!(ai_runtime["window_s"], json!(30));

        let mut failed = json!({
            "status": "ok", "health_state": "DEGRADED", "lifecycle_state": "FAILED_CONFIG",
            "last_error": {"code": "invalid_config", "message": "unknown field"}
        });
        load.add_to_status(&mut failed);
        assert_eq!(failed["health_state"], json!("DEGRADED"));
        assert_eq!(failed["last_error"]["code"], json!("invalid_config"));
        assert_eq!(
            failed["extensions"]["ai_runtime"]["state"],
            json!("saturated")
        );

        // Within the window it stays saturated; past it, with the turns still running, it serves.
        sleep(Duration::from_secs(29)).await;
        assert_eq!(load.snapshot().unwrap().state, RuntimeLoadState::Saturated);
        sleep(Duration::from_secs(1)).await;
        let calm = load.snapshot().unwrap();
        assert_eq!(calm.state, RuntimeLoadState::Serving);
        assert_eq!(calm.model_workers_busy, 1);
        assert_eq!(calm.turns_waiting, 1);
        assert!(
            calm.last_turned_away_ms_ago
                .is_some_and(|ms| (30_000..31_000).contains(&ms)),
            "{calm:?}"
        );
        let mut status = healthy_status();
        load.add_to_status(&mut status);
        assert_eq!(status["health_state"], json!("HEALTHY"));
        assert_eq!(status.get("last_error"), None);

        runtime.let_turns_go(2);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-2");
        let drained = runtime
            .load_until(|load| load.model_workers_busy == 0)
            .await;
        assert_eq!(drained.turns_waiting, 0);
    }

    /// A message dropped from the direct lane is work turned away too.
    #[tokio::test(start_paused = true)]
    async fn a_message_dropped_from_the_direct_lane_saturates_the_load() {
        let mut runtime = Harness::start(RuntimeConfig {
            direct_capacity: 1,
            direct_user_capacity: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(status_request("held")).await;
        assert_eq!(runtime.started(1).await, ["held"]);
        assert_eq!(runtime.load().snapshot().unwrap().direct_running, 1);
        runtime.send(handoff("dropped")).await;
        runtime.no_answer().await;
        let load = runtime.load().snapshot().unwrap();
        assert_eq!(load.state, RuntimeLoadState::Saturated);
        assert_eq!(load.direct_dropped, 1);
        runtime.let_held_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "held");
        runtime.load_until(|load| load.direct_running == 0).await;
    }

    /// Before its runtime runs, a load has nothing to say, and a status stays as it was.
    #[test]
    fn a_load_whose_runtime_does_not_run_adds_nothing() {
        let load = RuntimeLoad::new();
        assert_eq!(load.snapshot(), None);
        let mut status = healthy_status();
        load.add_to_status(&mut status);
        assert_eq!(status, healthy_status());
        // A payload that is no object is left alone.
        let mut odd = json!("HEALTHY");
        RuntimeLoadSnapshot {
            state: RuntimeLoadState::Saturated,
            window_s: 30,
            last_turned_away_ms_ago: Some(1),
            model_workers: 4,
            model_workers_busy: 4,
            turns_waiting: 128,
            queue_capacity: 128,
            direct_capacity: 64,
            direct_running: 0,
            turns_refused: 1,
            direct_dropped: 0,
            busy_answers_dropped: 0,
            replies_too_large: 0,
        }
        .add_to_status(&mut odd);
        assert_eq!(odd, json!("HEALTHY"));
    }

    #[test]
    fn the_runtime_runs_on_bounds_that_hold() {
        assert!(RuntimeConfig::default().check().is_ok());
        for config in [
            RuntimeConfig {
                worker_pool_size: 0,
                ..RuntimeConfig::default()
            },
            RuntimeConfig {
                direct_capacity: 0,
                ..RuntimeConfig::default()
            },
            RuntimeConfig {
                direct_user_capacity: 0,
                ..RuntimeConfig::default()
            },
            RuntimeConfig {
                direct_user_capacity: DEFAULT_DIRECT_CAPACITY + 1,
                ..RuntimeConfig::default()
            },
            RuntimeConfig {
                metrics_log_interval: Duration::ZERO,
                ..RuntimeConfig::default()
            },
        ] {
            assert!(config.check().is_err(), "{config:?}");
        }
        // Above every sender's wait (SY.admin's 25 s for a node's CONFIG_RESPONSE, SY.cloud's 20 s
        // for a handoff), far below an LLM turn's.
        assert_eq!(DEFAULT_DIRECT_HANDLER_TIMEOUT, Duration::from_secs(30));
    }

    /// A tap copy takes no worker and no place in the queue, and is answered by nothing, not even
    /// `ai_runtime_busy` when the queue is full (FINDINGS A-248).
    #[tokio::test(start_paused = true)]
    async fn a_tap_copy_takes_no_place_and_gets_no_answer_with_the_queue_full() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 0,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        let mut copy = turn("copy");
        copy.meta.via_tap = true;
        runtime.send(copy).await;
        runtime.no_answer().await;
        assert_eq!(
            runtime.metrics.tap_copies_ignored.load(Ordering::Relaxed),
            1
        );
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 0);

        // The queue was full: a turn is answered busy.
        runtime.send(turn("turn-2")).await;
        assert_eq!(
            runtime.answer().await.payload["code"],
            json!("ai_runtime_busy")
        );
        assert_eq!(runtime.node.started(), ["turn-1"]);
    }

    #[test]
    fn what_runs_without_the_model() {
        for kind in ["system", "SYSTEM", "admin", "Admin"] {
            for name in [
                "NODE_STATUS_GET",
                "CONFIG_SET",
                "VAULT_SECRET_CHANGED",
                "UNREACHABLE",
            ] {
                let mut msg = status_request("control");
                msg.meta.msg_type = kind.to_string();
                msg.meta.msg = Some(name.to_string());
                assert!(runs_without_model(&msg), "{kind} {name}");
            }
        }
        let mut notice = status_request("notice");
        notice.routing.src_l2_name = None;
        notice.meta.msg = Some("UNREACHABLE".to_string());
        assert!(runs_without_model(&notice));

        assert!(runs_without_model(&handoff("handoff")));
        let mut user_kind = handoff("handoff");
        user_kind.meta.msg_type = "USER".to_string();
        assert!(runs_without_model(&user_kind));

        // A conversation's turn, and a WF's message, whatever its name.
        assert!(!runs_without_model(&turn("turn")));
        let mut wf = turn("wf");
        wf.routing.src_l2_name = Some("WF.onboarding@motherbee".to_string());
        wf.meta.msg = Some("forward".to_string());
        assert!(!runs_without_model(&wf));

        // What the frontdesk does not take for a handoff, or takes from no IO node.
        let mut unmarked = handoff("unmarked");
        unmarked.meta.msg = None;
        assert!(!runs_without_model(&unmarked));
        let mut text = handoff("text");
        text.payload = json!({"type": "text", "content": "frontdesk_handoff"});
        assert!(!runs_without_model(&text));
        for sender in [
            None,
            Some(""),
            Some("WF.onboarding@motherbee"),
            Some("AI.sales@worker1"),
            Some("SY.admin@motherbee"),
            Some("io.api@motherbee"),
        ] {
            let mut msg = handoff("handoff");
            msg.routing.src_l2_name = sender.map(str::to_string);
            assert!(!runs_without_model(&msg), "{sender:?}");
        }
        let mut event = handoff("event");
        event.meta.msg_type = "event".to_string();
        assert!(!runs_without_model(&event));
    }

    /// The review of A-257: a marked handoff runs without the model only when its payload has the
    /// shape the frontdesk parses; any other is a conversation's turn there, which calls the model,
    /// and waits for a worker here. SY.cloud relays Cloud's `register_human` params as they come.
    #[test]
    fn a_marked_handoff_runs_without_the_model_only_in_the_shape_the_frontdesk_parses() {
        let with_payload = |payload: Value| {
            let mut msg = handoff("handoff");
            msg.routing.src_l2_name = Some("SY.cloud@motherbee".to_string());
            msg.payload = payload;
            msg
        };
        for payload in [
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "complete_registration"}),
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "x", "subject": {}}),
            json!({
                "type": "frontdesk_handoff", "schema_version": 1, "operation": "complete_registration",
                "subject": {
                    "display_name": null, "email": "ana@example.com", "phone": "+54 9 11 5555 0000",
                    "company_name": "ACME", "attributes": {"plan": 3}
                },
                "tenant_id": "tnt:acme", "context": [1, "two"], "extra": {"ignored": true}
            }),
        ] {
            assert!(
                runs_without_model(&with_payload(payload.clone())),
                "{payload}"
            );
        }
        for payload in [
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "x", "subject": {"email": "ana@example.com", "phone": 5491155550000_u64}}),
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "x", "subject": null}),
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "x", "subject": {"attributes": ["plan"]}}),
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": "x", "tenant_id": 7}),
            json!({"type": "frontdesk_handoff", "schema_version": "1", "operation": "x"}),
            json!({"type": "frontdesk_handoff", "schema_version": 1.0, "operation": "x"}),
            json!({"type": "frontdesk_handoff", "schema_version": -1, "operation": "x"}),
            json!({"type": "frontdesk_handoff", "schema_version": 4_294_967_296_u64, "operation": "x"}),
            json!({"type": "frontdesk_handoff", "operation": "x"}),
            json!({"type": "frontdesk_handoff", "schema_version": 1}),
            json!({"type": "frontdesk_handoff", "schema_version": 1, "operation": null}),
            json!("frontdesk_handoff"),
        ] {
            assert!(
                !runs_without_model(&with_payload(payload.clone())),
                "{payload}"
            );
        }
    }

    /// The review of A-257: a marked handoff the frontdesk cannot parse waits for a worker as an
    /// LLM turn, where it used to start at once on the direct lane, outside the workers' bound.
    #[tokio::test(start_paused = true)]
    async fn a_marked_handoff_the_frontdesk_cannot_parse_waits_as_a_turn() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        let mut malformed = handoff("malformed");
        malformed.payload["subject"]["phone"] = json!(5491155550000_u64);
        runtime.send(malformed).await;
        runtime.no_answer().await;
        assert_eq!(runtime.node.started(), ["turn-1"]);
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 1);

        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        assert_eq!(runtime.answer().await.routing.trace_id, "malformed");
        assert_eq!(runtime.node.started(), ["turn-1", "malformed"]);
    }

    // docs/digital-executive-v1-stage-4.md §4: a notice is kept, never run nor answered, but on a
    // conscious whose ED identity confirms (docs/digital-executive-v1-memory.md §7).

    /// A turn whose IO marks it with `notice` (`meta.context.io.notice`).
    fn notice_turn(id: &str, notice: Value) -> Message {
        let mut msg = turn(id);
        msg.meta.context = Some(json!({"io": {"channel": "email", "notice": notice}}));
        msg
    }

    /// On a node that speaks as no confirmed ED (any node but a confirmed ED's conscious), a
    /// notice of any kind reaches the agent and is kept: no handler runs, no model is called and
    /// nothing answers it; it takes no worker and no place in the queue, and with the queue full it
    /// gets no `ai_runtime_busy` either.
    #[tokio::test(start_paused = true)]
    async fn a_notice_is_neither_run_nor_answered() {
        let mut runtime = Harness::start(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 0,
            ..RuntimeConfig::default()
        });
        for (id, notice) in [
            ("copy", json!({"kind": "copy"})),
            (
                "machine",
                json!({"kind": "machine", "detail": {"auto_submitted": "auto-replied"}}),
            ),
            (
                "bounce",
                json!({"kind": "bounce", "detail": "550 mailbox unavailable"}),
            ),
            (
                "loop-bound",
                json!({"kind": "loop_bound", "detail": {"answers": 5, "window_s": 600}}),
            ),
            ("a-kind-of-later", json!({"kind": "auto_reply"})),
        ] {
            runtime.send(notice_turn(id, notice)).await;
        }
        runtime.no_answer().await;
        assert!(runtime.node.started().is_empty());

        // The one worker on a turn, and no queue: a notice still gets no busy answer.
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        runtime
            .send(notice_turn("copy-meanwhile", json!({"kind": "copy"})))
            .await;
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 0);
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 0);
        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        runtime.no_answer().await;
        assert_eq!(runtime.node.started(), ["turn-1"]);
    }

    /// A message with no notice, or `notice: null` (an IO's ordinary mail), runs and is answered as
    /// before; so does one whose `notice` has another shape, and a control message whatever its
    /// context says.
    #[tokio::test(start_paused = true)]
    async fn a_message_without_a_notice_runs_as_before() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        let mut status = status_request("status");
        status.meta.context = Some(json!({"io": {"notice": {"kind": "copy"}}}));
        runtime.send(status).await;
        assert_eq!(
            runtime.answer().await.meta.msg.as_deref(),
            Some("NODE_STATUS_GET_RESPONSE")
        );

        let mut no_notice = turn("no-notice");
        no_notice.meta.context = Some(json!({"io": {"channel": "email"}}));
        let turns = [
            turn("no-context"),
            no_notice,
            notice_turn("null", Value::Null),
            notice_turn("blank-kind", json!({"kind": "  "})),
            notice_turn("no-kind", json!({"detail": "550"})),
            notice_turn("kind-not-a-string", json!({"kind": 7})),
            notice_turn("not-an-object", json!("copy")),
        ];
        let count = turns.len();
        for msg in turns {
            runtime.send(msg).await;
        }
        runtime.let_turns_go(count);
        let mut answers = Vec::new();
        for _ in 0..count {
            answers.push(runtime.answer().await);
        }
        let mut answered = ids(&answers);
        answered.sort_unstable();
        assert_eq!(
            answered,
            [
                "blank-kind",
                "kind-not-a-string",
                "no-context",
                "no-kind",
                "no-notice",
                "not-an-object",
                "null"
            ]
        );
        assert_eq!(runtime.node.started().len(), count + 1);
    }

    /// A capability's result carries no notice: it is screened and answered in its person's
    /// conversation as before, with `notice: null` in its context too.
    #[tokio::test(start_paused = true)]
    async fn a_capabilitys_result_without_a_notice_is_answered_as_before() {
        let mut runtime = Harness::start_with_identity(
            RuntimeConfig {
                self_ilk_id: Some(CONSCIOUS.to_string()),
                speaks_as: Some(ED.to_string()),
                ..RuntimeConfig::default()
            },
            Some(ed_identity()),
        );
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        const IO: &str = "IO.wapp.ed4qm7k2xa@worker1";
        let mut with_null = result_turn("result-null", DOOR, IO);
        with_null.meta.context.as_mut().expect("a context")["io"] = json!({"notice": null});
        for msg in [result_turn("result", DOOR, IO), with_null] {
            runtime.send(msg).await;
        }
        runtime.let_turns_go(2);
        let answers = [runtime.answer().await, runtime.answer().await];
        for answer in &answers {
            assert!(
                matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == IO),
                "{:?}",
                answer.routing.dst
            );
            assert_eq!(answer.meta.dst_ilk.as_deref(), Some(PERSON));
            assert_eq!(answer.meta.src_ilk.as_deref(), Some(ED));
            assert_eq!(answer.meta.thread_id.as_deref(), Some("thread-of-ana"));
        }
        let mut answered = ids(&answers);
        answered.sort_unstable();
        assert_eq!(answered, ["result", "result-null"]);
        assert_eq!(runtime.node.started().len(), 2);
    }

    /// A runtime whose agent speaks as `ED`, its conscious, as identity confirms it now.
    fn confirmed_ed(config: RuntimeConfig) -> Harness {
        let runtime = Harness::start_with_identity(
            RuntimeConfig {
                self_ilk_id: Some(CONSCIOUS.to_string()),
                speaks_as: Some(ED.to_string()),
                ..config
            },
            Some(ed_identity()),
        );
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        runtime
    }

    /// docs/digital-executive-v1-memory.md §7: on a conscious whose ED identity confirms, a copy, a
    /// machine's mail and a bounce (a delivery report's, or a recipient refused at the send) each
    /// run the model as a turn, and nothing is sent: no answer, no trace entry. A turn after them is
    /// answered as ever.
    #[tokio::test(start_paused = true)]
    async fn a_copy_a_machines_mail_and_a_bounce_run_a_confirmed_eds_conscious_and_send_nothing() {
        let mut runtime = confirmed_ed(RuntimeConfig::default());
        for (id, notice) in [
            ("copy", json!({"kind": "copy", "detail": {"place": "cc"}})),
            (
                "machine",
                json!({"kind": "machine", "detail": {"marks": ["list-id"]}}),
            ),
            (
                "bounce",
                json!({"kind": "bounce", "detail": {
                    "failed_recipients": ["juan@client.example"],
                    "action": "failed",
                    "status": "5.1.1"
                }}),
            ),
            (
                "refused",
                json!({"kind": " bounce ", "detail": {
                    "recipient": "juan@client.example",
                    "reply": "550 5.1.1 no such user",
                    "at": "send"
                }}),
            ),
        ] {
            runtime.send(notice_turn(id, notice)).await;
        }
        let mut started = runtime.started(4).await;
        started.sort_unstable();
        assert_eq!(started, ["bounce", "copy", "machine", "refused"]);
        runtime.let_turns_go(4);
        runtime.no_answer().await;
        assert_eq!(
            runtime.metrics.processed_messages.load(Ordering::Relaxed),
            4
        );
        assert_eq!(runtime.metrics.responses_sent.load(Ordering::Relaxed), 0);
        assert!(runtime.notes.lock().unwrap().is_empty(), "no trace entry");

        runtime.send(turn("turn-1")).await;
        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
    }

    /// §7: the loop bound never runs the model, nor does a kind the runtime does not know, even on a
    /// confirmed ED's conscious.
    #[tokio::test(start_paused = true)]
    async fn a_loop_bound_or_an_unknown_kind_is_kept_on_a_confirmed_ed() {
        let mut runtime = confirmed_ed(RuntimeConfig::default());
        for (id, notice) in [
            (
                "loop-bound",
                json!({"kind": "loop_bound", "detail": {"address": "bot@x.example", "answers": 5, "minutes": 10}}),
            ),
            ("a-kind-of-later", json!({"kind": "auto_reply"})),
            ("another-case", json!({"kind": "Copy"})),
        ] {
            runtime.send(notice_turn(id, notice)).await;
        }
        runtime.no_answer().await;
        assert!(runtime.node.started().is_empty());
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 0);
    }

    /// §7: a conscious whose ED identity does not confirm keeps every notice, as any other node;
    /// once identity confirms it, the next copy runs.
    #[tokio::test(start_paused = true)]
    async fn a_conscious_whose_ed_is_not_confirmed_keeps_every_notice() {
        let mut runtime = Harness::start_with_identity(
            RuntimeConfig {
                self_ilk_id: Some(CONSCIOUS.to_string()),
                speaks_as: Some(ED.to_string()),
                ..RuntimeConfig::default()
            },
            Some(ed_identity()),
        );
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Err("identity names no person this node's ILK works for".to_string()),
            Instant::now(),
        );
        for kind in ["copy", "machine", "bounce"] {
            runtime.send(notice_turn(kind, json!({"kind": kind}))).await;
        }
        runtime.no_answer().await;
        assert!(runtime.node.started().is_empty());

        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        runtime
            .send(notice_turn("copy-confirmed", json!({"kind": "copy"})))
            .await;
        assert_eq!(runtime.started(1).await, ["copy-confirmed"]);
        runtime.let_turns_go(1);
        runtime.no_answer().await;
    }

    /// §7: a notice that runs takes a worker or waits in the queue, like any turn; with the queue
    /// full it is dropped, and nothing answers it, not even `ai_runtime_busy`.
    #[tokio::test(start_paused = true)]
    async fn a_notice_past_the_full_queue_is_dropped_without_a_busy_answer() {
        let mut runtime = confirmed_ed(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        runtime
            .send(notice_turn("copy-waits", json!({"kind": "copy"})))
            .await;
        runtime
            .send(notice_turn("copy-dropped", json!({"kind": "copy"})))
            .await;
        runtime.no_answer().await;
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 1);
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 0);
        assert_eq!(
            runtime.metrics.busy_answers_dropped.load(Ordering::Relaxed),
            0
        );

        runtime.let_turns_go(2);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        runtime.no_answer().await;
        assert_eq!(runtime.node.started(), ["turn-1", "copy-waits"]);

        // A turn past the full queue is still refused and answered busy.
        runtime.send(turn("turn-2")).await;
        assert_eq!(
            runtime.started(3).await.last().map(String::as_str),
            Some("turn-2")
        );
        runtime.send(turn("turn-3")).await;
        runtime.send(turn("turn-4")).await;
        let busy = runtime.answer().await;
        assert_eq!(busy.routing.trace_id, "turn-4");
        assert_eq!(busy.payload["code"], json!("ai_runtime_busy"));
        runtime.let_turns_go(2);
    }

    #[test]
    fn what_is_a_notice() {
        for ed_confirmed in [false, true] {
            // Whatever the node, the loop bound and a kind the runtime does not know are kept.
            for kind in ["loop_bound", "auto_reply", "Copy"] {
                assert!(
                    kept_notice(&notice_turn("kept", json!({"kind": kind})), ed_confirmed),
                    "{kind}"
                );
            }
            for notice in [
                Value::Null,
                json!({}),
                json!({"kind": ""}),
                json!({"kind": null}),
                json!(["copy"]),
                json!(true),
            ] {
                assert!(
                    !kept_notice(&notice_turn("not", notice.clone()), ed_confirmed),
                    "{notice}"
                );
            }
            assert!(!kept_notice(&turn("plain"), ed_confirmed));
            // Only a `user` message: control traffic and any other kind run as before.
            for kind in ["system", "admin", "event"] {
                let mut msg = notice_turn("other", json!({"kind": "copy"}));
                msg.meta.msg_type = kind.to_string();
                assert!(!kept_notice(&msg, ed_confirmed), "{kind}");
                assert_eq!(running_notice_kind(&msg), None, "{kind}");
            }
            // The notice lives under `io`, nowhere else.
            let mut elsewhere = turn("elsewhere");
            elsewhere.meta.context = Some(json!({"notice": {"kind": "copy"}}));
            assert!(!kept_notice(&elsewhere, ed_confirmed));
            assert_eq!(running_notice_kind(&elsewhere), None);
        }

        // A copy, a machine's mail and a bounce are kept unless identity confirms the ED.
        let mut user_kind = notice_turn("user", json!({"kind": "machine"}));
        user_kind.meta.msg_type = "USER".to_string();
        for msg in [
            notice_turn("copy", json!({"kind": "copy"})),
            notice_turn("trimmed", json!({"kind": " bounce "})),
            user_kind,
        ] {
            assert!(kept_notice(&msg, false));
            assert!(!kept_notice(&msg, true));
        }
        assert_eq!(
            running_notice_kind(&notice_turn("trimmed", json!({"kind": " bounce "}))).as_deref(),
            Some("bounce")
        );
        assert_eq!(
            running_notice_kind(&notice_turn("bound", json!({"kind": "loop_bound"}))),
            None
        );
        assert_eq!(running_notice_kind(&turn("plain")), None);
    }

    // docs/digital-executive-v1-tasks.md §3.4: a task's fire.

    const TASK_IO: &str = "IO.imap.ed4qm7k2xa@worker1";

    /// The ICH of the ED's mailbox, the connection a task's conversation came by.
    const TASK_ICH: &str = "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab";

    /// A task's conversation, by the ED's mailbox; `takes_answer`, whether an answer reaches its
    /// person.
    fn task_conversation(takes_answer: bool) -> Value {
        json!({
            "thread_id": "thread-of-pedro",
            "person_ilk": PERSON,
            "io_node": TASK_IO,
            "ich": TASK_ICH,
            "channel": "email",
            "takes_answer": takes_answer
        })
    }

    /// SY.timer's fire of the task t7k2qm under the trace `id`, as the router delivers it from
    /// `sender`, the task set in `conversation`.
    fn task_fire(id: &str, sender: &str, conversation: Value) -> Message {
        Message {
            routing: Routing {
                src: TEST_TIMER_UUID.to_string(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast("uuid-of-the-frontdesk".to_string()),
                ttl: 16,
                trace_id: id.to_string(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some("TIMER_FIRED".to_string()),
                ..Meta::default()
            },
            payload: json!({
                "timer_uuid": format!("uuid-of-timer-{id}"),
                "owner_l2_name": TEST_NODE_NAME,
                "client_ref": "task:t7k2qm",
                "kind": "oneshot",
                "scheduled_fire_at_utc_ms": 1_796_385_600_000_i64,
                "actual_fire_at_utc_ms": 1_796_385_600_120_i64,
                "fire_count": 1,
                "is_last_fire": true,
                "user_payload": {
                    "what": "send Pedro the updated quote for 40 licenses",
                    "for": "Pedro",
                    "set_at_utc_ms": 1_796_052_300_000_i64,
                    "zone": "America/Argentina/Buenos_Aires",
                    "conversation": conversation
                },
                "metadata": {"kind": "task", "schema": 1}
            }),
        }
    }

    /// `answer` is the NOT_TAKEN of the message under `trace_id`: to its sender's uuid, `to`, on its
    /// trace, `node_busy` and retryable, from this node.
    fn assert_not_taken(answer: &Message, trace_id: &str, to: &str) {
        assert_eq!(answer.routing.trace_id, trace_id);
        assert!(
            matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == to),
            "{:?}",
            answer.routing.dst
        );
        assert_eq!(answer.routing.src, "uuid-of-the-frontdesk");
        assert_eq!(answer.routing.ttl, 16);
        assert_eq!(answer.meta.msg_type, "system");
        assert_eq!(answer.meta.msg.as_deref(), Some("NOT_TAKEN"));
        assert_eq!(answer.payload["ok"], json!(false));
        assert_eq!(answer.payload["error"], json!("not_taken"));
        assert_eq!(answer.payload["reason"], json!("node_busy"));
        assert_eq!(answer.payload["retryable"], json!(true));
        assert!(answer.payload["detail"]
            .as_str()
            .is_some_and(|detail| !detail.is_empty()));
    }

    /// §3.4: on a confirmed ED's conscious a task's fire runs as an LLM turn, and its answer goes
    /// into the task's conversation, as a capability's result's does: a `user` message on the
    /// fire's trace, to the conversation's IO node, for its person, by its connection, in its
    /// thread, as the ED.
    #[tokio::test(start_paused = true)]
    async fn a_tasks_fire_on_a_confirmed_ed_runs_a_turn_answered_in_its_conversation() {
        let mut runtime = confirmed_ed(RuntimeConfig::default());
        runtime
            .send(task_fire("fire-1", TEST_TIMER, task_conversation(true)))
            .await;
        assert_eq!(runtime.started(1).await, ["fire-1"]);
        runtime.let_turns_go(1);
        let answer = runtime.answer().await;
        assert_eq!(answer.routing.trace_id, "fire-1");
        assert_eq!(answer.routing.src, "uuid-of-the-frontdesk");
        assert!(
            matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == TASK_IO),
            "{:?}",
            answer.routing.dst
        );
        assert_eq!(answer.meta.msg_type, "user");
        assert_eq!(answer.meta.msg, None);
        assert_eq!(answer.meta.src_ilk.as_deref(), Some(ED));
        assert_eq!(answer.meta.dst_ilk.as_deref(), Some(PERSON));
        assert_eq!(answer.meta.thread_id.as_deref(), Some("thread-of-pedro"));
        // By the connection the task kept, with no way back in it: the node goes on from the
        // conversation's last message (docs/ich-and-identifiers-v1.md §6.2).
        assert_eq!(answer.meta.ich.as_deref(), Some(TASK_ICH));
        assert!(
            answer
                .meta
                .context
                .as_ref()
                .and_then(|context| context.get("io"))
                .is_none(),
            "{:?}",
            answer.meta.context
        );
        assert_eq!(answer.payload["content"], json!("fire-1"));
        assert_eq!(runtime.note_of("fire-1").to.as_deref(), Some(TASK_IO));
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 0);
        runtime.no_answer().await;
    }

    /// §3.4, §9: while identity does not confirm the ED, as in the seconds after a restart, a
    /// task's fire is answered NOT_TAKEN (node_busy, retryable) and never run, so SY.timer sends it
    /// again; once identity confirms the ED, the fire sent again runs.
    #[tokio::test(start_paused = true)]
    async fn a_tasks_fire_before_the_ed_is_confirmed_is_not_taken_then_runs() {
        let mut runtime = Harness::start(RuntimeConfig {
            self_ilk_id: Some(CONSCIOUS.to_string()),
            speaks_as: Some(ED.to_string()),
            ..RuntimeConfig::default()
        });
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Err("identity names no person this node's ILK works for".to_string()),
            Instant::now(),
        );
        let conversation = task_conversation(true);
        runtime
            .send(task_fire("fire-early", TEST_TIMER, conversation.clone()))
            .await;
        assert_not_taken(&runtime.answer().await, "fire-early", TEST_TIMER_UUID);
        assert!(runtime.node.started().is_empty());
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 0);

        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        runtime
            .send(task_fire("fire-again", TEST_TIMER, conversation))
            .await;
        assert_eq!(runtime.started(1).await, ["fire-again"]);
        runtime.let_turns_go(1);
        let answer = runtime.answer().await;
        assert_eq!(answer.routing.trace_id, "fire-again");
        assert_eq!(answer.meta.msg_type, "user");
    }

    /// §3.4: a task's fire takes a worker or waits in the queue like any turn; past the full queue
    /// it is answered NOT_TAKEN, counted as a refused turn, and never run.
    #[tokio::test(start_paused = true)]
    async fn a_tasks_fire_past_the_full_queue_is_not_taken() {
        let mut runtime = confirmed_ed(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 1,
            ..RuntimeConfig::default()
        });
        let conversation = task_conversation(true);
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        runtime
            .send(task_fire("fire-waits", TEST_TIMER, conversation.clone()))
            .await;
        runtime
            .send(task_fire("fire-refused", TEST_TIMER, conversation))
            .await;
        assert_not_taken(&runtime.answer().await, "fire-refused", TEST_TIMER_UUID);
        assert_eq!(runtime.metrics.turns_queued.load(Ordering::Relaxed), 1);
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 1);

        runtime.let_turns_go(2);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        let answer = runtime.answer().await;
        assert_eq!(answer.routing.trace_id, "fire-waits");
        assert!(matches!(&answer.routing.dst, Destination::Unicast(dst) if dst == TASK_IO));
        assert_eq!(runtime.node.started(), ["turn-1", "fire-waits"]);
    }

    /// §3.4: any other TIMER_FIRED is control traffic, as before, answered at once on the direct
    /// lane: one with no task's mark, one from SY.timer of another hive, and a task's fire to a node
    /// whose config names no person it speaks as.
    #[tokio::test(start_paused = true)]
    async fn a_timer_fired_that_is_no_tasks_fire_runs_as_before() {
        let mut runtime = confirmed_ed(RuntimeConfig {
            worker_pool_size: 1,
            queue_capacity: 0,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        let conversation = task_conversation(true);
        let mut unmarked = task_fire("unmarked", TEST_TIMER, conversation.clone());
        unmarked.payload["metadata"] = json!({"kind": "wf"});
        let elsewhere = task_fire("elsewhere", "SY.timer@worker1", conversation.clone());
        for fire in [unmarked, elsewhere] {
            runtime.send(fire).await;
        }
        let answers = [runtime.answer().await, runtime.answer().await];
        let mut answered = ids(&answers);
        answered.sort_unstable();
        assert_eq!(answered, ["elsewhere", "unmarked"]);
        for answer in &answers {
            assert_eq!(answer.meta.msg.as_deref(), Some("NODE_STATUS_GET_RESPONSE"));
            assert!(matches!(
                &answer.routing.dst,
                Destination::Unicast(dst) if dst == "uuid-of-sy-timer"
            ));
        }
        assert_eq!(runtime.metrics.turns_refused.load(Ordering::Relaxed), 0);
        runtime.let_turns_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");

        let mut plain = Harness::start(RuntimeConfig::default());
        plain
            .send(task_fire("no-person", TEST_TIMER, conversation))
            .await;
        let answer = plain.answer().await;
        assert_eq!(answer.routing.trace_id, "no-person");
        assert_eq!(answer.meta.msg.as_deref(), Some("NODE_STATUS_GET_RESPONSE"));
    }

    /// §3.4, §9: a task set in no conversation runs its turn and its answer is sent to no one; one
    /// whose conversation takes no answer (a copy's) runs too, and its answer is dropped, a
    /// promise not kept; so is a turn that ends in an error. No trace has an entry of them.
    #[tokio::test(start_paused = true)]
    async fn a_tasks_answer_with_nowhere_to_go_is_not_sent() {
        let mut runtime = confirmed_ed(RuntimeConfig::default());
        for (id, conversation) in [
            ("own", Value::Null),
            ("copy", task_conversation(false)),
            ("error", task_conversation(true)),
        ] {
            runtime.send(task_fire(id, TEST_TIMER, conversation)).await;
        }
        let mut started = runtime.started(3).await;
        started.sort_unstable();
        assert_eq!(started, ["copy", "error", "own"]);
        runtime.let_turns_go(3);
        runtime.no_answer().await;
        assert_eq!(
            runtime.metrics.processed_messages.load(Ordering::Relaxed),
            3
        );
        assert_eq!(runtime.metrics.responses_sent.load(Ordering::Relaxed), 0);
        assert!(runtime.notes.lock().unwrap().is_empty(), "no trace entry");
    }

    #[test]
    fn a_tasks_fire_is_taken_only_on_a_node_that_speaks_as_a_person() {
        let fire = task_fire("fire", TEST_TIMER, task_conversation(false));
        let conscious = RuntimeConfig {
            speaks_as: Some(ED.to_string()),
            ..RuntimeConfig::default()
        };
        assert!(task_fire_taken(&fire, &conscious, TEST_NODE_NAME).is_some());
        assert!(task_fire_taken(&fire, &conscious, "AI.other@worker1").is_none());
        for speaks_as in [None, Some("  ".to_string())] {
            let config = RuntimeConfig {
                speaks_as,
                ..RuntimeConfig::default()
            };
            assert!(task_fire_taken(&fire, &config, TEST_NODE_NAME).is_none());
        }
        let not_taken = not_taken_node_busy(&fire, "busy");
        assert_eq!(not_taken.routing.src, "");
        assert_eq!(not_taken.meta.thread_id, None);
        assert_eq!(not_taken.payload["detail"], json!("busy"));
    }

    /// §9 (the operator: a task not done loses its promise, and that is logged): a task's fire
    /// still waiting for a model worker when the runtime stops is never run nor answered, as any
    /// waiting turn, and a WARN names the ED, the task and its due time; the turn that ran ends as
    /// ever.
    #[tokio::test]
    async fn a_tasks_fire_waiting_when_the_runtime_stops_is_dropped() {
        let config = RuntimeConfig {
            worker_pool_size: 1,
            self_ilk_id: Some(CONSCIOUS.to_string()),
            speaks_as: Some(ED.to_string()),
            ..RuntimeConfig::default()
        };
        let node = Arc::new(GatedNode::for_config(&config));
        let metrics = Arc::new(RuntimeMetrics::default());
        metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        let (sent, mut answers) = mpsc::unbounded_channel();
        let mut lanes = Lanes::new(node.clone(), TestWriter::new(sent), config, metrics);
        lanes.take(turn("turn-1")).unwrap();
        lanes
            .take(task_fire("fire-waits", TEST_TIMER, task_conversation(true)))
            .unwrap();
        assert_eq!(lanes.waiting.len(), 1);

        node.turns.add_permits(1);
        lanes.finish().await.expect("the runtime stops");
        assert!(lanes.waiting.is_empty());
        assert_eq!(node.started(), ["turn-1"]);
        assert_eq!(
            answers
                .recv()
                .await
                .expect("turn-1's answer")
                .routing
                .trace_id,
            "turn-1"
        );
        assert!(answers.try_recv().is_err(), "nothing for the fire");
    }

    /// docs/digital-executive-v1-cases.md §3.3: a message a turn's tool writes goes into its
    /// conversation as an answer goes: to its IO, for its person, in its thread, with its route,
    /// stamped as the ED while identity confirms it, each on a trace of its own; before the runtime
    /// runs, nothing goes.
    #[tokio::test]
    async fn a_tools_message_goes_into_its_conversation_as_an_answer_goes() {
        let config = RuntimeConfig {
            self_ilk_id: Some(CONSCIOUS.to_string()),
            speaks_as: Some(ED.to_string()),
            ..RuntimeConfig::default()
        };
        let load = RuntimeLoad::new();
        let outbox = load.outbox();
        let conversation: CapabilityConversation =
            serde_json::from_value(task_conversation(true)).expect("a conversation");
        let text = |content: &str| json!({"type": "text", "content": content});
        assert!(
            outbox.send_into(&conversation, text("Hola")).await.is_err(),
            "the runtime does not run yet"
        );
        load.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Ok(ED.to_string()),
            Instant::now(),
        );
        let node = Arc::new(GatedNode::for_config(&config));
        let (sent, mut answers) = mpsc::unbounded_channel();
        let _lanes = Lanes::new(node, TestWriter::new(sent), config, load.metrics.clone());
        let trace_id = outbox
            .send_into(&conversation, text("Hola Carlos"))
            .await
            .expect("it went");
        let message = answers.recv().await.expect("the message");
        assert_eq!(message.routing.trace_id, trace_id);
        assert!(matches!(
            message.routing.dst,
            Destination::Unicast(ref dst) if dst == TASK_IO
        ));
        assert_eq!(message.meta.msg_type, "user");
        assert_eq!(message.meta.thread_id.as_deref(), Some("thread-of-pedro"));
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(PERSON));
        assert_eq!(message.meta.src_ilk.as_deref(), Some(ED));
        assert_eq!(message.meta.ich.as_deref(), Some(TASK_ICH));
        assert_eq!(message.payload["content"], json!("Hola Carlos"));
        let again = outbox
            .send_into(&conversation, text("Otra vez"))
            .await
            .expect("it went");
        assert_ne!(again, trace_id, "each on a trace of its own");
        assert_eq!(
            answers.recv().await.expect("the second").routing.trace_id,
            again
        );
    }

    /// §9: a NOT_TAKEN that finds every place of the direct lane taken is not sent, so SY.timer
    /// takes the fire as delivered and the task is lost: a WARN names it, and nothing runs it.
    #[tokio::test(start_paused = true)]
    async fn a_not_taken_with_the_direct_lane_full_is_not_sent() {
        let mut runtime = Harness::start(RuntimeConfig {
            direct_capacity: 1,
            direct_user_capacity: 1,
            self_ilk_id: Some(CONSCIOUS.to_string()),
            speaks_as: Some(ED.to_string()),
            ..RuntimeConfig::default()
        });
        runtime.metrics.speaks_as.record(
            "AI.ed4qm7k2xa@worker1",
            ED,
            Err("identity names no person this node's ILK works for".to_string()),
            Instant::now(),
        );
        runtime.send(status_request("held")).await;
        assert_eq!(runtime.started(1).await, ["held"]);
        runtime
            .send(task_fire("fire-lost", TEST_TIMER, task_conversation(true)))
            .await;
        runtime.no_answer().await;
        assert_eq!(runtime.node.started(), ["held"]);
        runtime.let_held_go(1);
        assert_eq!(runtime.answer().await.routing.trace_id, "held");
        runtime.no_answer().await;
    }

    // FINDINGS A-454: the runtime's stop, and the answers that go again.

    fn code(answer: &Message) -> &str {
        answer.payload["code"].as_str().unwrap_or_default()
    }

    /// A stop takes no new turn and ends what it has in hand: the turn that runs, and the one that
    /// waits. The status is answered meanwhile.
    #[tokio::test(start_paused = true)]
    async fn a_stop_ends_what_is_in_hand_and_gives_back_what_comes() {
        let mut runtime = confirmed_ed(RuntimeConfig {
            worker_pool_size: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("turn-1")).await;
        runtime.send(turn("turn-2")).await;
        assert_eq!(runtime.started(1).await, ["turn-1"]);
        runtime.ask_to_stop().await;

        runtime.send(turn("late")).await;
        let refused = runtime.answer().await;
        assert_eq!(refused.routing.trace_id, "late");
        assert_eq!(code(&refused), CODE_AI_RUNTIME_BUSY);
        assert_eq!(refused.payload["retryable"], json!(true));
        assert_eq!(runtime.note_of("late").act, ["busy"]);
        // A mail the ED is only copied on is not lost either: its IO brings it again.
        let copy = notice_turn("late-copy", json!({"kind": "copy"}));
        runtime.send(copy).await;
        assert_eq!(code(&runtime.answer().await), CODE_AI_RUNTIME_BUSY);
        let late_result = result_turn("late-result", DOOR, TASK_IO);
        runtime.send(late_result).await;
        let refused = runtime.answer().await;
        assert_not_taken(&refused, "late-result", &format!("uuid-of-{DOOR}"));
        let fire = task_fire("late-fire", TEST_TIMER, Value::Null);
        runtime.send(fire).await;
        assert_not_taken(&runtime.answer().await, "late-fire", TEST_TIMER_UUID);
        runtime.send(status_request("status")).await;
        assert_eq!(runtime.answer().await.routing.trace_id, "status");
        assert!(!runtime.ended.is_finished(), "a turn runs, and one waits");

        runtime.let_turns_go(2);
        let answers = [runtime.answer().await, runtime.answer().await];
        assert_eq!(ids(&answers), ["turn-1", "turn-2"]);
        assert_eq!(runtime.ended().await, Ended::Stopped { left: 0 });
        assert_eq!(runtime.node.started(), ["turn-1", "status", "turn-2"]);
    }

    /// Past its 20 s a stop gives back the turn that waits, and cuts the one that runs, which may
    /// have acted. A task's fire that waits goes back to SY.timer as the stop begins.
    #[tokio::test(start_paused = true)]
    async fn past_its_time_a_stop_gives_back_what_waits_and_cuts_what_runs() {
        let mut runtime = confirmed_ed(RuntimeConfig {
            worker_pool_size: 1,
            ..RuntimeConfig::default()
        });
        runtime.send(turn("runs")).await;
        runtime.send(turn("waits")).await;
        let fire = task_fire("fire-waits", TEST_TIMER, Value::Null);
        runtime.send(fire).await;
        assert_eq!(runtime.started(1).await, ["runs"]);
        runtime.ask_to_stop().await;
        assert_not_taken(&runtime.answer().await, "fire-waits", TEST_TIMER_UUID);

        sleep(STOP_LIMIT).await;
        let mut answers = [runtime.answer().await, runtime.answer().await];
        answers.sort_by_key(|answer| answer.routing.trace_id.clone());
        assert_eq!(ids(&answers), ["runs", "waits"]);
        assert_eq!(code(&answers[0]), AI_RUNTIME_STOPPED);
        assert_eq!(answers[0].payload["retryable"], json!(false));
        assert_eq!(code(&answers[1]), CODE_AI_RUNTIME_BUSY);
        assert_eq!(runtime.ended().await, Ended::Stopped { left: 2 });
        assert_eq!(runtime.node.started(), ["runs"]);
    }

    /// The router says an answer did not reach its IO: it goes again, the same one on the same
    /// trace, which says so, until no word comes.
    #[tokio::test(start_paused = true)]
    async fn an_answer_that_did_not_reach_its_node_goes_again() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        runtime.let_turns_go(1);
        runtime.send(turn("turn-1")).await;
        let answer = runtime.answer().await;
        let unreachable =
            |reason| build_unreachable("uuid-router", "uuid-own", "turn-1", "uuid-io", reason);
        // Only the node the answer went to speaks of it, beside the router.
        let mut others = build_not_taken("uuid-other", &answer, "node_busy", true, "");
        others.routing.src_l2_name = Some("IO.other@motherbee".to_string());
        runtime.send(others).await;
        let logged = runtime.answer().await;
        assert_eq!(logged.meta.msg_type, "system", "its control plane gets it");

        for wait in [5, 10] {
            runtime.notes.lock().unwrap().clear();
            runtime.send(unreachable("NODE_NOT_FOUND")).await;
            let asked = Instant::now();
            let again = timeout(Duration::from_secs(60), runtime.answers.recv())
                .await
                .expect("it goes again")
                .expect("the runtime runs");
            assert_eq!(asked.elapsed().as_secs(), wait);
            assert_eq!(again.payload, answer.payload);
            assert_eq!(again.routing.trace_id, "turn-1");
            let note = runtime.note_of("turn-1");
            assert_eq!(note.act, ["answered", "handover", "resent"]);
        }

        // What does not pass is not tried again: its node's control plane logs it, and the node
        // is told its answer is lost, once.
        assert!(runtime.node.lost().is_empty(), "it went again so far");
        runtime.send(unreachable("VPN_BLOCKED")).await;
        assert_eq!(runtime.answer().await.meta.msg_type, "system");
        runtime.send(unreachable("NODE_NOT_FOUND")).await;
        assert_eq!(runtime.answer().await.meta.msg_type, "system");
        assert_eq!(
            runtime.node.lost(),
            [("turn-1".to_string(), "VPN_BLOCKED".to_string())]
        );
    }

    /// An answer its node does not take for an hour is lost, and the node is told.
    #[tokio::test(start_paused = true)]
    async fn an_answer_not_taken_for_an_hour_is_lost_and_its_node_told() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        runtime.let_turns_go(1);
        runtime.send(turn("turn-1")).await;
        runtime.answer().await;
        let unreachable = || {
            build_unreachable(
                "uuid-router",
                "uuid-own",
                "turn-1",
                "uuid-io",
                "NODE_NOT_FOUND",
            )
        };
        let started = Instant::now();
        loop {
            runtime.send(unreachable()).await;
            match timeout(Duration::from_secs(90), runtime.answers.recv()).await {
                Ok(again) => {
                    assert_eq!(again.expect("the runtime runs").routing.trace_id, "turn-1")
                }
                Err(_) => break,
            }
        }
        assert!(started.elapsed() >= fluxbee_sdk::delivery::RETRY_WINDOW);
        assert_eq!(
            runtime.node.lost(),
            [(
                "turn-1".to_string(),
                "NODE_NOT_FOUND for an hour".to_string()
            )]
        );
    }

    /// With the router's link down an answer waits for it, and a stop waits for the answer.
    #[tokio::test(start_paused = true)]
    async fn an_answer_waits_for_the_routers_link() {
        let mut runtime = Harness::start(RuntimeConfig::default());
        runtime.link.send_replace(false);
        runtime.let_turns_go(1);
        runtime.send(turn("turn-1")).await;
        runtime.no_answer().await;
        runtime.ask_to_stop().await;
        runtime.no_answer().await;
        runtime.link.send_replace(true);
        assert_eq!(runtime.answer().await.routing.trace_id, "turn-1");
        assert_eq!(runtime.ended().await, Ended::Stopped { left: 0 });
    }
}
