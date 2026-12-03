#![forbid(unsafe_code)]

//! `SY.web` is the motherbee's web node behind the edge, an SY service of Fluxbee
//! (docs/io-to-sy-v1.md; docs/io-web-v2.md §11.2 item 3, §12, §13; docs/io-web-v2-stage-2-1.md,
//! docs/io-web-v2-stage-2-2.md).
//!
//! The edge on the ingress proxies each exposure's host to it over the mesh's mutual TLS, on
//! `fluxbee_sdk::mesh::IO_WEB_PORT` (`web`). It holds the exposures SY.admin pushes and their keys
//! (`exposures`), mints and redeems their one-time links (`access`), and is a transparent reverse
//! proxy for a valid session: to its exposure's upstream (`proxy`, `upstream`), with §13.7's
//! headers (`headers`), cutting what is open once the exposure is left without access (`open`). The
//! exposures' two commands come on a channel of their own, from `SY.admin@motherbee` alone
//! (`run_exposure_commands`).
//!
//! It runs on the motherbee alone, as `SY.web@motherbee` (`SyNode`), installed by the package with
//! a unit of its own, always running: until it can serve it says why, DEGRADED. It reads its keys
//! from the vault with its system ILK. Its config (`sy_common::web_config`) has no field: with no
//! config it is CONFIGURED on its defaults, and CONFIG_GET and CONFIG_SET come from
//! SY.admin@motherbee alone (`sy_common::config`). The port opens once the config is in use and
//! the exposures are loaded: a config the contract refuses leaves SY.web FAILED_CONFIG, serving
//! nobody, until a CONFIG_SET it takes.

mod access;
mod exposures;
mod headers;
mod open;
mod proxy;
#[cfg(test)]
mod testing;
mod upstream;
mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fluxbee_sdk::node_config::build_node_config_response_message;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, IoWebAccessLinkRequest, IoWebAccessLinkResponse,
    IoWebExposuresPayload, IoWebExposuresResponse, Message, Meta, Routing,
    IO_WEB_ERROR_UNAUTHORIZED, MSG_CONFIG_GET, MSG_CONFIG_SET, MSG_IO_WEB_ACCESS_LINK,
    MSG_IO_WEB_ACCESS_LINK_RESPONSE, MSG_IO_WEB_EXPOSURES, MSG_IO_WEB_EXPOSURES_RESPONSE,
    MSG_NODE_STATUS_GET, MSG_NODE_STATUS_GET_RESPONSE, SYSTEM_KIND,
};
use fluxbee_sdk::{
    NodeSender, OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcher,
    RpcCommandReceiver, RpcError,
};
use serde::Serialize;
use serde_json::{json, Value};
use sy_common::config::{
    is_config_request, node_dir, ConfigCommand, ConfigState, ConfigStore, CONFIG_AUTHORITY,
    NODES_ROOT,
};
use sy_common::node::SyNode;
use sy_common::web_config::WebConfig;
use tokio::sync::watch;
use tracing_subscriber::EnvFilter;

use exposures::{
    boot_second, run_access_clock, unix_now, Exposures, VaultKeys, EXPOSURES_FILE, KEY_RETRY,
};
use proxy::Proxy;
use upstream::{archi_from_hive_yaml, Upstreams};
use web::{WebSetup, WebState, WebStatus};

type DynError = Box<dyn std::error::Error + Send + Sync>;

/// The name SY.web connects under; it runs as `SY.web@motherbee`.
const NODE_BASE_NAME: &str = "SY.web";

const RPC_CH_CONTROL: &str = "control";
/// The exposures' two commands, served by their own task (`run_exposure_commands`), so a key read
/// never holds NODE_STATUS_GET or CONFIG (docs/io-web-v2-stage-2-1.md §5.5).
const RPC_CH_EXPOSURES: &str = "exposures";
/// Whatever else reaches SY.web, on a channel and a task of its own (`run_unserved`): a flood of it
/// fills only its own bounded lanes, never those of the exposures' channel, where it would get
/// SY.admin's commands refused `NOT_TAKEN` (`node_busy`).
const RPC_CH_UNSERVED: &str = "unserved";

/// The one sender of SY.web's exposure commands, as the router stamps it: SY.admin on the
/// motherbee (§5.5), which acts on them for SY.cloud alone (§5.1), the one sender of its config
/// too.
const EXPOSURES_AUTHORITY: &str = CONFIG_AUTHORITY;

/// The error code of an exposure command whose payload SY.web cannot read: the set or the link
/// request is not taken.
const INVALID_REQUEST: &str = "INVALID_REQUEST";

