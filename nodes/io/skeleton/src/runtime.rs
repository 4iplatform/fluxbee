//! The node's main: its log, its config at boot, the router with three lanes, the control loop, and
//! its stop (docs/io/io-skeleton-v1.md §4, rows 1, 2 and 12).

use std::sync::Arc;
use std::time::{Duration, Instant};

use fluxbee_sdk::blob::{BlobConfig, BlobToolkit};
use fluxbee_sdk::control_rules::{
    control_request, is_infrastructure_message, is_vault_secret_changed, ControlRequest, MSG_PING,
    MSG_PONG, MSG_STATUS, MSG_STATUS_RESPONSE,
};
use fluxbee_sdk::delivery::Undelivered;
use fluxbee_sdk::identity::{
    find_ilk_by_id_from_hive_id, identifier_to_write_to, identifiers_of_from_hive_id,
    same_person_from_hive_id, stable_ich_id,
};
use fluxbee_sdk::managed_node::managed_node_instance_dir_with_root;
use fluxbee_sdk::node_config::build_node_config_response_message;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, MSG_CONFIG_GET, MSG_CONFIG_SET,
    MSG_NODE_STATUS_GET, MSG_NODE_STATUS_GET_RESPONSE, SYSTEM_KIND,
};
use fluxbee_sdk::rpc::{build_not_taken, may_answer_not_taken};
use fluxbee_sdk::stop::{self, Held, Stop, STOP_LIMIT};
use fluxbee_sdk::{
    NodeConfig, NodeSender, NodeUuidMode, OperationalRouteProfile, RouteMatch, RouteTarget,
    RouterDispatcher, RpcCommandReceiver, VaultCallerOwned, VaultClient, ADMIN_KIND,
};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify, Semaphore};
use tracing_subscriber::EnvFilter;

use crate::channel::Channel;
use crate::contract::Reach;
use crate::control::{
    Control, CredentialReader, NoIdentity, VaultReader, BACKOFF_MAX, BACKOFF_MIN, CONTROL_VERBS,
};
use crate::conversations::now_ms;
use crate::door;
use crate::inbound::{identity_timeout, Inbound, InboundHandle};
use crate::listen::Request;
use crate::message::Outbound;
use crate::open::{
    find_through, found_is, is_own_address, open_through, refused, refused_payload, OpenRefused,
    OpenTo, FIND_DEADLINE, MSG_CONVERSATION_OPEN, MSG_CONVERSATION_OPEN_RESPONSE, NO_ADDRESS,
    OWN_ADDRESS,
};
use crate::outbound::{
    error_of, frontdesk_leave, is_for_the_channel, not_registering, outbound_of, send_through,
    settled_leave, Asker, Leave, NotSent, Refusal, Work, REGISTERING_LOOK, REGISTERING_WAIT,
    SEND_DEADLINE,
};
use crate::sent::SentAction;
use crate::settings::Settings;

/// The lane of the control plane, its notices and SY.vault's broadcasts.
const LANE_CONTROL: &str = "control";
/// The lane of the calls of the shared door of a channel that is called in, as SY.edge hands them.
const LANE_REQUESTS: &str = "requests";
/// The lane of everything else: messages for the channel.
const LANE_OUTBOUND: &str = "outbound";
/// How long the router is tried again between attempts.
const ROUTER_RETRY: Duration = Duration::from_secs(2);
/// How many messages for the channel wait for the send worker.
const OUTBOUND_QUEUE: usize = 1_024;
/// How many messages of the frontdesk wait at once for this hive's copy of identity
/// (`hold_for_the_copy`).
const WAITING_FOR_THE_COPY: usize = 64;

/// The send worker's queue, as the loops fill it. What is queued is in hand until it is done.
#[derive(Clone)]
struct Queue {
    work: mpsc::Sender<(Work, Held)>,
    stop: Stop,
}

impl Queue {
    /// Queues something new for the channel. It comes back when it is not taken: the node is stopping,
    /// or the queue is full.
    fn take(&self, work: Work) -> Result<(), Work> {
        let Some(held) = self.stop.take() else {
            return Err(work);
        };
        self.work
            .try_send((work, held))
            .map_err(|refused| refused.into_inner().0)
    }

    /// Queues the notice for the writer of the message `trace_id` (row 9).
    fn tell(&self, node: &str, notice: Outbound, trace_id: &str) {
        let work = Work::Notice(notice, trace_id.to_string());
        if self.work.try_send((work, self.stop.hold())).is_err() {
            tracing::warn!(node_name = %node, trace_id = %trace_id,
                "a writer's notice found the send queue full");
        }
    }
}

/// What a sender is told when the queue takes nothing more.
fn no_room(node: &str) -> String {
    format!("{node} is stopping, or holds {OUTBOUND_QUEUE} messages to send; send it again later")
}

/// Runs the node of the channel `C` until it is stopped. A node's `main` calls it.
pub fn run<C: Channel>() -> ! {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the tokio runtime");
    let code = match runtime.block_on(run_node::<C>()) {
        Ok(()) => 0,
        Err(error) => {
            tracing::error!(error = %format!("{error:#}"), "the IO node stopped on an error");
            1
        }
    };
    std::process::exit(code)
}

