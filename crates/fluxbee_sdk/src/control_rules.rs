//! The rules of a managed node's control plane: which `system` requests it runs, and from whom, and
//! which messages it never answers. Added from the AI SDK's control plane
//! (`crates/fluxbee_ai_sdk/src/control_plane.rs`, 0.1.141), which keeps its own copy until it is
//! touched. The IO skeleton runs on these (docs/io/io-skeleton-v1.md §4, row 3).

use crate::protocol::{
    is_system_kind, Message, MSG_ANNOUNCE, MSG_CONFIG_GET, MSG_CONFIG_SET, MSG_HELLO,
    MSG_NODE_HELP, MSG_NODE_STATUS_GET, MSG_NOT_TAKEN, MSG_TTL_EXCEEDED, MSG_UNREACHABLE,
    MSG_VAULT_SECRET_CHANGED, MSG_WITHDRAW, PRIMARY_HIVE_ID,
};

/// A liveness probe: the node's name and state.
pub const MSG_PING: &str = "PING";
/// `PING`'s answer.
pub const MSG_PONG: &str = "PONG";
/// The node's state and config versions.
pub const MSG_STATUS: &str = "STATUS";
/// `STATUS`'s answer.
pub const MSG_STATUS_RESPONSE: &str = "STATUS_RESPONSE";
/// The suffix of a node's error answer to a message (`<msg>.error`).
pub const ERROR_MSG_SUFFIX: &str = ".error";