/// The node's runtime state. The port runs in its own task (`web::run`); the control loop reads
/// its state and tells it when the config is in use.
struct RuntimeState {
    config: ConfigStore,
    /// Whether the config is in use (CONFIGURED); the port opens once it is.
    configured: watch::Sender<bool>,
    web_setup: WebSetup,
    web_status: Arc<WebStatus>,
    exposures: Arc<Exposures>,
}

#[tokio::main]
async fn main() -> Result<(), DynError> {
    let log_level = std::env::var("JSR_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_level))
        .init();

    // The motherbee alone: on another role SY.web does not run, and its port never opens there.
    let Some(node) = SyNode::on_the_motherbee(NODE_BASE_NAME)? else {
        return Ok(());
    };
    let config = ConfigStore::open(&node.name, Path::new(NODES_ROOT), WebConfig);
    let boot = config.state();

    let started = unix_now();
    let dispatcher = RouterDispatcher::connect_with_retry(
        node.router_config(env!("CARGO_PKG_VERSION")),
        Duration::from_secs(1),
        web_profile()?,
    )
    .await?;
    let sender = dispatcher.sender_snapshot();

    // The exposures: their keys read from the vault as SY.web, with its system ILK (§3.1); their
    // copy beside SY.web's config.json (§2.3).
    let exposures = Arc::new(Exposures::new(
        exposures_file(&node.name, Path::new(NODES_ROOT)),
        Arc::new(VaultKeys::new(dispatcher.clone(), &node.name, node.ilk())),
        boot_second(started),
    ));
    let (loaded, loaded_rx) = watch::channel(false);
    tokio::spawn(run_exposure_commands(
        dispatcher.take_command_receiver(RPC_CH_EXPOSURES).await?,
        sender.clone(),
        Arc::clone(&exposures),
        loaded,
    ));
    tokio::spawn(run_unserved(
        dispatcher.take_command_receiver(RPC_CH_UNSERVED).await?,
        sender.clone(),
    ));
    tokio::spawn(run_key_retries(Arc::clone(&exposures)));
    tokio::spawn(run_access_clock(Arc::clone(&exposures)));

    let web_setup = WebSetup::motherbee();
    // Where each exposure's upstream is (docs/io-web-v2-stage-2-2.md §4.2): Archi where hive.yaml
    // says it listens, read once now; the workers from the registry, at each request.
    let upstreams = Upstreams::new(
        archi_from_hive_yaml(Path::new(sy_common::node::CONFIG_DIR)),
        web_setup.registry.clone(),
    );
    match upstreams.archi() {
        Ok(address) => tracing::info!(
            archi = %address,
            "SY.web dials Archi's exposure where hive.yaml's architect.listen says Archi listens"
        ),
        Err(reason) => tracing::error!(
            reason = %reason,
            "SY.web has no address for Archi: Archi's exposure answers 502 until SY.web restarts \
             with a hive.yaml it can use"
        ),
    }
    let web_status = Arc::new(WebStatus::new());
    let (configured, configured_rx) = watch::channel(boot.is_configured());
    tracing::info!(
        node = %sender.full_name(),
        lifecycle = %boot.lifecycle.as_str(),
        config_version = boot.config_version,
        last_error = ?boot.last_error,
        config = %config.path().display(),
        listen = %web_setup.listen,
        tls_dir = %web_setup.tls_dir.display(),
        hive_registry = %web_setup.registry.root().display(),
        exposures_file = %exposures.file().display(),
        ilk = %node.ilk(),
        "SY.web ready; its port opens once its config is in use and its exposures are loaded"
    );
    tokio::spawn(web::run(
        web_setup.clone(),
        Arc::clone(&web_status),
        configured_rx,
        loaded_rx,
        Arc::new(Proxy {
            exposures: Arc::clone(&exposures),
            upstreams,
        }),
    ));

    let state = RuntimeState {
        config,
        configured,
        web_setup,
        web_status,
        exposures,
    };

    let mut incoming = dispatcher.take_command_receiver(RPC_CH_CONTROL).await?;
    while let Some(message) = incoming.recv().await {
        let response = if is_node_status_request(&message) {
            let payload = node_status_payload(
                &state.config.state(),
                &state.web_status.get(),
                &state.web_setup,
                state.exposures.view(unix_now()),
            );
            build_reply(&sender, &message, MSG_NODE_STATUS_GET_RESPONSE, payload)
        } else if is_config_request(&message) {
            let payload = handle_config(&state, &message);
            build_node_config_response_message(&message, sender.uuid(), payload)
        } else {
            tracing::debug!(
                trace_id = %message.routing.trace_id,
                caller = ?message.routing.src_l2_name,
                msg = ?message.meta.msg,
                "SY.web ignored a message it does not serve"
            );
            continue;
        };
        sender.send(response).await?;
    }

    Ok(())
}

/// What reaches SY.web, and where:
/// - the exposures' commands, by their exact names, on their own channel, before any pending
///   answer, as the edge takes its door's commands (docs/io-web-v2-stage-2-1.md §5.5);
/// - NODE_STATUS_GET and CONFIG_GET/SET on the control channel;
/// - anything else on a channel of its own (`run_unserved`), which answers `UNAUTHORIZED` to a
///   message named after a command in another kind or spelling, and drops the rest.
fn web_profile() -> Result<OperationalRouteProfile, RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(RPC_CH_CONTROL)
        .command_channel(RPC_CH_EXPOSURES)
        .command_channel(RPC_CH_UNSERVED)
        .pre_pending_rule(
            RouteMatch::one_of(SYSTEM_KIND, [MSG_IO_WEB_EXPOSURES, MSG_IO_WEB_ACCESS_LINK]),
            RouteTarget::Command(RPC_CH_EXPOSURES),
        )
        .post_pending_rule(
            RouteMatch::exact(SYSTEM_KIND, MSG_NODE_STATUS_GET),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        // CONFIG_GET/SET come in through the same channel.
        .post_pending_rule(
            RouteMatch::one_of(SYSTEM_KIND, [MSG_CONFIG_GET, MSG_CONFIG_SET]),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        .post_pending_rule(RouteMatch::Any, RouteTarget::Command(RPC_CH_UNSERVED))
        .build()
}

/// SY.web's copy of the exposures: `exposures.json` beside its `config.json`, in its own directory
/// (§2.3).
fn exposures_file(node_name: &str, nodes_root: &Path) -> PathBuf {
    node_dir(nodes_root, node_name).join(EXPOSURES_FILE)
}

/// SY.web's exposure commands (§5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExposureCommand {
    Exposures,
    AccessLink,
}

impl ExposureCommand {
    /// The command a message is named after, in any case and spacing: a variant of the name is
    /// refused (`authorize_exposure_command`), never ignored.
    fn of(message: &Message) -> Option<Self> {
        let name = message.meta.msg.as_deref()?.trim();
        if name.eq_ignore_ascii_case(MSG_IO_WEB_EXPOSURES) {
            Some(Self::Exposures)
        } else if name.eq_ignore_ascii_case(MSG_IO_WEB_ACCESS_LINK) {
            Some(Self::AccessLink)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Exposures => MSG_IO_WEB_EXPOSURES,
            Self::AccessLink => MSG_IO_WEB_ACCESS_LINK,
        }
    }

    fn response(self) -> &'static str {
        match self {
            Self::Exposures => MSG_IO_WEB_EXPOSURES_RESPONSE,
            Self::AccessLink => MSG_IO_WEB_ACCESS_LINK_RESPONSE,
        }
    }
}