async fn run_node<C: Channel>() -> anyhow::Result<()> {
    fluxbee_sdk::logging::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let contract = C::contract();
    let problems = contract.problems();
    anyhow::ensure!(
        problems.is_empty(),
        "the channel's contract has mistakes: {}",
        problems.join("; ")
    );
    let settings = Settings::from_env()?;
    tracing::info!(node_name = %settings.node_name, channel = %contract.channel(), "IO node starting");

    let mut profile = OperationalRouteProfile::builder()
        .command_channel(LANE_CONTROL)
        .command_channel(LANE_OUTBOUND)
        .post_pending_rule(
            RouteMatch::any_msg_type(SYSTEM_KIND),
            RouteTarget::Command(LANE_CONTROL),
        )
        .post_pending_rule(
            RouteMatch::any_msg_type(ADMIN_KIND),
            RouteTarget::Command(LANE_CONTROL),
        );
    if let Reach::CalledIn { family, .. } = contract.reach() {
        profile = profile.command_channel(LANE_REQUESTS).post_pending_rule(
            RouteMatch::any_msg_type(family.clone()),
            RouteTarget::Command(LANE_REQUESTS),
        );
    }
    let profile = profile
        .post_pending_rule(RouteMatch::Any, RouteTarget::Command(LANE_OUTBOUND))
        .build()?;
    let dispatcher = RouterDispatcher::connect_with_retry(
        NodeConfig {
            name: settings.node_name.clone(),
            router_socket: settings.router_socket.clone(),
            uuid_persistence_dir: settings.uuid_dir.clone(),
            uuid_mode: NodeUuidMode::Persistent,
            config_dir: settings.config_dir.clone(),
            version: settings.version.clone(),
        },
        ROUTER_RETRY,
        profile,
    )
    .await?;

    let credentials: Arc<dyn CredentialReader> = match settings.ilk.as_ref() {
        Some(ilk) => Arc::new(VaultReader {
            client: VaultClient::for_primary(
                Arc::clone(&dispatcher),
                VaultCallerOwned::new(ilk.clone(), settings.node_name.clone()),
            ),
        }),
        None => Arc::new(NoIdentity),
    };
    let stop = Stop::new();
    // The node's own directory holds its index of conversations (docs/ich-and-identifiers-v1.md §6.2).
    let dir = managed_node_instance_dir_with_root(&settings.node_name, &settings.nodes_root)
        .inspect_err(|error| {
            tracing::warn!(node_name = %settings.node_name, error = %error,
                "the node's own directory cannot be told: its conversations are kept in memory");
        })
        .ok();
    let inbound = InboundHandle(Arc::new(Inbound::new(
        settings.node_name.clone(),
        settings.tenant.clone().unwrap_or_default(),
        settings.ilk.clone().unwrap_or_default(),
        contract.channel().to_string(),
        Arc::clone(&dispatcher),
        stop.clone(),
        dir.as_deref(),
    )?));
    let control = Arc::new(Control::<C>::boot(
        settings,
        contract,
        credentials,
        Arc::new(inbound.clone()),
    ));
    let (work, work_queue) = mpsc::channel(OUTBOUND_QUEUE);
    let queue = Queue {
        work,
        stop: stop.clone(),
    };
    let state = control.state();
    tracing::info!(node_name = %control.settings.node_name, state = %state.current_state.as_str(),
        config_version = state.config_version, "config at boot");
    // A channel that is called in asks for its channel's shared door as soon as the node is on its
    // router (row 11): before its login and whatever its login says, with or without a config, so
    // the door's address is there before the first credential is. In a task of its own: SY.admin
    // reads this node's contract (`CONFIG_GET`, on the control lane) while the ask waits.
    let door_ask = control.door().map(|door| {
        let dispatcher = Arc::clone(&dispatcher);
        let node = control.settings.node_name.clone();
        let channel = control.contract.channel().to_string();
        tokio::spawn(async move {
            door::ask_until_open(
                &node,
                &channel,
                &door,
                || door::ask_admin(&dispatcher, &channel),
                door::ask_again_after,
            )
            .await;
        })
    });
    control.start_at_boot();

    let refresh = Arc::new(Notify::new());
    let control_lane = dispatcher.take_command_receiver(LANE_CONTROL).await?;
    let outbound_lane = dispatcher.take_command_receiver(LANE_OUTBOUND).await?;
    let mut loops = vec![
        tokio::spawn(control_loop(
            Arc::clone(&control),
            Arc::clone(&dispatcher),
            control_lane,
            Arc::clone(&refresh),
            inbound.clone(),
            queue.clone(),
        )),
        tokio::spawn(send_worker(
            Sends {
                control: Arc::clone(&control),
                dispatcher: Arc::clone(&dispatcher),
                blobs: BlobToolkit::new(BlobConfig::default())?,
                inbound: inbound.clone(),
            },
            work_queue,
            stop.clone(),
        )),
        tokio::spawn(credentials_loop(
            Arc::clone(&control),
            Arc::clone(&dispatcher),
            Arc::clone(&refresh),
        )),
        tokio::spawn(outbound_loop(
            Arc::clone(&control),
            Arc::clone(&dispatcher),
            outbound_lane,
            inbound,
            queue,
        )),
    ];
    if matches!(control.contract.reach(), Reach::CalledIn { .. }) {
        let requests_lane = dispatcher.take_command_receiver(LANE_REQUESTS).await?;
        loops.push(tokio::spawn(requests_loop(
            Arc::clone(&control),
            requests_lane,
        )));
    }
    loops.extend(door_ask);

    let stopped_by = stop::asked().await;
    let node = &control.settings.node_name;
    tracing::info!(node_name = %node, signal = %stopped_by, "IO node stopping");
    // Its loops run until what is in hand ends: an answer being sent, word of a message that went.
    let left = stop.run(STOP_LIMIT).await;
    if left > 0 {
        tracing::warn!(node_name = %node, left, limit_s = STOP_LIMIT.as_secs(),
            "the node stopped with work in hand: what could be given back was");
    }
    control.stop();
    for task in loops {
        task.abort();
    }
    if let Err(error) = dispatcher.sender_snapshot().close().await {
        tracing::warn!(node_name = %node, error = %error, "the router did not end the connection");
    }
    Ok(())
}

