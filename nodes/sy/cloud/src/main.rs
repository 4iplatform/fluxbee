#![forbid(unsafe_code)]

//! `SY.cloud` — Fluxbee Cloud's door into the mesh, an SY service of Fluxbee
//! (docs/io-to-sy-v1.md). It takes Cloud's requests from SY.edge, relays its bounded set to
//! SY.admin, answers the identity reads itself, and hands `register_human` to the frontdesk; it is
//! the only inbound path from Fluxbee Cloud into the mesh (I2).
//!
//! The Cloud control-plane surface is deliberately small:
//! - it CONNECTS to the mesh as `SY.cloud@motherbee`, on the motherbee alone (`SyNode`);
//! - it registers its OWN door channel on its own system ILK in SY.identity (`ensure_own_channel`),
//!   so that SY.admin's `publish_cloud_endpoint` can resolve it and externalize it on `SY.edge`;
//! - it accepts Cloud operations only when the router-stamped source is the CURRENTLY
//!   configured `SY.edge` (`config.io.edge_node`) and the request targets that exact ICH;
//! - it relays the bounded Cloud set (`fluxbee_sdk::cloud::CLOUD_OP_ACTIONS`) to `SY.admin` and
//!   answers the identity reads in `CLOUD_LOCAL_OPS` itself;
//! - every op on a tenant acts on the tenant at the envelope root, never the root tenant
//!   (`claimed_tenant`), and SY.admin re-checks that server-side;
//! - the installation's ops, the exposures' and `list_hives`, refuse an envelope tenant
//!   (`refuse_tenant`, docs/io-web-v2-stage-2-1.md §5.3);
//! - SY.deploy's orders (`cd_*`, docs/digital-executive-v1-stage-2.md §2) carry the claimed tenant
//!   and only the params the SDK lists for each (`cloud_deploy_op_params`).
//!
//! # Configuration
//!
//! Its single field, `io.edge_node`, the `SY.edge` it trusts for inbound traffic
//! (`sy_common::cloud_config`), comes only by CONFIG_GET and CONFIG_SET from SY.admin@motherbee,
//! kept in its own directory (`sy_common::config`), never from an env var. `publish_cloud_endpoint`
//! applies the edge it publishes on with a `CONFIG_SET` of the live config with that edge, at its
//! `config_version` + 1, unless SY.cloud trusts that edge already (FINDINGS A-255); `CONFIG_SET` is
//! the manual override. There is deliberately NO secret field: the endpoint token is minted by
//! `SY.admin` into the vault. A `CONFIG_SET` reaches the live config, and the next request is
//! judged by it.
//!
//! Its defaults do not cover its work: with no edge to trust it drops every Cloud request. So it
//! is CONFIGURED only while its config names an edge (FINDINGS A-91); with no config, or one
//! without `io.edge_node`, it is UNCONFIGURED with `missing_edge_node` as its reason, which
//! NODE_STATUS_GET (DEGRADED) and CONFIG_GET both give, and so does the answer to a CONFIG_SET that
//! leaves it so.
//!
//! **Externalize is admin-driven.** SY.cloud registers its own door channel at start but does NOT
//! self-externalize — `publish_cloud_endpoint` owns opening the public door on `SY.edge`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use fluxbee_sdk::cloud::{
    admin_action_for_cloud_op, cloud_action_catalog, cloud_deploy_op_params, is_cloud_local_op,
};
use fluxbee_sdk::identity::{IdentityDirectory, IdentityIlkOption, IdentityShmError};
use fluxbee_sdk::node_config::build_node_config_response_message;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, MSG_NODE_STATUS_GET,
    MSG_NODE_STATUS_GET_RESPONSE, MSG_TTL_EXCEEDED, MSG_UNREACHABLE, PRIMARY_HIVE_ID, SYSTEM_KIND,
    WEB_EXPOSURE_ID_PREFIX,
};
use fluxbee_sdk::rpc::AdminCommandRequest;
use fluxbee_sdk::vault::{is_cloud_reserved_vault_key, CLOUD_RESERVED_VAULT_KEY_PREFIXES};
use fluxbee_sdk::{
    NodeSender, OperationalRouteProfile, PendingMatcher, RouteMatch, RouteTarget, RouterDispatcher,
    RpcCommandReceiver, RpcRequestLabels,
};
use serde_json::{json, Value};
use sy_common::cloud_config::{trusted_edge_node, CloudConfig};
use sy_common::config::{is_config_request, ConfigCommand, ConfigState, ConfigStore, NODES_ROOT};
use sy_common::frontdesk_contract::{
    frontdesk_response_contract, FrontdeskHandoffPayload, DEFAULT_FRONTDESK_TARGET,
    FRONTDESK_HANDOFF_MSG, FRONTDESK_HANDOFF_PAYLOAD_TYPE, FRONTDESK_OPERATION_REGISTER,
    FRONTDESK_SCHEMA_VERSION_V1,
};
use sy_common::node::SyNode;
use sy_common::provision::{
    ensure_own_ich, provision_ilk, IdentityError, IdentityProvisionConfig, ProvisionInput,
    ProvisionOutcome,
};
use sy_common::response_envelope::{parse_structured_response_payload, set_response_envelope};
use sy_common::router_message::{build_user_message, new_trace_id, DEFAULT_TTL};
use tokio::time::timeout;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

type DynError = Box<dyn std::error::Error + Send + Sync>;

/// The name SY.cloud connects under; it runs as `SY.cloud@motherbee`.
const NODE_BASE_NAME: &str = "SY.cloud";

const RPC_CH_INCOMING: &str = "incoming";

/// FROZEN channel identity, NOT operator config: the family under which the edge forwards inbound
/// Cloud requests, mirrored by the family gate in `run_loop`.
const CLOUD_INBOUND_FAMILY: &str = "user";

/// The msg_type of a mesh USER message — the kind the frontdesk replies in. Kept SEPARATE from
/// `CLOUD_INBOUND_FAMILY` (which happens to share the value today) so the frontdesk-reply matcher is
/// decoupled from the inbound-family gate.
const USER_KIND: &str = "user";

/// The channel type of SY.cloud's door, the one channel SY.cloud connects
/// (`fluxbee_sdk::cloud::CLOUD_DOOR_CHANNEL_TYPE`). No person's identifier has this type: a Fluxbee
/// Cloud account is its person's `email` identifier (`EMAIL_TYPE`).
const DOOR_CHANNEL_TYPE: &str = fluxbee_sdk::cloud::CLOUD_DOOR_CHANNEL_TYPE;

/// FROZEN channel identity: what names SY.cloud's door outside
/// (`fluxbee_sdk::cloud::CLOUD_DOOR_NAME`). With its type it is the seed of the door's ICH id
/// (`stable_ich_id("cloud", "door")`), the identity of the public URL; the channel itself holds no
/// address (docs/ich-and-identifiers-v1.md §5).
const DOOR_OUTSIDE_NAME: &str = fluxbee_sdk::cloud::CLOUD_DOOR_NAME;

/// How many times SY.cloud tries to register its door channel at start, 2 s apart, before it exits
/// for systemd to start it again.
const REGISTER_ATTEMPTS: u32 = 30;

/// The type of an email's identifier, SY.identity's `EMAIL_TYPE` (`src/bin/sy_identity.rs`). The
/// two emails the whole installation answers for are `email` identifiers in the installation's
/// scope (`fluxbee_sdk::INSTALLATION_SCOPE`, docs/ich-and-identifiers-v1.md §3.2): the one an ED
/// is born with (`ILK_CREATE_VIRTUAL`), and a Fluxbee Cloud account's, which `register_human`
/// provisions there and its registration verifies.
const EMAIL_TYPE: &str = "email";

/// Who SY.cloud is, and the nodes it answers to: never config (a `node.*_target` a config could
/// name would point Cloud's relay, put_token's values among it, at another node: FINDINGS A-350).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Node {
    name: String,
    hive_id: String,
    identity_target: String,
    /// SY.admin lives on the primary hive alone.
    admin_target: String,
}

impl Node {
    fn of(node: &SyNode) -> Self {
        Self {
            name: node.name.clone(),
            hive_id: node.hive_id.clone(),
            identity_target: format!("SY.identity@{}", node.hive_id),
            admin_target: format!("SY.admin@{PRIMARY_HIVE_ID}"),
        }
    }
}

/// Shared runtime state: the config store holds the live config, so a `CONFIG_SET` hot-applies
/// (the trusted edge is read from it on every request).
struct RuntimeState {
    node: Node,
    own_ich: String,
    config: ConfigStore,
    dispatcher: Arc<RouterDispatcher>,
}

#[tokio::main]
async fn main() -> Result<(), DynError> {
    let log_level = std::env::var("JSR_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_level))
        .init();

    // The motherbee alone: on another role SY.cloud does not run.
    let Some(sy_node) = SyNode::on_the_motherbee(NODE_BASE_NAME)? else {
        return Ok(());
    };
    let node = Node::of(&sy_node);

    // Its config from its own directory: with none, or one without an edge, it is a valid node
    // that cannot do its work yet, UNCONFIGURED, and says it misses `io.edge_node` (FINDINGS A-91).
    let config = ConfigStore::open(&node.name, Path::new(NODES_ROOT), CloudConfig);
    let boot = config.state();

    tracing::info!(
        node_name = %node.name,
        hive_id = %node.hive_id,
        identity_target = %node.identity_target,
        admin_target = %node.admin_target,
        config = %config.path().display(),
        lifecycle_state = %boot.lifecycle.as_str(),
        trusted_edge = ?trusted_edge_node(boot.effective.as_ref()),
        last_error = ?boot.last_error,
        "SY.cloud starting (Fluxbee Cloud's door)"
    );

    let dispatcher = RouterDispatcher::connect_with_retry(
        sy_node.router_config(env!("CARGO_PKG_VERSION")),
        Duration::from_secs(1),
        cloud_route_profile()?,
    )
    .await?;
    let sender = dispatcher.sender_snapshot();
    let full_name = sender.full_name().to_string();
    tracing::info!(full_name = %full_name, "SY.cloud connected to router");

    // Its door channel, on its own system ILK, so that the admin-driven `publish_cloud_endpoint`
    // can resolve it and externalize it on SY.edge. SY.cloud starts with the core and may come up
    // before SY.identity answers, so the registration retries; if it cannot land, SY.cloud exits
    // non-zero and systemd starts it again for a fresh attempt (SY.cloud with no door is useless).
    let own_ich = match ensure_own_channel_with_retry(
        &dispatcher,
        &node.identity_target,
        &sy_node.ilk(),
    )
    .await
    {
        Ok(ich_id) => {
            tracing::info!(
                ich_id = %ich_id,
                channel_type = %DOOR_CHANNEL_TYPE,
                "SY.cloud door channel written — ready for admin-driven externalize on SY.edge"
            );
            ich_id
        }
        Err(err) => {
            tracing::error!(error = %err, "SY.cloud door channel registration exhausted retries; exiting for restart");
            return Err(err.into());
        }
    };

    let state = Arc::new(RuntimeState {
        node,
        own_ich,
        config,
        dispatcher,
    });

    let mut incoming = state
        .dispatcher
        .take_command_receiver(RPC_CH_INCOMING)
        .await?;
    run_loop(&sender, &full_name, &state, &mut incoming).await
}

/// The dispatcher's routes. Broad catch-all: unsolicited traffic (edge-forwarded requests under any
/// family, plus system messages incl. CONFIG_GET/SET) lands on `incoming`. Admin responses to our
/// own outbound RPCs are correlated by trace_id in the pending map first, so they never leak here.
fn cloud_route_profile() -> Result<OperationalRouteProfile, fluxbee_sdk::RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(RPC_CH_INCOMING)
        .post_pending_rule(RouteMatch::Any, RouteTarget::Command(RPC_CH_INCOMING))
        .build()
}

fn is_node_status_request(message: &Message) -> bool {
    is_system_kind(&message.meta.msg_type)
        && message.meta.msg.as_deref() == Some(MSG_NODE_STATUS_GET)
}

/// The answer to NODE_STATUS_GET (FINDINGS A-91): the status of the live config
/// (`ConfigState::status_payload`: HEALTHY only while CONFIGURED, which SY.cloud is while it
/// trusts an edge; otherwise DEGRADED, never ERROR, with the reason in `last_error`,
/// `missing_edge_node` or the contract's for a refused config), to whoever asked, on its trace. The
/// receive loop gives it before anything else, never through the SDK's default handler, which says
/// HEALTHY whatever the state (`the_receive_loop_answers_node_status_from_the_config_state`).
fn node_status_reply(own_uuid: &str, request: &Message, config: &ConfigState) -> Message {
    Message {
        routing: Routing {
            src: own_uuid.to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(request.routing.src.clone()),
            ttl: request.routing.ttl.max(1),
            trace_id: request.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(MSG_NODE_STATUS_GET_RESPONSE.to_string()),
            action: Some(MSG_NODE_STATUS_GET_RESPONSE.to_string()),
            ..Meta::default()
        },
        payload: config.status_payload(),
    }
}

async fn run_loop(
    sender: &NodeSender,
    full_name: &str,
    state: &Arc<RuntimeState>,
    incoming: &mut RpcCommandReceiver,
) -> Result<(), DynError> {
    loop {
        let msg = match timeout(Duration::from_secs(300), incoming.recv()).await {
            Ok(Some(msg)) => msg,
            Ok(None) => return Ok(()),
            Err(_) => continue,
        };

        if is_node_status_request(&msg) {
            let reply = node_status_reply(sender.uuid(), &msg, &state.config.state());
            sender.send(reply).await?;
            continue;
        }

        // The config branch FIRST, BEFORE the edge gate: a CONFIG_GET/SET from SY.admin@motherbee
        // is answered here and hot-applies without a restart. It must precede the edge gate
        // because it comes from SY.admin, not from the edge — the edge gate would otherwise drop
        // it.
        if is_config_request(&msg) {
            let payload = handle_config(state, &msg);
            sender
                .send(build_node_config_response_message(
                    &msg,
                    sender.uuid(),
                    payload,
                ))
                .await?;
            continue;
        }

        // Trusted edge is read LIVE from the control plane on EVERY request (hot-apply): a
        // CONFIG_SET that changes `io.edge_node` takes effect on the very next message, no restart,
        // and so does the edge `publish_cloud_endpoint` publishes on, which SY.admin applies with
        // one (FINDINGS A-255).
        let cloud_edge_node = trusted_edge_node(state.config.state().effective.as_ref());
        let cloud_edge_node = cloud_edge_node.as_deref();

        // RouteMatch::Any also receives unsolicited mesh notifications (for example VAULT changes).
        // They are not Cloud requests and must not get a reply from SY.cloud.
        if !message_from_configured_edge(&msg, cloud_edge_node) {
            if msg.meta.ich.as_deref() == Some(state.own_ich.as_str()) {
                // A request for its own channel from an edge it does not trust, or while it
                // trusts none (FINDINGS A-91): Cloud gets nothing and waits out the edge's 30 s,
                // so the drop is said where the operator looks (its status is HEALTHY while it
                // trusts another edge).
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    trusted_edge = ?cloud_edge_node,
                    "SY.cloud dropped a request for its channel: its live config io.edge_node does \
                     not name the SY.edge it came through"
                );
            } else {
                tracing::debug!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    "SY.cloud ignored a non-edge mesh message"
                );
            }
            continue;
        }

        // FIX-16: family gate. The channel is externalized under `inbound_family`;
        // the edge forwards legitimate requests stamped with that family, so a frame of any other
        // msg_type is not a Cloud request — skip it. Defense-in-depth on top of src_l2_name + ich.
        if !msg.meta.msg_type.eq_ignore_ascii_case(CLOUD_INBOUND_FAMILY) {
            tracing::debug!(
                trace_id = %msg.routing.trace_id,
                msg_type = %msg.meta.msg_type,
                expected = %CLOUD_INBOUND_FAMILY,
                "SY.cloud skipped a frame whose msg_type != configured inbound_family"
            );
            continue;
        }

        // A request the edge forwarded under our channel. `meta.ich` = which channel (§4/§7.5).
        // SY.cloud is the internal Fluxbee Cloud relay (spec §3): the body is `{op, tenant_id,
        // params}` and we translate it into the matching ADMIN_COMMAND(s), returning the result.
        let ich = msg.meta.ich.clone().unwrap_or_default();
        let op = msg
            .payload
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        // Cloud's id of this attempt (docs/io-cloud-api.md §4.2): echoed in the answer, and logged
        // here next to the trace_id, so the request_id Cloud reports leads the operator to the
        // trace. Debug-quoted: Cloud writes it.
        let request_id = msg
            .payload
            .get("request_id")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);
        let started = std::time::Instant::now();
        tracing::info!(
            trace_id = %msg.routing.trace_id,
            ich = %ich,
            op = %op,
            request_id = ?request_id,
            routed_from = %msg.routing.src,
            "SY.cloud received a Cloud request"
        );

        let mut response = match authorize_cloud_message(&msg, &state.own_ich, cloud_edge_node) {
            // Rule 3: the tenant travels only at the envelope root. A tenant_id inside params is
            // refused rather than ignored: in get_ilk its presence picks the mode, and a client
            // still sending it there must find out at once.
            Ok(()) if tenant_in_params(&msg.payload) => {
                cloud_error("tenant_id goes at the envelope root, next to op, never inside params")
            }
            // SY.cloud-LOCAL ops (CLOUD_LOCAL_OPS: register_human, list_cloud_actions) are handled
            // here — SY.cloud does the work itself and NEVER touches SY.admin. The local-vs-relay
            // decision comes from the declared SDK set, not a magic string. Everything else is the
            // bounded SY.admin relay (dispatch_cloud_op, which also errors on an unknown op).
            Ok(()) if is_cloud_local_op(&op) => {
                handle_local_cloud_op(sender, state, &msg, &op).await
            }
            Ok(()) => {
                dispatch_cloud_op(
                    &state.dispatcher,
                    &state.node.admin_target,
                    &state.node.hive_id,
                    &msg.payload,
                )
                .await
            }
            Err(detail) => {
                tracing::warn!(
                    trace_id = %msg.routing.trace_id,
                    src_l2_name = ?msg.routing.src_l2_name,
                    ich = ?msg.meta.ich,
                    "SY.cloud rejected request outside the authenticated edge channel"
                );
                cloud_error_code("UNAUTHORIZED", detail)
            }
        };
        if let Some(obj) = response.as_object_mut() {
            if obj
                .get("request_id")
                .map(|value| value.is_null())
                .unwrap_or(true)
            {
                if let Some(request_id) = &request_id {
                    obj.insert("request_id".to_string(), json!(request_id));
                }
            }
            obj.insert("handled_by".to_string(), json!(full_name));
            obj.insert("ich".to_string(), json!(ich));
            if !obj.contains_key("op") && !op.is_empty() {
                obj.insert("op".to_string(), json!(op));
            }
        }

        // Egress/outcome line — the half the ingress log was missing. Every Cloud op now logs its
        // result (status, error, the id it touched, elapsed) at INFO, keyed by the SAME trace_id, so
        // the whole round-trip is greppable end-to-end (family tracing convention, cf. SY.identity).
        // It reads named fields only, never the result itself: a link's answer carries a one-time
        // code that no log may hold (docs/io-web-v2-stage-2-1.md §3.2).
        // NOTE: inside `tracing::*!`, a bare `Value` resolves to `tracing::Value` (a trait), so use
        // closures rather than `Value::as_str` for the serde_json reads here.
        tracing::info!(
            trace_id = %msg.routing.trace_id,
            op = %op,
            status = response.get("status").and_then(|v| v.as_str()).unwrap_or("unknown"),
            error_code = ?response.get("error_code").and_then(|v| v.as_str()),
            registration_status = ?response.get("registration_status").and_then(|v| v.as_str()),
            ilk_id = ?response.get("ilk_id").and_then(|v| v.as_str()),
            tenant_id = ?response
                .get("result")
                .and_then(|r| r.get("tenant_id"))
                .and_then(|v| v.as_str()),
            elapsed_ms = %started.elapsed().as_millis(),
            "SY.cloud Cloud op completed"
        );

        let reply = Message {
            routing: Routing {
                src: sender.uuid().to_string(),
                src_l2_name: None,
                dst: Destination::Unicast(msg.routing.src.clone()),
                ttl: 16,
                trace_id: msg.routing.trace_id.clone(),
            },
            meta: Meta {
                // reply in the same family, carry the channel back
                msg_type: msg.meta.msg_type.clone(),
                ich: msg.meta.ich.clone(),
                ..Meta::default()
            },
            payload: response,
        };
        sender.send(reply).await?;
    }
}

// ---------------------------------------------------------------------------
// Config (CONFIG_GET/SET from SY.admin@motherbee: sy_common::config).
// ---------------------------------------------------------------------------

/// CONFIG_GET and CONFIG_SET (`ConfigStore::take`), each answer with SY.cloud's runtime view. A
/// CONFIG_SET taken is in use at once: `run_loop` reads the trusted edge from the live config on
/// every request, so a new `io.edge_node` is authoritative on the next message with no restart.
fn handle_config(state: &RuntimeState, message: &Message) -> Value {
    let mut answer = match state.config.take(message) {
        ConfigCommand::Get => state.config.get_answer(&state.config.state()),
        ConfigCommand::Set { before, after } => {
            let trusted_before = trusted_edge_node(before.effective.as_ref());
            let trusted_after = trusted_edge_node(after.effective.as_ref());
            let mut hot_applied = Vec::new();
            if trusted_before != trusted_after {
                hot_applied.push("io.edge_node".to_string());
            }
            if let Some(error) = after.last_error.as_ref() {
                // Applied, and SY.cloud cannot work on it: said where the operator looks, with the
                // reason its status and this answer give (FINDINGS A-91's review).
                tracing::warn!(
                    node_name = %state.node.name,
                    config_version = after.config_version,
                    reason = %error.code,
                    "SY.cloud applied a config that names no SY.edge (io.edge_node): it drops \
                     every Cloud request until it trusts one"
                );
            }
            state.config.set_answer(&after, &hot_applied)
        }
        ConfigCommand::Refused(answer) => return answer,
    };
    inject_runtime_status(&mut answer, state);
    answer
}

/// A small runtime block on the CONFIG answers: the trusted edge read from the live config, the
/// node's own door channel, and that externalize is admin-driven.
fn inject_runtime_status(payload: &mut Value, state: &RuntimeState) {
    let trusted_edge = trusted_edge_node(state.config.state().effective.as_ref());
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            "runtime".to_string(),
            json!({
                "transport":"router_socket",
                "public_frontier":"SY.edge",
                "inbound_family":CLOUD_INBOUND_FAMILY,
                "own_ich":state.own_ich,
                "trusted_edge":trusted_edge,
                "externalize":"admin_driven",
            }),
        );
    }
}

/// Retry `ensure_own_channel` while the mesh is still starting (SY.identity not yet reachable):
/// `REGISTER_ATTEMPTS` tries, 2 s apart, so a genuinely broken deploy exits (systemd starts it
/// again) rather than hanging forever.
async fn ensure_own_channel_with_retry(
    dispatcher: &Arc<RouterDispatcher>,
    identity_target: &str,
    own_ilk: &str,
) -> Result<String, String> {
    let mut last_err = String::new();
    for attempt in 1..=REGISTER_ATTEMPTS {
        match ensure_own_channel(dispatcher, identity_target, own_ilk).await {
            Ok(ich) => return Ok(ich),
            Err(err) => {
                tracing::warn!(attempt, max = REGISTER_ATTEMPTS, error = %err, "SY.cloud door channel registration failed; mesh may still be starting — retrying");
                last_err = err;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
    Err(format!(
        "door channel registration failed after {REGISTER_ATTEMPTS} attempts: {last_err}"
    ))
}

/// SY.cloud's door channel in SY.identity, the ICH of `(cloud, door)`, on its own system ILK, the
/// one SY.identity seeds from its name: it never provisions an ILK for itself (docs/io-to-sy-v1.md
/// §2, decisions 5 and 8). The channel is the node's own, of the ILK that speaks through it, and
/// holds no address (docs/ich-and-identifiers-v1.md §5). Returns the ICH id, the stable identity
/// of the public URL that `publish_cloud_endpoint` binds to an edge endpoint.
async fn ensure_own_channel(
    dispatcher: &Arc<RouterDispatcher>,
    identity_target: &str,
    own_ilk: &str,
) -> Result<String, String> {
    let cfg = IdentityProvisionConfig {
        target: identity_target.to_string(),
        timeout: Duration::from_secs(10),
    };
    let result = ensure_own_ich(
        dispatcher,
        &cfg,
        own_ilk,
        DOOR_CHANNEL_TYPE,
        DOOR_OUTSIDE_NAME,
    )
    .await
    .map_err(|e| format!("ensure_own_ich failed: {e}"))?;
    tracing::info!(
        ilk = %own_ilk,
        ich_id = %result.ich_id,
        node = ?result.node,
        "SY.cloud door channel ensured"
    );
    Ok(result.ich_id)
}

/// The bearer is verified by SY.edge, so the exact configured edge origin and ICH are the internal
/// proof that this request passed through that authenticated door.
fn authorize_cloud_message(
    msg: &Message,
    own_ich: &str,
    cloud_edge_node: Option<&str>,
) -> Result<(), &'static str> {
    let Some(trusted_edge) = cloud_edge_node
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Err("Cloud endpoint is not configured");
    };
    if msg.routing.src_l2_name.as_deref().map(str::trim) != Some(trusted_edge) {
        return Err("Cloud operation did not originate from the configured SY.edge");
    }
    if msg.meta.ich.as_deref() != Some(own_ich) {
        return Err("Cloud operation targeted an unexpected ICH");
    }
    Ok(())
}

fn message_from_configured_edge(msg: &Message, cloud_edge_node: Option<&str>) -> bool {
    let Some(trusted_edge) = cloud_edge_node
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    msg.routing.src_l2_name.as_deref().map(str::trim) == Some(trusted_edge)
}

/// Error response payload for a rejected/malformed Cloud request. Every error carries an
/// `error_code`, so Cloud maps codes and never parses details.
fn cloud_error(detail: &str) -> serde_json::Value {
    cloud_error_code("INVALID_REQUEST", detail)
}

fn cloud_error_code(code: &str, detail: &str) -> serde_json::Value {
    json!({ "status": "error", "error_code": code, "error_detail": detail })
}

/// `params.limit`, the rows of one page (FINDINGS A-198): none when absent or null; anything but a
/// whole number from 1 is refused.
fn page_limit(params: &serde_json::Value) -> Result<Option<u64>, serde_json::Value> {
    match params.get("limit").filter(|value| !value.is_null()) {
        None => Ok(None),
        Some(limit) => limit
            .as_u64()
            .filter(|limit| *limit >= 1)
            .map(Some)
            .ok_or_else(|| cloud_error("params.limit must be an integer from 1")),
    }
}

/// `params.cursor`, the `next_cursor` of the page before (FINDINGS A-198): none when absent, null
/// or empty; anything but a string is refused.
fn page_cursor(params: &serde_json::Value) -> Result<Option<String>, serde_json::Value> {
    match params.get("cursor") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(cursor)) => {
            Ok(Some(cursor.trim().to_string()).filter(|cursor| !cursor.is_empty()))
        }
        Some(_) => Err(cloud_error(
            "params.cursor must be the next_cursor of the page before, a string",
        )),
    }
}