/// The exposures' channel: first the set of SY.web's file and its keys, then `loaded` turns true
/// and the port may open; then each command in its own task, so a link never waits behind a push
/// reading keys (pushes take their turn in `Exposures`).
async fn run_exposure_commands(
    mut commands: RpcCommandReceiver,
    sender: NodeSender,
    exposures: Arc<Exposures>,
    loaded: watch::Sender<bool>,
) {
    exposures.load_at_boot(unix_now()).await;
    loaded.send_replace(true);
    while let Some(message) = commands.recv().await {
        // Only the commands' exact names are routed here (`web_profile`).
        let Some(command) = ExposureCommand::of(&message) else {
            continue;
        };
        let sender = sender.clone();
        let exposures = Arc::clone(&exposures);
        tokio::spawn(async move {
            let payload = answer_exposure_command(&exposures, command, &message, unix_now()).await;
            send_answer(&sender, &message, command, payload).await;
        });
    }
}

/// Whatever else reaches SY.web (`RPC_CH_UNSERVED`): a message named after an exposure command in
/// another kind or spelling is answered `UNAUTHORIZED` and logged, never taken; the rest is
/// dropped without a line each, which a flood of it would turn into a flood of the journal.
async fn run_unserved(mut unserved: RpcCommandReceiver, sender: NodeSender) {
    while let Some(message) = unserved.recv().await {
        let Some(command) = ExposureCommand::of(&message) else {
            continue;
        };
        // The exact names go to the exposures' channel, so this never passes; and if it did, it
        // would still be refused here.
        let why = authorize_exposure_command(&message, command)
            .err()
            .unwrap_or_else(|| "not on the exposures' channel".to_string());
        let payload = refuse_exposure_command(&message, command, &why);
        send_answer(&sender, &message, command, payload).await;
    }
}

