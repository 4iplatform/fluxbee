//! io.imap's control plane: io-common's, over the SDK's single config (`config.json` in the node's
//! directory), as io.wapp and io.slack run it: `PING`, `STATUS`, `CONFIG_GET`, `CONFIG_SET` (replace
//! only, checked by [`crate::config::IoImapAdapterConfigContract`]), and `NODE_STATUS_GET` with the
//! node's extensions ([`crate::status`]).

use fluxbee_sdk::node_config::NodeConfigSetPayload;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, MSG_NODE_STATUS_GET,
    MSG_NODE_STATUS_GET_RESPONSE, SYSTEM_KIND,
};
use io_common::io_adapter_config::{
    apply_adapter_config_replace, build_io_adapter_contract_payload, IoAdapterConfigContract,
};
use io_common::io_control_plane::{
    build_io_config_get_response_payload, build_io_config_response_message,
    build_io_config_set_error_payload, build_io_config_set_ok_payload,
    ensure_config_version_advances, parse_and_validate_io_control_plane_request, IoConfigSource,
    IoControlPlaneErrorInfo, IoControlPlaneRequest, IoControlPlaneState, IoNodeLifecycleState,
};
use io_common::io_control_plane_logging::{
    log_config_get_served, log_config_set_applied, log_config_set_persist_error,
    log_config_set_stale_rejected, log_control_plane_request_rejected,
};
use io_common::io_control_plane_metrics::IoControlPlaneMetrics;
use io_common::io_control_plane_store::persist_io_control_plane_state;
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::status::StatusView;

/// Whether `message` asks for the node's status.
pub fn is_node_status_request(message: &Message) -> bool {
    is_system_kind(&message.meta.msg_type)
        && message.meta.msg.as_deref() == Some(MSG_NODE_STATUS_GET)
}

/// `NODE_STATUS_GET`'s answer to whoever asked, on its trace.
pub fn node_status_reply(own_uuid: &str, request: &Message, payload: Value) -> Message {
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
        payload,
    }
}

/// What a control-plane message asked, answered.
pub struct ControlAnswer {
    pub reply: Message,
    /// A `CONFIG_SET` applied a new config.
    pub config_applied: bool,
}

/// The answer to a control-plane message (`PING`, `STATUS`, `CONFIG_GET`, `CONFIG_SET`); None
/// for any other.
pub async fn handle_control_plane(
    message: &Message,
    node_name: &str,
    control_src: &str,
    control_plane: &RwLock<IoControlPlaneState>,
    metrics: &IoControlPlaneMetrics,
    contract: &dyn IoAdapterConfigContract,
    status: &StatusView,
) -> Option<ControlAnswer> {
    if !is_system_kind(&message.meta.msg_type) {
        return None;
    }
    let command = message.meta.msg.as_deref().unwrap_or_default();
    if command.eq_ignore_ascii_case("PING") {
        let state = control_plane.read().await.clone();
        let payload = json!({
            "ok": true, "node_name": node_name, "state": state.current_state.as_str(),
        });
        return Some(ControlAnswer {
            reply: system_reply(message, control_src, "PONG", payload),
            config_applied: false,
        });
    }
    if command.eq_ignore_ascii_case("STATUS") {
        let state = control_plane.read().await.clone();
        let mut payload = json!({
            "ok": true,
            "node_name": node_name,
            "state": state.current_state.as_str(),
            "config_source": state.config_source.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "last_error": state.last_error,
            "metrics": {"control_plane": metrics.snapshot()},
        });
        status.add_to_status(&mut payload);
        return Some(ControlAnswer {
            reply: system_reply(message, control_src, "STATUS_RESPONSE", payload),
            config_applied: false,
        });
    }
    if !command.eq_ignore_ascii_case("CONFIG_GET") && !command.eq_ignore_ascii_case("CONFIG_SET") {
        return None;
    }

    let mut config_applied = false;
    let payload = match parse_and_validate_io_control_plane_request(message, node_name) {
        Ok(IoControlPlaneRequest::Get(_)) => {
            let state = control_plane.read().await.clone();
            let redacted = redact_state(&state, contract);
            log_config_get_served(message.routing.trace_id.as_str(), node_name, &redacted);
            build_io_config_get_response_payload(
                node_name,
                &redacted,
                build_io_adapter_contract_payload(contract, state.effective_config.as_ref()),
            )
        }
        Ok(IoControlPlaneRequest::Set(set)) => {
            let (payload, applied) =
                apply_config_set(&set, node_name, control_plane, metrics, contract).await;
            config_applied = applied;
            payload
        }
        Err(error) => {
            let state = control_plane.read().await.clone();
            let redacted = redact_state(&state, contract);
            let text = error.to_string();
            log_control_plane_request_rejected(
                message.routing.trace_id.as_str(),
                node_name,
                error.code(),
                text.as_str(),
            );
            build_io_config_set_error_payload(node_name, &redacted, error.code(), text)
        }
    };
    let mut reply = build_io_config_response_message(message, payload);
    reply.routing.src = control_src.to_string();
    Some(ControlAnswer {
        reply,
        config_applied,
    })
}