/// A `system` answer to `incoming`, named `name`.
fn system_reply(sender: &NodeSender, incoming: &Message, name: &str, payload: Value) -> Message {
    Message {
        routing: Routing {
            src: sender.uuid().to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(incoming.routing.src.clone()),
            ttl: 16,
            trace_id: incoming.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(name.to_string()),
            ..Meta::default()
        },
        payload,
    }
}

/// The answer a refused control request names, in its verb's own shape, so its sender does not wait
/// out its timeout.
fn refusal_reply(sender: &NodeSender, incoming: &Message, verb: &str, reason: &str) -> Message {
    let refusal = json!({"status": "error", "error_code": "unauthorized", "message": reason});
    match verb {
        MSG_NODE_STATUS_GET => {
            system_reply(sender, incoming, MSG_NODE_STATUS_GET_RESPONSE, refusal)
        }
        MSG_PING => system_reply(sender, incoming, MSG_PONG, refusal),
        MSG_STATUS => system_reply(sender, incoming, MSG_STATUS_RESPONSE, refusal),
        _ => build_node_config_response_message(
            incoming,
            sender.uuid(),
            json!({"ok": false, "error": {"code": "unauthorized", "message": reason}}),
        ),
    }
}

/// The control lane: the control plane's requests, each answered; notices and replies never.
async fn control_loop<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    mut lane: RpcCommandReceiver,
    refresh: Arc<Notify>,
    inbound: InboundHandle,
    queue: Queue,
) {
    let node = control.settings.node_name.clone();
    let hive = node
        .split_once('@')
        .map(|(_, hive)| hive.to_string())
        .unwrap_or_default();
    while let Some(msg) = lane.recv().await {
        if let Some(word) = Undelivered::of(&msg) {
            if !hear(&word, &node, &inbound, &queue) {
                tracing::debug!(node_name = %node, src = ?word.from, reason = %word.reason,
                    "word of no message this node sent lately: not answered");
            }
            continue;
        }
        if is_infrastructure_message(&msg) {
            tracing::debug!(node_name = %node, msg = ?msg.meta.msg, src = ?msg.routing.src_l2_name,
                "a notice or a reply: not answered");
            continue;
        }
        if is_system_kind(&msg.meta.msg_type)
            && msg.meta.msg.as_deref() == Some(MSG_CONVERSATION_OPEN)
        {
            let identifiers = |person: &str| {
                identifiers_of_from_hive_id(&hive, person).map_err(|error| error.to_string())
            };
            let refusal = match control.open_request(&msg, identifiers) {
                Ok(request) => queue
                    .take(Work::Open(request))
                    .err()
                    .map(|_| refused("node_busy", no_room(&node))),
                Err(refusal) => Some(refusal),
            };
            if let Some(refusal) = refusal {
                tracing::warn!(node_name = %node, src = ?msg.routing.src_l2_name, code = %refusal.code,
                    detail = %refusal.message, "CONVERSATION_OPEN refused");
                answer_open(&dispatcher, &msg, refused_payload(&refusal)).await;
            }
            continue;
        }
        if is_vault_secret_changed(&msg) {
            if control.concerns(&msg.payload) {
                tracing::debug!(node_name = %node, "VAULT_SECRET_CHANGED for a credential of the node: read again");
                refresh.notify_one();
            }
            continue;
        }
        let sender = dispatcher.sender_snapshot();
        let reply = match control_request(&msg, &node, &CONTROL_VERBS) {
            ControlRequest::Run(MSG_CONFIG_GET) => Some(build_node_config_response_message(
                &msg,
                sender.uuid(),
                control.config_get_payload(),
            )),
            ControlRequest::Run(MSG_CONFIG_SET) => {
                // A CONFIG_SET reads credentials and starts the channel: it runs apart, so the
                // status is answered meanwhile.
                let control = Arc::clone(&control);
                let dispatcher = Arc::clone(&dispatcher);
                tokio::spawn(async move {
                    let payload = control.config_set(&msg).await;
                    let sender = dispatcher.sender_snapshot();
                    let reply = build_node_config_response_message(&msg, sender.uuid(), payload);
                    if let Err(error) = sender.send(reply).await {
                        tracing::warn!(error = %error, "the CONFIG_SET's answer was not sent");
                    }
                });
                None
            }
            ControlRequest::Run(MSG_NODE_STATUS_GET) => Some(system_reply(
                &sender,
                &msg,
                MSG_NODE_STATUS_GET_RESPONSE,
                control.status_payload(),
            )),
            ControlRequest::Run(MSG_PING) => Some(system_reply(
                &sender,
                &msg,
                MSG_PONG,
                control.ping_payload(),
            )),
            ControlRequest::Run(MSG_STATUS) => Some(system_reply(
                &sender,
                &msg,
                MSG_STATUS_RESPONSE,
                control.status_response_payload(),
            )),
            ControlRequest::Refuse { verb, reason } => {
                tracing::warn!(node_name = %node, src = ?msg.routing.src_l2_name, verb = %verb,
                    reason = %reason, "control request refused");
                Some(refusal_reply(&sender, &msg, verb, &reason))
            }
            ControlRequest::Run(_) | ControlRequest::Other => {
                if is_system_kind(&msg.meta.msg_type) {
                    let name = msg.meta.msg.clone().unwrap_or_default();
                    Some(build_node_config_response_message(
                        &msg,
                        sender.uuid(),
                        json!({"ok": false, "node_name": node,
                               "error": {"code": "unknown_system_msg",
                                         "message": format!("Unsupported control-plane command: {name}")}}),
                    ))
                } else {
                    tracing::debug!(node_name = %node, msg = ?msg.meta.msg, "an admin message that is no control verb: not answered");
                    None
                }
            }
        };
        if let Some(reply) = reply {
            if let Err(error) = sender.send(reply).await {
                tracing::warn!(node_name = %node, error = %error, "a control answer was not sent");
            }
        }
    }
}