fn required_string(params: &serde_json::Value, field: &str) -> Result<String, serde_json::Value> {
    params
        .get(field)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| cloud_error(&format!("missing or invalid params.{field}")))
}

/// The params of an op that takes `takes` and nothing else, as an object: any other param is
/// refused, never dropped in silence.
fn params_of<'a>(
    params: &'a serde_json::Value,
    op: &str,
    takes: &[&str],
) -> Result<&'a serde_json::Map<String, serde_json::Value>, serde_json::Value> {
    let Some(fields) = params.as_object() else {
        return Err(cloud_error(&format!("{op} takes params as an object")));
    };
    if let Some(other) = fields.keys().find(|key| !takes.contains(&key.as_str())) {
        return Err(cloud_error(&format!(
            "{op} takes only params {takes:?}, not params.{other}"
        )));
    }
    Ok(fields)
}

/// `params.{field}` as a trimmed non-empty string, or `None` (absent/empty/not-a-string).
fn optional_trimmed(params: &serde_json::Value, field: &str) -> Option<String> {
    params
        .get(field)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The envelope's `tenant_id`, canonical `tnt:<uuid>`: the UUID hyphenated and lowercase, the one
/// spelling the stores compare (a braced, simple or uppercase UUID parses too, but names a tenant
/// that does not exist, and slips past an exact root-tenant check).
fn require_tenant_id(tenant_id: Option<&str>, op: &str) -> Result<String, serde_json::Value> {
    let tenant_id = tenant_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| cloud_error(&format!("{op} requires tenant_id")))?;
    let valid = tenant_id
        .strip_prefix("tnt:")
        .and_then(|raw| {
            Uuid::parse_str(raw)
                .ok()
                .filter(|uuid| uuid.to_string() == raw)
        })
        .is_some();
    if !valid {
        return Err(cloud_error(&format!(
            "{op} requires canonical tenant_id tnt:<uuid>"
        )));
    }
    Ok(tenant_id.to_string())
}

/// Rule 3 of the Cloud contract: the tenant an op acts on is the one at the envelope root, and it
/// is never the root tenant, which holds the system and its nodes. Everything the op reads or
/// writes must belong to it; the stores answer anything of another tenant as missing (SY.admin
/// re-checks all of this server-side).
fn claimed_tenant(tenant_id: Option<&str>, op: &str) -> Result<String, serde_json::Value> {
    let tenant_id = require_tenant_id(tenant_id, op)?;
    if tenant_id == fluxbee_sdk::DEFAULT_ROOT_TENANT_ID {
        return Err(cloud_error_code(
            "TENANT_ROOT_PROTECTED",
            &format!("{op} cannot act on the root tenant"),
        ));
    }
    Ok(tenant_id)
}

/// Whether a request carries `tenant_id` inside `params` (it belongs at the envelope root).
fn tenant_in_params(request: &Value) -> bool {
    request
        .get("params")
        .and_then(|params| params.get("tenant_id"))
        .is_some()
}

/// The envelope's `tenant_id` as the translation reads it: absent or null is none, a string goes
/// as sent, and anything else as its JSON text, so a malformed tenant is never read as absent. An
/// op that reads the tenant refuses it as not canonical (`require_tenant_id`), and an exposure op
/// refuses any (`refuse_tenant`); the ops that take no tenant ignore it.
fn envelope_tenant(request: &Value) -> Option<String> {
    match request.get("tenant_id")? {
        Value::Null => None,
        Value::String(tenant) => Some(tenant.clone()),
        other => Some(other.to_string()),
    }
}

/// The ops of the installation, the exposures' (docs/io-web-v2-stage-2-1.md §5.3) and
/// `list_hives`, act on no tenant: an envelope tenant, any one, is refused rather than ignored, so a
/// client that sends one finds out. The reason names no exposure, as it serves both (FINDINGS A-487).
fn refuse_tenant(tenant_id: Option<&str>, op: &str) -> Result<(), Value> {
    match tenant_id {
        Some(_) => Err(cloud_error(&format!(
            "{op} takes no tenant_id: it is the installation's, not a tenant's"
        ))),
        None => Ok(()),
    }
}

/// `params.exposure_id`, canonical `exp:<uuid>`: the hyphenated lowercase spelling SY.admin mints
/// (docs/io-web-v2-stage-2-1.md §2.1). Another spelling names no exposure, and SY.admin would
/// answer it `EXPOSURE_NOT_FOUND`, which after an unpublish means done (§6).
fn require_exposure_id(params: &Value, op: &str) -> Result<String, Value> {
    let exposure_id = required_string(params, "exposure_id")?;
    let canonical = exposure_id
        .strip_prefix(WEB_EXPOSURE_ID_PREFIX)
        .and_then(|raw| {
            Uuid::parse_str(raw)
                .ok()
                .filter(|uuid| uuid.to_string() == raw)
        })
        .is_some();
    if !canonical {
        return Err(cloud_error(&format!(
            "{op} requires params.exposure_id as exp:<uuid>, as publish_exposure answered it"
        )));
    }
    Ok(exposure_id)
}

/// The refusal of a reserved infrastructure key by `put_token`, `assign_token` or `delete_token`.
/// It names the namespaces from the SDK's list, the one `is_cloud_reserved_vault_key` checks, so
/// the text names every key the check refuses (docs/io-cloud-api.md §5.3).
fn reserved_vault_key_refusal(op: &str, verb: &str) -> Value {
    let reserved = CLOUD_RESERVED_VAULT_KEY_PREFIXES
        .iter()
        .map(|prefix| format!("{prefix}*"))
        .collect::<Vec<_>>()
        .join(", ");
    cloud_error(&format!(
        "{op} may not {verb} a reserved infrastructure key ({reserved})"
    ))
}

fn copy_optional_field(
    src: &serde_json::Value,
    dst: &mut serde_json::Map<String, serde_json::Value>,
    field: &str,
) {
    if let Some(value) = src.get(field) {
        dst.insert(field.to_string(), value.clone());
    }
}

/// The identity SHM reads SY.cloud answers Cloud from. A trait so that what the reads decide is
/// tested on plain data (`shm_read_answer`); SY.cloud itself reads its hive's region
/// (`HiveIdentityShm`).
trait IdentityShm {
    /// The ILK that holds the identifier `(id_type, identifier)` in `scope`, the installation's
    /// (`fluxbee_sdk::INSTALLATION_SCOPE`) or a tenant's id, by the region's index: the identifier
    /// taken by its type's rule, its letters' case ignored.
    fn resolve(
        &self,
        id_type: &str,
        identifier: &str,
        scope: &str,
    ) -> Result<Option<IdentityIlkOption>, IdentityShmError>;
    /// The region's people and channels, read at once: every active ILK, the channels nodes
    /// connect, each ILK's identifiers, and the ILKs merged into another.
    fn directory(&self) -> Result<IdentityDirectory, IdentityShmError>;
}

/// The identity SHM region of SY.cloud's hive, the motherbee's, which SY.identity's primary
/// writes. The SDK's strict readers: a region SY.cloud cannot read is an error, never "it does not
/// exist" (an authoritative read API).
struct HiveIdentityShm<'a>(&'a str);

impl IdentityShm for HiveIdentityShm<'_> {
    fn resolve(
        &self,
        id_type: &str,
        identifier: &str,
        scope: &str,
    ) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
        fluxbee_sdk::identity::identifier_holder_from_hive_id(self.0, id_type, identifier, scope)
    }

    fn directory(&self) -> Result<IdentityDirectory, IdentityShmError> {
        fluxbee_sdk::identity::read_identity_directory_from_hive_id(self.0)
    }
}

/// The one identity an email names for the whole installation (docs/ich-and-identifiers-v1.md
/// §3.2): the ILK that holds it as an `email` identifier in the installation's scope, whatever
/// tenant it is charged to. An ED's own email (FINDINGS A-394) and a Fluxbee Cloud account's both
/// live there, and one key names one ILK, so ONE probe of the index finds either: an ED when the
/// holder is a virtual person (`is_virtual`), else the account's person, a pending signup while it
/// is temporary (`is_pending_signup`). An email only a tenant knows someone by (a contact who wrote
/// in, a person's other email) lives in that tenant's scope and names no account: it is not found.
///
/// An email no identifier can be (empty, or past what identity's region holds:
/// `fluxbee_sdk::canonical_identifier`) names nobody: `None`, not the refusal of its input the
/// probe would give, which would read as a region that cannot be read.
fn email_holder(
    identity: &impl IdentityShm,
    email: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    if fluxbee_sdk::canonical_identifier(EMAIL_TYPE, email).is_none() {
        return Ok(None);
    }
    identity.resolve(EMAIL_TYPE, email, fluxbee_sdk::INSTALLATION_SCOPE)
}

/// The Fluxbee Cloud account an email belongs to (docs/ilk-tenant-model-v1.md §2.1): the person
/// `email_holder` finds, whatever tenant it is charged to. An ED's email names no account.
fn account_by_email(
    identity: &impl IdentityShm,
    email: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    Ok(email_holder(identity, email)?.filter(|holder| !holder.is_virtual))
}

/// The answer to a read the identity SHM could not give: never "it does not exist".
fn identity_shm_unavailable(err: IdentityShmError) -> Value {
    cloud_error_code(
        "IDENTITY_SHM_UNAVAILABLE",
        &format!("identity SHM read failed: {err}"),
    )
}

/// `params.nodes`: the nodes a credential is assigned to, each a node name (`IO.slack.sales@motherbee`)
/// or an ILK id (`ilk:<uuid>`, as `list_ilks` shows them). Split for SY.admin, which resolves the
/// names and checks every node against the tenant.
fn split_nodes(
    params: &serde_json::Value,
) -> Result<(Vec<String>, Vec<String>), serde_json::Value> {
    let Some(nodes) = params.get("nodes").filter(|value| !value.is_null()) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let nodes = nodes
        .as_array()
        .ok_or_else(|| cloud_error("params.nodes must be a list of node names or ilk ids"))?;
    let mut names = Vec::new();
    let mut ilks = Vec::new();
    for node in nodes {
        let node = node
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| cloud_error("params.nodes must hold non-empty strings"))?;
        if node.starts_with("ilk:") {
            ilks.push(node.to_string());
        } else {
            names.push(node.to_string());
        }
    }
    Ok((names, ilks))
}

/// Pure translation of a Cloud op into the admin `(action, params)`, injecting the tenant claim.
/// Returns `Err(error_payload)` for a missing/unknown op, a missing tenant, or a tenant on an op
/// that takes none (the exposures' and `list_hives`, `refuse_tenant`). Kept pure (no admin call) so it is
/// unit-testable; the op→action pairs are pinned to the shared source
/// `fluxbee_sdk::cloud::CLOUD_OP_ACTIONS` (which SY.admin's relay allowlist also derives from) by
/// `translate_cloud_op_actions_match_the_shared_sdk_vocabulary`.
fn translate_cloud_op(
    op: &str,
    tenant_id: Option<&str>,
    params: &serde_json::Value,
) -> Result<(&'static str, serde_json::Value), serde_json::Value> {
    match op {
        "create_tenant" => {
            let name = required_string(params, "name")?;
            let mut tenant = serde_json::Map::new();
            tenant.insert("name".to_string(), json!(name));
            // Cloud's service token is the authority in the alpha contract, so Cloud-created
            // tenants are immediately usable unless it explicitly requests another state.
            tenant.insert(
                "status".to_string(),
                params
                    .get("status")
                    .cloned()
                    .unwrap_or_else(|| json!("active")),
            );
            for field in ["domain", "settings", "sponsor_tenant_id"] {
                copy_optional_field(params, &mut tenant, field);
            }
            Ok(("create_tenant", serde_json::Value::Object(tenant)))
        }
        "put_token" => {
            let tenant_id = claimed_tenant(tenant_id, "put_token")?;
            let key = required_string(params, "key")?;
            // put_token stores PROVIDER tokens; the keys that protect the mesh itself
            // (CLOUD_RESERVED_VAULT_KEY_PREFIXES) are reserved for SY.* internals. Reject early
            // with a clear error — SY.admin re-enforces this server-side (single source in the SDK).
            if is_cloud_reserved_vault_key(&key) {
                return Err(reserved_vault_key_refusal(op, "write"));
            }
            let value = params
                .get("value")
                .filter(|value| !value.is_null())
                .cloned()
                .ok_or_else(|| cloud_error("missing params.value"))?;
            let mut metadata = params
                .get("metadata")
                .and_then(|value| value.as_object())
                .cloned()
                .unwrap_or_default();
            let owner_node = params
                .get("owner_node")
                .or_else(|| metadata.get("owner_node"))
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            // Cloud may add descriptive metadata, but tenant, ownership and assignment are authority
            // fields. In particular, accepting metadata.ilk would bypass admin's owner_node
            // resolution; the nodes come only from params.nodes, which admin checks against the
            // tenant.
            for authority_field in [
                "tenant_id",
                "ilk",
                "owner_ilk",
                "owner_l2",
                "owner_node",
                "assigned_nodes",
                "assigned_ilks",
            ] {
                metadata.remove(authority_field);
            }
            let (assigned_nodes, assigned_ilks) = split_nodes(params)?;
            if !assigned_nodes.is_empty() {
                metadata.insert("assigned_nodes".to_string(), json!(assigned_nodes));
            }
            if !assigned_ilks.is_empty() {
                metadata.insert("assigned_ilks".to_string(), json!(assigned_ilks));
            }
            if let Some(resource_type) = params.get("resource_type") {
                metadata.insert("resource_type".to_string(), resource_type.clone());
            }
            let resource_type = metadata
                .get("resource_type")
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .ok_or_else(|| {
                    cloud_error(
                        "put_token requires params.resource_type or params.metadata.resource_type",
                    )
                })?;
            metadata.insert("resource_type".to_string(), json!(resource_type));
            metadata.insert("tenant_id".to_string(), json!(tenant_id));
            if let Some(owner_node) = owner_node {
                if !owner_node.starts_with("IO.") {
                    return Err(cloud_error("put_token owner_node must be an IO.* node"));
                }
                metadata.insert("owner_node".to_string(), json!(owner_node));
            } else {
                metadata.remove("owner_node");
            }
            Ok((
                "vault_put",
                json!({ "key": key, "value": value, "metadata": metadata }),
            ))
        }
        "assign_token" => {
            let tenant_id = claimed_tenant(tenant_id, "assign_token")?;
            let key = required_string(params, "key")?;
            if is_cloud_reserved_vault_key(&key) {
                return Err(reserved_vault_key_refusal(op, "touch"));
            }
            // A list, always: a missing or null one must never unassign everything by accident.
            if !params.get("nodes").is_some_and(Value::is_array) {
                return Err(cloud_error(
                    "assign_token requires params.nodes (a list; [] leaves the credential unassigned)",
                ));
            }
            let (assigned_nodes, assigned_ilks) = split_nodes(params)?;
            Ok((
                "vault_assign",
                json!({
                    "key": key,
                    "tenant_id": tenant_id,
                    "assigned_nodes": assigned_nodes,
                    "assigned_ilks": assigned_ilks,
                }),
            ))
        }
        "provision_node" => {
            let tenant_id = claimed_tenant(tenant_id, "provision_node")?;
            let node_name = required_string(params, "node_name")?;
            if !node_name.starts_with("IO.") {
                return Err(cloud_error("provision_node may launch only IO.* nodes"));
            }
            let mut provision = serde_json::Map::new();
            provision.insert("node_name".to_string(), json!(node_name));
            provision.insert("tenant_id".to_string(), json!(tenant_id));
            for field in ["runtime", "runtime_version"] {
                copy_optional_field(params, &mut provision, field);
            }
            if let Some(config) = params.get("config") {
                let mut config = config
                    .as_object()
                    .cloned()
                    .ok_or_else(|| cloud_error("params.config must be an object"))?;
                config.insert("tenant_id".to_string(), json!(tenant_id));
                provision.insert("config".to_string(), serde_json::Value::Object(config));
            }
            Ok(("run_node", serde_json::Value::Object(provision)))
        }
        "get_ilk_details" => {
            // FULL identity read — relayed to SY.admin's `get_ilk` (reads the DB record: all
            // identification PII, the tenant, the channels its nodes connect, each `{ich_id,
            // channel_type, node}` with no address, and its `identifiers`, a person's
            // email and phones among them: docs/ich-and-identifiers-v1.md §11.1). The FAST
            // existence/subset read is the LOCAL `get_ilk` (SHM); this is the "give me
            // everything" path. An email selector is accepted too: `dispatch_cloud_op`
            // pre-resolves email -> ilk_id from the SHM BEFORE this translation runs, so by the
            // time we get here a valid request always carries ilk_id (translation stays pure;
            // admin/identity need no email selector). Not tenant-filtered: a tenant is a cost
            // center, not a boundary (docs/ilk-tenant-model-v1.md).
            let ilk_id = match required_string(params, "ilk_id") {
                Ok(v) => v,
                Err(_) => {
                    return Err(cloud_error(
                        "get_ilk_details requires params.ilk_id (ilk:<uuid>) or params.email",
                    ))
                }
            };
            if !ilk_id.starts_with("ilk:") {
                return Err(cloud_error(
                    "get_ilk_details requires params.ilk_id as a canonical ilk:<uuid>",
                ));
            }
            Ok(("get_ilk", json!({ "ilk_id": ilk_id })))
        }
        // Lifecycle: mark / restore only (purge is operator-only). Deleting an account is not
        // tenant-scoped; Cloud deletes and restores people only (operator decision 2026-10-14):
        // SY.identity answers ILK_TYPE_MISMATCH for a node's identity.
        "delete_ilk" | "restore_ilk" => {
            let ilk_id = required_string(params, "ilk_id")?;
            if !ilk_id.starts_with("ilk:") {
                return Err(cloud_error(&format!(
                    "{op} requires params.ilk_id as a canonical ilk:<uuid>"
                )));
            }
            let action = if op == "delete_ilk" {
                "delete_ilk"
            } else {
                "restore_ilk"
            };
            Ok((action, json!({ "ilk_id": ilk_id, "ilk_type": "human" })))
        }
        // Charge a person to the claimed tenant, their cost center. It grants and revokes
        // nothing; SY.identity checks the rest (a person, a temporary only out of a deleted
        // tenant, an active target, the email).
        "set_ilk_tenant" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let ilk_id = required_string(params, "ilk_id")?;
            if !ilk_id.starts_with("ilk:") {
                return Err(cloud_error(
                    "set_ilk_tenant requires params.ilk_id as a canonical ilk:<uuid>",
                ));
            }
            Ok((
                "set_ilk_tenant",
                json!({ "ilk_id": ilk_id, "tenant_id": tenant_id }),
            ))
        }
        // An ED's settings (docs/digital-executive-v1-cloud-asks.md §1.4): the settings mode of
        // set_person_document, for an ED of the claimed tenant. SY.admin checks again that the ILK
        // is a virtual person of that tenant, and SY.identity checks the settings.
        "set_ed_settings" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            const TAKES: &str =
                "set_ed_settings takes params.ilk_id (the ED's ilk:<uuid>) and params.settings (an object)";
            let Some(fields) = params.as_object() else {
                return Err(cloud_error(TAKES));
            };
            if let Some(other) = fields
                .keys()
                .find(|key| !matches!(key.as_str(), "ilk_id" | "settings"))
            {
                return Err(cloud_error(&format!("{TAKES}, not params.{other}")));
            }
            let ilk_id = required_string(params, "ilk_id")?;
            if !ilk_id.starts_with("ilk:") {
                return Err(cloud_error(TAKES));
            }
            let Some(settings) = fields
                .get("settings")
                .filter(|settings| settings.is_object())
            else {
                return Err(cloud_error(TAKES));
            };
            Ok((
                "set_person_document",
                json!({ "ilk_id": ilk_id, "settings": settings, "tenant_id": tenant_id }),
            ))
        }
        "delete_tenant" | "restore_tenant" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let action = if op == "delete_tenant" {
                "delete_tenant"
            } else {
                "restore_tenant"
            };
            Ok((action, json!({ "tenant_id": tenant_id })))
        }
        // The tenant's credentials: metadata, version and use, never the value. Always filtered by
        // the claimed tenant, so the listing holds that tenant's keys and nothing else.
        "list_tokens" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let mut filter = serde_json::Map::new();
            filter.insert("tenant_id".to_string(), json!(tenant_id));
            for field in ["resource_type", "prefix"] {
                if let Some(value) = params.get(field).filter(|value| !value.is_null()) {
                    let text = value
                        .as_str()
                        .ok_or_else(|| cloud_error(&format!("params.{field} must be a string")))?;
                    filter.insert(field.to_string(), json!(text));
                }
            }
            if let Some(limit) = params.get("limit").filter(|value| !value.is_null()) {
                let limit = limit
                    .as_u64()
                    .filter(|limit| (1..=1000).contains(limit))
                    .ok_or_else(|| cloud_error("params.limit must be an integer from 1 to 1000"))?;
                filter.insert("limit".to_string(), json!(limit));
            }
            let mut admin_params = json!({ "filter": filter });
            // The next page: the next_cursor of the page before (FINDINGS A-198), beside the filter.
            if let Some(cursor) = page_cursor(params)? {
                admin_params["cursor"] = json!(cursor);
            }
            Ok(("vault_list", admin_params))
        }
        // One credential of the claimed tenant. SY.vault answers KEY_NOT_FOUND for a key of
        // another tenant, exactly like a missing one.
        "delete_token" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let key = required_string(params, "key")?;
            if is_cloud_reserved_vault_key(&key) {
                return Err(reserved_vault_key_refusal(op, "delete"));
            }
            Ok((
                "vault_delete",
                json!({ "key": key, "tenant_id": tenant_id }),
            ))
        }
        // Everything about the claimed tenant (docs/ilk-tenant-model-v1.md §2.4): name, domain,
        // status (active or suspended; pending stays the operator's), settings and sponsor.
        // Anything else is refused, never dropped in silence.
        "update_tenant" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            const FIELDS: &str =
                "params.name, params.domain, params.status, params.settings and/or params.sponsor_tenant_id";
            let Some(fields) = params.as_object() else {
                return Err(cloud_error(&format!("update_tenant requires {FIELDS}")));
            };
            if let Some(other) = fields.keys().find(|key| {
                !matches!(
                    key.as_str(),
                    "name" | "domain" | "status" | "settings" | "sponsor_tenant_id"
                )
            }) {
                return Err(cloud_error(&format!(
                    "update_tenant edits only {FIELDS}, not params.{other}"
                )));
            }
            let mut update = serde_json::Map::new();
            update.insert("tenant_id".to_string(), json!(tenant_id));
            if let Some(name) = fields.get("name") {
                let name = name
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| cloud_error("params.name must be a non-empty string"))?;
                update.insert("name".to_string(), json!(name));
            }
            if let Some(domain) = fields.get("domain") {
                // null or "" clears the domain (SY.identity clears it on an empty string).
                let domain = match domain {
                    Value::Null => "",
                    Value::String(domain) => domain.trim(),
                    _ => return Err(cloud_error("params.domain must be a string or null")),
                };
                update.insert("domain".to_string(), json!(domain));
            }
            if let Some(status) = fields.get("status") {
                let status = status
                    .as_str()
                    .map(|status| status.trim().to_ascii_lowercase())
                    .filter(|status| matches!(status.as_str(), "active" | "suspended"))
                    .ok_or_else(|| {
                        cloud_error("params.status must be \"active\" or \"suspended\"")
                    })?;
                update.insert("status".to_string(), json!(status));
            }
            if let Some(settings) = fields.get("settings") {
                if !settings.is_object() {
                    return Err(cloud_error("params.settings must be an object"));
                }
                update.insert("settings".to_string(), settings.clone());
            }
            if let Some(sponsor) = fields.get("sponsor_tenant_id") {
                let sponsor = match sponsor {
                    Value::Null => Value::Null,
                    Value::String(raw) => {
                        json!(claimed_tenant(Some(raw), "update_tenant sponsor")?)
                    }
                    _ => {
                        return Err(cloud_error(
                            "params.sponsor_tenant_id must be a tenant id or null",
                        ))
                    }
                };
                update.insert("sponsor_tenant_id".to_string(), sponsor);
            }
            if update.len() == 1 {
                return Err(cloud_error(&format!("update_tenant requires {FIELDS}")));
            }
            Ok(("update_tenant", Value::Object(update)))
        }
        // The whole record of the claimed tenant, and every tenant but the genesis one (SY.admin
        // leaves it out and shows the deleted ones).
        "get_tenant" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            Ok(("get_tenant", json!({ "tenant_id": tenant_id })))
        }
        // Every tenant, or one page of them (FINDINGS A-198): `limit` and the `cursor` of the page
        // before.
        "list_tenants" => {
            let mut admin_params = json!({});
            if let Some(limit) = page_limit(params)? {
                admin_params["limit"] = json!(limit);
            }
            if let Some(cursor) = page_cursor(params)? {
                admin_params["cursor"] = json!(cursor);
            }
            Ok(("list_tenants", admin_params))
        }
        // The claimed tenant's nodes on every hive, or one page of them (FINDINGS A-198): `limit`
        // and the `cursor` of the page before.
        "list_nodes" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let mut admin_params = json!({ "tenant_id": tenant_id });
            if let Some(limit) = page_limit(params)? {
                admin_params["limit"] = json!(limit);
            }
            if let Some(cursor) = page_cursor(params)? {
                admin_params["cursor"] = json!(cursor);
            }
            Ok(("list_tenant_nodes", admin_params))
        }
        // One IO node of the claimed tenant; start, stop and delete only the nodes Cloud launched
        // (SY.admin stamps that requirement, the hive that holds the node checks it).
        "get_node_status" | "start_node" | "stop_node" | "delete_node" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let node_name = required_string(params, "node_name")?;
            if !node_name.starts_with("IO.") {
                return Err(cloud_error(&format!("{op} acts only on IO.* nodes")));
            }
            let mut request = json!({ "node_name": node_name, "tenant_id": tenant_id });
            let action = match op {
                "get_node_status" => "get_node_status",
                "start_node" => "start_node",
                // A stop lasts: the node stays down, with its config and identity, until started.
                "stop_node" => {
                    request["purge_instance"] = json!(false);
                    "kill_node"
                }
                // The teardown: its timers, the credentials it owns and its identity go.
                _ => {
                    request["purge_instance"] = json!(true);
                    "kill_node"
                }
            };
            Ok((action, request))
        }
        // The service names the tenant once, in the envelope. The validated fields travel
        // flat to Admin, which checks them again before sending the operation to Storage.
        "get_usage_limit" | "set_usage_limit" | "reset_usage" | "remove_usage_limit" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let action = admin_action_for_cloud_op(op)
                .ok_or_else(|| cloud_error("unknown usage limit operation"))?;
            fluxbee_sdk::usage_limit::UsageLimitRequest::parse(action, &tenant_id, params)
                .map_err(|detail| cloud_error(&detail))?;
            let mut admin_params = params.clone();
            admin_params["tenant_id"] = json!(tenant_id);
            Ok((action, admin_params))
        }
        // The claimed tenant's LLM usage, one record per model call (docs/router-stream-v1.md
        // §7.6). Only the question's own fields: anything else is refused, never dropped in
        // silence. SY.admin checks the values, SY.storage the cursors.
        "get_usage" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            const FIELDS: &str = "params.from, params.to, params.group_by, params.since, params.after and params.limit";
            let mut query = serde_json::Map::new();
            query.insert("tenant_id".to_string(), json!(tenant_id));
            for (field, value) in params.as_object().into_iter().flatten() {
                if value.is_null() {
                    continue;
                }
                match field.as_str() {
                    "from" | "to" | "group_by" | "since" | "after" => {
                        let text = value.as_str().ok_or_else(|| {
                            cloud_error(&format!("params.{field} must be a string"))
                        })?;
                        query.insert(field.clone(), json!(text));
                    }
                    "limit" => {
                        let limit = value
                            .as_u64()
                            .ok_or_else(|| cloud_error("params.limit must be a whole number"))?;
                        query.insert(field.clone(), json!(limit));
                    }
                    other => {
                        return Err(cloud_error(&format!(
                            "get_usage takes only {FIELDS}, not params.{other}"
                        )))
                    }
                }
            }
            Ok(("get_llm_usage", Value::Object(query)))
        }
        // The hive's web exposures (docs/io-web-v2-stage-2-1.md §5.1, §5.3): each op relays to the
        // action of its own name with its own fields only, and refuses an envelope tenant. SY.admin
        // checks the values (the label's rules, the upstream, the duration's range) and answers
        // the codes of §6.
        "publish_exposure" => {
            refuse_tenant(tenant_id, op)?;
            // Taken as given, never trimmed or folded (§2.1): SY.admin refuses one that is not a
            // DNS label.
            let label = params
                .get("label")
                .and_then(Value::as_str)
                .ok_or_else(|| cloud_error("publish_exposure requires params.label, a string"))?;
            // Its kind and fields are SY.admin's to check (§2.2).
            let upstream = params
                .get("upstream")
                .filter(|upstream| upstream.is_object())
                .cloned()
                .ok_or_else(|| {
                    cloud_error("publish_exposure requires params.upstream, an object")
                })?;
            Ok((
                "publish_exposure",
                json!({ "label": label, "upstream": upstream }),
            ))
        }
        "enable_exposure" => {
            refuse_tenant(tenant_id, op)?;
            let exposure_id = require_exposure_id(params, op)?;
            let duration_s = params
                .get("duration_s")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    cloud_error(
                        "enable_exposure requires params.duration_s, a whole number of seconds",
                    )
                })?;
            Ok((
                "enable_exposure",
                json!({ "exposure_id": exposure_id, "duration_s": duration_s }),
            ))
        }
        "disable_exposure" | "unpublish_exposure" | "issue_exposure_link" => {
            refuse_tenant(tenant_id, op)?;
            let exposure_id = require_exposure_id(params, op)?;
            let action = match op {
                "disable_exposure" => "disable_exposure",
                "unpublish_exposure" => "unpublish_exposure",
                _ => "issue_exposure_link",
            };
            Ok((action, json!({ "exposure_id": exposure_id })))
        }
        "list_exposures" => {
            refuse_tenant(tenant_id, op)?;
            Ok(("list_exposures", json!({})))
        }
        // The installation's hives (docs/io-cloud-api.md §5.10), never a tenant's: no tenant, no
        // params; `cloud_view` keeps what each is and whether it runs.
        "list_hives" => {
            refuse_tenant(tenant_id, op)?;
            Ok(("list_hives", json!({})))
        }
        // The claimed tenant's legal entity, and a person's own data
        // (docs/digital-executive-v1-layer-3.md §9, §14 "Step 1's contract"): each relays to
        // SY.admin's action of its own name with the fields it takes and the tenant, which
        // SY.admin passes on to SY.identity, which checks the positions, the holders and the
        // person against it. Any other param is refused, never dropped; SY.identity checks the
        // values.
        "set_legal_entity" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            params_of(params, op, &["name"])?;
            let name = required_string(params, "name")?;
            Ok((
                "set_legal_entity",
                json!({ "tenant_id": tenant_id, "name": name }),
            ))
        }
        "set_position" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let fields = params_of(params, op, &["position"])?;
            let Some(position) = fields
                .get("position")
                .filter(|position| position.is_object())
            else {
                return Err(cloud_error(
                    "set_position takes params.position, one position whole: an object {id, \
                     name, reports_to, holder, responsibilities}",
                ));
            };
            Ok((
                "set_position",
                json!({ "tenant_id": tenant_id, "position": position }),
            ))
        }
        "remove_position" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            params_of(params, op, &["id"])?;
            let id = required_string(params, "id")?;
            Ok((
                "remove_position",
                json!({ "tenant_id": tenant_id, "id": id }),
            ))
        }
        // A page of its positions: `limit` and the `cursor` of the page before.
        "get_legal_entity" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            params_of(params, op, &["limit", "cursor"])?;
            let mut admin_params = json!({ "tenant_id": tenant_id });
            if let Some(limit) = page_limit(params)? {
                admin_params["limit"] = json!(limit);
            }
            if let Some(cursor) = page_cursor(params)? {
                admin_params["cursor"] = json!(cursor);
            }
            Ok(("get_legal_entity", admin_params))
        }
        // A person's name, phones and other emails, any of them, `phones` and `emails` each the
        // whole list (`[]` removes them all); never the account's email
        // (docs/digital-executive-v1-layer-3.md §14, step 2's contract; FINDINGS A-503).
        "update_person" => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let fields = params_of(params, op, &["ilk_id", "display_name", "phones", "emails"])?;
            let ilk_id = required_string(params, "ilk_id")?;
            if !ilk_id.starts_with("ilk:") {
                return Err(cloud_error(
                    "update_person requires params.ilk_id as a canonical ilk:<uuid>",
                ));
            }
            let mut update = serde_json::Map::new();
            update.insert("tenant_id".to_string(), json!(tenant_id));
            update.insert("ilk_id".to_string(), json!(ilk_id));
            if let Some(name) = fields.get("display_name") {
                if !name.is_string() {
                    return Err(cloud_error("params.display_name must be a string"));
                }
                update.insert("display_name".to_string(), name.clone());
            }
            for list in ["phones", "emails"] {
                let Some(values) = fields.get(list) else {
                    continue;
                };
                let listed = values
                    .as_array()
                    .is_some_and(|values| values.iter().all(Value::is_string));
                if !listed {
                    return Err(cloud_error(&format!(
                        "params.{list} must be a list of strings, the person's whole list ([] \
                         removes them all)"
                    )));
                }
                update.insert(list.to_string(), values.clone());
            }
            if update.len() == 2 {
                return Err(cloud_error(
                    "update_person changes params.display_name, params.phones, params.emails or \
                     more: name at least one",
                ));
            }
            Ok(("update_person", Value::Object(update)))
        }
        // SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2): each relays to SY.admin's
        // action of its own name, for the claimed tenant, which SY.admin carries to SY.deploy as
        // the caller's (SY.deploy answers NOT_FOUND for another tenant's), with the params the SDK
        // lists for the op, the list SY.admin checks again (`cloud_deploy_op_params`). Any other
        // param is refused, never dropped; a null one reads as absent. SY.deploy checks the values.
        deploy_op if cloud_deploy_op_params(deploy_op).is_some() => {
            let tenant_id = claimed_tenant(tenant_id, op)?;
            let allowed = cloud_deploy_op_params(op).unwrap_or(&[]);
            let action = admin_action_for_cloud_op(op)
                .ok_or_else(|| cloud_error(&format!("unknown op '{op}'")))?;
            let Some(fields) = params.as_object() else {
                return Err(cloud_error(&format!("{op} takes params as an object")));
            };
            let mut order = serde_json::Map::new();
            for (field, value) in fields {
                if !allowed.contains(&field.as_str()) {
                    return Err(cloud_error(&format!(
                        "{op} takes only params {allowed:?}, not params.{field}"
                    )));
                }
                if !value.is_null() {
                    order.insert(field.clone(), value.clone());
                }
            }
            order.insert("tenant_id".to_string(), json!(tenant_id));
            Ok((action, Value::Object(order)))
        }
        "" => Err(cloud_error("missing 'op'")),
        other => Err(cloud_error(&format!("unknown op '{other}'"))),
    }
}

