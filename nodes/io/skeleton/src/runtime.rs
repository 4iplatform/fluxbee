//! The node's main: its log, its config at boot, the router with three lanes, the control loop, and
//! its stop (docs/io/io-skeleton-v1.md §4, rows 1, 2 and 12).

use std::sync::Arc;
use std::time::Duration;

use fluxbee_sdk::blob::{BlobConfig, BlobToolkit};
use fluxbee_sdk::control_rules::{
    control_request, is_infrastructure_message, is_vault_secret_changed, ControlRequest, MSG_PING,
    MSG_PONG, MSG_STATUS, MSG_STATUS_RESPONSE,
};
use fluxbee_sdk::identity::list_ich_options_from_hive_id;
use fluxbee_sdk::node_config::build_node_config_response_message;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, MSG_CONFIG_GET, MSG_CONFIG_SET,
    MSG_NODE_STATUS_GET, MSG_NODE_STATUS_GET_RESPONSE, MSG_NOT_TAKEN, SYSTEM_KIND,
};
use fluxbee_sdk::rpc::{build_not_taken, may_answer_not_taken};
use fluxbee_sdk::{
    NodeConfig, NodeSender, NodeUuidMode, OperationalRouteProfile, RouteMatch, RouteTarget,
    RouterDispatcher, RpcCommandReceiver, VaultCallerOwned, VaultClient, ADMIN_KIND,
};
use serde_json::{json, Map, Value};
use tokio::sync::{mpsc, oneshot, Notify};
use tracing_subscriber::EnvFilter;

use crate::channel::Channel;
use crate::contract::Reach;
use crate::control::{Control, CredentialReader, NoIdentity, VaultReader, CONTROL_VERBS};
use crate::inbound::{Inbound, InboundHandle, NotTakenAction};
use crate::listen::Request;
use crate::message::Outbound;
use crate::open::{
    open_through, refused, refused_payload, MSG_CONVERSATION_OPEN, MSG_CONVERSATION_OPEN_RESPONSE,
};
use crate::outbound::{
    error_of, is_for_the_channel, outbound_of, send_through, Refusal, Work, SEND_DEADLINE,
};
use crate::settings::Settings;

/// The lane of the control plane, its notices and SY.vault's broadcasts.
const LANE_CONTROL: &str = "control";
/// The lane of the calls SY.edge sends to a channel that is called in.
const LANE_REQUESTS: &str = "requests";
/// The lane of everything else: messages for the channel.
const LANE_OUTBOUND: &str = "outbound";
/// How long SY.edge's call waits for the channel's reply.
const REQUEST_REPLY_WAIT: Duration = Duration::from_secs(25);
/// How long the router is tried again between attempts.
const ROUTER_RETRY: Duration = Duration::from_secs(2);
/// How many messages for the channel wait for the send worker.
const OUTBOUND_QUEUE: usize = 1_024;
/// The wait before a message a busy node refused is sent again.
const RESEND_WAIT: Duration = Duration::from_secs(5);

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
    if let Reach::CalledIn { family } = contract.reach() {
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
    let inbound = InboundHandle(Arc::new(Inbound::new(
        settings.node_name.clone(),
        settings.tenant.clone().unwrap_or_default(),
        settings.ilk.clone().unwrap_or_default(),
        contract.channel().to_string(),
        Arc::clone(&dispatcher),
    )?));
    let control = Arc::new(Control::<C>::boot(
        settings,
        contract,
        credentials,
        Arc::new(inbound.clone()),
    ));
    let (work, work_queue) = mpsc::channel(OUTBOUND_QUEUE);
    let state = control.state();
    tracing::info!(node_name = %control.settings.node_name, state = %state.current_state.as_str(),
        config_version = state.config_version, "config at boot");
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
            work.clone(),
        )),
        tokio::spawn(send_worker(
            Arc::clone(&control),
            Arc::clone(&dispatcher),
            BlobToolkit::new(BlobConfig::default())?,
            work_queue,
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
            work,
        )),
    ];
    if matches!(control.contract.reach(), Reach::CalledIn { .. }) {
        let requests_lane = dispatcher.take_command_receiver(LANE_REQUESTS).await?;
        loops.push(tokio::spawn(requests_loop(
            Arc::clone(&control),
            Arc::clone(&dispatcher),
            requests_lane,
        )));
    }

    let stopped_by = wait_for_stop().await;
    tracing::info!(node_name = %control.settings.node_name, signal = %stopped_by, "IO node stopping");
    control.stop();
    for task in loops {
        task.abort();
    }
    let _ = dispatcher.sender_snapshot().close().await;
    Ok(())
}