/// Acts on `word`, when it is of a message this node sent lately (row 9). Returns whether it is.
fn hear(word: &Undelivered, node: &str, inbound: &InboundHandle, queue: &Queue) -> bool {
    let Some(action) = inbound.0.undelivered(word) else {
        return false;
    };
    let what = match word.from.as_deref() {
        Some(from) => format!("was not taken: {} ({from})", word.reason),
        None => format!("did not reach its node: {} (the router)", word.reason),
    };
    act(action, &what, &word.trace_id, node, inbound, queue);
    true
}

/// Acts on word of the message `trace_id`, which this node sent (row 9): `what` says it, for the log.
fn act(
    action: SentAction,
    what: &str,
    trace_id: &str,
    node: &str,
    inbound: &InboundHandle,
    queue: &Queue,
) {
    match action {
        SentAction::GivenBack => {
            tracing::debug!(node_name = %node, trace_id = %trace_id, what = %what,
            "a message this node sent goes back to its channel, which keeps it")
        }
        SentAction::Resend(message, wait) => {
            tracing::warn!(node_name = %node, trace_id = %trace_id, what = %what,
                wait_s = wait.as_secs(), "a message this node sent goes again");
            inbound.0.resend_later(*message, wait);
        }
        SentAction::Tell(notice) => {
            tracing::warn!(node_name = %node, trace_id = %trace_id, what = %what,
                "a message this node sent is given up: its writer is told");
            queue.tell(node, notice, trace_id);
        }
        SentAction::Untold => tracing::warn!(node_name = %node, trace_id = %trace_id, what = %what,
            "a message this node sent is given up: nothing answers its arrival, so nobody is told"),
    }
}

/// How often the credentials are read again without a notice from SY.vault.
const CREDENTIALS_CHECK: Duration = Duration::from_secs(15 * 60);
/// How often the router link is looked at, to read the credentials again after a reconnect.
const LINK_LOOK: Duration = Duration::from_secs(2);

/// A read of the credentials that SY.vault could not answer, to be made again.
struct ReadAgain {
    at: Instant,
    wait: Duration,
}

impl ReadAgain {
    /// After `last`, which failed too, if any: from 5 to 60 s.
    fn after(last: Option<Self>) -> Self {
        let wait = last.map_or(BACKOFF_MIN, |last| (last.wait * 2).min(BACKOFF_MAX));
        Self {
            at: Instant::now() + wait,
            wait,
        }
    }
}

/// The credentials' refresh: on SY.vault's notice for a credential of the node, after a router
/// reconnect (a notice may have been missed), every 15 minutes, and soon after a read SY.vault could
/// not answer (A-465). A notice brings a new value, and nothing else: a value saved again as it
/// was, or SY.vault's own start, tries no refused login again (A-441, A-538, A-541).
async fn credentials_loop<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    refresh: Arc<Notify>,
) {
    let mut check = tokio::time::interval(CREDENTIALS_CHECK);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    check.tick().await;
    let mut look = tokio::time::interval(LINK_LOOK);
    let mut was_connected = dispatcher.sender_snapshot().is_connected();
    let mut again: Option<ReadAgain> = None;
    loop {
        tokio::select! {
            _ = refresh.notified() => {}
            _ = check.tick() => {}
            _ = look.tick() => {
                let connected = dispatcher.sender_snapshot().is_connected();
                let reconnected = connected && !was_connected;
                was_connected = connected;
                let due = again.as_ref().is_some_and(|again| again.at <= Instant::now());
                if reconnected {
                    tracing::info!(node_name = %control.settings.node_name, "the router link is back: the credentials are read again");
                } else if !due {
                    continue;
                }
            }
        };
        again = match control.refresh_credentials().await {
            true => None,
            false => Some(ReadAgain::after(again)),
        };
    }
}

/// Why a message for the channel is not taken now, or a conversation not opened.
pub(crate) struct NotRunning {
    /// `not_configured`, or `channel_not_running`.
    pub reason: &'static str,
    pub detail: String,
    /// The same message may go later: the node has its config, and its channel starts, waits for its
    /// credential or is tried again. An answer that comes right after the IO's own restart is one
    /// (FINDINGS A-454).
    pub retryable: bool,
}

/// While the channel does not run, its reason (the rule of docs/io/io-skeleton-v1.md §4, row 8).
pub(crate) fn not_running<C: Channel>(control: &Control<C>) -> Option<NotRunning> {
    let problem = control
        .channel_problem()
        .filter(|problem| problem.code != "listen_failed" && !connection_state(&problem.code))?;
    let configured = !matches!(problem.code.as_str(), "not_configured" | "unconfigured");
    Some(NotRunning {
        reason: if configured {
            "channel_not_running"
        } else {
            "not_configured"
        },
        detail: format!("{}: {}", problem.code, problem.message),
        retryable: configured,
    })
}