/// Translate a Cloud request (`{op, tenant_id, params}`) into the matching ADMIN_COMMAND and
/// return the response payload. SY.cloud is the internal Fluxbee Cloud relay (spec §3): it injects
/// the (trusted for the MVP — §1.2) tenant claim into each admin call and relays over the same
/// `send_admin_rpc` seam it already uses. The op→action pairs come from the shared
/// `fluxbee_sdk::cloud::CLOUD_OP_ACTIONS` (SY.admin's relay allowlist derives from the same table);
/// `translate_cloud_op` rebuilds each admin payload from the fields that op takes.
/// For an owner-scoped token the caller must provision_node BEFORE put_token (Caveat B: the
/// `owner_node -> ilk` resolution needs the target node registered in identity SHM first). Tokens
/// needed during first boot must be stored in the tenant pool by omitting owner_node.
async fn dispatch_cloud_op(
    dispatcher: &Arc<RouterDispatcher>,
    admin_target: &str,
    hive_id: &str,
    request: &serde_json::Value,
) -> serde_json::Value {
    let op = request.get("op").and_then(|v| v.as_str()).unwrap_or("");
    let tenant_id = envelope_tenant(request);
    let tenant_id = tenant_id.as_deref();
    let mut params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    // get_ilk_details accepts an email selector: pre-resolve email -> canonical ilk_id from the
    // local identity SHM (the one probe of the index the LOCAL `get_ilk` email path makes,
    // `email_holder`: the email's holder in the installation's scope), then relay by ilk_id
    // exactly as before. Admin/identity never learn about the email selector; the translation
    // below stays pure. The email selects an account only (`account_by_email`): an ED's email,
    // which `get_ilk` answers too, is none and answers NOT_FOUND.
    if op == "get_ilk_details" {
        // Exactly-one selector, mirroring the local get_ilk arm: both present is ambiguous
        // (a stale ilk_id next to a fresh email would silently win) — fail loud instead.
        if optional_trimmed(&params, "ilk_id").is_some()
            && optional_trimmed(&params, "email").is_some()
        {
            return cloud_error(
                "get_ilk_details requires exactly one of params.ilk_id (ilk:<uuid>) or params.email",
            );
        }
        if let Some(email) = optional_trimmed(&params, "email") {
            // A tenant is optional here; when named it must be canonical and not the root one, and
            // it changes nothing in what the email selects (FINDINGS A-399).
            if let Some(raw) = tenant_id {
                if let Err(refused) = claimed_tenant(Some(raw), "get_ilk_details") {
                    return refused;
                }
            }
            if !email.contains('@') || email.len() < 3 {
                return cloud_error("params.email must be a valid email address");
            }
            match account_by_email(&HiveIdentityShm(hive_id), &email) {
                Ok(Some(account)) => {
                    params["ilk_id"] = json!(account.ilk_id);
                }
                // The same answer SY.identity gives by ilk_id.
                Ok(None) => {
                    return json!({
                        "status": "error",
                        "op": op,
                        "error_code": "NOT_FOUND",
                        "error_detail": "no account with that email",
                    })
                }
                Err(err) => return identity_shm_unavailable(err),
            }
        }
    }
    let request_id = request
        .get("request_id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    // The hive the admin action targets (MVP: the admin's own hive, e.g. motherbee).
    let hive = admin_target.split_once('@').map(|(_, h)| h.to_string());

    let (action, admin_params) = match translate_cloud_op(op, tenant_id, &params) {
        Ok(pair) => pair,
        Err(error_payload) => return error_payload,
    };

    match dispatcher
        .send_admin_rpc(AdminCommandRequest {
            admin_target,
            action,
            target: hive.as_deref(),
            params: admin_params,
            request_id,
            // Launching a node, tearing one down and reading the usage records (SY.admin waits up to
            // 20 s for SY.storage) take the longest; all stay under the edge's 30 s. An exposure op
            // takes about 15 s at most, a link that finds SY.web's set older: three calls of 5 s
            // (docs/io-web-v2-stage-2-1.md §5.1).
            timeout: Duration::from_secs(match action {
                "run_node" | "kill_node" | "get_llm_usage" => 25,
                _ => 20,
            }),
        })
        .await
    {
        Ok(res) if res.status.eq_ignore_ascii_case("ok") => {
            json!({
                "status": "ok",
                "op": op,
                "request_id": res.request_id,
                "result": cloud_view(op, res.payload),
            })
        }
        Ok(res) => relayed_error(
            op,
            res.request_id,
            res.error_code,
            res.error_detail,
            res.payload,
        ),
        Err(e) => cloud_error_code("ADMIN_UNAVAILABLE", &format!("admin call failed: {e}")),
    }
}

/// A relayed action's refusal as Cloud sees it: its code and detail (its payload when it has no
/// detail).
fn relayed_error(
    op: &str,
    request_id: Option<String>,
    error_code: Option<String>,
    error_detail: Option<Value>,
    payload: Value,
) -> Value {
    json!({
        "status": "error",
        "op": op,
        "request_id": request_id,
        "error_code": error_code,
        "error_detail": error_detail.unwrap_or(payload),
    })
}

/// What Fluxbee Cloud sees of a node: its state, not how the hive runs it (operator, 2026-10-15:
/// inventory and state, nothing operational). The hive's answer carries more (the process, the
/// host paths); `list_nodes` and `get_node_status` give Cloud this view. Every other op answers as
/// the hive does.
fn cloud_view(op: &str, payload: Value) -> Value {
    fn node_view(node: &Value) -> Value {
        let field = |key: &str| node.get(key).cloned().unwrap_or(Value::Null);
        // IO, AI, WF...: the first segment of the name when the hive does not say.
        let kind = node.get("kind").cloned().unwrap_or_else(|| {
            node.get("node_name")
                .and_then(Value::as_str)
                .and_then(|name| name.split('.').next())
                .map(|kind| json!(kind))
                .unwrap_or(Value::Null)
        });
        let mut view = json!({
            "node_name": field("node_name"),
            "hive": node.get("hive").or_else(|| node.get("hive_id")).cloned().unwrap_or(Value::Null),
            "kind": kind,
            "lifecycle_state": field("lifecycle_state"),
            "health_state": field("health_state"),
            "runtime": {
                "name": node.pointer("/runtime/name").cloned().unwrap_or(Value::Null),
                "version": node
                    .pointer("/runtime/version")
                    .or_else(|| node.pointer("/runtime/resolved_version"))
                    .cloned()
                    .unwrap_or(Value::Null),
            },
            "identity": field("identity"),
            "config_version": node.pointer("/config/config_version").cloned().unwrap_or(Value::Null),
        });
        for optional in [
            "launched_by",
            "relaunch_on_boot",
            "observed_at",
            "health_source",
            "last_error",
        ] {
            if let Some(value) = node.get(optional) {
                view[optional] = value.clone();
            }
        }
        view
    }
    match op {
        "list_nodes" => {
            let nodes: Vec<Value> = payload
                .get("nodes")
                .and_then(Value::as_array)
                .map(|nodes| nodes.iter().map(node_view).collect())
                .unwrap_or_default();
            let mut view = json!({
                "status": payload.get("status").cloned().unwrap_or_else(|| json!("ok")),
                "tenant_id": payload.get("tenant_id").cloned().unwrap_or(Value::Null),
                "count": nodes.len(),
                "nodes": nodes,
                "unreachable_hives": payload.get("unreachable_hives").cloned().unwrap_or_else(|| json!([])),
            });
            // One page of them (FINDINGS A-198): where the next starts, and how many there are.
            for key in ["next_cursor", "total"] {
                if let Some(value) = payload.get(key).filter(|value| !value.is_null()) {
                    view[key] = value.clone();
                }
            }
            view
        }
        "get_node_status" => match payload.get("node_status") {
            Some(status) => json!({
                "status": payload.get("status").cloned().unwrap_or_else(|| json!("ok")),
                "node_status": node_view(status),
            }),
            None => payload,
        },
        // What happened to the node, not how: no unit, signal, host path or timer report.
        "start_node" | "stop_node" | "delete_node" => {
            let mut view = serde_json::Map::new();
            for key in [
                "status",
                "state",
                "node_name",
                "hive",
                "relaunch_on_boot",
                "unit_was_active",
                "instance_purged",
            ] {
                if let Some(value) = payload.get(key) {
                    view.insert(key.to_string(), value.clone());
                }
            }
            if op == "delete_node" && !view.contains_key("state") {
                view.insert("state".to_string(), json!("deleted"));
            }
            Value::Object(view)
        }
        // The installation's hives (docs/io-cloud-api.md §5.10): which, what each is and whether it
        // runs now, never how a hive is reached (its address, SSH user, Syncthing device, join).
        "list_hives" => {
            let hives: Vec<Value> = payload
                .get("hives")
                .and_then(Value::as_array)
                .map(|hives| {
                    hives
                        .iter()
                        .filter(|hive| hive.get("hive_id").is_some_and(Value::is_string))
                        .map(|hive| {
                            let field = |key: &str| hive.get(key).cloned().unwrap_or(Value::Null);
                            json!({
                                "hive_id": field("hive_id"),
                                "role": field("role"),
                                "alive": field("alive"),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "status": payload.get("status").cloned().unwrap_or_else(|| json!("ok")),
                "count": hives.len(),
                "hives": hives,
            })
        }
        _ => payload,
    }
}

/// Dispatch an SY.cloud-LOCAL Cloud op (one of `CLOUD_LOCAL_OPS`) — SY.cloud does the work itself;
/// these NEVER relay to SY.admin. `op` was already confirmed local by `is_cloud_local_op` upstream.
async fn handle_local_cloud_op(
    sender: &NodeSender,
    state: &Arc<RuntimeState>,
    msg: &Message,
    op: &str,
) -> Value {
    match op {
        "register_human" => handle_register_human(sender, state, msg).await,
        // FAST identity reads straight from the local identity SHM — NO mesh round-trip.
        "get_ilk" | "list_ilks" => handle_shm_read(state, msg, op),
        // Discovery: return the shared catalog (relay + local, with help) so Cloud knows its surface.
        "list_cloud_actions" => json!({
            "status": "ok",
            "op": "list_cloud_actions",
            "result": { "actions": cloud_action_catalog() },
        }),
        // Unreachable while CLOUD_LOCAL_OPS and this match stay in lock-step; fail-closed if a new
        // local op is declared without a handler here.
        other => cloud_error_code(
            "INVALID_REQUEST",
            &format!("no handler for local op '{other}'"),
        ),
    }
}

/// The SHM subset of one ilk returned by the fast reads (get_ilk / list_ilks). The full
/// `identification` PII, the channels and the identifiers live behind the `get_ilk_details` relay,
/// not in this SHM view. `pending_signup` is whether it is a pending signup (`is_pending_signup`).
/// `virtual` is the identity SHM's flag (FINDINGS A-396): `true` for an ED, a virtual person, and
/// `false` for anyone else. It is always there, as `pending_signup` is, so Cloud tells an ED from
/// a person by it, and both from an older SY.cloud's answer, which has no `virtual`.
fn ilk_shm_subset(i: &IdentityIlkOption, pending_signup: bool) -> Value {
    json!({
        "ilk_id": i.ilk_id,
        "ilk_type": i.ilk_type,
        "registration_status": i.registration_status,
        "tenant_id": i.tenant_id,
        "display_name": i.display_name,
        "pending_signup": pending_signup,
        "virtual": i.is_virtual,
    })
}

/// A person nobody registered yet, `temporary` or one the frontdesk is registering
/// (`not_registered_yet` in SY.identity; docs/registration-by-capability-v1.md §5.1): what a
/// pending signup is, with the email it was born with.
fn is_temporary_person(ilk: &IdentityIlkOption) -> bool {
    ilk.ilk_type == "human"
        && matches!(
            ilk.registration_status.as_str(),
            "temporary" | "registering"
        )
}

/// Whether `ilk` is a pending signup, as SY.identity defines one (`is_pending_signup` there): a
/// temporary person holding an `email` identifier in the installation's scope, the one a Fluxbee
/// Cloud signup is born with (`register_human`'s provision). Nobody finished registering them;
/// the next `register_human` of that email takes one over (docs/ilk-tenant-model-v1.md D11). A
/// contact who wrote in from an email holds it in their tenant's scope, and is none.
fn is_pending_signup(directory: &IdentityDirectory, ilk: &IdentityIlkOption) -> bool {
    is_temporary_person(ilk)
        && directory.identifiers_of(&ilk.ilk_id).iter().any(|held| {
            held.id_type.eq_ignore_ascii_case(EMAIL_TYPE)
                && held
                    .scope
                    .eq_ignore_ascii_case(fluxbee_sdk::INSTALLATION_SCOPE)
        })
}

/// FAST SY.cloud-LOCAL identity reads served straight from the local identity SHM (SY.cloud
/// co-resides with SY.identity on motherbee), NO mesh round-trip. They
/// return the SHM subset (identity + tenant + status + name + whether it is an ED); the full
/// `identification` PII lives behind the `get_ilk_details` relay.
fn handle_shm_read(state: &Arc<RuntimeState>, msg: &Message, op: &str) -> Value {
    let params = msg
        .payload
        .get("params")
        .cloned()
        .unwrap_or_else(|| json!({}));
    // The envelope's tenant (rule 3); `tenant_in_params` already refused one inside params.
    let envelope_tenant = msg
        .payload
        .get("tenant_id")
        .filter(|value| !value.is_null());
    shm_read_answer(
        &HiveIdentityShm(&state.node.hive_id),
        &params,
        envelope_tenant,
        op,
    )
}

/// `handle_shm_read`'s answer to `op`, from what `identity` reads.
fn shm_read_answer(
    identity: &impl IdentityShm,
    params: &Value,
    envelope_tenant: Option<&Value>,
    op: &str,
) -> Value {
    match op {
        "get_ilk" => {
            // Two selectors, exactly one: params.ilk_id (canonical id), or params.email, an ED's
            // own email or a Fluxbee Cloud account's (register_human provisions it), each an
            // `email` identifier in the installation's scope: `get_ilk_by_email`.
            let ilk_id = optional_trimmed(params, "ilk_id");
            let email = optional_trimmed(params, "email");
            match (ilk_id, email) {
                // By id: any ilk, whatever tenant it is charged to. A tenant is a cost center,
                // not a boundary (docs/ilk-tenant-model-v1.md); the subset says which one. The
                // directory is one read: the ILK, and its identifiers for `pending_signup`. The
                // id of an ILK merged into another answers the ILK that stays, under its own id
                // (docs/ich-and-identifiers-v1.md §8, as SY.identity's `ILK_GET` does).
                (Some(ilk_id), None) => match identity.directory() {
                    Ok(directory) => {
                        let ilk = directory
                            .ilk(&ilk_id)
                            .map(|ilk| ilk_shm_subset(ilk, is_pending_signup(&directory, ilk)));
                        json!({
                            "status": "ok",
                            "op": "get_ilk",
                            "result": { "exists": ilk.is_some(), "ilk": ilk },
                        })
                    }
                    Err(err) => identity_shm_unavailable(err),
                },
                (None, Some(email)) => get_ilk_by_email(identity, &email, envelope_tenant),
                _ => cloud_error(
                    "get_ilk requires exactly one of params.ilk_id (ilk:<uuid>) or params.email (by email the envelope tenant_id is optional)",
                ),
            }
        }
        "list_ilks" => {
            let tenant_id = match claimed_tenant(envelope_tenant.and_then(Value::as_str), op) {
                Ok(v) => v,
                Err(e) => return e,
            };
            // A contact merged into a person (a registration's merge, `update_person`'s) is no
            // longer one of the tenant's people, and the region holds no record of it: the merge
            // removes it in the same write (docs/ich-and-identifiers-v1.md §11.2).
            match identity.directory() {
                Ok(directory) => {
                    let ilks: Vec<Value> = directory
                        .ilks
                        .iter()
                        .filter(|ilk| ilk.tenant_id == tenant_id)
                        .map(|ilk| ilk_shm_subset(ilk, is_pending_signup(&directory, ilk)))
                        .collect();
                    json!({
                        "status": "ok",
                        "op": "list_ilks",
                        "result": { "tenant_id": tenant_id, "count": ilks.len(), "ilks": ilks },
                    })
                }
                Err(err) => identity_shm_unavailable(err),
            }
        }
        other => cloud_error_code("INVALID_REQUEST", &format!("no SHM handler for '{other}'")),
    }
}

/// `get_ilk` by `params.email`: `{exists, ilk}`, one identity at most (FINDINGS A-399): the one
/// holder of the email in the installation's scope (`email_holder`, one probe), or none
/// (`exists: false`). What the holder is, the subset says:
/// - An ED (`virtual: true`), whose own email it is (FINDINGS A-394), whatever tenant the ED is
///   charged to, as by id: Cloud asks before it sends a proof code, which an ED's mailbox would
///   hand to its conscious. An email is never both an ED's and a Fluxbee Cloud account's: one key
///   names one ILK, and SY.identity refuses each to the other (`check_identifier_free` at the ED's
///   birth, `check_email_not_an_eds` at a signup).
/// - The Fluxbee Cloud account's person (`virtual: false`), whatever tenant it is charged to:
///   `pending_signup: true` while it is temporary (found by the very email a signup is born with,
///   a temporary person is a pending signup: `is_pending_signup`).
///
/// A tenant at the envelope root is optional, checked as every op's (`claimed_tenant`), and changes
/// nothing in the answer. The probe trims the email and ignores its letters' case, as SY.identity
/// does. A read of the SHM that fails answers `IDENTITY_SHM_UNAVAILABLE`, never `exists: false`.
fn get_ilk_by_email(
    identity: &impl IdentityShm,
    email: &str,
    envelope_tenant: Option<&Value>,
) -> Value {
    if !email.contains('@') || email.len() < 3 {
        return cloud_error("params.email must be a valid email address");
    }
    // Checked before any read, by its PRESENCE: a present-but-malformed tenant_id (a number, an
    // empty string, an object) fails loud, never read as absent.
    if let Some(raw) = envelope_tenant {
        if let Err(refused) = claimed_tenant(raw.as_str(), "get_ilk by email") {
            return refused;
        }
    }
    let ilk = match email_holder(identity, email) {
        Ok(holder) => holder.map(|ilk| ilk_shm_subset(&ilk, is_temporary_person(&ilk))),
        Err(err) => return identity_shm_unavailable(err),
    };
    json!({
        "status": "ok",
        "op": "get_ilk",
        "result": { "exists": ilk.is_some(), "ilk": ilk },
    })
}

/// An account that already exists answers here, with no frontdesk handoff and nothing created: a
/// complete person holds the email (charging them to another tenant is `set_ilk_tenant`). Their
/// tenant is never the root one: nobody registers there, and nobody is charged there later
/// (SY.identity's ILK_REGISTER and ILK_SET_TENANT both refuse it). A temporary goes on to the
/// frontdesk: SY.identity has already charged it to the requesting tenant.
fn existing_account_reply(outcome: &ProvisionOutcome) -> Option<Value> {
    if outcome.created || outcome.registration_status != "complete" {
        return None;
    }
    Some(json!({
        "status": "ok",
        "op": "register_human",
        "ilk_id": outcome.ilk_id,
        "registration_status": "complete",
        "tenant_id": outcome.tenant_id,
        "existing": true,
        "success": true,
        "merged": false,
    }))
}

/// A provision SY.identity refused keeps its code: a deleted person or tenant, a Digital
/// Executive's email (`ADDRESS_TAKEN`: FINDINGS A-378), or an email that is not one address or a
/// phone that is no phone (`INVALID_REQUEST`: SY.identity's rule for a signup's email is stricter
/// than this node's gate, and its reason says what an email takes; FINDINGS A-495). A phone
/// another person holds refuses nothing (FINDINGS A-523). Anything else is the
/// identity service being unreachable.
fn provision_error_reply(err: &IdentityError) -> Value {
    const PASSED_THROUGH: &[&str] = &[
        "ILK_DELETED",
        "TENANT_DELETED",
        "ADDRESS_TAKEN",
        "INVALID_REQUEST",
    ];
    // `provision rejected: CODE`, or `provision rejected: CODE: why`: identity's reason goes
    // along (A-495).
    let refused = match err {
        IdentityError::Other(message) => message
            .strip_prefix("provision rejected: ")
            .map(|rest| match rest.split_once(": ") {
                Some((code, why)) => (code.trim(), Some(why.trim())),
                None => (rest.trim(), None),
            })
            .filter(|(code, _)| PASSED_THROUGH.contains(code)),
        _ => None,
    };
    if let Some((code, why)) = refused {
        let detail = match why {
            Some(why) => format!("SY.identity refused the account: {code}: {why}"),
            None => format!("SY.identity refused the account: {code}"),
        };
        return cloud_error_code(code, &detail);
    }
    cloud_error_code(
        "IDENTITY_UNAVAILABLE",
        &format!("could not provision the human ilk: {err}"),
    )
}

/// The two fields SY.cloud must read off the Cloud request to relay a human registration: the
/// verbatim `frontdesk_handoff` payload it forwards, plus the tenant + email it provisions on.
#[derive(Debug)]
struct RegisterHumanRequest {
    handoff: Value,
    tenant_id: String,
    email: String,
    request_id: Option<String>,
    /// The subject's phone, a phone by `phone_key`: identity checks it at the provision (A-495).
    phone: Option<String>,
}

/// Validate a `register_human` Cloud request and extract what SY.cloud needs. SY.cloud owns NO
/// format decision: it only checks the payload will reach the deterministic frontdesk path (it
/// parses as the frontdesk's handoff) and carries the tenant + email required to provision. On
/// failure it returns the JSON error to relay straight back to Cloud (the flow dies there).
fn parse_register_human_request(payload: &Value) -> Result<RegisterHumanRequest, Value> {
    let Some(mut handoff) = payload.get("params").filter(|v| v.is_object()).cloned() else {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            "register_human requires an object 'params' (the frontdesk_handoff payload)",
        ));
    };
    // The gate MUST match EVERYTHING the deterministic frontdesk path requires. FrontdeskHandoffPayload
    // has no serde defaults for type / schema_version / operation, so a payload missing any of them
    // would pass a laxer gate, mint a temporary ilk, then FAIL to deserialize at the frontdesk and
    // fall silently to the conversational path (stranding the ilk). Reject up front instead.
    if handoff.get("type").and_then(Value::as_str) != Some(FRONTDESK_HANDOFF_PAYLOAD_TYPE) {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            "params.type must be \"frontdesk_handoff\"",
        ));
    }
    if handoff.get("schema_version").and_then(Value::as_u64)
        != Some(u64::from(FRONTDESK_SCHEMA_VERSION_V1))
    {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            "params.schema_version must be 1",
        ));
    }
    if handoff.get("operation").and_then(Value::as_str) != Some(FRONTDESK_OPERATION_REGISTER) {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            "params.operation must be \"complete_registration\"",
        ));
    }
    // tenant_id lives in the ROOT of the envelope, like the relay ops (io-cloud-api.md §4) — NOT in
    // params — and is validated (canonical tnt:<uuid>) BEFORE any provisioning so a bad tenant never
    // mints an orphan ilk. SY.cloud injects it into the handoff below so the frontdesk gets it.
    let tenant_id = require_tenant_id(
        payload.get("tenant_id").and_then(Value::as_str),
        "register_human",
    )?;
    // Nobody registers into the root tenant (operator decision 2026-10-02; SY.identity and the
    // frontdesk refuse it too). Refused here, before provisioning, so it never leaves a person's
    // temporary ilk, keyed by their email, in the root tenant.
    if tenant_id == fluxbee_sdk::DEFAULT_ROOT_TENANT_ID {
        return Err(cloud_error_code(
            "TENANT_ROOT_NOT_REGISTRABLE",
            "register_human cannot register a person into the root tenant",
        ));
    }
    // The email is the person's account key, in the whole hive: the handler provisions it as their
    // `email` identifier in the installation's scope, so one email is one account. An address is
    // required here; whether it is one address is SY.identity's rule, the stricter one, and its
    // refusal reaches Cloud as INVALID_REQUEST with the reason (`provision_error_reply`).
    let Some(email) = handoff
        .get("subject")
        .and_then(|s| s.get("email"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| v.contains('@') && v.len() >= 3)
        .map(ToString::to_string)
    else {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            "params.subject.email is required and must be an email address",
        ));
    };
    if let Err(detail) = check_handoff_subject(&handoff["subject"]) {
        return Err(cloud_error_code("INVALID_REQUEST", &detail));
    }
    let request_id = payload
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string);
    let phone = handoff["subject"]
        .get("phone")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string);
    // Inject the root tenant_id into the handoff so the frontdesk (which reads handoff.tenant_id) gets
    // it: the Cloud envelope carries tenant_id at the root; the frontdesk_handoff contract carries it
    // inside. This is the same "root tenant → injected downstream" pattern the relay ops use.
    if let Some(obj) = handoff.as_object_mut() {
        obj.insert("tenant_id".to_string(), Value::String(tenant_id.clone()));
    }
    // What goes on must parse as the frontdesk's handoff, read here with that contract's own type
    // once the tenant_id is in (FINDINGS A-293). The checks above name each field the contract
    // reads today; this parse holds the gate to the type itself, should it change. A message that
    // does not parse takes the frontdesk's conversational path, not its registration: an LLM turn
    // on the JSON or, while the frontdesk has no model, `node_not_configured`, retryable, which
    // would read to Cloud as FRONTDESK_UNAVAILABLE on every attempt.
    if let Err(err) = serde_json::from_value::<FrontdeskHandoffPayload>(handoff.clone()) {
        return Err(cloud_error_code(
            "INVALID_REQUEST",
            &format!("params is not a frontdesk_handoff the frontdesk can read: {err}"),
        ));
    }
    Ok(RegisterHumanRequest {
        handoff,
        tenant_id,
        email,
        request_id,
        phone,
    })
}