/// A `CONFIG_SET` applied: a newer version, a config the contract takes, written to the node's
/// `config.json`. Its answer, and whether it applied.
async fn apply_config_set(
    set: &NodeConfigSetPayload,
    node_name: &str,
    control_plane: &RwLock<IoControlPlaneState>,
    metrics: &IoControlPlaneMetrics,
    contract: &dyn IoAdapterConfigContract,
) -> (Value, bool) {
    let mut state = control_plane.write().await;
    if let Err(error) = ensure_config_version_advances(set.config_version, state.config_version) {
        log_config_set_stale_rejected(node_name, set.config_version, state.config_version);
        metrics.record_config_set_error(
            state.current_state.as_str(),
            state.config_version,
            "stale_config",
        );
        let redacted = redact_state(&state, contract);
        return (
            build_io_config_set_error_payload(
                node_name,
                &redacted,
                "stale_config",
                error.to_string(),
            ),
            false,
        );
    }
    let candidate = match apply_adapter_config_replace(contract, &set.config) {
        Ok(candidate) => candidate,
        Err(error) => {
            state.current_state = IoNodeLifecycleState::FailedConfig;
            state.last_error = Some(IoControlPlaneErrorInfo {
                code: error.code().to_string(),
                message: error.to_string(),
            });
            metrics.record_config_set_error(
                state.current_state.as_str(),
                state.config_version,
                error.code(),
            );
            let redacted = redact_state(&state, contract);
            return (
                build_io_config_set_error_payload(
                    node_name,
                    &redacted,
                    error.code(),
                    error.to_string(),
                ),
                false,
            );
        }
    };
    let previous_version = state.config_version;
    state.current_state = IoNodeLifecycleState::Configured;
    state.config_source = IoConfigSource::Dynamic;
    state.schema_version = set.schema_version;
    state.config_version = set.config_version;
    state.effective_config = Some(candidate);
    state.last_error = None;
    if let Err(error) = persist_io_control_plane_state(node_name, &state) {
        let code = "persist_failed";
        let message = error.to_string();
        state.last_error = Some(IoControlPlaneErrorInfo {
            code: code.to_string(),
            message: message.clone(),
        });
        log_config_set_persist_error(node_name, set.schema_version, set.config_version, &message);
        metrics.record_config_set_error(state.current_state.as_str(), previous_version, code);
        let redacted = redact_state(&state, contract);
        return (
            build_io_config_set_error_payload(node_name, &redacted, code, message),
            true,
        );
    }
    metrics.record_config_set_ok(state.current_state.as_str(), state.config_version);
    log_config_set_applied(
        node_name,
        set.schema_version,
        set.config_version,
        &[],
        &[],
        &[],
    );
    let redacted = redact_state(&state, contract);
    (build_io_config_set_ok_payload(node_name, &redacted), true)
}

fn redact_state(
    state: &IoControlPlaneState,
    contract: &dyn IoAdapterConfigContract,
) -> IoControlPlaneState {
    let mut redacted = state.clone();
    redacted.effective_config = redacted
        .effective_config
        .as_ref()
        .map(|effective| contract.redact_effective_config(effective));
    redacted
}

fn system_reply(incoming: &Message, control_src: &str, response: &str, payload: Value) -> Message {
    let dst = if incoming.routing.src.trim().is_empty() {
        Destination::Broadcast
    } else {
        Destination::Unicast(incoming.routing.src.clone())
    };
    Message {
        routing: Routing {
            src: control_src.to_string(),
            src_l2_name: None,
            dst,
            ttl: incoming.routing.ttl.max(1),
            trace_id: incoming.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(response.to_string()),
            ..Meta::default()
        },
        payload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::node_status_payload;
    use io_common::connection_status::{ConnectionState, ConnectionStatus};

    fn request(msg: &str) -> Message {
        Message {
            routing: Routing {
                src: "uuid-orchestrator".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast("uuid-io".to_string()),
                ttl: 16,
                trace_id: "trace-status".to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        }
    }

    #[test]
    fn node_status_is_answered_to_whoever_asked_with_the_extensions() {
        let ask = request(MSG_NODE_STATUS_GET);
        assert!(is_node_status_request(&ask));
        assert!(!is_node_status_request(&request("PING")));
        let view = StatusView::default();
        view.set_imap(ConnectionStatus {
            detail: Some("IMAP: NO [AUTHENTICATIONFAILED]".to_string()),
            ..ConnectionStatus::new(ConnectionState::AuthFailed)
        });
        let reply = node_status_reply(
            "uuid-io",
            &ask,
            node_status_payload(&IoControlPlaneState::default(), &view),
        );
        assert!(matches!(
            reply.routing.dst,
            Destination::Unicast(ref dst) if dst == "uuid-orchestrator"
        ));
        assert_eq!(reply.routing.trace_id, "trace-status");
        assert_eq!(
            reply.meta.msg.as_deref(),
            Some(MSG_NODE_STATUS_GET_RESPONSE)
        );
        assert_eq!(reply.payload["lifecycle_state"], "UNCONFIGURED");
        assert_eq!(
            reply.payload["extensions"]["connection"]["state"],
            "auth_failed"
        );
    }

    #[tokio::test]
    async fn status_and_ping_are_answered_and_other_messages_are_not() {
        let control_plane = RwLock::new(IoControlPlaneState::default());
        let metrics = IoControlPlaneMetrics::with_initial_state("UNCONFIGURED", 0);
        let view = StatusView::default();
        let contract = crate::config::IoImapAdapterConfigContract;
        let answer = handle_control_plane(
            &request("STATUS"),
            "IO.imap.laura@worker1",
            "uuid-io",
            &control_plane,
            &metrics,
            &contract,
            &view,
        )
        .await
        .expect("an answer");
        assert_eq!(answer.reply.meta.msg.as_deref(), Some("STATUS_RESPONSE"));
        assert_eq!(
            answer.reply.payload["extensions"]["connection"]["state"],
            "connecting"
        );
        assert!(!answer.config_applied);

        let mut user = request("PING");
        user.meta.msg_type = "user".to_string();
        assert!(handle_control_plane(
            &user,
            "IO.imap.laura@worker1",
            "uuid-io",
            &control_plane,
            &metrics,
            &contract,
            &view,
        )
        .await
        .is_none());
    }
}