fn connection_state(code: &str) -> bool {
    matches!(
        code,
        "connecting" | "auth_failed" | "untrusted_certificate" | "unreachable"
    )
}

/// The outbound lane: messages for the channel, queued for the send worker. One from a node this IO
/// does not send for is answered `NOT_TAKEN` `not_allowed` here, so it never takes a place in the
/// queue (stage 2 §5). The frontdesk's goes only to a person it is registering, and waits for this
/// hive's copy of identity to say so (`hold_for_the_copy`). The rest is `take_outbound`'s.
async fn outbound_loop<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    mut lane: RpcCommandReceiver,
    inbound: InboundHandle,
    queue: Queue,
) {
    let node = control.settings.node_name.clone();
    let waiting = Arc::new(Semaphore::new(WAITING_FOR_THE_COPY));
    while let Some(msg) = lane.recv().await {
        if !is_for_the_channel(&msg) {
            tracing::debug!(node_name = %node, msg = ?msg.meta.msg, "a notice or a reply on the outbound lane: not answered");
            continue;
        }
        match control.who_asks(&msg) {
            Err(refusal) => {
                refuse_sender(&dispatcher, &node, &msg, &refusal).await;
                continue;
            }
            Ok(Asker::DstNode) => {}
            Ok(Asker::Frontdesk) => {
                let hive = inbound.0.hive();
                match frontdesk_leave(&msg, &node, |person| registration_status(hive, person)) {
                    Leave::Goes => {}
                    Leave::Refused(refusal) => {
                        refuse_frontdesk(&dispatcher, &node, &msg, &refusal).await;
                        continue;
                    }
                    Leave::NotYet => {
                        let onward = Onward {
                            control: Arc::clone(&control),
                            dispatcher: Arc::clone(&dispatcher),
                            inbound: inbound.clone(),
                            queue: queue.clone(),
                        };
                        hold_for_the_copy(onward, msg, &waiting).await;
                        continue;
                    }
                }
            }
        }
        take_outbound(&control, &dispatcher, &node, &inbound, &queue, msg).await;
    }
}

/// Takes `msg`, a message for the channel whose sender this IO sends for. A message this IO sent
/// that its agent did not run goes again (row 9, FINDINGS A-454); any other error that answers one
/// is told to its writer with row 9's notice, and only its code is logged (FINDINGS A-452). While
/// the channel does not run, the message is answered with the reason; with the queue full, or the
/// node stopping, `node_busy`. Otherwise it is queued for the send worker.
async fn take_outbound<C: Channel>(
    control: &Control<C>,
    dispatcher: &RouterDispatcher,
    node: &str,
    inbound: &InboundHandle,
    queue: &Queue,
    msg: Message,
) {
    if Undelivered::of(&msg).is_some_and(|word| hear(&word, node, inbound, queue)) {
        return;
    }
    if let Some(error) = error_of(&msg) {
        if let Some(action) = inbound.0.failed(&msg, &error) {
            let from = msg.routing.src_l2_name.as_deref().unwrap_or_default();
            let what = format!("was answered with an error: {} ({from})", error.code);
            act(action, &what, &msg.routing.trace_id, node, inbound, queue);
            return;
        }
    }
    if let Some(why) = not_running(control) {
        refuse(dispatcher, &msg, why.reason, why.retryable, &why.detail).await;
    } else if let Err(Work::Message(msg)) = queue.take(Work::Message(msg)) {
        refuse(dispatcher, &msg, "node_busy", true, &no_room(node)).await;
    }
}

/// The registration status of `person` in this hive's copy of identity, as its shared memory names
/// it; `None` when the copy holds no such person, or could not be read.
fn registration_status(hive: &str, person: &str) -> Option<String> {
    find_ilk_by_id_from_hive_id(hive, person)
        .ok()
        .flatten()
        .map(|ilk| ilk.registration_status)
}

/// What `hold_for_the_copy`'s task goes on with.
struct Onward<C> {
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    inbound: InboundHandle,
    queue: Queue,
}

/// Holds `msg`, a message of the frontdesk, while this hive's copy of identity catches up with the
/// status the frontdesk wrote on the motherbee (docs/registration-by-capability-v1.md §5.3; the
/// operator, 2026-12-22: *"el IO espera a su copia"*). It waits on a task of its own, so no other
/// send waits for it, and it is in hand until it is done:
///
/// - the copy says `registering` within `REGISTERING_WAIT`: it goes on as any message
///   (`take_outbound`);
/// - it does not, or says the person is registered: refused, `not_allowed`;
/// - the node stops meanwhile, or `WAITING_FOR_THE_COPY` messages already wait: `node_busy`, to be
///   sent again.
async fn hold_for_the_copy<C: Channel>(with: Onward<C>, msg: Message, waiting: &Arc<Semaphore>) {
    let node = with.control.settings.node_name.clone();
    let place = Arc::clone(waiting).try_acquire_owned().ok();
    let in_hand = with.queue.stop.take();
    let (Some(place), Some(in_hand)) = (place, in_hand) else {
        let detail = format!(
            "{node} is stopping, or holds {WAITING_FOR_THE_COPY} messages of the frontdesk that \
             wait for identity; send it again later"
        );
        refuse(&with.dispatcher, &msg, "node_busy", true, &detail).await;
        return;
    };
    tracing::info!(node_name = %node, trace_id = %msg.routing.trace_id,
        "a message of the frontdesk waits for identity's copy to say its person is registering");
    tokio::spawn(async move {
        let (_place, _in_hand) = (place, in_hand);
        let Onward {
            control,
            dispatcher,
            inbound,
            queue,
        } = with;
        let hive = inbound.0.hive().to_string();
        let started = Instant::now();
        let read = || frontdesk_leave(&msg, &node, |person| registration_status(&hive, person));
        let leave = tokio::select! {
            leave = settled_leave(read, REGISTERING_LOOK, REGISTERING_WAIT) => leave,
            () = queue.stop.begun() => {
                refuse(&dispatcher, &msg, "node_busy", true, &no_room(&node)).await;
                return;
            }
        };
        let waited_ms = started.elapsed().as_millis();
        match leave {
            Leave::Goes => {
                tracing::info!(node_name = %node, trace_id = %msg.routing.trace_id, waited_ms,
                    "identity's copy says the person is registering: the frontdesk's message goes on");
                take_outbound(&control, &dispatcher, &node, &inbound, &queue, msg).await;
            }
            Leave::NotYet => {
                refuse_frontdesk(&dispatcher, &node, &msg, &not_registering(&node)).await;
            }
            Leave::Refused(refusal) => {
                refuse_frontdesk(&dispatcher, &node, &msg, &refusal).await;
            }
        }
    });
}