/// What a node's control plane does with a message it got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlRequest {
    /// One of the node's control verbs, as the router's authority gate sees it (a `system` message
    /// with the verb in its own case) and from the node that delivers it: the node runs it.
    Run(&'static str),
    /// One of the node's control verbs, which the node refuses: it is not a `system` message, the
    /// verb is in another case, or its sender does not deliver it. `verb` is the verb in its own
    /// case, `reason` says why.
    Refuse { verb: &'static str, reason: String },
    /// Anything else: no `msg`, or one that is no control verb of the node.
    Other,
}

/// How the node `node_name` takes `msg`, a message of its control plane, when its control verbs are
/// `verbs`. A verb runs only as the router's authority gate sees it: in a `system` message
/// (`is_system_kind`, case-insensitive like the router) with the verb in its own case, which the
/// router delivers only from an origin `policy/system.rego` admits. The same verb as an `admin`
/// message or in another case passes no gate, so it is refused, and so is a verb from a sender that
/// does not deliver it (`control_caller_authorized`).
pub fn control_request(msg: &Message, node_name: &str, verbs: &[&'static str]) -> ControlRequest {
    let Some(name) = msg.meta.msg.as_deref() else {
        return ControlRequest::Other;
    };
    let Some(verb) = verbs
        .iter()
        .copied()
        .find(|verb| verb.eq_ignore_ascii_case(name))
    else {
        return ControlRequest::Other;
    };
    let refuse = |reason: String| ControlRequest::Refuse { verb, reason };
    if !is_system_kind(&msg.meta.msg_type) {
        return refuse(format!(
            "{verb} comes as a system message, not msg_type '{}'",
            msg.meta.msg_type
        ));
    }
    if name != verb {
        return refuse(format!("the verb is {verb}, not '{name}'"));
    }
    let sender = msg.routing.src_l2_name.as_deref();
    if !control_caller_authorized(verb, node_name, sender) {
        return refuse(format!(
            "{} does not send {verb} to {node_name}",
            sender.unwrap_or("a sender without a name")
        ));
    }
    ControlRequest::Run(verb)
}

/// Whether `sender`, the name the router stamps on a message (`routing.src_l2_name`), is the node
/// that delivers `verb` to the node `node_name`:
///
/// - **`CONFIG_GET` and `CONFIG_SET`:** SY.admin@motherbee, which sends them straight to the node on
///   any hive. The router admits no other origin for them (`policy/system.rego` rule 2).
/// - **`NODE_STATUS_GET` and `NODE_HELP`:** the orchestrator of the node's own hive.
/// - **`PING` and `STATUS`:** either of them.
pub fn control_caller_authorized(verb: &str, node_name: &str, sender: Option<&str>) -> bool {
    let Some((role, hive)) = sender.and_then(|sender| sender.trim().split_once('@')) else {
        return false;
    };
    let admin = role == "SY.admin" && hive == PRIMARY_HIVE_ID;
    let own_orchestrator = role == "SY.orchestrator"
        && !hive.is_empty()
        && node_name
            .split_once('@')
            .is_some_and(|(_, node_hive)| node_hive.trim() == hive);
    match verb {
        MSG_CONFIG_GET | MSG_CONFIG_SET => admin,
        MSG_NODE_STATUS_GET | MSG_NODE_HELP => own_orchestrator,
        MSG_PING | MSG_STATUS => admin || own_orchestrator,
        _ => false,
    }
}

/// Whether `msg` is a notice or a reply rather than a request, so it gets no answer: the router made
/// it (it carries no `src_l2_name`, which the router stamps on every message a node sends), as
/// UNREACHABLE and TTL_EXCEEDED, or its name is a notice's or a reply's: HELLO, ANNOUNCE, WITHDRAW,
/// any `*_RESPONSE`, a `NOT_TAKEN` or an error answer (`<msg>.error`). An answer to the router's own
/// notice would go to the router's UUID, which no node has, and the two would bounce it forever
/// (FINDINGS A-112, A-218, A-339).
pub fn is_infrastructure_message(msg: &Message) -> bool {
    let from_a_node = msg
        .routing
        .src_l2_name
        .as_deref()
        .is_some_and(|name| !name.trim().is_empty());
    if !from_a_node {
        return true;
    }
    match msg.meta.msg.as_deref().unwrap_or_default() {
        "" | MSG_HELLO | MSG_ANNOUNCE | MSG_WITHDRAW | MSG_UNREACHABLE | MSG_TTL_EXCEEDED
        | MSG_NOT_TAKEN => true,
        name => name.ends_with("_RESPONSE") || name.ends_with(ERROR_MSG_SUFFIX),
    }
}

/// Whether `msg` is SY.vault's `VAULT_SECRET_CHANGED`, a `system` message so named: the broadcast of
/// a secret's change. It is an event, not a request, and SY.vault takes no answer to it.
pub fn is_vault_secret_changed(msg: &Message) -> bool {
    is_system_kind(&msg.meta.msg_type) && msg.meta.msg.as_deref() == Some(MSG_VAULT_SECRET_CHANGED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Destination, Meta, Routing, SYSTEM_KIND};

    const VERBS: [&str; 5] = [
        MSG_CONFIG_GET,
        MSG_CONFIG_SET,
        MSG_NODE_STATUS_GET,
        MSG_PING,
        MSG_STATUS,
    ];

    fn message(msg_type: &str, msg: &str, sender: Option<&str>) -> Message {
        Message {
            routing: Routing {
                src: "uuid-sender".to_string(),
                src_l2_name: sender.map(str::to_string),
                dst: Destination::Unicast("IO.chat.main@worker1".to_string()),
                ttl: 16,
                trace_id: "trace-1".to_string(),
            },
            meta: Meta {
                msg_type: msg_type.to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload: serde_json::Value::Null,
        }
    }

    #[test]
    fn config_comes_only_from_the_admin() {
        let node = "IO.chat.main@worker1";
        let from_admin = message(SYSTEM_KIND, MSG_CONFIG_SET, Some("SY.admin@motherbee"));
        assert_eq!(
            control_request(&from_admin, node, &VERBS),
            ControlRequest::Run(MSG_CONFIG_SET)
        );
        for sender in [
            "SY.admin@worker1",
            "SY.orchestrator@worker1",
            "AI.sales@motherbee",
        ] {
            let other = message(SYSTEM_KIND, MSG_CONFIG_SET, Some(sender));
            assert!(
                matches!(
                    control_request(&other, node, &VERBS),
                    ControlRequest::Refuse { .. }
                ),
                "{sender}"
            );
        }
    }

    #[test]
    fn status_comes_from_the_nodes_own_orchestrator() {
        let node = "IO.chat.main@worker1";
        let own = message(
            SYSTEM_KIND,
            MSG_NODE_STATUS_GET,
            Some("SY.orchestrator@worker1"),
        );
        assert_eq!(
            control_request(&own, node, &VERBS),
            ControlRequest::Run(MSG_NODE_STATUS_GET)
        );
        let other_hive = message(
            SYSTEM_KIND,
            MSG_NODE_STATUS_GET,
            Some("SY.orchestrator@motherbee"),
        );
        assert!(matches!(
            control_request(&other_hive, node, &VERBS),
            ControlRequest::Refuse { .. }
        ));
        let ping = message(SYSTEM_KIND, MSG_PING, Some("SY.admin@motherbee"));
        assert_eq!(
            control_request(&ping, node, &VERBS),
            ControlRequest::Run(MSG_PING)
        );
    }

    #[test]
    fn a_verb_outside_a_system_message_or_in_another_case_is_refused() {
        let node = "IO.chat.main@worker1";
        let as_admin_kind = message("admin", MSG_CONFIG_SET, Some("SY.admin@motherbee"));
        assert!(matches!(
            control_request(&as_admin_kind, node, &VERBS),
            ControlRequest::Refuse { .. }
        ));
        let lower = message(SYSTEM_KIND, "config_set", Some("SY.admin@motherbee"));
        assert!(matches!(
            control_request(&lower, node, &VERBS),
            ControlRequest::Refuse { .. }
        ));
        let other = message(SYSTEM_KIND, "SOMETHING", Some("SY.admin@motherbee"));
        assert_eq!(control_request(&other, node, &VERBS), ControlRequest::Other);
    }

    #[test]
    fn notices_and_replies_are_never_answered() {
        for (msg, sender) in [
            (MSG_UNREACHABLE, None),
            (MSG_NOT_TAKEN, Some("WF.a@motherbee")),
            ("CONFIG_RESPONSE", Some("SY.admin@motherbee")),
            ("ask.error", Some("AI.a@motherbee")),
            (MSG_PING, None),
        ] {
            assert!(
                is_infrastructure_message(&message(SYSTEM_KIND, msg, sender)),
                "{msg}"
            );
        }
        assert!(!is_infrastructure_message(&message(
            SYSTEM_KIND,
            MSG_PING,
            Some("SY.admin@motherbee")
        )));
        assert!(is_vault_secret_changed(&message(
            SYSTEM_KIND,
            MSG_VAULT_SECRET_CHANGED,
            Some("SY.vault@motherbee")
        )));
        assert!(!is_vault_secret_changed(&message(
            "user",
            MSG_VAULT_SECRET_CHANGED,
            Some("SY.vault@motherbee")
        )));
    }
}