/// The handoff subject's fields besides the email, each checked by name, so that a refusal says
/// which one is wrong (FINDINGS A-293). `display_name` is required, a string with the person's
/// name: without it the frontdesk answers `missing_required_fields` (unless an earlier attempt
/// left it a name), and the person stays a pending signup. `phone` and `company_name` are
/// strings, `attributes` an object, each optional (null is none): the types the frontdesk's
/// handoff takes.
fn check_handoff_subject(subject: &Value) -> Result<(), String> {
    if subject
        .get("display_name")
        .and_then(Value::as_str)
        .is_none_or(|name| name.trim().is_empty())
    {
        return Err(
            "params.subject.display_name is required and must be a string with the person's name"
                .to_string(),
        );
    }
    for field in ["phone", "company_name"] {
        if !matches!(
            subject.get(field),
            None | Some(Value::Null | Value::String(_))
        ) {
            return Err(format!("params.subject.{field} must be a string"));
        }
    }
    // A phone becomes one of the person's identifiers, by `phone_key`: one that is no phone is
    // refused here, before anything is created, not at the frontdesk, whose codes carry no reason
    // (A-495).
    if let Some(phone) = subject
        .get("phone")
        .and_then(Value::as_str)
        .filter(|phone| !phone.trim().is_empty())
    {
        if fluxbee_sdk::phone_key(phone).is_none() {
            return Err(format!(
                "params.subject.phone is no phone: {}",
                fluxbee_sdk::PHONE_RULE
            ));
        }
    }
    if !matches!(
        subject.get("attributes"),
        None | Some(Value::Null | Value::Object(_))
    ) {
        return Err("params.subject.attributes must be an object".to_string());
    }
    Ok(())
}

/// Matcher for the frontdesk's reply: a `user`-kind FrontdeskResultPayload is success; the router's
/// UNREACHABLE / TTL_EXCEEDED (a genuinely-unreachable frontdesk) is a terminal transport error,
/// surfaced as `Err`.
fn frontdesk_reply_matcher() -> PendingMatcher {
    PendingMatcher::new(
        vec![RouteMatch::any_msg_type(USER_KIND)],
        vec![
            RouteMatch::exact(SYSTEM_KIND, MSG_UNREACHABLE),
            RouteMatch::exact(SYSTEM_KIND, MSG_TTL_EXCEEDED),
        ],
        Vec::new(),
    )
}

/// Op `register_human` — the automatic Fluxbee Cloud -> frontdesk human-registration relay. UNLIKE
/// the admin-relay ops (create_tenant / put_token / provision_node), this NEVER touches SY.admin:
///   1. SY.cloud mints a TEMPORARY human ilk (ILK_PROVISION, which SY.identity takes from it by
///      name), then
///   2. hands the Cloud `frontdesk_handoff` payload (VERBATIM) to the frontdesk via UNICAST to the
///      CONFIGURED registrar (`DEFAULT_FRONTDESK_TARGET` = `government.identity_frontdesk`). Unicast —
///      not the router's temporary-only Resolve force — because an explicit handoff must reach the
///      frontdesk for ANY ilk status: a repeat/idempotent registration of an already-`complete` human
///      still lands, and `ILK_REGISTER` no-ops to success. SY.cloud has no target discretion (it uses
///      the one configured frontdesk); the force rule stays the safety net for IMPLICIT first-contact
///      senders (the channel IOs). The `response_envelope` makes the frontdesk emit its STRUCTURED
///      `{success, human_message, error_code}` verdict instead of plain text; a synthetic thread_id
///      satisfies the frontdesk's user-message pre-gate (there is no conversation).
///
/// SY.cloud CONSTRUCTS no handoff — the JSON is a Cloud<->frontdesk contract; it reads only the tenant
/// and email it provisions on, and stamps the verdict it relays with the ilk_id it minted.
async fn handle_register_human(
    sender: &NodeSender,
    state: &Arc<RuntimeState>,
    msg: &Message,
) -> Value {
    // Validate the request (fail -> JSON error straight back to Cloud, flow dies) and extract the
    // fields SY.cloud needs. Cloud owns the format.
    let RegisterHumanRequest {
        handoff,
        tenant_id,
        email,
        request_id,
        phone,
    } = match parse_register_human_request(&msg.payload) {
        Ok(req) => req,
        Err(error) => return error,
    };

    // (1) Provision the person's account, a signup: their email, an `email` identifier in the
    // installation's scope, so one email is one account, and the person charged to the requesting
    // tenant (docs/ilk-tenant-model-v1.md §2.1, docs/ich-and-identifiers-v1.md §3.2). SY.identity
    // takes a provision in that scope from this node alone, and answers the ILK that holds the
    // email there; else the contact of the requesting tenant who wrote from it, who becomes the
    // signup under the ILK their cases already name (§8.1, §11.2); else a new temporary person
    // born with it. The registration then completes that ILK, the one this answers.
    let cfg = IdentityProvisionConfig {
        target: state.node.identity_target.clone(),
        timeout: Duration::from_secs(10),
    };
    let input = ProvisionInput {
        id_type: EMAIL_TYPE.to_string(),
        identifier: email,
        scope: fluxbee_sdk::INSTALLATION_SCOPE.to_string(),
        tenant_id,
        ilk_type: "human".to_string(),
        phone,
    };
    let outcome = match provision_ilk(&state.dispatcher, &cfg, &input).await {
        Ok(outcome) => outcome,
        Err(err) => return provision_error_reply(&err),
    };
    if let Some(reply) = existing_account_reply(&outcome) {
        return reply;
    }
    let temp_ilk = outcome.ilk_id;

    // (2) Unicast the handoff to the configured frontdesk, asking for its structured verdict.
    let thread_id = format!(
        "thread:cloud:{}",
        request_id.as_deref().unwrap_or(temp_ilk.as_str())
    );
    let context = match set_response_envelope(
        Some(json!({ "io": { "conversation": { "thread_id": thread_id } } })),
        frontdesk_response_contract(),
    ) {
        Ok(ctx) => ctx,
        Err(err) => {
            return cloud_error_code(
                "INTERNAL",
                &format!("could not build response envelope: {err}"),
            )
        }
    };
    let mut message = build_user_message(
        sender.uuid(),
        Some(DEFAULT_FRONTDESK_TARGET.to_string()),
        DEFAULT_TTL,
        new_trace_id(),
        Some(temp_ilk.clone()),
        None,
        context,
        handoff,
    );
    message.meta.msg = Some(FRONTDESK_HANDOFF_MSG.to_string());
    let reply = match state
        .dispatcher
        .send_with_matcher(
            message,
            frontdesk_reply_matcher(),
            RpcRequestLabels::new(
                DEFAULT_FRONTDESK_TARGET,
                "FRONTDESK_HANDOFF",
                "FRONTDESK_REPLY",
            ),
            Duration::from_secs(20),
        )
        .await
    {
        Ok(reply) => reply,
        Err(err) => {
            return cloud_error_code(
                "FRONTDESK_UNAVAILABLE",
                &format!("frontdesk handoff failed: {err}"),
            )
        }
    };

    // (3) Parse the frontdesk's structured verdict and relay it to Cloud, stamped with the ilk_id
    // the provision answered (the frontdesk's minimal contract omits it, but SY.cloud knows it). An error
    // the frontdesk sends in its place reaches Cloud by its `retryable` (FINDINGS A-293).
    if reply.payload.get("type").and_then(Value::as_str) == Some("error") {
        let answer = frontdesk_error_reply(&temp_ilk, &reply.payload);
        // The frontdesk's journal has this handoff under its own trace_id, not the Cloud
        // request's: this line joins the two.
        tracing::warn!(
            trace_id = %msg.routing.trace_id,
            handoff_trace_id = %reply.routing.trace_id,
            ilk_id = %temp_ilk,
            frontdesk_code = ?reply.payload.get("code").and_then(|v| v.as_str()),
            retryable = ?reply.payload.get("retryable").and_then(|v| v.as_bool()),
            error_code = ?answer.get("error_code").and_then(|v| v.as_str()),
            "SY.cloud got an error from the frontdesk in place of its verdict"
        );
        return answer;
    }
    let structured =
        match parse_structured_response_payload(&reply.payload, &frontdesk_response_contract()) {
            Ok(map) => map,
            Err(err) => {
                return cloud_error_code(
                    "INVALID_FRONTDESK_RESPONSE",
                    &format!("could not parse frontdesk reply: {err}"),
                )
            }
        };
    register_human_reply(&temp_ilk, &structured)
}

/// Cloud's answer when the frontdesk sends an error in place of its verdict (FINDINGS A-293), in
/// the shape of every AI runtime error: `type`, `code`, `message`, `retryable`. The frontdesk's
/// `retryable` picks the code, never its text:
/// - `retryable: true`: nothing was done that sending the request again would repeat, and the
///   cause may pass (the frontdesk was busy). That is `FRONTDESK_UNAVAILABLE`, the code of a
///   frontdesk that does not answer within SY.cloud's 20 s, on which Cloud sends the request
///   again: one code for one action.
/// - anything else, `retryable` false or missing: `FRONTDESK_REJECTED`. The frontdesk failed on
///   this registration and does not say the same request would pass; a handler that failed may
///   have acted before it stopped.
///
/// Either way the answer names the person's ilk_id, and its detail the frontdesk's code.
fn frontdesk_error_reply(temp_ilk: &str, error: &Value) -> Value {
    let retryable = error.get("retryable").and_then(Value::as_bool) == Some(true);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .unwrap_or("the frontdesk answered with an error");
    let detail = match error
        .get("code")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|code| !code.is_empty())
    {
        Some(code) => format!("{code}: {message}"),
        None => message.to_string(),
    };
    json!({
        "status": "error",
        "op": "register_human",
        "ilk_id": temp_ilk,
        "error_code": if retryable { "FRONTDESK_UNAVAILABLE" } else { "FRONTDESK_REJECTED" },
        "error_detail": detail,
    })
}