/// The send worker: one thing at a time, in the order they came. Past the time of the node's stop,
/// what is left goes back to its senders.
async fn send_worker<C: Channel>(
    sends: Sends<C>,
    mut queue: mpsc::Receiver<(Work, Held)>,
    stop: Stop,
) {
    while let Some((work, _held)) = queue.recv().await {
        if stop.is_over() {
            sends.give_back(&work, false).await;
            continue;
        }
        tokio::select! {
            () = sends.run(&work) => {}
            () = stop.over() => sends.give_back(&work, true).await,
        }
    }
}

/// What the send worker sends with. The inbound finds who holds an address a conversation is opened
/// to.
struct Sends<C> {
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    blobs: BlobToolkit,
    inbound: InboundHandle,
}

impl<C: Channel> Sends<C> {
    /// Does `work` through the running instance. A message that is not sent is answered `NOT_TAKEN`
    /// with the reason, and whether it may go later: its sender, which keeps it, then sends it again
    /// (FINDINGS A-459). A writer's notice that is not sent is logged. A message's sender is checked
    /// again, since the config may change while it waits; and the frontdesk's person, since their
    /// registration may end: what the copy says now decides, with no more wait.
    async fn run(&self, work: &Work) {
        let control = &self.control;
        let dispatcher = &self.dispatcher;
        let node = control.settings.node_name.as_str();
        match work {
            Work::Message(msg) => match control.who_asks(msg) {
                Err(refusal) => {
                    refuse_sender(dispatcher, node, msg, &refusal).await;
                    return;
                }
                Ok(Asker::DstNode) => {}
                Ok(Asker::Frontdesk) => {
                    let hive = self.inbound.0.hive();
                    let refusal = match frontdesk_leave(msg, node, |person| {
                        registration_status(hive, person)
                    }) {
                        Leave::Goes => None,
                        Leave::NotYet => Some(not_registering(node)),
                        Leave::Refused(refusal) => Some(refusal),
                    };
                    if let Some(refusal) = refusal {
                        refuse_frontdesk(dispatcher, node, msg, &refusal).await;
                        return;
                    }
                }
            },
            Work::Open(request) => {
                if let Some(refusal) = control.sender_refusal(&request.msg) {
                    tracing::warn!(node_name = %node, detail = %refusal.detail, "CONVERSATION_OPEN refused");
                    let payload = refused_payload(&refused(refusal.reason, refusal.detail));
                    answer_open(dispatcher, &request.msg, payload).await;
                    return;
                }
            }
            Work::Notice(..) => {}
        }
        let Some((instance, address)) = control.current_instance() else {
            let why = not_running(control).unwrap_or_else(|| NotRunning {
                reason: "channel_not_running",
                detail: "the channel stopped".to_string(),
                retryable: true,
            });
            match work {
                Work::Message(msg) => {
                    refuse(dispatcher, msg, why.reason, why.retryable, &why.detail).await;
                }
                Work::Open(request) => {
                    let payload = refused_payload(&refused(why.reason, why.detail));
                    answer_open(dispatcher, &request.msg, payload).await;
                }
                Work::Notice(_, trace_id) => {
                    tracing::warn!(node_name = %node, trace_id = %trace_id,
                        "a writer's notice came while the channel does not run: dropped")
                }
            }
            return;
        };
        let channel = control.contract.channel();
        let conversations = self.inbound.0.conversations();
        match work {
            Work::Message(msg) => {
                // The node's own ICH: its channel's type and its address outside, as identity has
                // it. A message is this node's by it (docs/ich-and-identifiers-v1.md §6.1).
                let own_ich = match stable_ich_id(channel, &address) {
                    Ok(ich) => ich,
                    Err(error) => {
                        let detail = format!("the node's ICH cannot be told: {error}");
                        refuse(dispatcher, msg, "channel_not_running", true, &detail).await;
                        return;
                    }
                };
                // A copy names a person: their identifier of the channel's type, as this IO's
                // tenant sees it (docs/ich-and-identifiers-v1.md §3.5, §7.2).
                let tenant = control.settings.tenant.as_deref().unwrap_or_default();
                let hive = self.inbound.0.hive();
                let copy_address = |person: &str| {
                    let identifiers =
                        identifiers_of_from_hive_id(hive, person).map_err(|error| {
                            format!("identity's shared memory was not read: {error}")
                        })?;
                    identifier_to_write_to(&identifiers, channel, tenant)
                        .map(|held| held.identifier.clone())
                        .ok_or_else(|| {
                            format!("{person} has no address in {channel} this IO can write to")
                        })
                };
                let read = outbound_of(
                    msg,
                    &own_ich,
                    conversations,
                    C::forwards(),
                    &self.blobs,
                    copy_address,
                )
                .await;
                match read {
                    Err(refusal) => {
                        refuse(dispatcher, msg, refusal.reason, false, &refusal.detail).await;
                    }
                    Ok(out) => {
                        let trace_id = msg.routing.trace_id.as_str();
                        if let Err(not_sent) =
                            self.send(&instance, out, trace_id, "a message").await
                        {
                            let NotSent { why, may_go_later } = not_sent;
                            refuse(dispatcher, msg, "not_sent", may_go_later, &why).await;
                        }
                    }
                }
            }
            Work::Notice(out, trace_id) => {
                let _ = self
                    .send(&instance, out.clone(), trace_id, "a writer's notice")
                    .await;
            }
            Work::Open(request) => {
                let payload = match self.open_to(&instance, &address, &request.to).await {
                    Ok((person, to)) => {
                        open_through(
                            &*instance,
                            &address,
                            channel,
                            &to,
                            &person,
                            conversations,
                            SEND_DEADLINE,
                        )
                        .await
                    }
                    Err(refusal) => refused_payload(&refusal),
                };
                if payload["ok"] == true {
                    tracing::info!(node_name = %node, "a conversation was opened to write first");
                } else {
                    tracing::warn!(node_name = %node, error = %payload["error"], "CONVERSATION_OPEN refused");
                }
                answer_open(dispatcher, &request.msg, payload).await;
            }
        }
    }