/// Sends the answer to an exposure command, logged when it cannot.
async fn send_answer(
    sender: &NodeSender,
    message: &Message,
    command: ExposureCommand,
    payload: Value,
) {
    let reply = build_reply(sender, message, command.response(), payload);
    if let Err(err) = sender.send(reply).await {
        tracing::warn!(
            trace_id = %message.routing.trace_id,
            command = command.name(),
            error = %err,
            "SY.web could not answer an exposure command"
        );
    }
}

/// Every 30 s, the keys still unavailable are read again (§5.5).
async fn run_key_retries(exposures: Arc<Exposures>) {
    let mut every = tokio::time::interval(KEY_RETRY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick is at once, and the boot reads the keys itself.
    every.tick().await;
    loop {
        every.tick().await;
        exposures.retry(unix_now()).await;
    }
}

/// An exposure command is taken only as a system message from the router-stamped
/// `SY.admin@motherbee`, by its exact name, and never as a tap copy, which keeps its sender's name
/// but was sent to another node (§5.5). Why not, otherwise.
fn authorize_exposure_command(message: &Message, command: ExposureCommand) -> Result<(), String> {
    if message.meta.via_tap {
        return Err("a tap copy".to_string());
    }
    if !is_system_kind(&message.meta.msg_type) {
        return Err(format!(
            "not a system message (type '{}')",
            message.meta.msg_type
        ));
    }
    if message.meta.msg.as_deref() != Some(command.name()) {
        return Err(format!("not named exactly {}", command.name()));
    }
    match message.routing.src_l2_name.as_deref().map(str::trim) {
        Some(EXPOSURES_AUTHORITY) => Ok(()),
        Some("") | None => Err("no router-stamped sender".to_string()),
        Some(sender) => Err(format!("from {sender}")),
    }
}

/// The answer's payload to an exposure command: `UNAUTHORIZED`, logged, when it is not
/// SY.admin's; the set applied or the link minted otherwise.
async fn answer_exposure_command(
    exposures: &Exposures,
    command: ExposureCommand,
    message: &Message,
    now: u64,
) -> Value {
    if let Err(why) = authorize_exposure_command(message, command) {
        return refuse_exposure_command(message, command, &why);
    }
    match command {
        ExposureCommand::Exposures => {
            match serde_json::from_value::<IoWebExposuresPayload>(message.payload.clone()) {
                Ok(set) => wire(&exposures.apply_push(set, now).await),
                Err(err) => wire(&IoWebExposuresResponse::Error {
                    error_code: INVALID_REQUEST.to_string(),
                    error_detail: format!("SY.web cannot read the set: {err}"),
                }),
            }
        }
        ExposureCommand::AccessLink => {
            match serde_json::from_value::<IoWebAccessLinkRequest>(message.payload.clone()) {
                Ok(request) => wire(&exposures.issue_link(&request, now)),
                Err(err) => wire(&IoWebAccessLinkResponse::Error {
                    error_code: INVALID_REQUEST.to_string(),
                    error_detail: format!("SY.web cannot read the request: {err}"),
                }),
            }
        }
    }
}

/// The `UNAUTHORIZED` answer's payload to an exposure command that is not SY.admin's, logged
/// with why.
fn refuse_exposure_command(message: &Message, command: ExposureCommand, why: &str) -> Value {
    tracing::warn!(
        trace_id = %message.routing.trace_id,
        caller = ?message.routing.src_l2_name,
        msg = ?message.meta.msg,
        msg_type = %message.meta.msg_type,
        via_tap = message.meta.via_tap,
        why = %why,
        "SY.web refused an exposure command: only SY.admin@motherbee sends them"
    );
    refusal(
        IO_WEB_ERROR_UNAUTHORIZED,
        format!(
            "{} is taken only from {EXPOSURES_AUTHORITY}, as a system message: {why}",
            command.name()
        ),
    )
}

/// `{"status": "error", error_code, error_detail}`, the error shape of both answers.
fn refusal(error_code: &str, error_detail: String) -> Value {
    json!({"status": "error", "error_code": error_code, "error_detail": error_detail})
}

/// An answer as it travels. Both answers' shapes always serialize.
fn wire(answer: &impl Serialize) -> Value {
    serde_json::to_value(answer).unwrap_or_else(|err| refusal(INVALID_REQUEST, err.to_string()))
}

// --- Config and status ----------------------------------------------------------------------------

fn is_node_status_request(message: &Message) -> bool {
    is_system_kind(&message.meta.msg_type)
        && message.meta.msg.as_deref() == Some(MSG_NODE_STATUS_GET)
}

/// NODE_STATUS_GET: the config's status (`ConfigState::status_payload`: HEALTHY only while
/// CONFIGURED), then the port's. SY.web is HEALTHY only while its config is in use AND its port
/// serves. Otherwise it is DEGRADED, never ERROR, with the reason in `last_error`: the config's
/// while it is not in use, else the port's (`web::MESH_TLS_UNAVAILABLE` and the other codes).
/// `extensions.web` is the port's state, with its `exposures` (`Exposures::view`,
/// docs/io-web-v2-stage-2-1.md §5.5). The orchestrator's `get_node_status` reports
/// `health_state`, `last_error` and `extensions`.
fn node_status_payload(
    config: &ConfigState,
    web: &WebState,
    setup: &WebSetup,
    exposures: Value,
) -> Value {
    let mut payload = config.status_payload();
    if config.is_configured() {
        match web {
            WebState::Serving => {}
            WebState::Starting => payload["health_state"] = json!("DEGRADED"),
            WebState::Unavailable { code, message } => {
                payload["health_state"] = json!("DEGRADED");
                payload["last_error"] = json!({ "code": code, "message": message });
            }
        }
    }
    let mut view = setup.view(web);
    view["exposures"] = exposures;
    payload["extensions"] = json!({ "web": view });
    payload
}

/// CONFIG_GET and CONFIG_SET (`ConfigStore::take`), each answer with the port's runtime view. A
/// CONFIG_SET taken puts its config in use: a port that waited on a FAILED_CONFIG boot opens now.
fn handle_config(state: &RuntimeState, message: &Message) -> Value {
    let mut answer = match state.config.take(message) {
        ConfigCommand::Get => state.config.get_answer(&state.config.state()),
        ConfigCommand::Set { after, .. } => {
            state.configured.send_replace(after.is_configured());
            state.config.set_answer(&after, &[])
        }
        ConfigCommand::Refused(answer) => return answer,
    };
    inject_runtime_status(&mut answer, state);
    answer
}

fn inject_runtime_status(payload: &mut Value, state: &RuntimeState) {
    let mut web = state.web_setup.view(&state.web_status.get());
    web["exposures"] = state.exposures.view(unix_now());
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            "runtime".to_string(),
            json!({
                "transport":"router_socket",
                "role":"web",
                "web":web,
                "tls_dir":state.web_setup.tls_dir.display().to_string(),
                "hive_registry":state.web_setup.registry.root().display().to_string(),
            }),
        );
    }
}