/// Waits for `SIGTERM` or ctrl-c, and names which came.
async fn wait_for_stop() -> &'static str {
    let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(term) => term,
        Err(error) => {
            tracing::warn!(error = %error, "no SIGTERM handler; waiting for ctrl-c only");
            let _ = tokio::signal::ctrl_c().await;
            return "ctrl-c";
        }
    };
    tokio::select! {
        _ = term.recv() => "SIGTERM",
        _ = tokio::signal::ctrl_c() => "ctrl-c",
    }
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
    work: mpsc::Sender<Work>,
) {
    let node = control.settings.node_name.clone();
    let hive = node
        .split_once('@')
        .map(|(_, hive)| hive.to_string())
        .unwrap_or_default();
    while let Some(msg) = lane.recv().await {
        if is_system_kind(&msg.meta.msg_type) && msg.meta.msg.as_deref() == Some(MSG_NOT_TAKEN) {
            match inbound.0.not_taken(&msg) {
                Some(NotTakenAction::Resend(message)) => {
                    let inbound = inbound.clone();
                    tokio::spawn(async move {
                        tokio::time::sleep(RESEND_WAIT).await;
                        inbound.0.resend(message).await;
                    });
                }
                Some(NotTakenAction::Notice(notice)) => {
                    tell_writer(&work, &node, notice, msg.routing.trace_id.clone());
                }
                None => tracing::debug!(node_name = %node, src = ?msg.routing.src_l2_name,
                    "a NOT_TAKEN of no message this node sent lately: not answered"),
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
            let options =
                || list_ich_options_from_hive_id(&hive).map_err(|error| error.to_string());
            let refusal = match control.open_request(&msg, options) {
                Ok(request) => match work.try_send(Work::Open(request)) {
                    Ok(()) => None,
                    Err(_) => Some(refused(
                        "node_busy",
                        format!("{node} holds {OUTBOUND_QUEUE} messages to send; ask again later"),
                    )),
                },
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

/// Queues `notice`, for the writer of the message `trace_id` (row 9).
fn tell_writer(work: &mpsc::Sender<Work>, node: &str, notice: Outbound, trace_id: String) {
    if work.try_send(Work::Notice(notice, trace_id)).is_err() {
        tracing::warn!(node_name = %node, "a writer's notice found the send queue full");
    }
}

/// How often the credentials are read again without a notice from SY.vault.
const CREDENTIALS_CHECK: Duration = Duration::from_secs(15 * 60);
/// How often the router link is looked at, to read the credentials again after a reconnect.
const LINK_LOOK: Duration = Duration::from_secs(2);

/// The credentials' refresh: on SY.vault's notice for a credential of the node, after a router
/// reconnect (a notice may have been missed), and every 15 minutes. Only the notice says the
/// credential was saved, which tries a refused login again (A-441).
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
    loop {
        let saved = tokio::select! {
            _ = refresh.notified() => true,
            _ = check.tick() => false,
            _ = look.tick() => {
                let connected = dispatcher.sender_snapshot().is_connected();
                let reconnected = connected && !was_connected;
                was_connected = connected;
                if !reconnected {
                    continue;
                }
                tracing::info!(node_name = %control.settings.node_name, "the router link is back: the credentials are read again");
                false
            }
        };
        control.refresh_credentials(saved).await;
    }
}

/// Why a message for the channel is not taken now, or a conversation not opened: while the channel
/// does not run, its reason (the rule of docs/io/io-skeleton-v1.md §4, row 8).
pub(crate) fn not_running_reason<C: Channel>(control: &Control<C>) -> Option<(String, String)> {
    control
        .channel_problem()
        .filter(|problem| problem.code != "listen_failed" && !connection_state(&problem.code))
        .map(|problem| {
            let reason = if problem.code == "not_configured" || problem.code == "unconfigured" {
                "not_configured"
            } else {
                "channel_not_running"
            };
            (
                reason.to_string(),
                format!("{}: {}", problem.code, problem.message),
            )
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
/// queue (stage 2 §5). An error that answers a message this IO sent is told to its writer with row
/// 9's notice, and only its code is logged (FINDINGS A-452). While the channel does not run, each
/// message is answered with the reason; with the queue full, `node_busy`.
async fn outbound_loop<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    mut lane: RpcCommandReceiver,
    inbound: InboundHandle,
    work: mpsc::Sender<Work>,
) {
    let node = control.settings.node_name.clone();
    while let Some(msg) = lane.recv().await {
        if !is_for_the_channel(&msg) {
            tracing::debug!(node_name = %node, msg = ?msg.meta.msg, "a notice or a reply on the outbound lane: not answered");
            continue;
        }
        if let Some(refusal) = control.sender_refusal(&msg) {
            refuse_sender(&dispatcher, &node, &msg, &refusal).await;
            continue;
        }
        if let Some(error) = error_of(&msg) {
            if let Some(notice) = inbound.0.failed(&msg, error.reason) {
                let trace_id = msg.routing.trace_id.clone();
                tracing::warn!(node_name = %node, src = ?msg.routing.src_l2_name, trace_id = %trace_id,
                    code = %error.code, told = notice.is_some(),
                    "a message this node sent was answered with an error");
                if let Some(notice) = notice {
                    tell_writer(&work, &node, notice, trace_id);
                }
                continue;
            }
        }
        let refused = match not_running_reason(&control) {
            Some((reason, detail)) => Some((reason, false, detail, msg)),
            None => match work.try_send(Work::Message(msg)) {
                Ok(()) => None,
                Err(mpsc::error::TrySendError::Full(Work::Message(msg)))
                | Err(mpsc::error::TrySendError::Closed(Work::Message(msg))) => Some((
                    "node_busy".to_string(),
                    true,
                    format!("{node} holds {OUTBOUND_QUEUE} messages to send; send it again later"),
                    msg,
                )),
                Err(_) => None,
            },
        };
        if let Some((reason, retryable, detail, msg)) = refused {
            let sender = dispatcher.sender_snapshot();
            let answer = build_not_taken(sender.uuid(), &msg, &reason, retryable, &detail);
            if let Err(error) = sender.send(answer).await {
                tracing::warn!(node_name = %node, error = %error, "a NOT_TAKEN was not sent");
            }
        }
    }
}

/// The send worker: one message at a time, in the order they came, through the running instance.
/// A message that is not sent is answered `NOT_TAKEN` with the reason; a writer's notice that is not
/// sent is logged. Its sender is checked again, since the config may change while it waits.
async fn send_worker<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    blobs: BlobToolkit,
    mut queue: mpsc::Receiver<Work>,
) {
    let node = control.settings.node_name.clone();
    let channel = control.contract.channel().to_string();
    while let Some(work) = queue.recv().await {
        match &work {
            Work::Message(msg) => {
                if let Some(refusal) = control.sender_refusal(msg) {
                    refuse_sender(&dispatcher, &node, msg, &refusal).await;
                    continue;
                }
            }
            Work::Open(request) => {
                if let Some(refusal) = control.sender_refusal(&request.msg) {
                    tracing::warn!(node_name = %node, detail = %refusal.detail, "CONVERSATION_OPEN refused");
                    let payload = refused_payload(&refused(refusal.reason, refusal.detail));
                    answer_open(&dispatcher, &request.msg, payload).await;
                    continue;
                }
            }
            Work::Notice(..) => {}
        }
        let Some((instance, address)) = control.current_instance() else {
            let (reason, detail) = not_running_reason(&control).unwrap_or_else(|| {
                (
                    "channel_not_running".to_string(),
                    "the channel stopped".to_string(),
                )
            });
            match work {
                Work::Message(msg) => refuse(&dispatcher, &msg, &reason, &detail).await,
                Work::Open(request) => {
                    let payload = refused_payload(&refused(&reason, detail));
                    answer_open(&dispatcher, &request.msg, payload).await;
                }
                Work::Notice(..) => {
                    tracing::warn!(node_name = %node, "a writer's notice came while the channel does not run: dropped")
                }
            }
            continue;
        };
        match work {
            Work::Message(msg) => match outbound_of(&msg, &channel, &address, &blobs).await {
                Err(refusal) => refuse(&dispatcher, &msg, refusal.reason, &refusal.detail).await,
                Ok(mut out) => {
                    out.person_name = control.person_name();
                    match send_through(&*instance, &out, SEND_DEADLINE).await {
                        Ok(id) => {
                            control.send_went();
                            tracing::debug!(node_name = %node, id = ?id, "a message went out");
                        }
                        Err(why) => {
                            let trace_id = msg.routing.trace_id.as_str();
                            control.send_failed(&why, trace_id);
                            tracing::warn!(node_name = %node, trace_id = %trace_id, error = %why,
                                "a message was not sent");
                            refuse(&dispatcher, &msg, "not_sent", &why).await;
                        }
                    }
                }
            },
            Work::Notice(mut out, trace_id) => {
                out.person_name = control.person_name();
                match send_through(&*instance, &out, SEND_DEADLINE).await {
                    Ok(_) => control.send_went(),
                    Err(why) => {
                        control.send_failed(&why, &trace_id);
                        tracing::warn!(node_name = %node, trace_id = %trace_id, error = %why,
                            "a writer's notice was not sent");
                    }
                }
            }
            Work::Open(request) => {
                let payload =
                    open_through(&*instance, &address, &channel, &request, SEND_DEADLINE).await;
                if payload["ok"] == true {
                    tracing::info!(node_name = %node, "a conversation was opened to write first");
                } else {
                    tracing::warn!(node_name = %node, error = %payload["error"], "CONVERSATION_OPEN refused");
                }
                answer_open(&dispatcher, &request.msg, payload).await;
            }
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
    refuse(dispatcher, msg, refusal.reason, &refusal.detail).await;
}

/// Answers a `CONVERSATION_OPEN` with `payload` (stage 2 §4).
async fn answer_open(dispatcher: &RouterDispatcher, msg: &Message, payload: Value) {
    let sender = dispatcher.sender_snapshot();
    let answer = system_reply(&sender, msg, MSG_CONVERSATION_OPEN_RESPONSE, payload);
    if let Err(error) = sender.send(answer).await {
        tracing::warn!(error = %error, "a CONVERSATION_OPEN_RESPONSE was not sent");
    }
}

/// Answers `msg`, a message for the channel, `NOT_TAKEN` with `reason`.
async fn refuse(dispatcher: &RouterDispatcher, msg: &Message, reason: &str, detail: &str) {
    if !may_answer_not_taken(msg) {
        return;
    }
    let sender = dispatcher.sender_snapshot();
    let answer = build_not_taken(sender.uuid(), msg, reason, false, detail);
    if let Err(error) = sender.send(answer).await {
        tracing::warn!(error = %error, "a NOT_TAKEN was not sent");
    }
}

/// A call from SY.edge as `listen` takes it: its method, path, query and headers from the message's
/// context, its body the payload. A call sent to the node alone waits for the channel's reply; one
/// sent to a family (a shared webhook) does not.
fn request_of(msg: &Message) -> (Request, Option<oneshot::Receiver<Value>>) {
    let context = msg.meta.context.clone().unwrap_or(Value::Null);
    let text = |key: &str| context.get(key).and_then(Value::as_str).map(str::to_string);
    let waits = matches!(msg.routing.dst, Destination::Unicast(_));
    let (answer, answered) = if waits {
        let (answer, answered) = oneshot::channel();
        (Some(answer), Some(answered))
    } else {
        (None, None)
    };
    let request = Request::new(
        &text("method").unwrap_or_else(|| "POST".to_string()),
        &text("path").unwrap_or_else(|| "/".to_string()),
        text("query"),
        context
            .get("headers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new),
        msg.payload.clone(),
        answer,
    );
    (request, answered)
}

/// The requests lane: SY.edge's calls, each handed to the running channel's `listen`. While the
/// channel does not run, a call that waits is answered with the reason.
async fn requests_loop<C: Channel>(
    control: Arc<Control<C>>,
    dispatcher: Arc<RouterDispatcher>,
    mut lane: RpcCommandReceiver,
) {
    let node = control.settings.node_name.clone();
    while let Some(msg) = lane.recv().await {
        let target = {
            let slot = control
                .slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.running
                .as_ref()
                .map(|running| running.requests.clone())
        };
        let (request, answered) = request_of(&msg);
        let reply_to = msg.clone();
        let dispatcher = Arc::clone(&dispatcher);
        let node = node.clone();
        match target {
            Some(requests) => {
                if requests.send(request).await.is_err() {
                    tracing::warn!(node_name = %node, "a call came while the channel restarted");
                    continue;
                }
                if let Some(answered) = answered {
                    tokio::spawn(async move {
                        if let Ok(Ok(body)) =
                            tokio::time::timeout(REQUEST_REPLY_WAIT, answered).await
                        {
                            send_edge_reply(&dispatcher, &reply_to, body).await;
                        }
                    });
                }
            }
            None => {
                let reason = not_running_reason(&control)
                    .map(|(reason, _)| reason)
                    .unwrap_or_else(|| "channel_not_running".to_string());
                tracing::warn!(node_name = %node, reason = %reason, "a call came while the channel does not run");
                if answered.is_some() {
                    send_edge_reply(
                        &dispatcher,
                        &reply_to,
                        json!({"status": "error", "error_code": reason}),
                    )
                    .await;
                }
            }
        }
    }
}

/// The channel's reply to a call: a message of the call's family on its trace, which SY.edge turns
/// into HTTP 200 with `body`.
async fn send_edge_reply(dispatcher: &RouterDispatcher, call: &Message, body: Value) {
    let sender = dispatcher.sender_snapshot();
    let reply = Message {
        routing: Routing {
            src: sender.uuid().to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(call.routing.src.clone()),
            ttl: 16,
            trace_id: call.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: call.meta.msg_type.clone(),
            ..Meta::default()
        },
        payload: body,
    };
    if let Err(error) = sender.send(reply).await {
        tracing::warn!(error = %error, "a reply to SY.edge was not sent");
    }
}