    /// Whom `to` names, for the channel to open a conversation with: the person's ILK and their
    /// address in the channel, or why none opens. `own` is the node's own address there.
    ///
    /// - A person with an address goes as the door read them.
    /// - An address as text: who holds it, found as a writer is, and registered when nobody holds
    ///   it and the request says so (docs/ich-and-identifiers-v1.md §7.1).
    /// - A person the node has no address of: the channel is asked who they are by what identity
    ///   holds of them (`Channel::find`), and whom it answers enters by the writer's door, where
    ///   SY.identity writes the address on whoever its channel proved them to be. The conversation
    ///   opens only when that is the person the request named (stage 2 §4).
    ///
    /// Nobody writes to the node's own address, a person's or one written.
    async fn open_to(
        &self,
        instance: &C,
        own: &str,
        to: &OpenTo,
    ) -> Result<(String, String), OpenRefused> {
        let control = &self.control;
        let channel = control.contract.channel();
        let not_own = |address: &str| {
            if is_own_address(channel, own, address) {
                return Err(refused(
                    OWN_ADDRESS,
                    "the address is this connection's own: it writes to others",
                ));
            }
            Ok(())
        };
        let identity_wait =
            || identity_timeout(&control.state().effective_config.unwrap_or_default());
        match to {
            OpenTo::Person { person, address } => {
                not_own(address)?;
                Ok((person.clone(), address.clone()))
            }
            OpenTo::Address { address, register } => {
                not_own(address)?;
                let person = self
                    .inbound
                    .holder(address, *register, identity_wait())
                    .await?;
                Ok((person, address.clone()))
            }
            OpenTo::Sought { person, known } => {
                let Some(finds_by) = control.contract.finds_by() else {
                    return Err(refused(
                        NO_ADDRESS,
                        format!("{person} has no address in {channel} this IO can write to"),
                    ));
                };
                let found = find_through(instance, finds_by, person, known, FIND_DEADLINE).await?;
                not_own(&found.address)?;
                let answered = self.inbound.found(&found, identity_wait()).await?;
                let hive = self.inbound.0.hive();
                found_is(person, &answered, |one, other| {
                    same_person_from_hive_id(hive, one, other).ok()
                })?;
                Ok((person.clone(), found.address))
            }
        }
    }

    /// Sends `out`, which is `what`, on the trace `trace_id`, counted for the status: why not, when it
    /// did not go.
    async fn send(
        &self,
        instance: &C,
        mut out: Outbound,
        trace_id: &str,
        what: &str,
    ) -> Result<(), NotSent> {
        let node = self.control.settings.node_name.as_str();
        out.person_name = self.control.person_name();
        // Its line in the log says when it left the node, on which trace, and no address or id of
        // its medium (FINDINGS A-563).
        let (files, started) = (out.files.len(), Instant::now());
        match send_through(instance, &out, SEND_DEADLINE).await {
            Ok(_) => {
                // Its conversation is kept 400 days from its last message, this one (§6.2).
                if let Some(thread_id) = out.thread_id.as_deref() {
                    self.inbound.0.conversations().went(thread_id, now_ms());
                }
                self.control.send_went();
                tracing::info!(node_name = %node, trace_id = %trace_id, files,
                    ms = started.elapsed().as_millis() as u64, "{what} went to its medium");
                Ok(())
            }
            Err(not_sent) => {
                self.control.send_failed(&not_sent.why, trace_id);
                tracing::warn!(node_name = %node, trace_id = %trace_id, error = %not_sent.why,
                    may_go_later = not_sent.may_go_later, files,
                    ms = started.elapsed().as_millis() as u64, "{what} was not sent");
                Err(not_sent)
            }
        }
    }