fn build_reply(
    sender: &NodeSender,
    request: &Message,
    response_msg: &str,
    payload: Value,
) -> Message {
    Message {
        routing: Routing {
            src: sender.uuid().to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(request.routing.src.clone()),
            ttl: request.routing.ttl.max(1),
            trace_id: request.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(response_msg.to_string()),
            action: Some(response_msg.to_string()),
            ..Meta::default()
        },
        payload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::managed_control_plane::{ControlPlaneErrorInfo, ManagedNodeLifecycleState};
    use fluxbee_sdk::protocol::PRIMARY_HIVE_ID;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NODE: &str = "SY.web@motherbee";

    /// A fresh nodes root of its own under the system's temp dir.
    fn nodes_root(label: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "sy-web-nodes-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create nodes root");
        dir
    }

    fn write_config(root: &Path, raw: &str) {
        let dir = node_dir(root, NODE);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), raw).unwrap();
    }

    fn boot(root: &Path) -> ConfigState {
        ConfigStore::open(NODE, root, WebConfig).state()
    }

    /// With no config.json, SY.web is CONFIGURED on its defaults: never left UNCONFIGURED, which
    /// would keep it DEGRADED for good. What a CONFIG_SET persists boots the same.
    #[test]
    fn no_config_boots_configured_on_the_defaults() {
        let root = nodes_root("defaults");
        let state = boot(&root);
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Configured);
        assert_eq!(state.effective, Some(json!({"io": {}})));
        assert_eq!(state.config_version, 0);
        assert_eq!(state.schema_version, 1);
        assert_eq!(state.last_error, None);

        write_config(
            &root,
            r#"{"schema_version": 1, "config_version": 4, "config": {"io": {}}}"#,
        );
        let state = boot(&root);
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Configured);
        assert_eq!(state.config_version, 4);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A config the contract refuses is FAILED_CONFIG with the contract's reason, and so is a
    /// config.json that is not JSON.
    #[test]
    fn a_config_the_contract_refuses_boots_failed_config() {
        let root = nodes_root("refused");
        write_config(
            &root,
            r#"{"schema_version": 1, "config_version": 2, "config": {"io": {"port": 9300}}}"#,
        );
        let state = boot(&root);
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(state.effective, None);
        assert_eq!(state.config_version, 2);
        let error = state.last_error.expect("why");
        assert_eq!(error.code, "invalid_config");
        assert!(error.message.contains("io.port"), "{}", error.message);

        write_config(&root, "not json");
        let state = boot(&root);
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(state.effective, None);
        let _ = std::fs::remove_dir_all(root);
    }

    /// HEALTHY only while the config is in use and the port serves; otherwise DEGRADED with the
    /// reason: the config's while it is not in use, else the port's.
    #[test]
    fn the_status_is_healthy_only_while_configured_and_serving() {
        let setup = WebSetup::motherbee();
        let configured = ConfigState {
            lifecycle: ManagedNodeLifecycleState::Configured,
            schema_version: 1,
            config_version: 3,
            effective: Some(json!({"io": {}})),
            last_error: None,
        };

        let exposures = json!({"generation": 7, "exposures": 1, "enabled": 1});
        let serving =
            node_status_payload(&configured, &WebState::Serving, &setup, exposures.clone());
        assert_eq!(serving["status"], "ok");
        assert_eq!(serving["health_state"], "HEALTHY");
        assert_eq!(serving["lifecycle_state"], "CONFIGURED");
        assert!(serving.get("last_error").is_none());
        assert_eq!(
            serving["extensions"]["web"],
            json!({
                "state": "serving",
                "listen": "0.0.0.0:9200",
                "admits": ["ingress"],
                "exposures": exposures,
            })
        );

        let starting = node_status_payload(&configured, &WebState::Starting, &setup, json!({}));
        assert_eq!(starting["health_state"], "DEGRADED");
        assert!(starting.get("last_error").is_none());
        assert_eq!(starting["extensions"]["web"]["state"], "starting");

        let unavailable = WebState::Unavailable {
            code: web::MESH_TLS_UNAVAILABLE,
            message: "/var/lib/fluxbee/tls/motherbee: io: not found".to_string(),
        };
        let no_material = node_status_payload(&configured, &unavailable, &setup, json!({}));
        assert_eq!(no_material["health_state"], "DEGRADED");
        assert_eq!(no_material["lifecycle_state"], "CONFIGURED");
        assert_eq!(no_material["last_error"]["code"], "mesh_tls_unavailable");
        assert_eq!(no_material["extensions"]["web"]["state"], "unavailable");
        assert_eq!(
            no_material["extensions"]["web"]["code"],
            "mesh_tls_unavailable"
        );

        let failed = ConfigState {
            lifecycle: ManagedNodeLifecycleState::FailedConfig,
            effective: None,
            last_error: Some(ControlPlaneErrorInfo {
                code: "invalid_config".to_string(),
                message: "SY.web has no configurable field; refused: io.port".to_string(),
            }),
            ..configured
        };
        let refused = node_status_payload(&failed, &WebState::Starting, &setup, json!({}));
        assert_eq!(refused["health_state"], "DEGRADED");
        assert_eq!(refused["lifecycle_state"], "FAILED_CONFIG");
        assert_eq!(refused["last_error"]["code"], "invalid_config");
        assert_eq!(refused["extensions"]["web"]["state"], "starting");
    }

    /// An exposure command as it arrives: `msg` of kind `msg_type`, from the router-stamped
    /// `caller`, a tap copy when `via_tap`.
    fn exposure_command(
        caller: Option<&str>,
        msg_type: &str,
        msg: &str,
        via_tap: bool,
        payload: Value,
    ) -> Message {
        Message {
            routing: Routing {
                src: "00000000-0000-4000-8000-0000000000ad".to_string(),
                src_l2_name: caller.map(str::to_string),
                dst: Destination::Unicast(NODE.to_string()),
                ttl: 16,
                trace_id: uuid::Uuid::new_v4().to_string(),
            },
            meta: Meta {
                msg_type: msg_type.to_string(),
                msg: Some(msg.to_string()),
                via_tap,
                ..Meta::default()
            },
            payload,
        }
    }

    /// Through SY.web's own routes and channels: the exposures' commands are taken only as system
    /// messages, by their exact names, from the router-stamped SY.admin@motherbee, never as a tap
    /// copy. Anything else named after them is answered UNAUTHORIZED, on its own trace, and
    /// changes nothing.
    #[tokio::test]
    async fn pushes_are_taken_only_from_sy_admin_at_the_motherbee_and_never_via_tap() {
        use crate::exposures::testing::{
            enablement, exposure, file, remove, MapKeys, SHOP, SHOP_ENB, SHOP_ID,
        };
        use fluxbee_sdk::protocol::WebExposureKeySlot;
        use fluxbee_sdk::RouterDispatcherTestHarness;

        assert_eq!(EXPOSURES_AUTHORITY, format!("SY.admin@{PRIMARY_HIVE_ID}"));
        let (dispatcher, mut router) =
            RouterDispatcherTestHarness::new(NODE, web_profile().expect("SY.web's profile"));
        let keys = MapKeys::new();
        keys.put(SHOP_ID, WebExposureKeySlot::A, 4, 1);
        let now = unix_now();
        let exposures = Arc::new(Exposures::new(file("authority"), keys, now));
        let (loaded, mut loaded_rx) = watch::channel(false);
        tokio::spawn(run_exposure_commands(
            dispatcher
                .take_command_receiver(RPC_CH_EXPOSURES)
                .await
                .expect("the exposures' channel"),
            dispatcher.sender_snapshot(),
            Arc::clone(&exposures),
            loaded,
        ));
        tokio::spawn(run_unserved(
            dispatcher
                .take_command_receiver(RPC_CH_UNSERVED)
                .await
                .expect("the unserved channel"),
            dispatcher.sender_snapshot(),
        ));
        loaded_rx.wait_for(|loaded| *loaded).await.unwrap();

        let shop = exposure(
            SHOP_ID,
            SHOP,
            vec![enablement(SHOP_ENB, now + 3600, WebExposureKeySlot::A, 4)],
        );
        let set = json!({"generation": 5, "exposures": [shop]});
        let ask = json!({"exposure_id": SHOP_ID, "enablement_id": SHOP_ENB, "generation": 5});
        let admin = Some(EXPOSURES_AUTHORITY);
        let push = MSG_IO_WEB_EXPOSURES;
        let link = MSG_IO_WEB_ACCESS_LINK;
        for (case, message) in [
            (
                "SY.admin@worker1",
                exposure_command(
                    Some("SY.admin@worker1"),
                    SYSTEM_KIND,
                    push,
                    false,
                    set.clone(),
                ),
            ),
            (
                "SY.architect@motherbee",
                exposure_command(
                    Some("SY.architect@motherbee"),
                    SYSTEM_KIND,
                    push,
                    false,
                    set.clone(),
                ),
            ),
            (
                "SY.cloud@motherbee",
                exposure_command(
                    Some("SY.cloud@motherbee"),
                    SYSTEM_KIND,
                    push,
                    false,
                    set.clone(),
                ),
            ),
            (
                "no router-stamped sender",
                exposure_command(None, SYSTEM_KIND, push, false, set.clone()),
            ),
            (
                "an empty sender",
                exposure_command(Some(""), SYSTEM_KIND, push, false, set.clone()),
            ),
            (
                "a tap copy",
                exposure_command(admin, SYSTEM_KIND, push, true, set.clone()),
            ),
            (
                "not a system message",
                exposure_command(admin, "user", push, false, set.clone()),
            ),
            (
                "another spelling",
                exposure_command(admin, SYSTEM_KIND, "io_web_exposures", false, set.clone()),
            ),
            (
                "a link for SY.architect",
                exposure_command(
                    Some("SY.architect@motherbee"),
                    SYSTEM_KIND,
                    link,
                    false,
                    ask.clone(),
                ),
            ),
            (
                "a link as a tap copy",
                exposure_command(admin, SYSTEM_KIND, link, true, ask.clone()),
            ),
        ] {
            let trace = message.routing.trace_id.clone();
            let expected = ExposureCommand::of(&message).expect(case).response();
            router.inject(message).await.unwrap();
            let answer = router
                .next_outgoing_within(Duration::from_secs(2))
                .await
                .unwrap_or_else(|| panic!("{case}: answered"));
            assert_eq!(answer.meta.msg.as_deref(), Some(expected), "{case}");
            assert_eq!(answer.routing.trace_id, trace, "{case}");
            assert_eq!(answer.payload["status"], "error", "{case}");
            assert_eq!(
                answer.payload["error_code"], IO_WEB_ERROR_UNAUTHORIZED,
                "{case}"
            );
            assert_eq!(
                exposures.view(now)["generation"],
                0,
                "{case}: nothing taken"
            );
            assert_eq!(exposures.view(now)["links_issued"], 0, "{case}: no link");
        }

        router
            .inject(exposure_command(admin, SYSTEM_KIND, push, false, set))
            .await
            .unwrap();
        let answer = router
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("SY.admin's push is answered");
        assert_eq!(
            answer.meta.msg.as_deref(),
            Some(MSG_IO_WEB_EXPOSURES_RESPONSE)
        );
        assert!(
            matches!(
                &answer.routing.dst,
                Destination::Unicast(to) if to == "00000000-0000-4000-8000-0000000000ad"
            ),
            "answered to SY.admin's own uuid: {:?}",
            answer.routing.dst
        );
        assert_eq!(answer.payload["status"], "ok");
        assert_eq!(answer.payload["generation"], 5);
        assert_eq!(answer.payload["enablements"][0]["key"], "ready");

        router
            .inject(exposure_command(admin, SYSTEM_KIND, link, false, ask))
            .await
            .unwrap();
        let answer = router
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("SY.admin's link is answered");
        assert_eq!(
            answer.meta.msg.as_deref(),
            Some(MSG_IO_WEB_ACCESS_LINK_RESPONSE)
        );
        assert_eq!(answer.payload["status"], "ok");
        assert!(answer.payload["url"]
            .as_str()
            .unwrap()
            .starts_with(&format!("https://{SHOP}/.fluxbee/enter?code=L1.")));

        // A payload SY.web cannot read is not taken.
        router
            .inject(exposure_command(
                admin,
                SYSTEM_KIND,
                push,
                false,
                json!({"generation": "x"}),
            ))
            .await
            .unwrap();
        let answer = router
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("answered");
        assert_eq!(answer.payload["error_code"], INVALID_REQUEST);
        assert_eq!(exposures.view(now)["generation"], 5);
        remove(&exposures);
    }

    /// Whatever else reaches SY.web, unrelated messages and the commands' names in another kind
    /// or spelling, has a channel of its own and never enters the exposures' bounded lanes, so a
    /// flood of it cannot get SY.admin's commands refused NOT_TAKEN. There the variants are
    /// answered UNAUTHORIZED, and the rest is dropped unanswered.
    #[tokio::test]
    async fn the_catch_all_never_reaches_the_exposures_channel() {
        use fluxbee_sdk::RouterDispatcherTestHarness;

        let (dispatcher, mut router) =
            RouterDispatcherTestHarness::new(NODE, web_profile().expect("SY.web's profile"));
        let mut commands = dispatcher
            .take_command_receiver(RPC_CH_EXPOSURES)
            .await
            .expect("the exposures' channel");
        tokio::spawn(run_unserved(
            dispatcher
                .take_command_receiver(RPC_CH_UNSERVED)
                .await
                .expect("the unserved channel"),
            dispatcher.sender_snapshot(),
        ));
        let admin = Some(EXPOSURES_AUTHORITY);
        let unrelated = [
            exposure_command(admin, SYSTEM_KIND, "VAULT_CHANGED", false, json!({})),
            exposure_command(
                Some("AI.chat@motherbee"),
                "user",
                "hello",
                false,
                json!({"text": "hi"}),
            ),
            exposure_command(None, "user", "", false, json!({})),
        ];
        let variants = [
            exposure_command(admin, "user", MSG_IO_WEB_EXPOSURES, false, json!({})),
            exposure_command(admin, SYSTEM_KIND, "io_web_exposures", false, json!({})),
            exposure_command(admin, SYSTEM_KIND, " IO_WEB_ACCESS_LINK", false, json!({})),
        ];
        let mut refused: Vec<String> = variants
            .iter()
            .map(|message| message.routing.trace_id.clone())
            .collect();
        refused.sort();
        for message in unrelated.into_iter().chain(variants) {
            router.inject(message).await.unwrap();
        }
        // SY.admin's push comes last, and is the first message the exposures' channel holds.
        let push = exposure_command(
            admin,
            SYSTEM_KIND,
            MSG_IO_WEB_EXPOSURES,
            false,
            json!({"generation": 1, "exposures": []}),
        );
        let trace = push.routing.trace_id.clone();
        router.inject(push).await.unwrap();
        let first = tokio::time::timeout(Duration::from_secs(2), commands.recv())
            .await
            .expect("the push reaches the exposures' channel")
            .expect("the channel is open");
        assert_eq!(first.routing.trace_id, trace, "nothing came before it");
        assert!(commands.try_recv().is_none(), "nothing came after it");

        // Each variant is refused on its own trace; a channel reads its system lane first, so not
        // in the order they came.
        let mut answers = Vec::new();
        for _ in 0..refused.len() {
            let answer = router
                .next_outgoing_within(Duration::from_secs(2))
                .await
                .expect("a variant is answered");
            assert_eq!(answer.payload["error_code"], IO_WEB_ERROR_UNAUTHORIZED);
            answers.push(answer.routing.trace_id);
        }
        answers.sort();
        assert_eq!(answers, refused);
        assert!(
            router
                .next_outgoing_within(Duration::from_millis(200))
                .await
                .is_none(),
            "the rest goes unanswered"
        );
    }

    /// SY.web's copy of the exposures lies beside its config.json.
    #[test]
    fn the_exposures_file_lies_beside_the_config() {
        assert_eq!(
            exposures_file(NODE, Path::new("/var/lib/fluxbee/nodes")),
            Path::new("/var/lib/fluxbee/nodes/SY/SY.web@motherbee/exposures.json")
        );
    }
}