/// Cloud's answer from the frontdesk's structured verdict. `ilk_id` is the ILK that was completed,
/// where the person ended up: the one the provision answered, or, after a merge by email, the ILK
/// that already had the email (the one the provision answered is then only an alias of it, with no
/// end), reported with `merged` and `merged_from_ilk_id`.
fn register_human_reply(temp_ilk: &str, structured: &serde_json::Map<String, Value>) -> Value {
    let success = structured
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let human_message = structured
        .get("human_message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let error_code = structured
        .get("error_code")
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let merged = success
        && structured
            .get("merged")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let ilk_id = structured
        .get("ilk_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| success && !id.is_empty())
        .unwrap_or(temp_ilk);
    let mut reply = json!({
        "status": if success { "ok" } else { "error" },
        "op": "register_human",
        "ilk_id": ilk_id,
        "registration_status": if success { "complete" } else { "temporary" },
        "success": success,
        "merged": merged,
        "human_message": human_message,
        "error_code": error_code,
    });
    if merged {
        reply["merged_from_ilk_id"] = json!(temp_ilk);
    }
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::identity::PersonIdentifier;
    use fluxbee_sdk::managed_control_plane::ManagedNodeLifecycleState;
    use std::path::PathBuf;
    use sy_common::cloud_config::MISSING_EDGE_NODE;

    /// The exposure ops (docs/io-web-v2-stage-2-1.md §5.3), each relayed to the action of its own
    /// name, with no tenant.
    const EXPOSURE_OPS: [&str; 6] = [
        "publish_exposure",
        "enable_exposure",
        "disable_exposure",
        "unpublish_exposure",
        "issue_exposure_link",
        "list_exposures",
    ];
    /// An exposure id as SY.admin mints it, `exp:<uuid v4>`.
    const EXPOSURE_ID: &str = "exp:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";

    /// The fields each exposure op takes, with values SY.cloud relays as they are.
    fn exposure_op_fields(op: &str) -> Value {
        match op {
            "publish_exposure" => json!({
                "label": "shop",
                "upstream": {"kind": "hive", "hive": "worker1", "port": 8080},
            }),
            "enable_exposure" => json!({"exposure_id": EXPOSURE_ID, "duration_s": 600}),
            "list_exposures" => json!({}),
            _ => json!({"exposure_id": EXPOSURE_ID}),
        }
    }

    #[test]
    fn translate_cloud_op_actions_match_the_shared_sdk_vocabulary() {
        // FIX-12: SY.cloud's op→action translation must agree with the single source in
        // fluxbee_sdk::cloud (which SY.admin's relay gate also derives from). Every exposed op maps
        // to its shared action, and every produced action is in the enforced allowlist.
        use fluxbee_sdk::cloud::{
            admin_action_for_cloud_op, cloud_exposed_actions, CLOUD_OP_ACTIONS,
        };
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        // Superset of every exposed op's required params, so one loop body drives them all
        // (update_tenant and get_usage take only their own fields).
        let params = json!({
            "name": "acme",
            "key": "k", "value": {"t": "1"}, "resource_type": "bearer_token",
            "node_name": "IO.wapp@motherbee",
            "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
            "nodes": [],
            "label": "shop", "upstream": {"kind": "archi"},
            "exposure_id": EXPOSURE_ID, "duration_s": 600,
        });
        for (op, expected_action) in CLOUD_OP_ACTIONS {
            let op_params = match *op {
                "update_tenant" => json!({"name": "acme"}),
                "get_usage" => json!({"since": "2026-10-01T00:00:00Z"}),
                "get_usage_limit" => json!({}),
                "set_usage_limit" => json!({"limit_tokens": 0, "operation_id": "initial"}),
                "reset_usage" => json!({"tokens": 250, "operation_id": "paid-1"}),
                "remove_usage_limit" => json!({"operation_id": "remove-1"}),
                "set_ed_settings" => json!({
                    "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
                    "settings": {"timezone": "Europe/Madrid"},
                }),
                // The legal entity's ops and update_person take only their own params
                // (docs/io-cloud-api.md §5.11).
                "set_legal_entity" => json!({"name": "Papeles del Sur S.A."}),
                "set_position" => json!({"position": {"id": "ceo", "name": "CEO"}}),
                "remove_position" => json!({"id": "ceo"}),
                "get_legal_entity" => json!({}),
                "update_person" => json!({
                    "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
                    "phones": ["+54 11 5555 0100"],
                }),
                // SY.deploy's orders take only their own params (docs/io-cloud-api.md §5.9).
                deploy_op if cloud_deploy_op_params(deploy_op).is_some() => json!({}),
                _ => params.clone(),
            };
            // An exposure is the installation's: its ops refuse a tenant (docs/io-cloud-api.md §5.8);
            // so do the hives (§5.10).
            let claimed = (!EXPOSURE_OPS.contains(op) && *op != "list_hives").then_some(tenant);
            let (action, _) = translate_cloud_op(op, claimed, &op_params)
                .unwrap_or_else(|e| panic!("op {op} should translate: {e:?}"));
            assert_eq!(&action, expected_action, "op {op} action drift");
            assert_eq!(admin_action_for_cloud_op(op), Some(action));
            assert!(
                cloud_exposed_actions().contains(&action),
                "action {action} not exposed"
            );
        }
        // An op outside the vocabulary is rejected, not silently relayed.
        assert!(translate_cloud_op("kill_node", Some(tenant), &params).is_err());
        // Purge is operator-only: never translatable from Cloud.
        assert!(translate_cloud_op("purge_ilk", Some(tenant), &params).is_err());
        assert!(translate_cloud_op("purge_tenant", Some(tenant), &params).is_err());
    }

    #[test]
    fn translate_lifecycle_ops_are_scoped_to_the_claimed_tenant() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let params = json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
                            "tenant_id": "tnt:99999999-9999-4999-8999-999999999999"});
        // Deleting an account is not tenant-scoped, and Cloud deletes people only.
        for op in ["delete_ilk", "restore_ilk"] {
            let (action, payload) = translate_cloud_op(op, None, &params).unwrap();
            assert_eq!(action, op);
            assert_eq!(
                payload,
                json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222", "ilk_type": "human"})
            );
        }
        let (action, payload) = translate_cloud_op("delete_tenant", Some(tenant), &params).unwrap();
        assert_eq!(action, "delete_tenant");
        assert_eq!(payload, json!({"tenant_id": tenant}));
        assert!(translate_cloud_op("delete_tenant", None, &params).is_err());
    }

    #[test]
    fn register_human_reports_the_ilk_the_person_ended_up_on() {
        let verdict = |v: Value| v.as_object().cloned().expect("object");
        let temp = "ilk:11111111-1111-4111-8111-111111111111";
        let existing = "ilk:22222222-2222-4222-8222-222222222222";

        let merged = register_human_reply(
            temp,
            &verdict(
                json!({"success": true, "human_message": "ok", "ilk_id": existing, "merged": true}),
            ),
        );
        assert_eq!(merged["ilk_id"], existing);
        assert_eq!(merged["merged"], true);
        assert_eq!(merged["merged_from_ilk_id"], temp);

        let registered = register_human_reply(
            temp,
            &verdict(
                json!({"success": true, "human_message": "ok", "ilk_id": temp, "merged": false}),
            ),
        );
        assert_eq!(registered["ilk_id"], temp);
        assert_eq!(registered["merged"], false);
        assert!(registered.get("merged_from_ilk_id").is_none());

        // A failure keeps the temporary: it is still the person's ILK.
        let failed = register_human_reply(
            temp,
            &verdict(
                json!({"success": false, "human_message": "no", "error_code": "register_failed"}),
            ),
        );
        assert_eq!(failed["ilk_id"], temp);
        assert_eq!(failed["registration_status"], "temporary");
        assert_eq!(failed["merged"], false);
    }

    #[test]
    fn register_human_refuses_the_root_tenant_before_provisioning() {
        let err = parse_register_human_request(&json!({
            "op": "register_human", "tenant_id": fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
            "params": {
                "type": "frontdesk_handoff", "schema_version": 1, "operation": "complete_registration",
                "subject": {"display_name": "Juan Perez", "email": "juan@acme.com"}
            }
        }))
        .expect_err("the root tenant takes no people");
        assert_eq!(err["status"], "error");
        assert_eq!(err["error_code"], "TENANT_ROOT_NOT_REGISTRABLE");
    }

    #[test]
    fn register_human_gate_takes_the_tenant_from_the_envelope_root_and_injects_it() {
        let tnt = "tnt:11111111-1111-4111-8111-111111111111";
        // The frontdesk_handoff params (tenant_id is NOT here — it lives at the envelope ROOT).
        let params = |over: Value| {
            let mut p = serde_json::Map::new();
            p.insert("type".into(), json!("frontdesk_handoff"));
            p.insert("schema_version".into(), json!(1));
            p.insert("operation".into(), json!("complete_registration"));
            p.insert(
                "subject".into(),
                json!({"display_name": "Juan Perez", "email": "juan@acme.com"}),
            );
            if let Value::Object(o) = over {
                for (k, v) in o {
                    p.insert(k, v);
                }
            }
            Value::Object(p)
        };
        let env = |tenant: Value, over: Value| json!({"op": "register_human", "tenant_id": tenant, "params": params(over)});

        // Non-object params.
        assert!(
            parse_register_human_request(&json!({"op": "register_human", "tenant_id": tnt}))
                .is_err()
        );
        // Wrong type / schema_version / operation → rejected up front (frontdesk has no serde defaults).
        assert!(parse_register_human_request(&env(json!(tnt), json!({"type": "text"}))).is_err());
        assert!(
            parse_register_human_request(&env(json!(tnt), json!({"schema_version": 2}))).is_err()
        );
        assert!(parse_register_human_request(&env(json!(tnt), json!({"operation": "x"}))).is_err());
        // tenant_id at the ROOT: missing or non-canonical is rejected before provisioning.
        assert!(parse_register_human_request(
            &json!({"op": "register_human", "params": params(json!({}))})
        )
        .is_err());
        assert!(parse_register_human_request(&env(json!("tnt:acme"), json!({}))).is_err());
        // subject.email must be a real address.
        assert!(parse_register_human_request(&env(
            json!(tnt),
            json!({"subject": {"email": "demo"}})
        ))
        .is_err());

        // Well-formed: tenant from the root, extracted + INJECTED into the forwarded handoff.
        let ok = parse_register_human_request(&json!({
            "op": "register_human", "request_id": "req-1", "tenant_id": tnt,
            "params": {
                "type": "frontdesk_handoff", "schema_version": 1, "operation": "complete_registration",
                "subject": {"display_name": "Juan Perez", "email": "  juan@acme.com  "}
            }
        }))
        .expect("well-formed register_human parses");
        assert_eq!(ok.tenant_id, tnt);
        assert_eq!(ok.email, "juan@acme.com"); // trimmed
        assert_eq!(ok.request_id.as_deref(), Some("req-1"));
        // The root tenant_id is injected into the handoff SY.cloud forwards to the frontdesk.
        assert_eq!(
            ok.handoff.get("tenant_id").and_then(Value::as_str),
            Some(tnt)
        );
        assert_eq!(
            ok.handoff.get("operation").and_then(Value::as_str),
            Some("complete_registration")
        );
    }

    /// FINDINGS A-293: a handoff the frontdesk cannot parse, or without the person's name, is
    /// refused before anything is created, and the refusal names the field. A field of another
    /// type went on to the frontdesk's conversational path, whose retryable answers would read to
    /// Cloud as FRONTDESK_UNAVAILABLE for a request no attempt can register; a handoff without a
    /// name was answered `missing_required_fields`, and left a pending signup.
    #[test]
    fn register_human_refuses_a_handoff_the_frontdesk_cannot_read() {
        let request = |subject: Value| {
            json!({
                "op": "register_human", "tenant_id": TEST_TENANT,
                "params": {
                    "type": "frontdesk_handoff", "schema_version": 1,
                    "operation": "complete_registration", "subject": subject
                }
            })
        };
        for (field, subject) in [
            (
                "phone",
                json!({"display_name": "Juan Perez", "email": "juan@acme.com",
                       "phone": 5491100000000_u64}),
            ),
            // A-495: a phone that is no phone, refused here and not at the frontdesk.
            (
                "phone",
                json!({"display_name": "Juan Perez", "email": "juan@acme.com",
                       "phone": "llamame a la tarde"}),
            ),
            (
                "display_name",
                json!({"display_name": ["Juan", "Perez"], "email": "juan@acme.com"}),
            ),
            (
                "company_name",
                json!({"display_name": "Juan Perez", "email": "juan@acme.com",
                       "company_name": {"name": "ACME"}}),
            ),
            (
                "attributes",
                json!({"display_name": "Juan Perez", "email": "juan@acme.com",
                       "attributes": ["vip"]}),
            ),
            ("display_name", json!({"email": "juan@acme.com"})),
            (
                "display_name",
                json!({"display_name": null, "email": "juan@acme.com"}),
            ),
            (
                "display_name",
                json!({"display_name": "  ", "email": "juan@acme.com"}),
            ),
        ] {
            let Err(err) = parse_register_human_request(&request(subject.clone())) else {
                panic!("{subject} would reach the frontdesk");
            };
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{subject}");
            // The check of that field refused it: the detail names it, and no value Cloud sent.
            let detail = err["error_detail"].as_str().unwrap_or_default();
            assert!(
                detail.starts_with(&format!("params.subject.{field} ")),
                "{subject}: {detail}"
            );
            assert!(!detail.contains("5491100000000"), "{detail}");
        }
        // Every field the frontdesk reads, null where it takes none, and one it does not read.
        let ok = parse_register_human_request(&request(json!({
            "display_name": "Juan Perez", "email": "juan@acme.com", "phone": "+54 9 11 0000-0000",
            "company_name": null, "attributes": {"crm_customer_id": "crm-123"}, "nickname": 7
        })))
        .expect("a handoff the frontdesk reads");
        // Its phone goes to the provision, for identity to check (A-495).
        assert_eq!(ok.phone.as_deref(), Some("+54 9 11 0000-0000"));
        // What SY.cloud forwards is a handoff the frontdesk parses, with its own contract.
        assert!(gov_common::frontdesk_contract::parse_frontdesk_handoff(
            Some(FRONTDESK_HANDOFF_MSG),
            &ok.handoff
        )
        .is_some());
    }

    /// FINDINGS A-293: SY.cloud's gate reads the handoff with sy-common's copy of the frontdesk's
    /// contract, and SY.frontdesk.gov parses it with gov-common's. A field made required, or given
    /// another type, in one copy alone would let the gate pass a handoff the frontdesk takes for a
    /// conversation, whose retryable answers read to Cloud as FRONTDESK_UNAVAILABLE on every
    /// attempt. The two copies take the same shapes, to the same handoff.
    #[test]
    fn sy_commons_handoff_contract_is_the_frontdesks() {
        use gov_common::frontdesk_contract as frontdesk;
        use sy_common::frontdesk_contract as sy;
        assert_eq!(
            sy::FRONTDESK_HANDOFF_PAYLOAD_TYPE,
            frontdesk::FRONTDESK_HANDOFF_PAYLOAD_TYPE
        );
        assert_eq!(sy::FRONTDESK_HANDOFF_MSG, frontdesk::FRONTDESK_HANDOFF_MSG);
        assert_eq!(
            sy::FRONTDESK_SCHEMA_VERSION_V1,
            frontdesk::FRONTDESK_SCHEMA_VERSION_V1
        );

        let handoff = json!({
            "type": "frontdesk_handoff", "schema_version": 1, "operation": "complete_registration",
            "subject": {
                "display_name": "Juan Perez", "email": "juan@acme.com",
                "phone": "+54 9 11 0000-0000", "company_name": "ACME",
                "attributes": {"crm_customer_id": "crm-123"}
            },
            "tenant_id": TEST_TENANT, "context": {"source": "SY.cloud"}
        });
        let with = |field: &str, value: Value| {
            let mut shape = handoff.clone();
            shape[field] = value;
            shape
        };
        let with_subject = |field: &str, value: Value| {
            let mut shape = handoff.clone();
            shape["subject"][field] = value;
            shape
        };
        let without = |field: &str| {
            let mut shape = handoff.clone();
            shape.as_object_mut().expect("an object").remove(field);
            shape
        };
        let shapes = [
            handoff.clone(),
            without("subject"),
            without("tenant_id"),
            without("context"),
            without("schema_version"),
            without("operation"),
            without("type"),
            with("subject", json!({})),
            with("subject", Value::Null),
            with("subject", json!("Juan Perez")),
            with("tenant_id", Value::Null),
            with("tenant_id", json!(7)),
            with("context", json!([1, "two", {"three": 3}])),
            with("schema_version", json!(2)),
            with("schema_version", json!("1")),
            with("schema_version", json!(1.0)),
            with("schema_version", json!(-1)),
            with("schema_version", json!(4_294_967_296_u64)),
            with("operation", json!("rename_person")),
            with("operation", json!(1)),
            with("type", json!("text")),
            with("type", json!("FRONTDESK_HANDOFF")),
            with("extra", json!({"ignored": true})),
            with_subject("display_name", json!(true)),
            with_subject("display_name", Value::Null),
            with_subject("email", json!(["juan@acme.com"])),
            with_subject("email", Value::Null),
            with_subject("phone", json!(5_491_100_000_000_u64)),
            with_subject("company_name", json!({"name": "ACME"})),
            with_subject("attributes", json!(["vip"])),
            with_subject("attributes", Value::Null),
            with_subject("nickname", json!(7)),
            json!({"type": "text", "content": "frontdesk_handoff"}),
            json!("frontdesk_handoff"),
            Value::Null,
        ];
        let mut handoffs = 0;
        for shape in &shapes {
            let ours = sy::parse_frontdesk_handoff_payload(shape)
                .map(|parsed| serde_json::to_value(parsed).expect("sy-common's handoff"));
            let theirs = frontdesk::parse_frontdesk_handoff_payload(shape)
                .map(|parsed| serde_json::to_value(parsed).expect("gov-common's handoff"));
            handoffs += usize::from(theirs.is_some());
            assert_eq!(ours, theirs, "{shape}");
        }
        // The shapes hold handoffs as well as what is none.
        assert!(handoffs > 0 && handoffs < shapes.len());
    }

    #[test]
    fn translate_put_token_injects_tenant_and_builds_vault_put() {
        let params = json!({
            "key": "wapp_token:acme",
            "value": {"token": "abc"},
            "resource_type": "bearer_token",
            "owner_node": "IO.wapp@motherbee",
            "metadata": {
                "tenant_id": "tnt:22222222-2222-4222-8222-222222222222",
                "ilk": "ilk:22222222-2222-4222-8222-222222222222",
                "owner_ilk": "ilk:33333333-3333-4333-8333-333333333333",
                "description": "WhatsApp token"
            }
        });
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let (action, p) = translate_cloud_op("put_token", Some(tenant), &params).unwrap();
        assert_eq!(action, "vault_put");
        assert_eq!(p["key"], "wapp_token:acme");
        assert_eq!(p["value"]["token"], "abc");
        assert_eq!(p["metadata"]["resource_type"], "bearer_token");
        assert_eq!(p["metadata"]["owner_node"], "IO.wapp@motherbee");
        assert_eq!(p["metadata"]["tenant_id"], tenant); // injected from the claim
        assert_eq!(p["metadata"]["description"], "WhatsApp token");
        assert!(p["metadata"].get("ilk").is_none());
        assert!(p["metadata"].get("owner_ilk").is_none());
    }

    #[test]
    fn translate_assigns_a_credential_to_the_nodes_cloud_names() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        // put_token with nodes: names and ilk ids, split for admin; metadata cannot plant them.
        let params = json!({
            "key": "slack:acme:bot",
            "value": {"bot_token": "x"},
            "resource_type": "slack",
            "nodes": ["IO.slack.sales@motherbee", "ilk:44444444-4444-4444-8444-444444444444"],
            "metadata": {"assigned_ilks": ["ilk:55555555-5555-4555-8555-555555555555"]}
        });
        let (action, p) = translate_cloud_op("put_token", Some(tenant), &params).unwrap();
        assert_eq!(action, "vault_put");
        assert_eq!(
            p["metadata"]["assigned_nodes"],
            json!(["IO.slack.sales@motherbee"])
        );
        assert_eq!(
            p["metadata"]["assigned_ilks"],
            json!(["ilk:44444444-4444-4444-8444-444444444444"])
        );
        // assign_token replaces the list; [] unassigns; the list is required.
        let (action, p) = translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "slack:acme:bot", "nodes": ["IO.slack.support@motherbee"]}),
        )
        .unwrap();
        assert_eq!(action, "vault_assign");
        assert_eq!(p["tenant_id"], tenant);
        assert_eq!(p["assigned_nodes"], json!(["IO.slack.support@motherbee"]));
        assert_eq!(p["assigned_ilks"], json!([]));
        let (_, p) = translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "slack:acme:bot", "nodes": []}),
        )
        .unwrap();
        assert_eq!(p["assigned_nodes"], json!([]));
        assert!(translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "slack:acme:bot"})
        )
        .is_err());
        assert!(translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "k", "nodes": "x"})
        )
        .is_err());
        assert!(translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "k", "nodes": null})
        )
        .is_err());
        assert!(translate_cloud_op(
            "assign_token",
            Some(tenant),
            &json!({"key": "edge_channel_secret:ich:x", "nodes": []})
        )
        .is_err());
        assert!(
            translate_cloud_op("assign_token", None, &json!({"key": "k", "nodes": []})).is_err()
        );
    }

    #[test]
    fn translate_provision_node_requires_tenant_and_passes_runtime() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let params = json!({
            "node_name": "IO.wapp@motherbee",
            "runtime": "io.generic",
            "runtime_version": "current",
            "config": {"provider": "wapp", "tenant_id": "tnt:spoofed"}
        });
        let (action, p) = translate_cloud_op("provision_node", Some(tenant), &params).unwrap();
        assert_eq!(action, "run_node");
        assert_eq!(p["node_name"], "IO.wapp@motherbee");
        assert_eq!(p["tenant_id"], tenant);
        assert_eq!(p["runtime"], "io.generic");
        assert_eq!(p["runtime_version"], "current");
        assert_eq!(p["config"]["provider"], "wapp");
        assert_eq!(p["config"]["tenant_id"], tenant);
    }

    #[test]
    fn translate_create_tenant_defaults_to_active() {
        let (action, p) = translate_cloud_op(
            "create_tenant",
            None,
            &json!({"name": "Acme", "domain": "acme.example"}),
        )
        .unwrap();
        assert_eq!(action, "create_tenant");
        assert_eq!(p["name"], "Acme");
        assert_eq!(p["status"], "active");
        assert_eq!(p["domain"], "acme.example");
    }

    #[test]
    fn translate_get_ilk_details_relays_to_admin_get_ilk() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let ilk = json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222"});
        // Not tenant-filtered: the same read with or without a tenant.
        for claimed in [Some(tenant), None] {
            let (action, p) = translate_cloud_op("get_ilk_details", claimed, &ilk).unwrap();
            assert_eq!(action, "get_ilk");
            assert_eq!(
                p,
                json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222"})
            );
        }
        assert!(
            translate_cloud_op("get_ilk_details", Some(tenant), &json!({"ilk_id": "nope"}))
                .is_err()
        );
        assert!(translate_cloud_op("get_ilk_details", Some(tenant), &json!({})).is_err());
    }

    #[test]
    fn every_tenant_op_takes_the_claimed_tenant_and_never_the_root() {
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let params = json!({
            "key": "google:acme:sales", "value": {"t": "1"}, "resource_type": "gmail",
            "node_name": "IO.wapp@motherbee", "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
        });
        for op in [
            "put_token",
            "provision_node",
            "delete_tenant",
            "restore_tenant",
            "list_tokens",
            "delete_token",
            "update_tenant",
            "set_ilk_tenant",
            "set_ed_settings",
            "set_legal_entity",
            "set_position",
            "remove_position",
            "get_legal_entity",
            "update_person",
        ] {
            let op_params = match op {
                "update_tenant" => json!({"name": "Acme"}),
                "set_ed_settings" => json!({
                    "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
                    "settings": {"timezone": "Europe/Madrid"},
                }),
                "set_legal_entity" => json!({"name": "Acme S.A."}),
                "set_position" => json!({"position": {"id": "ceo"}}),
                "remove_position" => json!({"id": "ceo"}),
                "get_legal_entity" => json!({}),
                "update_person" => json!({
                    "ilk_id": "ilk:22222222-2222-4222-8222-222222222222",
                    "phones": [],
                }),
                _ => params.clone(),
            };
            let err = translate_cloud_op(op, Some(root), &op_params).unwrap_err();
            assert_eq!(err["error_code"], "TENANT_ROOT_PROTECTED", "{op}");
            let err = translate_cloud_op(op, None, &op_params).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{op}");
        }
        // Only the canonical spelling: other spellings of a UUID (the root's included) name no
        // tenant the stores know.
        for spelling in [
            "tnt:00000000000000000000000000000001",
            "tnt:{00000000-0000-0000-0000-000000000001}",
            "tnt:AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA",
        ] {
            let err = translate_cloud_op("delete_tenant", Some(spelling), &json!({})).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{spelling}");
        }
        // create_tenant has no tenant yet.
        assert!(translate_cloud_op("create_tenant", None, &json!({"name": "Acme"})).is_ok());
        // A tenant inside params is spotted (run_loop refuses it before any op runs).
        assert!(tenant_in_params(
            &json!({"op": "get_ilk", "params": {"tenant_id": "tnt:x"}})
        ));
        assert!(!tenant_in_params(
            &json!({"op": "get_ilk", "tenant_id": "tnt:x", "params": {}})
        ));
        // Every error SY.cloud writes has a code.
        assert_eq!(cloud_error("x")["error_code"], "INVALID_REQUEST");
    }

    #[test]
    fn translate_list_and_delete_tokens_stay_in_the_claimed_tenant() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let (action, p) = translate_cloud_op(
            "list_tokens",
            Some(tenant),
            &json!({"resource_type": "gmail", "prefix": "google:", "limit": 50, "ilk": "ilk:x", "tags": ["a"]}),
        )
        .unwrap();
        assert_eq!(action, "vault_list");
        // Only the tenant, resource type, prefix and limit reach the filter.
        assert_eq!(
            p,
            json!({"filter": {"tenant_id": tenant, "resource_type": "gmail", "prefix": "google:", "limit": 50}})
        );
        let (_, p) = translate_cloud_op("list_tokens", Some(tenant), &json!({})).unwrap();
        assert_eq!(p, json!({"filter": {"tenant_id": tenant}}));
        // The next page (FINDINGS A-198): the cursor beside the filter.
        let (_, p) = translate_cloud_op(
            "list_tokens",
            Some(tenant),
            &json!({"limit": 20, "cursor": "0a1b"}),
        )
        .unwrap();
        assert_eq!(
            p,
            json!({"filter": {"tenant_id": tenant, "limit": 20}, "cursor": "0a1b"})
        );
        for bad in [
            json!({"limit": 0}),
            json!({"limit": 1001}),
            json!({"limit": "10"}),
            json!({"prefix": 3}),
            json!({"cursor": 5}),
        ] {
            assert!(
                translate_cloud_op("list_tokens", Some(tenant), &bad).is_err(),
                "{bad}"
            );
        }

        let (action, p) = translate_cloud_op(
            "delete_token",
            Some(tenant),
            &json!({"key": "google:acme:sales"}),
        )
        .unwrap();
        assert_eq!(action, "vault_delete");
        assert_eq!(p, json!({"key": "google:acme:sales", "tenant_id": tenant}));
        assert!(translate_cloud_op("delete_token", Some(tenant), &json!({})).is_err());
        for reserved in [
            "edge_tls_fluxbee_ai",
            "edge_channel_secret:ich:x",
            "ssh:motherbee",
            "edge_door_token:slack:ingress1",
        ] {
            assert!(
                translate_cloud_op("delete_token", Some(tenant), &json!({"key": reserved}))
                    .is_err(),
                "{reserved}"
            );
        }
    }

    /// An ED's settings (docs/digital-executive-v1-cloud-asks.md §1.4): for the claimed tenant, the
    /// ED's ILK and its settings, an object, relayed as set_person_document's settings mode and never
    /// its whole document; anything else is refused, never dropped.
    #[test]
    fn translate_set_ed_settings_relays_an_eds_settings_alone() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let ed = "ilk:22222222-2222-4222-8222-222222222222";
        let settings =
            json!({"timezone": "Europe/Madrid", "deals_with": "Invoices.", "region_code": null});
        let (action, payload) = translate_cloud_op(
            "set_ed_settings",
            Some(tenant),
            &json!({"ilk_id": format!(" {ed} "), "settings": settings}),
        )
        .unwrap();
        assert_eq!(action, "set_person_document");
        assert_eq!(
            payload,
            json!({"ilk_id": ed, "settings": settings, "tenant_id": tenant})
        );
        for bad in [
            json!({}),
            json!({"settings": {"timezone": "Europe/Madrid"}}),
            json!({"ilk_id": ed}),
            json!({"ilk_id": ed, "settings": "Europe/Madrid"}),
            json!({"ilk_id": ed, "settings": null}),
            json!({"ilk_id": "22222222-2222-4222-8222-222222222222", "settings": {}}),
            json!({"ilk_id": ed, "document": {"schema": 1}}),
            json!({"ilk_id": ed, "settings": {}, "document": {"schema": 1}}),
            json!({"ilk_id": ed, "settings": {}, "tenant_id": tenant}),
        ] {
            let err = translate_cloud_op("set_ed_settings", Some(tenant), &bad).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{bad}");
        }
        let err = translate_cloud_op(
            "set_ed_settings",
            Some(tenant),
            &json!({"ilk_id": ed, "document": {}}),
        )
        .unwrap_err();
        assert!(
            err["error_detail"]
                .as_str()
                .unwrap()
                .contains("not params.document"),
            "{err}"
        );
    }

    /// The claimed tenant's legal entity and a person's data (docs/digital-executive-v1-layer-3.md
    /// §14 "Step 1's contract"): each op relays to SY.admin's action of its own name with exactly
    /// the fields SY.identity takes and the claimed tenant; anything else is refused, never
    /// dropped, and a person's email is never among them.
    #[test]
    fn translate_the_legal_entity_ops_carry_their_fields_and_the_claimed_tenant() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let person = "ilk:22222222-2222-4222-8222-222222222222";
        let position = json!({
            "id": "sales-assistant",
            "name": "Sales assistant",
            "reports_to": "sales-manager",
            "holder": {"ilk": person, "contact_channels": ["email"]},
            "responsibilities": [{
                "id": "sales",
                "text": "Sales: clients, quotes and orders",
                "limits": "Discounts up to 5%",
                "approver": null,
            }],
        });
        for (op, params, expected) in [
            (
                "set_legal_entity",
                json!({"name": " Papeles del Sur S.A. "}),
                json!({"tenant_id": tenant, "name": "Papeles del Sur S.A."}),
            ),
            (
                "set_position",
                json!({"position": position}),
                json!({"tenant_id": tenant, "position": position}),
            ),
            (
                "remove_position",
                json!({"id": "sales-assistant"}),
                json!({"tenant_id": tenant, "id": "sales-assistant"}),
            ),
            ("get_legal_entity", json!({}), json!({"tenant_id": tenant})),
            (
                "get_legal_entity",
                json!({"limit": 20, "cursor": "sales-assistant"}),
                json!({"tenant_id": tenant, "limit": 20, "cursor": "sales-assistant"}),
            ),
            (
                "get_legal_entity",
                json!({"limit": null, "cursor": ""}),
                json!({"tenant_id": tenant}),
            ),
            (
                "update_person",
                json!({"ilk_id": person, "display_name": "Ana Ruiz",
                       "phones": ["+54 11 5555 0100", "+54 9 11 5555 0101"]}),
                json!({
                    "tenant_id": tenant,
                    "ilk_id": person,
                    "display_name": "Ana Ruiz",
                    "phones": ["+54 11 5555 0100", "+54 9 11 5555 0101"],
                }),
            ),
            (
                "update_person",
                json!({"ilk_id": person, "phones": []}),
                json!({"tenant_id": tenant, "ilk_id": person, "phones": []}),
            ),
            (
                "update_person",
                json!({"ilk_id": person, "emails": ["ana.home@example.com"], "phones": []}),
                json!({
                    "tenant_id": tenant,
                    "ilk_id": person,
                    "phones": [],
                    "emails": ["ana.home@example.com"],
                }),
            ),
            (
                "update_person",
                json!({"ilk_id": person, "emails": []}),
                json!({"tenant_id": tenant, "ilk_id": person, "emails": []}),
            ),
        ] {
            let (action, payload) = translate_cloud_op(op, Some(tenant), &params)
                .unwrap_or_else(|err| panic!("{op} {params}: {err}"));
            assert_eq!(action, op);
            assert_eq!(payload, expected, "{op} {params}");
        }
        for (op, bad) in [
            ("set_legal_entity", json!({})),
            ("set_legal_entity", json!({"name": "  "})),
            (
                "set_legal_entity",
                json!({"name": "Acme", "tenant_id": tenant}),
            ),
            ("set_position", json!({})),
            ("set_position", json!({"position": "ceo"})),
            ("set_position", json!({"position": [position]})),
            ("set_position", json!({"position": position, "id": "ceo"})),
            ("remove_position", json!({})),
            ("remove_position", json!({"id": "ceo", "cascade": true})),
            ("get_legal_entity", json!({"limit": 0})),
            ("get_legal_entity", json!({"cursor": 5})),
            ("get_legal_entity", json!({"scope": "all"})),
            ("update_person", json!({"ilk_id": person})),
            ("update_person", json!({"phones": ["+54 11 5555 0100"]})),
            ("update_person", json!({"ilk_id": "22222222", "phones": []})),
            (
                "update_person",
                json!({"ilk_id": person, "display_name": null}),
            ),
            ("update_person", json!({"ilk_id": person, "phones": [5]})),
            (
                "update_person",
                json!({"ilk_id": person, "phones": "+54 11 5555 0100"}),
            ),
            ("update_person", json!({"ilk_id": person, "phones": null})),
            ("update_person", json!({"ilk_id": person, "emails": null})),
            (
                "update_person",
                json!({"ilk_id": person, "emails": "ana.home@example.com"}),
            ),
            ("update_person", json!({"ilk_id": person, "emails": [7]})),
            (
                "update_person",
                json!({"ilk_id": person, "phone": "+54 11 5555 0100"}),
            ),
            (
                "update_person",
                json!({"ilk_id": person, "email": "ana@example.com"}),
            ),
        ] {
            let err = translate_cloud_op(op, Some(tenant), &bad).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {bad}");
        }
        let err = translate_cloud_op(
            "update_person",
            Some(tenant),
            &json!({"ilk_id": person, "email": "ana@example.com"}),
        )
        .unwrap_err();
        assert!(
            err["error_detail"]
                .as_str()
                .unwrap()
                .contains("not params.email"),
            "{err}"
        );
    }

    #[test]
    fn translate_update_tenant_edits_the_whole_tenant_but_pending() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let sponsor = "tnt:22222222-2222-4222-8222-222222222222";
        let (action, p) = translate_cloud_op(
            "update_tenant",
            Some(tenant),
            &json!({"name": "  Acme S.A. ", "domain": "Acme.com"}),
        )
        .unwrap();
        assert_eq!(action, "update_tenant");
        assert_eq!(
            p,
            json!({"tenant_id": tenant, "name": "Acme S.A.", "domain": "Acme.com"})
        );
        // null clears the domain (an empty string for SY.identity).
        let (_, p) =
            translate_cloud_op("update_tenant", Some(tenant), &json!({"domain": null})).unwrap();
        assert_eq!(p, json!({"tenant_id": tenant, "domain": ""}));
        // Stage 4: the status (active or suspended), the settings and the sponsor too.
        let (_, p) = translate_cloud_op(
            "update_tenant",
            Some(tenant),
            &json!({"status": "Suspended", "settings": {"plan": "pro"}, "sponsor_tenant_id": sponsor}),
        )
        .unwrap();
        assert_eq!(
            p,
            json!({"tenant_id": tenant, "status": "suspended", "settings": {"plan": "pro"},
                   "sponsor_tenant_id": sponsor})
        );
        let (_, p) = translate_cloud_op(
            "update_tenant",
            Some(tenant),
            &json!({"sponsor_tenant_id": null}),
        )
        .unwrap();
        assert_eq!(p, json!({"tenant_id": tenant, "sponsor_tenant_id": null}));
        // Nothing to change, a bad value, pending (the operator's), the root tenant as sponsor or
        // an unknown field: refused, never dropped in silence.
        for bad in [
            json!({}),
            json!({"name": "  "}),
            json!({"name": 3}),
            json!({"domain": 3}),
            json!({"status": "pending"}),
            json!({"status": 1}),
            json!({"settings": "x"}),
            json!({"sponsor_tenant_id": fluxbee_sdk::DEFAULT_ROOT_TENANT_ID}),
            json!({"sponsor_tenant_id": "tnt:NOT-CANONICAL"}),
            json!({"name": "Acme", "approved_by": "x"}),
        ] {
            assert!(
                translate_cloud_op("update_tenant", Some(tenant), &bad).is_err(),
                "{bad}"
            );
        }
    }

    /// What Cloud sees of a node is its state: the process and the host paths stay in the hive.
    #[test]
    fn cloud_sees_the_state_of_its_nodes_not_how_they_run() {
        let node = json!({
            "node_name": "IO.slack.a@motherbee", "hive": "motherbee", "kind": "IO",
            "lifecycle_state": "RUNNING", "health_state": "HEALTHY",
            "runtime": {"name": "io.slack", "version": "0.1.68"},
            "config": {"path": "/var/lib/fluxbee/nodes/IO/x/config.json", "config_version": 3},
            "state": {"path": "/var/lib/fluxbee/nodes/IO/x/state.json"},
            "identity": {"ilk_id": "ilk:a", "tenant_id": "tnt:a"},
            "launched_by": "cloud", "relaunch_on_boot": true, "managed": true
        });
        let listed = cloud_view(
            "list_nodes",
            json!({"status": "ok", "tenant_id": "tnt:a", "nodes": [node], "unreachable_hives": []}),
        );
        let seen = &listed["nodes"][0];
        assert_eq!(seen["config_version"], 3);
        assert_eq!(seen["launched_by"], "cloud");
        assert_eq!(seen["runtime"]["version"], "0.1.68");
        assert!(seen.get("config").is_none() && seen.get("state").is_none());
        let status = cloud_view(
            "get_node_status",
            json!({"status": "ok", "node_status": {
                "node_name": "IO.slack.a@motherbee", "hive_id": "motherbee",
                "lifecycle_state": "STOPPED", "health_state": "UNKNOWN",
                "runtime": {"name": "io.slack", "resolved_version": "0.1.68"},
                "process": {"pid": 42, "unit": "fluxbee-node-x"},
                "config": {"path": "/x", "config_version": 3},
                "identity": {"ilk_id": "ilk:a", "tenant_id": "tnt:a"}
            }}),
        );
        assert_eq!(status["node_status"]["hive"], "motherbee");
        assert_eq!(status["node_status"]["runtime"]["version"], "0.1.68");
        assert!(status["node_status"].get("process").is_none());
        // Starting, stopping and deleting: what happened, not the unit, signal or host paths.
        let stopped = cloud_view(
            "stop_node",
            json!({"status": "ok", "state": "stopped", "node_name": "IO.slack.a@motherbee",
                   "unit": "fluxbee-node-x", "signal": "SIGTERM", "relaunch_on_boot": false,
                   "unit_was_active": true}),
        );
        assert_eq!(
            stopped,
            json!({"status": "ok", "state": "stopped", "node_name": "IO.slack.a@motherbee",
                   "relaunch_on_boot": false, "unit_was_active": true})
        );
        let deleted = cloud_view(
            "delete_node",
            json!({"status": "ok", "node_name": "IO.slack.a@motherbee", "instance_purged": true,
                   "removed_path": "/var/lib/fluxbee/nodes/IO/x", "timer_purge": {"status": "ok"}}),
        );
        assert_eq!(deleted["state"], "deleted");
        assert!(deleted.get("removed_path").is_none() && deleted.get("timer_purge").is_none());
        // The kind comes from the name when the hive does not say it.
        assert_eq!(status["node_status"]["kind"], "IO");
        // Any other op answers as the hive does.
        assert_eq!(cloud_view("list_tokens", json!({"x": 1})), json!({"x": 1}));
    }

    /// The installation's hives (docs/io-cloud-api.md §5.10): what each is and whether it runs,
    /// never how a hive is reached; a tenant is refused, and SY.admin gets no params.
    #[test]
    fn cloud_sees_each_hive_and_whether_it_runs_never_how_to_reach_it() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let refused = translate_cloud_op("list_hives", Some(tenant), &json!({})).unwrap_err();
        assert_eq!(
            refused["error_detail"],
            "list_hives takes no tenant_id: it is the installation's, not a tenant's"
        );
        assert_eq!(
            translate_cloud_op("list_hives", None, &json!({})).unwrap(),
            ("list_hives", json!({}))
        );
        let listed = cloud_view(
            "list_hives",
            json!({"status": "ok", "hives": [
                {"hive_id": "motherbee", "role": "motherbee", "status": "alive", "is_local": true,
                 "alive": true},
                {"hive_id": "worker1", "role": "worker", "status": "connected",
                 "address": "192.0.2.10", "ssh_user": "root", "syncthing_device_id": "ABC",
                 "join": {"nat": {"public_ip": "198.51.100.7"}}, "created_at": "2026-01-01T00:00:00Z",
                 "alive": false},
                {"hive_id": "joining1"},
                {"role": "worker"},
            ]}),
        );
        assert_eq!(
            listed,
            json!({"status": "ok", "count": 3, "hives": [
                {"hive_id": "motherbee", "role": "motherbee", "alive": true},
                {"hive_id": "worker1", "role": "worker", "alive": false},
                {"hive_id": "joining1", "role": null, "alive": null},
            ]})
        );
        let empty = cloud_view("list_hives", json!({"status": "ok"}));
        assert_eq!(empty, json!({"status": "ok", "count": 0, "hives": []}));
    }

    /// Stage 4: the tenant reads and the node lifecycle go to the admin, scoped to the claimed
    /// tenant; stop and delete are kills, a stop that lasts and the teardown.
    #[test]
    fn translate_stage_four_ops() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        assert_eq!(
            translate_cloud_op("get_tenant", Some(tenant), &json!({})).unwrap(),
            ("get_tenant", json!({"tenant_id": tenant}))
        );
        assert_eq!(
            translate_cloud_op("list_tenants", None, &json!({})).unwrap(),
            ("list_tenants", json!({}))
        );
        // One page of them (FINDINGS A-198).
        assert_eq!(
            translate_cloud_op(
                "list_tenants",
                None,
                &json!({"limit": 50, "cursor": "tnt:a", "x": 1})
            )
            .unwrap(),
            ("list_tenants", json!({"limit": 50, "cursor": "tnt:a"}))
        );
        for bad in [
            json!({"limit": 0}),
            json!({"limit": "5"}),
            json!({"cursor": []}),
        ] {
            assert!(
                translate_cloud_op("list_tenants", None, &bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(
            translate_cloud_op("list_nodes", Some(tenant), &json!({})).unwrap(),
            ("list_tenant_nodes", json!({"tenant_id": tenant}))
        );
        // One page of them (FINDINGS A-198): only the page's params go on.
        assert_eq!(
            translate_cloud_op(
                "list_nodes",
                Some(tenant),
                &json!({"limit": 20, "cursor": "worker1|IO.a", "x": 1})
            )
            .unwrap(),
            (
                "list_tenant_nodes",
                json!({"tenant_id": tenant, "limit": 20, "cursor": "worker1|IO.a"})
            )
        );
        for bad in [
            json!({"limit": 0}),
            json!({"limit": "5"}),
            json!({"cursor": 3}),
        ] {
            assert!(
                translate_cloud_op("list_nodes", Some(tenant), &bad).is_err(),
                "{bad}"
            );
        }
        let page = cloud_view(
            "list_nodes",
            json!({"status": "ok", "tenant_id": tenant, "nodes": [], "next_cursor": "worker1|IO.a", "total": 40}),
        );
        assert_eq!(page["next_cursor"], json!("worker1|IO.a"));
        assert_eq!(page["total"], json!(40));
        let last = cloud_view("list_nodes", json!({"status": "ok", "nodes": []}));
        assert!(last.get("next_cursor").is_none());
        let node = json!({"node_name": "IO.slack.acme@motherbee"});
        assert_eq!(
            translate_cloud_op("get_node_status", Some(tenant), &node).unwrap(),
            (
                "get_node_status",
                json!({"node_name": "IO.slack.acme@motherbee", "tenant_id": tenant})
            )
        );
        assert_eq!(
            translate_cloud_op("start_node", Some(tenant), &node)
                .unwrap()
                .0,
            "start_node"
        );
        let (action, p) = translate_cloud_op("stop_node", Some(tenant), &node).unwrap();
        assert_eq!(
            (action, p["purge_instance"].clone()),
            ("kill_node", json!(false))
        );
        let (action, p) = translate_cloud_op("delete_node", Some(tenant), &node).unwrap();
        assert_eq!(
            (action, p["purge_instance"].clone()),
            ("kill_node", json!(true))
        );
        // Never a node that is not IO.*, never without the claimed tenant, never the genesis.
        for op in ["get_node_status", "start_node", "stop_node", "delete_node"] {
            assert!(
                translate_cloud_op(op, Some(tenant), &json!({"node_name": "AI.x@motherbee"}))
                    .is_err()
            );
            assert!(translate_cloud_op(op, None, &node).is_err());
            assert!(
                translate_cloud_op(op, Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID), &node).is_err()
            );
        }
        assert!(translate_cloud_op(
            "get_tenant",
            Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID),
            &json!({})
        )
        .is_err());
    }

    #[test]
    fn usage_limit_ops_take_only_the_claimed_tenant_and_their_own_fields() {
        for (op, params) in [
            ("get_usage_limit", json!({})),
            (
                "set_usage_limit",
                json!({"limit_tokens": 0, "operation_id": "set:1"}),
            ),
            (
                "reset_usage",
                json!({"tokens": 17, "operation_id": "paid.2"}),
            ),
            ("remove_usage_limit", json!({"operation_id": "remove-3"})),
        ] {
            let mut expected = params.clone();
            expected["tenant_id"] = json!(TEST_TENANT);
            assert_eq!(
                translate_cloud_op(op, Some(TEST_TENANT), &params).unwrap(),
                (op, expected)
            );
            for tenant in [None, Some("bad"), Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID)] {
                assert!(translate_cloud_op(op, tenant, &params).is_err(), "{op}");
            }
            for field in [
                "op",
                "tenant_id",
                "all_tenants",
                "from",
                "to",
                "used_tokens",
            ] {
                let mut extra = params.clone();
                extra[field] = Value::Null;
                assert!(
                    translate_cloud_op(op, Some(TEST_TENANT), &extra).is_err(),
                    "{op} {field}"
                );
            }
        }
        for (op, params) in [
            ("get_usage_limit", json!({"operation_id": "extra"})),
            (
                "set_usage_limit",
                json!({"limit_tokens": -1, "operation_id": "bad"}),
            ),
            ("reset_usage", json!({"tokens": 0, "operation_id": "zero"})),
            (
                "reset_usage",
                json!({"tokens": 1.25, "operation_id": "fractional"}),
            ),
            ("reset_usage", json!({"tokens": 100})),
            ("remove_usage_limit", json!({"operation_id": ""})),
        ] {
            assert!(
                translate_cloud_op(op, Some(TEST_TENANT), &params).is_err(),
                "{op}: {params}"
            );
        }
    }

    /// A-70 stage 3: the claimed tenant's LLM usage through SY.admin's get_llm_usage, with the
    /// question's own fields only: never without the claim, never the root tenant, another tenant
    /// or every tenant.
    #[test]
    fn translate_get_usage_reads_the_claimed_tenant_only() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let period = json!({"from": "2026-10-01T00:00:00Z", "to": "2026-11-01T00:00:00Z",
                            "group_by": "day", "limit": 50, "after": null});
        assert_eq!(
            translate_cloud_op("get_usage", Some(tenant), &period).unwrap(),
            (
                "get_llm_usage",
                json!({"tenant_id": tenant, "from": "2026-10-01T00:00:00Z",
                       "to": "2026-11-01T00:00:00Z", "group_by": "day", "limit": 50})
            )
        );
        let sync = json!({"since": "2026-10-01T00:00:00Z", "after": "cursor"});
        assert_eq!(
            translate_cloud_op("get_usage", Some(tenant), &sync)
                .unwrap()
                .1,
            json!({"tenant_id": tenant, "since": "2026-10-01T00:00:00Z", "after": "cursor"})
        );
        let refused = |tenant: Option<&str>| {
            translate_cloud_op("get_usage", tenant, &sync).unwrap_err()["error_code"].clone()
        };
        assert_eq!(refused(None), "INVALID_REQUEST");
        assert_eq!(
            refused(Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID)),
            "TENANT_ROOT_PROTECTED"
        );
        assert_eq!(refused(Some("tnt:acme")), "INVALID_REQUEST");
        for bad in [
            json!({"tenant_id": "tnt:99999999-9999-4999-8999-999999999999"}),
            json!({"all_tenants": true}),
            json!({"since": "2026-10-01T00:00:00Z", "node_name": "IO.x@motherbee"}),
            json!({"from": 20261001}),
            json!({"limit": "50"}),
            json!({"limit": -1}),
        ] {
            assert!(
                translate_cloud_op("get_usage", Some(tenant), &bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn translate_put_token_rejects_reserved_infra_keys() {
        // A Cloud relay must not be able to overwrite an endpoint's own bearer via put_token.
        for reserved in [
            "edge_channel_secret:ich:14b66389-d425-531c-a140-a591d25e8f39",
            "edge_tls",
            "edge_tls_fluxbee_ai",
            "ssh:motherbee",
            "edge_door_token:slack:ingress1",
            "edge_door_key:slack:ingress1",
        ] {
            let err = translate_cloud_op(
                "put_token",
                Some("tnt:11111111-1111-4111-8111-111111111111"),
                &json!({"key": reserved, "value": {"secret": "x"}, "resource_type": "bearer_token"}),
            )
            .unwrap_err();
            assert!(
                err["error_detail"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("reserved infrastructure key"),
                "expected reserved-key rejection for {reserved:?}, got {err}"
            );
        }
        // A normal provider token still translates fine.
        let (action, _p) = translate_cloud_op(
            "put_token",
            Some("tnt:11111111-1111-4111-8111-111111111111"),
            &json!({"key": "slack:auth:bot", "value": {"token": "xoxb"}, "resource_type": "slack"}),
        )
        .unwrap();
        assert_eq!(action, "vault_put");
    }

    /// Each op that refuses a reserved key names every namespace the SDK reserves, read from the
    /// SDK's own list, the one the check reads (docs/io-cloud-api.md §5.3).
    #[test]
    fn reserved_key_refusals_name_every_reserved_prefix() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        for prefix in CLOUD_RESERVED_VAULT_KEY_PREFIXES {
            let key = format!("{prefix}x");
            for (op, params) in [
                (
                    "put_token",
                    json!({"key": key, "value": {"secret": "x"}, "resource_type": "bearer_token"}),
                ),
                ("assign_token", json!({"key": key, "nodes": []})),
                ("delete_token", json!({"key": key})),
            ] {
                let err = translate_cloud_op(op, Some(tenant), &params).unwrap_err();
                assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {key}");
                let detail = err["error_detail"].as_str().unwrap_or_default();
                assert!(
                    detail.starts_with(op) && detail.contains("reserved infrastructure key"),
                    "{op} {key}: {detail}"
                );
                for named in CLOUD_RESERVED_VAULT_KEY_PREFIXES {
                    assert!(
                        detail.contains(&format!("{named}*")),
                        "{op}'s refusal of {key} names {named}*: {detail}"
                    );
                }
            }
        }
    }

    /// SY.web's stage 2.1 (docs/io-web-v2-stage-2-1.md §5.3): each exposure op relays to the action
    /// of its own name with its own fields only, dropping the rest as the other relay ops do, and
    /// refuses an envelope tenant, whichever, rather than ignore it. SY.admin checks the values.
    #[test]
    fn translate_exposure_ops_copy_only_their_fields_and_refuse_a_tenant() {
        for op in EXPOSURE_OPS {
            let own = exposure_op_fields(op);
            // Fields the op does not take, other exposure ops' among them, are dropped.
            let mut sent = json!({
                "name": "acme", "key": "k", "node_name": "IO.x@motherbee", "until": 1,
                "slot": "a", "enablement_id": "enb:x", "label": "other",
                "upstream": {"kind": "archi"}, "exposure_id": EXPOSURE_ID, "duration_s": 5,
            });
            for (field, value) in own.as_object().unwrap() {
                sent[field] = value.clone();
            }
            assert_eq!(
                translate_cloud_op(op, None, &sent).unwrap(),
                (op, own.clone()),
                "{op} relays its own fields only"
            );
            // Any envelope tenant is refused: a tenant's, the root one, an empty one, or a
            // malformed one, which `envelope_tenant` reads as its JSON text.
            for tenant in [
                "tnt:11111111-1111-4111-8111-111111111111",
                fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
                "",
                "5",
            ] {
                let err = translate_cloud_op(op, Some(tenant), &own).unwrap_err();
                assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {tenant:?}");
                assert_eq!(
                    err["error_detail"],
                    format!("{op} takes no tenant_id: it is the installation's, not a tenant's")
                );
            }
            // The hive's answer reaches Cloud untouched, a link's url included.
            let answer = json!({
                "exposure_id": EXPOSURE_ID,
                "url": "https://shop.hive-k3m9x7q2.fluxbee.ai/.fluxbee/enter?code=L1.x",
                "expires_at": 1_763_121_720u64, "link_id": "0123456789abcdef",
            });
            assert_eq!(cloud_view(op, answer.clone()), answer, "{op}");
        }
        // The label goes as given, never trimmed or folded, and the upstream as sent, whatever it
        // holds: SY.admin refuses a label that is not a DNS label (§2.1) and checks the upstream
        // (§2.2).
        for label in ["Shop", " shop", ""] {
            let (_, relayed) = translate_cloud_op(
                "publish_exposure",
                None,
                &json!({"label": label, "upstream": {"kind": "archi"}}),
            )
            .unwrap();
            assert_eq!(relayed["label"], label);
        }
        let refused_upstream =
            json!({"kind": "address", "address": "127.0.0.1", "port": 22, "x": 1});
        let (_, relayed) = translate_cloud_op(
            "publish_exposure",
            None,
            &json!({"label": "shop", "upstream": refused_upstream}),
        )
        .unwrap();
        assert_eq!(relayed["upstream"], refused_upstream);
        // A field missing, or of another type, is refused.
        for (op, bad) in [
            ("publish_exposure", json!({"upstream": {"kind": "archi"}})),
            (
                "publish_exposure",
                json!({"label": 5, "upstream": {"kind": "archi"}}),
            ),
            ("publish_exposure", json!({"label": "shop"})),
            (
                "publish_exposure",
                json!({"label": "shop", "upstream": "archi"}),
            ),
            (
                "publish_exposure",
                json!({"label": "shop", "upstream": null}),
            ),
            ("enable_exposure", json!({"exposure_id": EXPOSURE_ID})),
            (
                "enable_exposure",
                json!({"exposure_id": EXPOSURE_ID, "duration_s": "600"}),
            ),
            (
                "enable_exposure",
                json!({"exposure_id": EXPOSURE_ID, "duration_s": -1}),
            ),
            (
                "enable_exposure",
                json!({"exposure_id": EXPOSURE_ID, "duration_s": 600.5}),
            ),
            ("enable_exposure", json!({"duration_s": 600})),
        ] {
            let err = translate_cloud_op(op, None, &bad).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {bad}");
        }
        // The id as SY.admin mints it, and no other spelling: another names no exposure.
        for op in [
            "enable_exposure",
            "disable_exposure",
            "unpublish_exposure",
            "issue_exposure_link",
        ] {
            for id in [
                json!(null),
                json!(5),
                json!("shop"),
                json!("6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b"),
                json!("exp:6F1C2A3B-4D5E-4F60-8A7B-9C0D1E2F3A4B"),
                json!("exp:{6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b}"),
                json!("exp:6f1c2a3b4d5e4f608a7b9c0d1e2f3a4b"),
                json!("enb:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b"),
            ] {
                let err =
                    translate_cloud_op(op, None, &json!({"exposure_id": id, "duration_s": 600}))
                        .unwrap_err();
                assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {id}");
            }
        }
    }

    /// SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2): each relays to the SY.admin
    /// action of its own name with the claimed tenant and its own params as Cloud sent them, a null
    /// one left out; a missing or root tenant, a param the op does not take (`_caller` and
    /// `tenant_id` among them) and params that are no object are refused.
    #[test]
    fn translate_deploy_ops_carry_the_claimed_tenant_and_their_params() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let blanks = json!({
            "display_name": "Laura",
            "company_name": "Client Co",
            "mailbox_name": "laura",
            "personality": {
                "timezone": "America/Argentina/Buenos_Aires",
                "country_code": "AR",
                "primary_language": "es",
            },
        });
        for (op, params) in [
            (
                "cd_deploy",
                json!({
                    "request_key": "cloud-ed-7f3a",
                    "source": {"id": "plain-ed", "version": "7"},
                    "grouping": {"kind": "ed"},
                    "blanks": blanks,
                    "hive": "worker1",
                }),
            ),
            // An upgrade and a going back (docs/deployment-versions-v1.md D4, D5).
            (
                "cd_upgrade",
                json!({
                    "deployment_id": "dp7xk3m2qa",
                    "version": "2",
                    "blanks": {"erp_key": "acme-erp"},
                    "request_key": "cloud-up-2",
                }),
            ),
            (
                "cd_rollback",
                json!({"deployment_id": "dp7xk3m2qa", "to": 1, "request_key": "cloud-back-1"}),
            ),
            ("cd_get", json!({"deployment_id": "dp7xk3m2qa"})),
            ("cd_list", json!({"grouping_kind": "ed"})),
            ("cd_list", json!({"limit": 1, "node_status": false})),
            (
                "cd_remove",
                json!({"grouping_id": "ilk:22222222-2222-4222-8222-222222222222"}),
            ),
            ("cd_catalog", json!({})),
            // The catalog's filters (docs/io-cloud-api.md §5.9).
            ("cd_catalog", json!({"kind": "capability"})),
            (
                "cd_catalog",
                json!({"kind": "capability", "grouping_id": "ilk:22222222-2222-4222-8222-222222222222"}),
            ),
            ("cd_tree", json!({})),
            ("cd_tree", json!({"node_status": false})),
        ] {
            let (action, payload) = translate_cloud_op(op, Some(tenant), &params)
                .unwrap_or_else(|e| panic!("{op}: {e}"));
            assert_eq!(action, op);
            let mut expected = params.clone();
            expected["tenant_id"] = json!(tenant);
            assert_eq!(payload, expected, "{op}");

            let err = translate_cloud_op(op, None, &params).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{op}");
            let err = translate_cloud_op(op, Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID), &params)
                .unwrap_err();
            assert_eq!(err["error_code"], "TENANT_ROOT_PROTECTED", "{op}");
        }
        let (_, payload) = translate_cloud_op(
            "cd_list",
            Some(tenant),
            &json!({"grouping_kind": null, "grouping_id": "ilk:22222222-2222-4222-8222-222222222222"}),
        )
        .unwrap();
        assert_eq!(
            payload,
            json!({"tenant_id": tenant, "grouping_id": "ilk:22222222-2222-4222-8222-222222222222"})
        );
        for (op, params) in [
            (
                "cd_get",
                json!({"deployment_id": "dp7xk3m2qa", "hive": "worker1"}),
            ),
            (
                "cd_get",
                json!({"deployment_id": "dp7xk3m2qa", "node_status": false}),
            ),
            (
                "cd_deploy",
                json!({"request_key": "k", "_caller": {"by": "operator"}}),
            ),
            // An ED is born with no connection: each is an order of its own (notes §61).
            ("cd_deploy", json!({"request_key": "k", "connections": []})),
            (
                "cd_tree",
                json!({"tenant_id": "tnt:99999999-9999-4999-8999-999999999999"}),
            ),
            ("cd_catalog", json!({"origin": "system"})),
            ("cd_get", json!(["dp7xk3m2qa"])),
            // A going back names no blanks: its version's are taken.
            (
                "cd_rollback",
                json!({"deployment_id": "dp7xk3m2qa", "request_key": "k", "blanks": {}}),
            ),
        ] {
            let err = translate_cloud_op(op, Some(tenant), &params).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{op} {params}");
        }
    }

    /// The envelope's tenant is read by its presence (`envelope_tenant`): a malformed one is
    /// refused, never read as absent. An exposure op refuses it; a tenant op finds it missing or
    /// not canonical.
    #[test]
    fn a_malformed_envelope_tenant_is_refused_never_read_as_absent() {
        assert_eq!(envelope_tenant(&json!({"op": "list_exposures"})), None);
        assert_eq!(envelope_tenant(&json!({"tenant_id": null})), None);
        assert_eq!(
            envelope_tenant(&json!({"tenant_id": "tnt:a"})).as_deref(),
            Some("tnt:a")
        );
        for malformed in [
            json!(5),
            json!({"tenant_id": "tnt:a"}),
            json!(["tnt:a"]),
            json!(true),
            json!(""),
        ] {
            let tenant = envelope_tenant(&json!({"op": "x", "tenant_id": malformed}));
            assert!(tenant.is_some(), "{malformed}");
            assert!(
                translate_cloud_op("list_exposures", tenant.as_deref(), &json!({})).is_err(),
                "{malformed}"
            );
            let err =
                translate_cloud_op("delete_tenant", tenant.as_deref(), &json!({})).unwrap_err();
            assert_eq!(err["error_code"], "INVALID_REQUEST", "{malformed}");
        }
    }

    #[test]
    fn cloud_message_requires_edge_origin_and_own_ich() {
        let mut msg = Message {
            routing: Routing {
                src: "edge-uuid".to_string(),
                src_l2_name: Some("SY.edge@ingress1".to_string()),
                dst: Destination::Unicast("SY.cloud@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                ich: Some("ich:own".to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        };
        assert!(message_from_configured_edge(&msg, Some("SY.edge@ingress1")));
        assert!(authorize_cloud_message(&msg, "ich:own", Some("SY.edge@ingress1")).is_ok());
        msg.routing.src_l2_name = Some("SY.edge@ingress2".to_string());
        assert!(!message_from_configured_edge(
            &msg,
            Some("SY.edge@ingress1")
        ));
        assert!(authorize_cloud_message(&msg, "ich:own", Some("SY.edge@ingress1")).is_err());
        msg.routing.src_l2_name = Some("IO.other@motherbee".to_string());
        assert!(!message_from_configured_edge(
            &msg,
            Some("SY.edge@ingress1")
        ));
        assert!(authorize_cloud_message(&msg, "ich:own", Some("SY.edge@ingress1")).is_err());
        msg.routing.src_l2_name = Some("SY.edge@ingress1".to_string());
        msg.meta.ich = Some("ich:other".to_string());
        assert!(authorize_cloud_message(&msg, "ich:own", Some("SY.edge@ingress1")).is_err());
        assert!(!message_from_configured_edge(&msg, None));
        assert!(authorize_cloud_message(&msg, "ich:other", None).is_err());
    }

    const NODE: &str = "SY.cloud@motherbee";

    /// A fresh nodes root of the test's own under the system's temp dir.
    fn nodes_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sy-cloud-nodes-{label}-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("create nodes root");
        dir
    }

    /// SY.cloud's `config.json` as its store writes it, with `config` at `config_version`.
    fn write_config(root: &Path, config_version: u64, config: &Value) {
        let dir = sy_common::config::node_dir(root, NODE);
        std::fs::create_dir_all(&dir).unwrap();
        let file = json!({"schema_version": 1, "config_version": config_version, "config": config});
        std::fs::write(dir.join("config.json"), file.to_string()).unwrap();
    }

    fn store(root: &Path) -> ConfigStore {
        ConfigStore::open(NODE, root, CloudConfig)
    }

    /// A CONFIG_SET of `config` at `config_version`, from the router-stamped `caller`.
    fn config_set(caller: &str, config_version: u64, config: Value) -> Message {
        use fluxbee_sdk::node_config::{
            build_node_config_set_message, NodeConfigEnvelopeOptions, NodeConfigSetPayload,
        };
        let mut message = build_node_config_set_message(
            "uuid-of-the-caller",
            NODE,
            &NodeConfigSetPayload {
                node_name: NODE.to_string(),
                config_version,
                config,
                ..NodeConfigSetPayload::default()
            },
            &NodeConfigEnvelopeOptions::default(),
            "trace-config-set",
        )
        .expect("a CONFIG_SET");
        message.routing.src_l2_name = Some(caller.to_string());
        message
    }

    /// FINDINGS A-350: the nodes SY.cloud answers to are its hive's, never config: a
    /// `node.*_target` a config could name would point Cloud's relay at another node.
    #[test]
    fn the_nodes_sy_cloud_answers_to_are_its_hives() {
        let node = Node::of(&SyNode::on_hive(NODE_BASE_NAME, "motherbee"));
        assert_eq!(
            node,
            Node {
                name: NODE.to_string(),
                hive_id: "motherbee".to_string(),
                identity_target: "SY.identity@motherbee".to_string(),
                admin_target: "SY.admin@motherbee".to_string(),
            }
        );
    }

    /// FINDINGS A-91: SY.cloud's defaults do not cover its work, so with no config.json, or one
    /// without an edge, it is UNCONFIGURED, naming what it misses, `io.edge_node`; never a silent
    /// UNCONFIGURED. The reason says how the edge gets there: the publish applies it to the running
    /// SY.cloud at once (FINDINGS A-255), as a CONFIG_SET does, so it names no restart.
    #[test]
    fn no_config_boots_unconfigured_naming_the_missing_edge() {
        let root = nodes_root("defaults");
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Unconfigured);
        assert_eq!(state.effective, Some(json!({"io": {}})));
        assert_eq!(state.config_version, 0);
        let error = state.last_error.expect("what it misses");
        assert_eq!(error.code, MISSING_EDGE_NODE);
        for what in [
            "io.edge_node",
            "publish_cloud_endpoint",
            "applies that edge here at once",
            "CONFIG_SET io.edge_node (node_control_config_set)",
        ] {
            assert!(error.message.contains(what), "{what}: {}", error.message);
        }
        for gone in ["restart", "only when it starts"] {
            assert!(!error.message.contains(gone), "{gone}: {}", error.message);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// What `publish_cloud_endpoint` applies (a CONFIG_SET of `io.edge_node`, persisted) boots
    /// CONFIGURED on that edge. A config the contract takes without an edge is still UNCONFIGURED,
    /// missing it; a config the contract refuses is FAILED_CONFIG with the contract's reason.
    #[test]
    fn only_a_config_that_names_an_edge_is_configured() {
        let root = nodes_root("edge");
        write_config(&root, 4, &json!({"io": {"edge_node": "SY.edge@ingress1"}}));
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Configured);
        assert_eq!(
            trusted_edge_node(state.effective.as_ref()).as_deref(),
            Some("SY.edge@ingress1")
        );
        assert_eq!(state.last_error, None);

        write_config(&root, 5, &json!({"io": {}}));
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Unconfigured);
        assert_eq!(state.effective, Some(json!({"io": {}})));
        assert_eq!(
            state.last_error.as_ref().map(|error| error.code.as_str()),
            Some(MISSING_EDGE_NODE)
        );

        write_config(&root, 6, &json!({"io": {"edge_node": "AI.x@motherbee"}}));
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(state.effective, None);
        assert_eq!(state.config_version, 6);
        let error = state.last_error.expect("why");
        assert_eq!(error.code, "invalid_config");
        assert!(error.message.contains("SY.edge"), "{}", error.message);
        let _ = std::fs::remove_dir_all(root);
    }

    /// FINDINGS A-91: the status is HEALTHY only while SY.cloud trusts an edge, and CONFIG_GET is
    /// `ok` only then; otherwise both give the same reason: `missing_edge_node`, or the contract's
    /// for a refused config.
    #[test]
    fn the_status_and_the_config_answer_name_what_is_missing() {
        let root = nodes_root("answers");
        let missing = store(&root);
        let status = missing.state().status_payload();
        assert_eq!(status["status"], "ok");
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["lifecycle_state"], "UNCONFIGURED");
        assert_eq!(status["last_error"]["code"], MISSING_EDGE_NODE);
        let answer = missing.get_answer(&missing.state());
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["state"], "UNCONFIGURED");
        assert_eq!(answer["error"], status["last_error"]);
        assert_eq!(answer["contract"]["node_kind"], "SY.cloud");
        assert_eq!(
            answer["contract"]["optional_fields"],
            json!(["config.io.edge_node"])
        );

        write_config(&root, 2, &json!({"io": {"edge_node": "AI.x@motherbee"}}));
        let refused = store(&root);
        let status = refused.state().status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["lifecycle_state"], "FAILED_CONFIG");
        assert_eq!(status["last_error"]["code"], "invalid_config");
        let answer = refused.get_answer(&refused.state());
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"]["code"], "invalid_config");

        write_config(&root, 3, &json!({"io": {"edge_node": "SY.edge@ingress1"}}));
        let configured = store(&root);
        let _ = std::fs::remove_dir_all(root);
        let status = configured.state().status_payload();
        assert_eq!(status["health_state"], "HEALTHY");
        assert_eq!(status["lifecycle_state"], "CONFIGURED");
        assert!(status.get("last_error").is_none());
        let answer = configured.get_answer(&configured.state());
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["state"], "CONFIGURED");
        assert_eq!(answer["error"], Value::Null);
        assert_eq!(
            answer["effective_config"]["io"]["edge_node"],
            "SY.edge@ingress1"
        );
    }

    /// FINDINGS A-91's review and A-255, through the handler, as `publish_cloud_endpoint` applies
    /// the edge: a CONFIG_SET that names no edge is applied (`ok`, the config in use and
    /// persisted), and its answer says what SY.cloud still misses, as its status does; one that
    /// names an edge is CONFIGURED, with no error, says it applied the edge, and the next request
    /// is judged by it. Only SY.admin@motherbee configures it.
    #[tokio::test]
    async fn a_config_set_reaches_the_live_config_and_says_what_is_missing() {
        let root = nodes_root("config-set");
        let (state, _router) = sy_cloud_on_a_test_router_with(store(&root));
        let admin = sy_common::config::CONFIG_AUTHORITY;

        let answer = handle_config(&state, &config_set(admin, 8, json!({"io": {}})));
        assert_eq!(answer["ok"], true, "applied and persisted: {answer}");
        assert_eq!(answer["state"], "UNCONFIGURED");
        assert_eq!(answer["config_version"], 8);
        assert_eq!(answer["error"]["code"], MISSING_EDGE_NODE);
        assert_eq!(
            answer["error"],
            state.config.state().status_payload()["last_error"]
        );
        assert_eq!(answer["apply"]["mode"], "hot_reload");
        assert_eq!(answer["apply"]["hot_applied"], json!([]));
        assert_eq!(answer["runtime"]["trusted_edge"], Value::Null);

        let answer = handle_config(
            &state,
            &config_set(admin, 9, json!({"io": {"edge_node": "SY.edge@ingress1"}})),
        );
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["state"], "CONFIGURED");
        assert_eq!(answer["error"], Value::Null);
        assert_eq!(answer["apply"]["hot_applied"], json!(["io.edge_node"]));
        assert_eq!(
            answer["effective_config"]["io"]["edge_node"],
            "SY.edge@ingress1"
        );
        assert_eq!(answer["runtime"]["trusted_edge"], "SY.edge@ingress1");
        assert_eq!(
            trusted_edge_node(state.config.state().effective.as_ref()).as_deref(),
            Some("SY.edge@ingress1"),
            "the live config the next request is judged by"
        );
        assert_eq!(store(&root).state(), state.config.state(), "persisted");

        for caller in [
            "SY.orchestrator@motherbee",
            "SY.admin@worker1",
            "SY.edge@ingress1",
        ] {
            let answer = handle_config(&state, &config_set(caller, 10, json!({"io": {}})));
            assert_eq!(answer["ok"], false, "{caller}");
            assert_eq!(answer["error"]["code"], "unauthorized", "{caller}");
        }
        assert_eq!(state.config.state().config_version, 9);
        let _ = std::fs::remove_dir_all(root);
    }

    fn status_request(trace_id: &str) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-orchestrator".to_string(),
                src_l2_name: Some("SY.orchestrator@motherbee".to_string()),
                dst: Destination::Unicast(NODE.to_string()),
                ttl: 16,
                trace_id: trace_id.to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_NODE_STATUS_GET.to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        }
    }

    /// FINDINGS A-91's review: NODE_STATUS_GET is answered to whoever asked, on its trace, as
    /// NODE_STATUS_GET_RESPONSE, with the status of the live config it is given.
    #[test]
    fn node_status_is_answered_to_the_asker_from_the_live_state() {
        let request = status_request("trace-status-1");
        assert!(is_node_status_request(&request));
        let root = nodes_root("status-reply");
        let missing = store(&root).state();
        write_config(&root, 1, &json!({"io": {"edge_node": "SY.edge@ingress1"}}));
        let trusting = store(&root).state();
        let _ = std::fs::remove_dir_all(root);

        let reply = node_status_reply("uuid-of-sy-cloud", &request, &missing);
        assert_eq!(reply.routing.src, "uuid-of-sy-cloud");
        let Destination::Unicast(dst) = &reply.routing.dst else {
            panic!("a reply goes to whoever asked: {:?}", reply.routing.dst);
        };
        assert_eq!(dst, "uuid-of-the-orchestrator");
        assert_eq!(reply.routing.trace_id, "trace-status-1");
        assert_eq!(reply.meta.msg_type, SYSTEM_KIND);
        assert_eq!(
            reply.meta.msg.as_deref(),
            Some(MSG_NODE_STATUS_GET_RESPONSE)
        );
        assert_eq!(reply.payload, missing.status_payload());
        assert_eq!(reply.payload["health_state"], "DEGRADED");
        assert_eq!(reply.payload["last_error"]["code"], MISSING_EDGE_NODE);

        let reply = node_status_reply("uuid-of-sy-cloud", &request, &trusting);
        assert_eq!(reply.payload["health_state"], "HEALTHY");
        assert_eq!(reply.payload["lifecycle_state"], "CONFIGURED");
    }

    /// FINDINGS A-91's review: the receive loop answers NODE_STATUS_GET from the config state, as
    /// its first branch, ahead of the config commands and the edge gate, and the SDK's default
    /// handler, which says HEALTHY whatever the state, is called nowhere.
    ///
    /// It is pinned by reading the source because the property is one of ORDER: a test on
    /// `node_status_reply` alone passes just as happily with the default handler put back ahead
    /// of it. The literals are split with `concat!` so this test cannot find ITSELF.
    #[test]
    fn the_receive_loop_answers_node_status_from_the_config_state() {
        let src = include_str!("main.rs");
        assert!(
            !src.contains(concat!("try_handle_default_", "node_status(")),
            "the SDK's default handler says HEALTHY whatever the config state"
        );
        let loop_at = src
            .find(concat!("async fn run_", "loop("))
            .expect("the receive loop");
        let in_loop = |what: &str| {
            loop_at
                + src[loop_at..]
                    .find(what)
                    .unwrap_or_else(|| panic!("the receive loop has {what}"))
        };
        let receive = in_loop(concat!("incoming.", "recv()"));
        let status = in_loop(concat!("if is_node_status_", "request(&msg) {"));
        let reply = in_loop(concat!("node_status_", "reply(sender.uuid(), &msg, "));
        let config = in_loop(concat!("if is_config_", "request(&msg) {"));
        let edge_gate = in_loop(concat!("if !message_from_", "configured_edge("));
        assert!(
            receive < status && status < reply && reply < config && config < edge_gate,
            "broken order: receive={receive} status={status} reply={reply} config={config} \
             edge_gate={edge_gate}"
        );
        assert!(
            !src[receive..status].contains("\n        if "),
            "nothing is decided between the receive and the status branch"
        );
    }

    /// FINDINGS A-255: the edge `publish_cloud_endpoint` publishes on reaches the running SY.cloud
    /// (SY.admin applies it with a CONFIG_SET), so no text of SY.cloud tells the operator to
    /// restart it after a publish, as `missing_edge_node`'s reason and the line logged for a
    /// dropped request did in 0.1.131. Read from the source, the literals split so this test cannot
    /// find itself.
    #[test]
    fn no_text_of_sy_cloud_asks_for_a_restart_after_a_publish() {
        let src = include_str!("main.rs");
        for gone in [
            concat!("restart SY", ".cloud"),
            concat!("trusted after its ", "restart"),
            concat!("reads only when it ", "starts"),
            concat!("(restart", "_node)"),
        ] {
            assert!(!src.contains(gone), "{gone}");
        }
    }

    #[test]
    fn translate_rejects_missing_tenant_unknown_and_empty_op() {
        assert!(translate_cloud_op("put_token", None, &json!({})).is_err());
        assert!(translate_cloud_op("provision_node", None, &json!({})).is_err());
        assert!(translate_cloud_op("provision_node", Some("tnt:not-a-uuid"), &json!({})).is_err());
        assert!(translate_cloud_op("", None, &json!({})).is_err());
        let err = translate_cloud_op("frobnicate", None, &json!({})).unwrap_err();
        assert_eq!(err["status"], "error");
    }

    #[test]
    fn translate_set_ilk_tenant_names_the_target_tenant() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let (action, p) = translate_cloud_op(
            "set_ilk_tenant",
            Some(tenant),
            &json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222"}),
        )
        .unwrap();
        assert_eq!(action, "set_ilk_tenant");
        assert_eq!(
            p,
            json!({"ilk_id": "ilk:22222222-2222-4222-8222-222222222222", "tenant_id": tenant})
        );
        assert!(
            translate_cloud_op("set_ilk_tenant", Some(tenant), &json!({"ilk_id": "nope"})).is_err()
        );
    }

    #[test]
    fn an_existing_account_answers_without_a_handoff() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let outcome = |created: bool, status: &str, charged: &str| ProvisionOutcome {
            ilk_id: "ilk:22222222-2222-4222-8222-222222222222".to_string(),
            created,
            registration_status: status.to_string(),
            tenant_id: Some(charged.to_string()),
        };
        // A complete account: existing, charged where it is, nothing created.
        let reply = existing_account_reply(&outcome(false, "complete", tenant)).expect("existing");
        assert_eq!(reply["existing"], true);
        assert_eq!(reply["tenant_id"], tenant);
        assert_eq!(reply["registration_status"], "complete");
        assert_eq!(reply["status"], "ok");
        // New, or a temporary: on to the frontdesk.
        assert!(existing_account_reply(&outcome(true, "temporary", tenant)).is_none());
        assert!(existing_account_reply(&outcome(false, "temporary", tenant)).is_none());
    }

    #[test]
    fn a_refused_account_keeps_its_code() {
        for code in [
            "ILK_DELETED",
            "TENANT_DELETED",
            "ADDRESS_TAKEN",
            "INVALID_REQUEST",
        ] {
            let reply =
                provision_error_reply(&IdentityError::Other(format!("provision rejected: {code}")));
            assert_eq!(reply["error_code"], code);
        }
        // An email SY.identity's signup refuses as not one address: its reason goes along, and
        // Cloud does not send the request again, as it would on IDENTITY_UNAVAILABLE.
        let reply = provision_error_reply(&IdentityError::Other(
            "provision rejected: INVALID_REQUEST: email must be one address: a local part, one @ \
             and a domain with a dot, with no spaces, at most 256 bytes"
                .to_string(),
        ));
        assert_eq!(reply["error_code"], "INVALID_REQUEST");
        assert_eq!(
            reply["error_detail"],
            "SY.identity refused the account: INVALID_REQUEST: email must be one address: a local \
             part, one @ and a domain with a dot, with no spaces, at most 256 bytes"
        );
        // A-495: identity's reason goes along.
        let reply = provision_error_reply(&IdentityError::Other(
            "provision rejected: INVALID_REQUEST: phone is no phone: a number of 6 to 15 digits"
                .to_string(),
        ));
        assert_eq!(reply["error_code"], "INVALID_REQUEST");
        assert_eq!(
            reply["error_detail"],
            "SY.identity refused the account: INVALID_REQUEST: phone is no phone: a number of 6 \
             to 15 digits"
        );
        let reply = provision_error_reply(&IdentityError::Other(
            "provision rejected: SOMETHING_ELSE".to_string(),
        ));
        assert_eq!(reply["error_code"], "IDENTITY_UNAVAILABLE");
        assert_eq!(
            provision_error_reply(&IdentityError::Timeout)["error_code"],
            "IDENTITY_UNAVAILABLE"
        );
    }

    /// A person as the identity SHM lists them: a `human` charged to `tenant_id`.
    fn shm_person(ilk_id: &str, tenant_id: &str, status: &str) -> IdentityIlkOption {
        IdentityIlkOption {
            ilk_id: ilk_id.to_string(),
            tenant_id: tenant_id.to_string(),
            display_name: None,
            handler_node: None,
            registration_status: status.to_string(),
            ilk_type: "human".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document_hash: None,
        }
    }

    /// An ED as the identity SHM lists it: a complete `human` with the `virtual` flag, as
    /// ILK_CREATE_VIRTUAL makes it, charged to `tenant_id`.
    fn shm_ed(ilk_id: &str, tenant_id: &str) -> IdentityIlkOption {
        IdentityIlkOption {
            display_name: Some("Ana Executive".to_string()),
            is_virtual: true,
            ..shm_person(ilk_id, tenant_id, "complete")
        }
    }

    /// The installation's scope, where an ED's own email and a Fluxbee Cloud account's live.
    const INSTALLATION: &str = fluxbee_sdk::INSTALLATION_SCOPE;

    /// One identifier as the identity SHM lists it: of `id_type`, in `scope` (`INSTALLATION`, or a
    /// tenant's id), as a registration wrote it.
    fn shm_identifier(id_type: &str, identifier: &str, scope: &str) -> PersonIdentifier {
        PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: scope.to_string(),
            source: fluxbee_sdk::IDENTIFIER_SOURCE_REGISTRATION.to_string(),
            written_at_ms: 1_765_700_000_000,
        }
    }

    /// The identity SHM as plain data: its directory (the ILKs, the channels nodes connect, each
    /// ILK's identifiers and the ILKs merged into others). `resolve` answers as the region's
    /// strict reader does: the SDK's own lookup over the directory, the identifier by its type's
    /// rule and its letters' case ignored, and an identifier no key can be refused as an input.
    #[derive(Default)]
    struct FakeIdentityShm {
        directory: IdentityDirectory,
    }

    impl FakeIdentityShm {
        /// With `ilk`, holding `identifiers`.
        fn with(mut self, ilk: IdentityIlkOption, identifiers: Vec<PersonIdentifier>) -> Self {
            if !identifiers.is_empty() {
                self.directory
                    .identifiers
                    .insert(ilk.ilk_id.to_ascii_lowercase(), identifiers);
            }
            self.directory.ilks.push(ilk);
            self
        }

        /// With an ILK merged into another: `old` answers `stays`, and has no record.
        fn with_alias(mut self, old: &str, stays: &str) -> Self {
            self.directory.aliases.insert(old, stays);
            self
        }
    }

    impl IdentityShm for FakeIdentityShm {
        fn resolve(
            &self,
            id_type: &str,
            identifier: &str,
            scope: &str,
        ) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
            if fluxbee_sdk::canonical_identifier(id_type, identifier).is_none() {
                return Err(IdentityShmError::InvalidLookupInput);
            }
            Ok(self.directory.holder(id_type, identifier, scope).cloned())
        }

        fn directory(&self) -> Result<IdentityDirectory, IdentityShmError> {
            Ok(self.directory.clone())
        }
    }

    /// An identity SHM that cannot be read: every read is an error.
    struct UnreadableIdentityShm;

    impl UnreadableIdentityShm {
        fn error() -> IdentityShmError {
            IdentityShmError::Custom("the region cannot be read".to_string())
        }
    }

    impl IdentityShm for UnreadableIdentityShm {
        fn resolve(
            &self,
            _id_type: &str,
            _identifier: &str,
            _scope: &str,
        ) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
            Err(Self::error())
        }

        fn directory(&self) -> Result<IdentityDirectory, IdentityShmError> {
            Err(Self::error())
        }
    }

    /// Cloud's `get_ilk` by `email`, with `tenant` at the envelope root or none, answered from
    /// `identity`.
    fn get_ilk_by_email_from(
        identity: &FakeIdentityShm,
        email: &str,
        tenant: Option<&str>,
    ) -> Value {
        let tenant = tenant.map(|tenant| json!(tenant));
        shm_read_answer(
            identity,
            &json!({ "email": email }),
            tenant.as_ref(),
            "get_ilk",
        )
    }

    /// The tenant the tests' ED is charged to, another than the one Cloud claims (`TEST_TENANT`).
    const ED_TENANT: &str = "tnt:44444444-4444-4444-8444-444444444444";
    const ED_ILK: &str = "ilk:55555555-5555-4555-8555-555555555555";
    /// The ED's email, its `email` identifier in the installation's scope.
    const ED_EMAIL: &str = "ana.ed@acme.com";
    const ACCOUNT_ILK: &str = "ilk:66666666-6666-4666-8666-666666666666";

    /// An installation with an ED, born with its email, and a Fluxbee Cloud account: each holds
    /// its email in the installation's scope.
    fn an_ed_and_an_account() -> FakeIdentityShm {
        FakeIdentityShm::default()
            .with(
                shm_ed(ED_ILK, ED_TENANT),
                vec![shm_identifier("email", ED_EMAIL, INSTALLATION)],
            )
            .with(
                shm_person(ACCOUNT_ILK, TEST_TENANT, "complete"),
                vec![shm_identifier("email", "bob@acme.com", INSTALLATION)],
            )
    }

    #[test]
    fn a_pending_signup_is_a_temporary_person_holding_an_email_of_the_installation() {
        let person = |ilk_id: &str, status: &str| shm_person(ilk_id, TEST_TENANT, status);
        let shm = FakeIdentityShm::default()
            .with(
                person("ilk:pending", "temporary"),
                vec![shm_identifier("email", "pending@acme.com", INSTALLATION)],
            )
            .with(
                person("ilk:account", "complete"),
                vec![shm_identifier("email", "account@acme.com", INSTALLATION)],
            )
            // Contacts who wrote in: their tenant knows them by what they wrote from.
            .with(
                person("ilk:wrote-by-mail", "temporary"),
                vec![shm_identifier("email", "wrote@acme.com", TEST_TENANT)],
            )
            .with(
                person("ilk:wrote-in", "temporary"),
                vec![shm_identifier("slack", "T0AAA/U0BBB", TEST_TENANT)],
            )
            .with(person("ilk:nameless", "temporary"), Vec::new())
            // One the frontdesk is registering stays what it was: a pending signup, or a contact.
            .with(
                person("ilk:pending-registering", "registering"),
                vec![shm_identifier("email", "taken@acme.com", INSTALLATION)],
            )
            .with(
                person("ilk:wrote-registering", "registering"),
                vec![shm_identifier("email", "bruno@acme.com", TEST_TENANT)],
            );
        let directory = &shm.directory;
        let pending: Vec<&str> = directory
            .ilks
            .iter()
            .filter(|ilk| is_pending_signup(directory, ilk))
            .map(|ilk| ilk.ilk_id.as_str())
            .collect();
        assert_eq!(pending, ["ilk:pending", "ilk:pending-registering"]);

        // Each read says so: by id, in the tenant's list, and by the email itself.
        let by_id = |ilk_id: &str| {
            let answer = shm_read_answer(&shm, &json!({ "ilk_id": ilk_id }), None, "get_ilk");
            answer["result"]["ilk"]["pending_signup"].clone()
        };
        assert_eq!(by_id("ilk:pending"), true);
        assert_eq!(by_id("ilk:account"), false);
        assert_eq!(by_id("ilk:wrote-by-mail"), false);
        let listed = shm_read_answer(&shm, &json!({}), Some(&json!(TEST_TENANT)), "list_ilks");
        let listed_pending: Vec<&str> = listed["result"]["ilks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|ilk| ilk["pending_signup"] == true)
            .map(|ilk| ilk["ilk_id"].as_str().unwrap())
            .collect();
        assert_eq!(listed_pending, ["ilk:pending", "ilk:pending-registering"]);
        let by_email =
            |email: &str| get_ilk_by_email_from(&shm, email, None)["result"]["ilk"].clone();
        assert_eq!(by_email("pending@acme.com")["pending_signup"], true);
        assert_eq!(by_email("taken@acme.com")["pending_signup"], true);
        assert_eq!(
            by_email("taken@acme.com")["registration_status"],
            "registering"
        );
        assert_eq!(by_email("account@acme.com")["pending_signup"], false);
        // A contact's email is no account's: nobody answers for it in the installation.
        assert_eq!(by_email("wrote@acme.com"), Value::Null);
    }

    /// FINDINGS A-396: the subset marks an ED `virtual: true`, and anyone else `virtual: false`,
    /// always there; in get_ilk by id and in list_ilks.
    #[test]
    fn the_subset_tells_an_ed_from_a_person() {
        assert_eq!(
            ilk_shm_subset(&shm_ed(ED_ILK, ED_TENANT), false),
            json!({
                "ilk_id": ED_ILK, "ilk_type": "human", "registration_status": "complete",
                "tenant_id": ED_TENANT, "display_name": "Ana Executive",
                "pending_signup": false, "virtual": true,
            })
        );
        let person = ilk_shm_subset(&shm_person(ACCOUNT_ILK, TEST_TENANT, "complete"), false);
        assert_eq!(person.get("virtual"), Some(&json!(false)));

        // By id: the ED whatever tenant Cloud claims, as any ILK.
        let shm = an_ed_and_an_account();
        for tenant in [None, Some(json!(TEST_TENANT))] {
            let answer = shm_read_answer(
                &shm,
                &json!({ "ilk_id": ED_ILK }),
                tenant.as_ref(),
                "get_ilk",
            );
            assert_eq!(answer["result"]["exists"], true);
            assert_eq!(answer["result"]["ilk"]["virtual"], true);
        }
        let answer = shm_read_answer(&shm, &json!({ "ilk_id": ACCOUNT_ILK }), None, "get_ilk");
        assert_eq!(answer["result"]["ilk"]["virtual"], false);

        // A tenant's list: what is charged to it, each marked.
        let list = |tenant: &str| {
            shm_read_answer(&shm, &json!({}), Some(&json!(tenant)), "list_ilks")["result"]["ilks"]
                .clone()
        };
        assert_eq!(list(ED_TENANT)[0]["ilk_id"], ED_ILK);
        assert_eq!(list(ED_TENANT)[0]["virtual"], true);
        assert_eq!(list(TEST_TENANT)[0]["ilk_id"], ACCOUNT_ILK);
        assert_eq!(list(TEST_TENANT)[0]["virtual"], false);
    }

    /// A contact merged into a person leaves the tenant's list with its record, which the merge
    /// removes (FINDINGS A-507, docs/ich-and-identifiers-v1.md §11.2); the person stays. By its
    /// id the answer is the person it merged into, under the person's own id.
    #[test]
    fn list_ilks_leaves_out_a_contact_merged_into_a_person() {
        const CONTACT_ILK: &str = "ilk:77777777-7777-4777-8777-777777777777";
        const OTHER_CONTACT_ILK: &str = "ilk:88888888-8888-4888-8888-888888888888";
        let contact = shm_person(CONTACT_ILK, TEST_TENANT, "temporary");
        let other_contact = shm_person(OTHER_CONTACT_ILK, TEST_TENANT, "temporary");
        let listed = |shm: &FakeIdentityShm| {
            let answer = shm_read_answer(shm, &json!({}), Some(&json!(TEST_TENANT)), "list_ilks");
            assert_eq!(answer["status"], "ok");
            let ids: Vec<String> = answer["result"]["ilks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|ilk| ilk["ilk_id"].as_str().unwrap().to_string())
                .collect();
            assert_eq!(answer["result"]["count"], json!(ids.len()));
            ids
        };

        // Before the merge: the person and both contacts.
        let before = an_ed_and_an_account()
            .with(contact, Vec::new())
            .with(other_contact.clone(), Vec::new());
        assert_eq!(
            listed(&before),
            vec![ACCOUNT_ILK, CONTACT_ILK, OTHER_CONTACT_ILK]
        );

        // Merged: the person and the contact nobody merged. The merged contact has no record,
        // only its alias.
        let after = an_ed_and_an_account()
            .with(other_contact, Vec::new())
            .with_alias(CONTACT_ILK, ACCOUNT_ILK);
        assert_eq!(listed(&after), vec![ACCOUNT_ILK, OTHER_CONTACT_ILK]);

        // By id, the merged contact answers the person, as the person's own id does.
        let by_alias = shm_read_answer(&after, &json!({ "ilk_id": CONTACT_ILK }), None, "get_ilk");
        let by_id = shm_read_answer(&after, &json!({ "ilk_id": ACCOUNT_ILK }), None, "get_ilk");
        assert_eq!(by_alias["result"]["exists"], true);
        assert_eq!(by_alias["result"]["ilk"]["ilk_id"], ACCOUNT_ILK);
        assert_eq!(by_alias, by_id);
        // Before the merge its id was its own record.
        let own = shm_read_answer(&before, &json!({ "ilk_id": CONTACT_ILK }), None, "get_ilk");
        assert_eq!(own["result"]["ilk"]["ilk_id"], CONTACT_ILK);
        assert_eq!(own["result"]["ilk"]["registration_status"], "temporary");
    }

    /// FINDINGS A-394: get_ilk by email finds an ED's email, whatever tenant the ED is charged to
    /// and whatever tenant Cloud names, so Cloud asks before it sends a proof code there.
    #[test]
    fn get_ilk_by_email_finds_an_eds_email() {
        let shm = an_ed_and_an_account();
        let ed = ilk_shm_subset(&shm_ed(ED_ILK, ED_TENANT), false);
        // The address in any letter case, as Cloud has it.
        for tenant in [None, Some(TEST_TENANT), Some(ED_TENANT)] {
            assert_eq!(
                get_ilk_by_email_from(&shm, " Ana.ED@Acme.com ", tenant),
                json!({ "status": "ok", "op": "get_ilk",
                        "result": { "exists": true, "ilk": ed } }),
                "{tenant:?}"
            );
        }
        // A tenant named is still checked first: a malformed or the root one never reads as
        // absent.
        let refused = shm_read_answer(
            &shm,
            &json!({ "email": ED_EMAIL }),
            Some(&json!(7)),
            "get_ilk",
        );
        assert_eq!(refused["status"], "error");
        assert_eq!(refused["error_code"], "INVALID_REQUEST");
        let refused =
            get_ilk_by_email_from(&shm, ED_EMAIL, Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID));
        assert_eq!(refused["error_code"], "TENANT_ROOT_PROTECTED");

        // An ED's email names no account: `get_ilk_details` by email selects nobody with it.
        assert_eq!(account_by_email(&shm, ED_EMAIL).expect("the read"), None);
    }

    /// A Fluxbee Cloud account's email: the account in the installation's scope, whatever tenant
    /// Cloud names, which changes nothing in the answer.
    #[test]
    fn get_ilk_by_email_answers_the_installation_wide_account() {
        let shm = an_ed_and_an_account();
        let person = shm_person(ACCOUNT_ILK, TEST_TENANT, "complete");
        let account = ilk_shm_subset(&person, false);
        assert_eq!(account["virtual"], false);
        for tenant in [None, Some(TEST_TENANT), Some(ED_TENANT)] {
            assert_eq!(
                get_ilk_by_email_from(&shm, "BOB@acme.com", tenant)["result"],
                json!({ "exists": true, "ilk": account }),
                "{tenant:?}"
            );
        }

        // The same probe selects the account for `get_ilk_details` by email.
        assert_eq!(
            account_by_email(&shm, " BOB@acme.com ").expect("the read"),
            Some(person)
        );
    }

    /// FINDINGS A-399: one identity at most. An email a tenant knows someone by (a contact who
    /// wrote in, a person's other email) lives in that tenant's scope and is no account: neither
    /// the tenant Cloud names nor a scan of every scope finds it, and no answer lists `matches`.
    /// The root tenant's scope is a tenant's as any other, never the installation's.
    #[test]
    fn get_ilk_by_email_finds_no_account_in_a_tenants_scope() {
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let first = shm_person(
            "ilk:77777777-7777-4777-8777-777777777777",
            TEST_TENANT,
            "complete",
        );
        let second = shm_person(
            "ilk:88888888-8888-4888-8888-888888888888",
            ED_TENANT,
            "complete",
        );
        // A contact who wrote to an IO of the root tenant.
        let third = shm_person(
            "ilk:99999999-9999-4999-8999-999999999999",
            root,
            "temporary",
        );
        let shm = FakeIdentityShm::default()
            .with(
                first,
                vec![shm_identifier("email", "old@acme.com", TEST_TENANT)],
            )
            .with(
                second,
                vec![shm_identifier("email", "old@acme.com", ED_TENANT)],
            )
            .with(third, vec![shm_identifier("email", "wrote@acme.com", root)]);
        for email in ["old@acme.com", "wrote@acme.com"] {
            for tenant in [None, Some(TEST_TENANT), Some(ED_TENANT)] {
                assert_eq!(
                    get_ilk_by_email_from(&shm, email, tenant)["result"],
                    json!({ "exists": false, "ilk": null }),
                    "{email} {tenant:?}"
                );
            }
            assert_eq!(account_by_email(&shm, email).expect("the read"), None);
        }
    }

    #[test]
    fn get_ilk_by_an_unknown_email_does_not_exist() {
        let shm = an_ed_and_an_account();
        // An email nobody holds, and one longer than any identifier: it names nobody, and is no
        // region that cannot be read.
        let too_long = format!("{}@acme.com", "a".repeat(300));
        for email in ["nobody@acme.com", too_long.as_str()] {
            for tenant in [None, Some(TEST_TENANT)] {
                assert_eq!(
                    get_ilk_by_email_from(&shm, email, tenant),
                    json!({ "status": "ok", "op": "get_ilk",
                            "result": { "exists": false, "ilk": null } }),
                    "{tenant:?}"
                );
            }
            assert_eq!(account_by_email(&shm, email).expect("the read"), None);
        }
    }

    /// A region SY.cloud cannot read is `IDENTITY_SHM_UNAVAILABLE` in every read, never "it does
    /// not exist": by id, by email, and a tenant's list.
    #[test]
    fn an_unreadable_identity_shm_is_never_nobody() {
        let shm = UnreadableIdentityShm;
        let by_id = shm_read_answer(&shm, &json!({ "ilk_id": ACCOUNT_ILK }), None, "get_ilk");
        let by_email = shm_read_answer(&shm, &json!({ "email": "bob@acme.com" }), None, "get_ilk");
        let listed = shm_read_answer(&shm, &json!({}), Some(&json!(TEST_TENANT)), "list_ilks");
        for answer in [by_id, by_email, listed] {
            assert_eq!(answer["status"], "error", "{answer}");
            assert_eq!(answer["error_code"], "IDENTITY_SHM_UNAVAILABLE", "{answer}");
            assert!(answer.get("result").is_none(), "{answer}");
        }
        // And `get_ilk_details` by email selects nobody from it: the read's error.
        assert!(account_by_email(&shm, "bob@acme.com").is_err());
    }

    const TEST_TENANT: &str = "tnt:11111111-1111-4111-8111-111111111111";
    /// The temporary ILK SY.identity gives the person in the tests through the handler.
    const TEST_TEMP_ILK: &str = "ilk:33333333-3333-4333-8333-333333333333";

    /// An SY.cloud whose router is the test: the SDK's in-process harness, with the receive loop's
    /// routes, on its defaults. The test plays SY.identity, SY.admin and the frontdesk.
    fn sy_cloud_on_a_test_router() -> (Arc<RuntimeState>, fluxbee_sdk::RouterDispatcherTestHarness)
    {
        sy_cloud_on_a_test_router_with(ConfigStore::open(
            NODE,
            Path::new("/nonexistent/sy-cloud-tests"),
            CloudConfig,
        ))
    }

    /// The same, with `config`.
    fn sy_cloud_on_a_test_router_with(
        config: ConfigStore,
    ) -> (Arc<RuntimeState>, fluxbee_sdk::RouterDispatcherTestHarness) {
        let (dispatcher, router) = fluxbee_sdk::RouterDispatcherTestHarness::new(
            NODE,
            cloud_route_profile().expect("the routes"),
        );
        let state = Arc::new(RuntimeState {
            node: Node::of(&SyNode::on_hive(NODE_BASE_NAME, "motherbee")),
            own_ich: fluxbee_sdk::stable_ich_id(DOOR_CHANNEL_TYPE, DOOR_OUTSIDE_NAME)
                .expect("the door's ICH"),
            config,
            dispatcher,
        });
        (state, router)
    }

    /// A peer's answer to one of SY.cloud's requests: the same trace, back to SY.cloud.
    fn answer_to(request: &Message, msg_type: &str, msg: Option<&str>, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-peer".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast(request.routing.src.clone()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: msg_type.to_string(),
                msg: msg.map(ToString::to_string),
                ..Meta::default()
            },
            payload,
        }
    }

    /// One `register_human` through the handler: the test answers SY.identity's ILK_PROVISION with
    /// a new temporary person, then the handoff with `frontdesk_answer`, and gives Cloud's answer.
    async fn register_human_answered_by(frontdesk_answer: Value) -> Value {
        register_human_answered_with(move |handoff| {
            answer_to(handoff, USER_KIND, None, frontdesk_answer)
        })
        .await
    }

    /// Cloud's `register_human` of one person, as the edge hands it to SY.cloud.
    fn register_human_request() -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-edge".to_string(),
                src_l2_name: Some("SY.edge@ingress1".to_string()),
                dst: Destination::Unicast("SY.cloud@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-of-the-cloud-request".to_string(),
            },
            meta: Meta {
                msg_type: CLOUD_INBOUND_FAMILY.to_string(),
                ..Meta::default()
            },
            payload: json!({
                "op": "register_human", "tenant_id": TEST_TENANT, "request_id": "req-a293",
                "params": {
                    "type": "frontdesk_handoff", "schema_version": 1,
                    "operation": "complete_registration",
                    "subject": {"display_name": "Juan Perez", "email": "juan@acme.com"}
                }
            }),
        }
    }

    /// The same, with the handoff answered by the message `answer` makes of it: the frontdesk's,
    /// or the router's in its place.
    async fn register_human_answered_with(answer: impl FnOnce(&Message) -> Message) -> Value {
        let (state, mut router) = sy_cloud_on_a_test_router();
        let sender = state.dispatcher.sender_snapshot();
        let request = register_human_request();
        let peers = async {
            let provision = router
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("SY.cloud provisions the person first");
            assert_eq!(
                provision.meta.msg.as_deref(),
                Some(fluxbee_sdk::MSG_ILK_PROVISION)
            );
            // A Fluxbee Cloud signup: the person's email, an `email` identifier in the
            // installation's scope, charged to the tenant Cloud names (SY.identity's
            // `provision_signup`).
            assert_eq!(
                provision.payload,
                json!({"type": "email", "identifier": "juan@acme.com", "scope": "installation",
                       "tenant_id": TEST_TENANT, "ilk_type": "human"})
            );
            router
                .inject(answer_to(
                    &provision,
                    SYSTEM_KIND,
                    Some(fluxbee_sdk::MSG_ILK_PROVISION_RESPONSE),
                    json!({"status": "ok", "ilk_id": TEST_TEMP_ILK, "created": true,
                           "registration_status": "temporary", "tenant_id": TEST_TENANT}),
                ))
                .await
                .expect("SY.identity answers");
            let handoff = router
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("then SY.cloud hands the person to the frontdesk");
            assert_eq!(handoff.meta.msg.as_deref(), Some(FRONTDESK_HANDOFF_MSG));
            assert!(matches!(
                &handoff.routing.dst,
                Destination::Unicast(target) if target == DEFAULT_FRONTDESK_TARGET
            ));
            // The frontdesk runs it as a handoff, by gov-common's own reading (FINDINGS A-293): a
            // `user` message with its mark and shape.
            assert_eq!(handoff.meta.msg_type, USER_KIND);
            assert!(gov_common::frontdesk_contract::parse_frontdesk_handoff(
                handoff.meta.msg.as_deref(),
                &handoff.payload
            )
            .is_some());
            // From SY.cloud, the sender the frontdesk admits by its exact name (docs/io-to-sy-v1.md).
            assert!(
                gov_common::frontdesk_contract::frontdesk_handoff_sender_allowed(Some(
                    state.node.name.as_str()
                ))
            );
            router
                .inject(answer(&handoff))
                .await
                .expect("the handoff is answered");
        };
        let (answer, ()) = tokio::join!(handle_register_human(&sender, &state, &request), peers);
        answer
    }

    /// SY.cloud's door as SY.identity takes it (docs/ich-and-identifiers-v1.md §5, §11.1): the
    /// channel of `(cloud, door)` written on SY.cloud's own system ILK with ILK_ADD_CHANNEL, with
    /// no address and no tenant, in that one message: a channel has no switch (§5.7). Its ICH id
    /// is the one a Cloud request arrives on (`authorize_cloud_message`).
    #[tokio::test]
    async fn the_door_is_written_on_the_own_ilk_in_one_message() {
        let (state, mut router) = sy_cloud_on_a_test_router();
        let own_ilk = fluxbee_sdk::deterministic_system_ilk_id(NODE);
        let door = state.own_ich.clone();
        let identity = async {
            let add = router
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("SY.cloud writes its channel first");
            assert_eq!(add.meta.msg_type, SYSTEM_KIND);
            assert_eq!(
                add.meta.msg.as_deref(),
                Some(fluxbee_sdk::MSG_ILK_ADD_CHANNEL)
            );
            assert!(matches!(
                &add.routing.dst,
                Destination::Unicast(target) if target == &state.node.identity_target
            ));
            // Exactly these: SY.identity refuses a field it does not know.
            assert_eq!(
                add.payload,
                json!({"ilk_id": own_ilk, "ich_id": door, "channel_type": "cloud"})
            );
            router
                .inject(answer_to(
                    &add,
                    SYSTEM_KIND,
                    Some("ILK_ADD_CHANNEL_RESPONSE"),
                    json!({"status": "ok", "ilk_id": own_ilk, "ich_id": door, "node": NODE}),
                ))
                .await
                .expect("SY.identity answers");
        };
        let (ensured, ()) = tokio::join!(
            ensure_own_channel(&state.dispatcher, &state.node.identity_target, &own_ilk),
            identity
        );
        assert_eq!(ensured.as_deref(), Ok(door.as_str()));
        // Nothing follows the add: no second message turns the door on.
        assert!(
            router
                .next_outgoing_within(Duration::from_millis(200))
                .await
                .is_none(),
            "the door is written in one message"
        );

        // A door one SY.identity refuses is an error that names its code.

        let identity = async {
            let add = router
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("SY.cloud writes its channel");
            router
                .inject(answer_to(
                    &add,
                    SYSTEM_KIND,
                    Some("ILK_ADD_CHANNEL_RESPONSE"),
                    json!({"status": "error", "error_code": "NOT_ITS_CHANNEL",
                           "message": "a node writes a channel on its own ILK, or on the ED \
                                       its ILK works for as its channel"}),
                ))
                .await
                .expect("SY.identity refuses");
        };
        let (refused, ()) = tokio::join!(
            ensure_own_channel(&state.dispatcher, &state.node.identity_target, &own_ilk),
            identity
        );
        assert_eq!(
            refused.unwrap_err(),
            "ensure_own_ich failed: other: ILK_ADD_CHANNEL rejected: NOT_ITS_CHANNEL"
        );
    }

    /// FINDINGS A-378, through the handler: SY.identity refuses the signup of a Digital
    /// Executive's email with ADDRESS_TAKEN, and Cloud gets that code, where it got
    /// IDENTITY_UNAVAILABLE, a code it sends the request again on. Nobody is handed to the
    /// frontdesk.
    #[tokio::test]
    async fn an_eds_email_reaches_cloud_as_address_taken() {
        let (state, mut router) = sy_cloud_on_a_test_router();
        let sender = state.dispatcher.sender_snapshot();
        let request = register_human_request();
        let identity = async {
            let provision = router
                .next_outgoing_within(Duration::from_secs(5))
                .await
                .expect("SY.cloud provisions the person first");
            assert_eq!(
                provision.meta.msg.as_deref(),
                Some(fluxbee_sdk::MSG_ILK_PROVISION)
            );
            router
                .inject(answer_to(
                    &provision,
                    SYSTEM_KIND,
                    Some(fluxbee_sdk::MSG_ILK_PROVISION_RESPONSE),
                    json!({"status": "error", "error_code": "ADDRESS_TAKEN",
                           "message": "another ILK holds the identifier in the installation's scope"}),
                ))
                .await
                .expect("SY.identity refuses");
        };
        let (answer, ()) = tokio::join!(handle_register_human(&sender, &state, &request), identity);
        assert_eq!(answer["status"], "error");
        assert_eq!(answer["error_code"], "ADDRESS_TAKEN");
        assert_eq!(
            answer["error_detail"],
            "SY.identity refused the account: ADDRESS_TAKEN: another ILK holds the identifier in \
             the installation's scope"
        );
        assert!(
            router
                .next_outgoing_within(Duration::from_millis(200))
                .await
                .is_none(),
            "no handoff to the frontdesk"
        );
    }

    /// FINDINGS A-293, through the handler: an error the frontdesk sends in place of its verdict
    /// reaches Cloud by its `retryable`. A frontdesk too busy to run the handoff (the AI runtime's
    /// `ai_runtime_busy`: retryable, nothing run) is FRONTDESK_UNAVAILABLE, the code Cloud sends the
    /// request again on, where it was FRONTDESK_REJECTED, a final refusal; a handler that failed
    /// (`ai_runtime_error`, not retryable) stays FRONTDESK_REJECTED. Both keep the person's ILK and
    /// name the frontdesk's code, and the frontdesk's verdict is relayed as before.
    #[tokio::test]
    async fn a_frontdesk_error_reaches_cloud_by_its_retryable() {
        let busy = register_human_answered_by(json!({
            "type": "error",
            "code": "ai_runtime_busy",
            "message": "The AI runtime is busy: its 4 model workers are all taken and 128 more \
                        messages wait for them. This message was not run; send it again later.",
            "retryable": true
        }))
        .await;
        assert_eq!(busy["status"], "error");
        assert_eq!(busy["op"], "register_human");
        assert_eq!(busy["error_code"], "FRONTDESK_UNAVAILABLE");
        assert_eq!(busy["ilk_id"], TEST_TEMP_ILK);
        assert!(
            busy["error_detail"]
                .as_str()
                .is_some_and(|detail| detail.starts_with("ai_runtime_busy: The AI runtime is busy")),
            "{busy}"
        );

        let failed = register_human_answered_by(json!({
            "type": "error",
            "code": "ai_runtime_error",
            "message": "The AI runtime failed while processing this message.",
            "retryable": false
        }))
        .await;
        assert_eq!(failed["status"], "error");
        assert_eq!(failed["error_code"], "FRONTDESK_REJECTED");
        assert_eq!(failed["ilk_id"], TEST_TEMP_ILK);
        assert_eq!(
            failed["error_detail"],
            "ai_runtime_error: The AI runtime failed while processing this message."
        );

        let registered = register_human_answered_by(json!({
            "type": "text",
            "content": json!({
                "success": true,
                "human_message": "Registration completed successfully.",
                "ilk_id": TEST_TEMP_ILK,
                "merged": false
            })
            .to_string()
        }))
        .await;
        assert_eq!(registered["status"], "ok");
        assert_eq!(registered["registration_status"], "complete");
        assert_eq!(registered["ilk_id"], TEST_TEMP_ILK);
    }

    /// FINDINGS A-293, through the handler: the handoff answered by neither the frontdesk's verdict
    /// nor its error. A reply that is neither is INVALID_FRONTDESK_RESPONSE; the router's
    /// UNREACHABLE in its place (the frontdesk down, or its link full) is FRONTDESK_UNAVAILABLE at
    /// once, as a frontdesk that does not answer within the 20 s. Neither names the person
    /// (docs/io-cloud-api.md §5.2).
    #[tokio::test]
    async fn a_handoff_answered_by_no_verdict_and_no_error() {
        let not_a_verdict =
            register_human_answered_by(json!({"type": "text", "content": "not a verdict"})).await;
        assert_eq!(not_a_verdict["status"], "error");
        assert_eq!(not_a_verdict["error_code"], "INVALID_FRONTDESK_RESPONSE");
        assert!(not_a_verdict.get("ilk_id").is_none(), "{not_a_verdict}");

        let unreachable = register_human_answered_with(|handoff| {
            answer_to(
                handoff,
                SYSTEM_KIND,
                Some(MSG_UNREACHABLE),
                json!({"original_dst": DEFAULT_FRONTDESK_TARGET, "reason": "NODE_NOT_FOUND"}),
            )
        })
        .await;
        assert_eq!(unreachable["status"], "error");
        assert_eq!(unreachable["error_code"], "FRONTDESK_UNAVAILABLE");
        assert!(unreachable.get("ilk_id").is_none(), "{unreachable}");
        // From the router's answer, not from the 20 s running out.
        assert!(
            unreachable["error_detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("reason=NODE_NOT_FOUND")),
            "{unreachable}"
        );
    }

    /// FINDINGS A-293: only the frontdesk's own `retryable: true` makes an error one to send again;
    /// an error that does not say so is final, as every error was before.
    #[test]
    fn only_an_error_the_frontdesk_marks_retryable_is_unavailable() {
        // The frontdesk's error with this `retryable`, or none when it is absent.
        let code = |retryable: Option<Value>| {
            let mut error =
                json!({"type": "error", "code": "provider_unreachable", "message": "m"});
            if let Some(retryable) = retryable {
                error["retryable"] = retryable;
            }
            frontdesk_error_reply(TEST_TEMP_ILK, &error)["error_code"].clone()
        };
        assert_eq!(code(Some(json!(true))), "FRONTDESK_UNAVAILABLE");
        for not_retryable in [
            Some(json!(false)),
            None,
            Some(json!("true")),
            Some(Value::Null),
        ] {
            assert_eq!(
                code(not_retryable.clone()),
                "FRONTDESK_REJECTED",
                "{not_retryable:?}"
            );
        }
        // With neither a code nor a message, the detail still says what happened.
        let bare = json!({"type": "error", "retryable": true});
        let bare = frontdesk_error_reply(TEST_TEMP_ILK, &bare);
        assert_eq!(bare["error_detail"], "the frontdesk answered with an error");
        assert_eq!(bare["ilk_id"], TEST_TEMP_ILK);
    }

    /// `issue_exposure_link` through the relay, the test playing SY.admin (docs/io-cloud-api.md
    /// §5.8): one command, the action of the op's own name with its own fields, on the motherbee;
    /// the hive's answer reaches Cloud untouched, its url included; an error comes back as its code
    /// and text, so Cloud matches on the code.
    #[tokio::test]
    async fn an_exposure_op_relays_its_own_fields_and_the_hive_s_answer() {
        let link = json!({
            "exposure_id": EXPOSURE_ID,
            "url": "https://shop.hive-k3m9x7q2.fluxbee.ai/.fluxbee/enter?code=L1.x",
            "expires_at": 1_763_121_720u64, "link_id": "0123456789abcdef",
        });
        let unavailable = json!({
            "status": "error", "action": "issue_exposure_link", "request_id": "req-link",
            "payload": {"retryable": true}, "error_code": "IO_WEB_UNAVAILABLE",
            "error_detail": "SY.web did not answer",
        });
        for (answer, cloud_sees) in [
            (
                json!({"status": "ok", "action": "issue_exposure_link", "request_id": "req-link",
                       "payload": link}),
                json!({"status": "ok", "op": "issue_exposure_link", "request_id": "req-link",
                       "result": link}),
            ),
            (
                unavailable,
                json!({"status": "error", "op": "issue_exposure_link", "request_id": "req-link",
                       "error_code": "IO_WEB_UNAVAILABLE", "error_detail": "SY.web did not answer"}),
            ),
        ] {
            let (state, mut router) = sy_cloud_on_a_test_router();
            let request = json!({
                "op": "issue_exposure_link", "request_id": "req-link",
                "params": {"exposure_id": EXPOSURE_ID, "duration_s": 600},
            });
            let admin = async {
                let command = router
                    .next_outgoing_within(Duration::from_secs(5))
                    .await
                    .expect("SY.cloud asks SY.admin");
                assert_eq!(
                    command.meta.msg.as_deref(),
                    Some(fluxbee_sdk::MSG_ADMIN_COMMAND)
                );
                assert!(matches!(
                    &command.routing.dst,
                    Destination::Unicast(target) if target == "SY.admin@motherbee"
                ));
                assert_eq!(command.payload["action"], "issue_exposure_link");
                assert_eq!(command.payload["target"], "motherbee");
                assert_eq!(
                    command.payload["params"],
                    json!({"exposure_id": EXPOSURE_ID})
                );
                router
                    .inject(answer_to(
                        &command,
                        fluxbee_sdk::ADMIN_KIND,
                        Some(fluxbee_sdk::MSG_ADMIN_COMMAND_RESPONSE),
                        answer,
                    ))
                    .await
                    .expect("SY.admin answers");
            };
            let (seen, ()) = tokio::join!(
                dispatch_cloud_op(
                    &state.dispatcher,
                    &state.node.admin_target,
                    &state.node.hive_id,
                    &request
                ),
                admin
            );
            assert_eq!(seen, cloud_sees);
        }
    }

    /// A numeric envelope tenant on each exposure op, through the relay: refused with
    /// INVALID_REQUEST at once, and no ADMIN_COMMAND leaves SY.cloud. The tenant is read by its
    /// presence (`envelope_tenant`); read as absent, the op would go to SY.admin, which the test
    /// never answers.
    #[tokio::test]
    async fn a_numeric_envelope_tenant_on_an_exposure_op_never_reaches_sy_admin() {
        let (state, mut router) = sy_cloud_on_a_test_router();
        for op in EXPOSURE_OPS {
            let request = json!({"op": op, "tenant_id": 5, "params": exposure_op_fields(op)});
            let answer = timeout(
                Duration::from_secs(3),
                dispatch_cloud_op(
                    &state.dispatcher,
                    &state.node.admin_target,
                    &state.node.hive_id,
                    &request,
                ),
            )
            .await
            .unwrap_or_else(|_| panic!("{op}: SY.cloud answers at once, asking SY.admin nothing"));
            assert_eq!(answer["status"], "error", "{op}");
            assert_eq!(answer["error_code"], "INVALID_REQUEST", "{op}");
            assert!(
                router
                    .next_outgoing_within(Duration::from_millis(200))
                    .await
                    .is_none(),
                "{op}: no ADMIN_COMMAND leaves SY.cloud"
            );
        }
    }
}