    /// Gives `work` back to its sender, past the time of the node's stop: to be sent again later,
    /// unless it is a message `cut` while it was being sent, which may have gone.
    async fn give_back(&self, work: &Work, cut: bool) {
        let node = self.control.settings.node_name.as_str();
        let later = format!("{node} stopped before it was done; send it again later");
        match work {
            Work::Message(msg) if cut => {
                let detail = format!("{node} stopped while it was being sent: it may have gone");
                refuse(&self.dispatcher, msg, "not_sent", false, &detail).await;
            }
            Work::Message(msg) => refuse(&self.dispatcher, msg, "node_busy", true, &later).await,
            Work::Open(request) => {
                let payload = refused_payload(&refused("node_busy", later));
                answer_open(&self.dispatcher, &request.msg, payload).await;
            }
            Work::Notice(_, trace_id) => tracing::warn!(node_name = %node, trace_id = %trace_id,
                "the node stopped: a writer's notice was not sent"),
        }
    }
}

/// Answers `msg` `NOT_TAKEN` `not_allowed`: its sender is not the node this IO sends for (stage 2
/// §5, A-421). A WARN names the sender and the trace, never the text.
async fn refuse_sender(
    dispatcher: &RouterDispatcher,
    node: &str,
    msg: &Message,
    refusal: &Refusal,
) {
    tracing::warn!(node_name = %node, trace_id = %msg.routing.trace_id, detail = %refusal.detail,
        "a message for the channel from a node this IO does not send for: refused");
    refuse(dispatcher, msg, refusal.reason, false, &refusal.detail).await;
}

/// Answers `msg`, a message of the frontdesk, `NOT_TAKEN` `not_allowed`: it is not let out
/// (docs/registration-by-capability-v1.md §5.3). A WARN names the trace and why, never the text.
async fn refuse_frontdesk(
    dispatcher: &RouterDispatcher,
    node: &str,
    msg: &Message,
    refusal: &Refusal,
) {
    tracing::warn!(node_name = %node, trace_id = %msg.routing.trace_id, detail = %refusal.detail,
        "a message of the frontdesk is not let out: refused");
    refuse(dispatcher, msg, refusal.reason, false, &refusal.detail).await;
}

/// Answers a `CONVERSATION_OPEN` with `payload` (stage 2 §4).
async fn answer_open(dispatcher: &RouterDispatcher, msg: &Message, payload: Value) {
    let sender = dispatcher.sender_snapshot();
    let answer = system_reply(&sender, msg, MSG_CONVERSATION_OPEN_RESPONSE, payload);
    if let Err(error) = sender.send(answer).await {
        tracing::warn!(error = %error, "a CONVERSATION_OPEN_RESPONSE was not sent");
    }
}

/// Answers `msg`, a message for the channel, `NOT_TAKEN` with `reason`, and whether the same message
/// may go later.
async fn refuse(
    dispatcher: &RouterDispatcher,
    msg: &Message,
    reason: &str,
    retryable: bool,
    detail: &str,
) {
    if !may_answer_not_taken(msg) {
        return;
    }
    let sender = dispatcher.sender_snapshot();
    let answer = build_not_taken(sender.uuid(), msg, reason, retryable, detail);
    if let Err(error) = sender.send(answer).await {
        tracing::warn!(error = %error, "a NOT_TAKEN was not sent");
    }
}

/// A call of the channel's shared door as `listen` takes it (row 11,
/// docs/edge-ingress-spec-v6.md §18.5): its method, the path after the door's key, its query and
/// the declared headers that came, from the message's context; and its body, the exact bytes that
/// came, SY.edge's wrapper undone. An error says why a message of the family has no door's shape.
pub(crate) fn request_of(msg: &Message) -> Result<Request, String> {
    let body = fluxbee_sdk::shared_door::call_body(&msg.payload)?;
    let context = msg.meta.context.as_ref();
    let text = |key: &str| {
        context
            .and_then(|context| context.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    // A header is text by its name, in lower case, as the contract's door declares it.
    let headers: std::collections::BTreeMap<String, String> = context
        .and_then(|context| context.get("headers"))
        .and_then(Value::as_object)
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.to_ascii_lowercase(), value.as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Request::new(
        &text("method").unwrap_or_else(|| "POST".to_string()),
        &text("path").unwrap_or_else(|| "/".to_string()),
        text("query"),
        headers,
        body,
    ))
}

/// The requests lane: the calls of the channel's shared door, each handed to the running channel's
/// `listen`. There is no reply to give: SY.edge answered the provider already. A message of the
/// family that is no door's call is dropped with a warning, and so is a call that comes while the
/// channel does not run: the node's own sweep covers what it missed. Each call that reaches the
/// node is counted, for the status.
async fn requests_loop<C: Channel>(control: Arc<Control<C>>, mut lane: RpcCommandReceiver) {
    let node = control.settings.node_name.clone();
    let door = control.door();
    while let Some(msg) = lane.recv().await {
        let request = match request_of(&msg) {
            Ok(request) => request,
            Err(why) => {
                tracing::warn!(node_name = %node, trace_id = %msg.routing.trace_id, why = %why,
                    "a message of the channel's family is no call of its door: dropped");
                continue;
            }
        };
        let request = match door.as_ref() {
            Some(door) => {
                door.call_reached();
                request.counted_by(Arc::clone(door))
            }
            None => request,
        };
        let target = {
            let slot = control
                .slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.running
                .as_ref()
                .map(|running| running.requests.clone())
        };
        match target {
            Some(requests) => {
                if requests.send(request).await.is_err() {
                    tracing::warn!(node_name = %node, "a call came while the channel restarted: dropped");
                }
            }
            None => {
                let reason = not_running(&control).map_or("channel_not_running", |why| why.reason);
                tracing::warn!(node_name = %node, reason = %reason,
                    "a call came while the channel does not run: dropped");
            }
        }
    }
}
