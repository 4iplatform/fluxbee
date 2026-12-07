//! Word that a message did not reach its node, and when it goes again (FINDINGS A-454).
//!
//! The router keeps no message. One it cannot deliver it answers `UNREACHABLE` (or `TTL_EXCEEDED`) to
//! its sender, on the message's own trace; a node that takes one nowhere answers `NOT_TAKEN`, and an
//! agent that does not run a turn answers `ai_runtime_busy`. What was not delivered is its
//! interlocutors' matter, never the router's (the operator, 2026-12-01): a sender that must not lose its
//! message keeps it, reads that word here, and sends it again on SY.timer's delays (FINDINGS A-115). The
//! Go SDK has the same list and the same delays (delivery.go).

use std::time::Duration;

use serde_json::Value;

use crate::protocol::{is_system_kind, Message, MSG_NOT_TAKEN, MSG_TTL_EXCEEDED, MSG_UNREACHABLE};

/// How long a message just sent waits for word that it did not reach its node: the router says it at
/// once. Word that comes later finds the message in what its sender remembers.
pub const FIRST_WORD: Duration = Duration::from_millis(300);

/// How long a message is sent again, from its first try.
pub const RETRY_WINDOW: Duration = Duration::from_secs(60 * 60);

/// The waits before each new try, in seconds; the last one repeats.
const RETRY_DELAYS_S: [u64; 5] = [5, 10, 20, 40, 60];

/// The router's reasons for a node that is down, restarting or behind a link that is down, and for a
/// link whose queue is full: they pass. Any other (`VPN_BLOCKED`, `OPA_*`, `FRAME_TOO_LARGE`) does
/// not pass by itself.
const PASSING: [&str; 5] = [
    "NODE_NOT_FOUND",
    "PEER_UNAVAILABLE",
    "WAN_UNAVAILABLE",
    "GATEWAY_UNAVAILABLE",
    "LINK_BUSY",
];

/// The router's reason for a message over the size a frame may have: it never goes as it is.
pub const REASON_FRAME_TOO_LARGE: &str = "FRAME_TOO_LARGE";

/// The code of an agent's answer to a message it did not run: it has no room for one more turn, or it is
/// stopping. Cognition takes that message out of the conversation's history (FINDINGS A-292), which a
/// `NOT_TAKEN` would leave there, so the same message sent again is in it once.
pub const CODE_AI_RUNTIME_BUSY: &str = "ai_runtime_busy";

/// The wait after `tries` tries, counted from 1: 5, 10, 20 and 40 s, then a minute.
pub fn retry_delay(tries: u32) -> Duration {
    let last = RETRY_DELAYS_S.len() - 1;
    let place = (tries.max(1) as usize - 1).min(last);
    Duration::from_secs(RETRY_DELAYS_S[place])
}

/// Word that a message did not reach its node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undelivered {
    /// The message's trace.
    pub trace_id: String,
    /// Why: the router's reason (`NODE_NOT_FOUND`), or the node's (`node_busy`, `ai_runtime_busy`).
    pub reason: String,
    /// Whether it passes: the same message may go later.
    pub passing: bool,
    /// The node that did not take it, by the name its router stamps; `None` for the router's own word.
    pub from: Option<String>,
}

impl Undelivered {
    /// What `msg` says of a message this node sent, when `msg` is such a word.
    pub fn of(msg: &Message) -> Option<Self> {
        let from = msg
            .routing
            .src_l2_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let text = |key: &str| msg.payload.get(key).and_then(Value::as_str);
        let retryable = msg.payload.get("retryable").and_then(Value::as_bool) == Some(true);
        let reason = text("reason").unwrap_or_default();
        let (reason, passing) = if is_system_kind(&msg.meta.msg_type) {
            match msg.meta.msg.as_deref()? {
                // Only the router says them, and it stamps no name on its own messages.
                MSG_UNREACHABLE if from.is_none() => (reason, PASSING.contains(&reason)),
                MSG_TTL_EXCEEDED if from.is_none() => (MSG_TTL_EXCEEDED, false),
                MSG_NOT_TAKEN if from.is_some() => (reason, retryable),
                _ => return None,
            }
        } else {
            let busy = text("type") == Some("error")
                && text("code") == Some(CODE_AI_RUNTIME_BUSY)
                && retryable;
            if !busy || from.is_none() {
                return None;
            }
            (CODE_AI_RUNTIME_BUSY, true)
        };
        Some(Self {
            trace_id: msg.routing.trace_id.clone(),
            reason: reason.to_string(),
            passing,
            from: from.map(str::to_string),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{build_ttl_exceeded, build_unreachable};
    use crate::rpc::build_not_taken;
    use serde_json::json;

    #[test]
    fn the_waits_are_sy_timers() {
        let waits: Vec<u64> = (1..=7).map(|tries| retry_delay(tries).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(retry_delay(0), retry_delay(1));
    }

    #[test]
    fn the_routers_word_passes_only_when_the_node_may_come_back() {
        for (reason, passing) in [
            ("NODE_NOT_FOUND", true),
            ("PEER_UNAVAILABLE", true),
            ("WAN_UNAVAILABLE", true),
            ("GATEWAY_UNAVAILABLE", true),
            ("LINK_BUSY", true),
            ("VPN_BLOCKED", false),
            ("OPA_NO_TARGET", false),
            (REASON_FRAME_TOO_LARGE, false),
        ] {
            let word = build_unreachable("router", "own", "t-1", "AI.laura@worker1", reason);
            assert_eq!(
                Undelivered::of(&word),
                Some(Undelivered {
                    trace_id: "t-1".to_string(),
                    reason: reason.to_string(),
                    passing,
                    from: None,
                }),
                "{reason}"
            );
        }
        let looped = build_ttl_exceeded("router", "own", "t-1", "AI.laura@worker1", "RT.x");
        let word = Undelivered::of(&looped).expect("the router's word");
        assert_eq!(word.reason, MSG_TTL_EXCEEDED);
        assert!(!word.passing);
    }

    #[test]
    fn a_nodes_word_is_its_not_taken_and_no_node_speaks_for_the_router() {
        let sent = build_unreachable("own", "x", "t-2", "y", "");
        let mut refused = build_not_taken("uuid-agent", &sent, "node_busy", true, "stopping");
        assert_eq!(
            Undelivered::of(&refused),
            None,
            "with no name, nobody says it"
        );
        refused.routing.src_l2_name = Some("AI.laura@worker1".to_string());
        let word = Undelivered::of(&refused).expect("the node's word");
        assert_eq!(word.reason, "node_busy");
        assert!(word.passing);
        assert_eq!(word.from.as_deref(), Some("AI.laura@worker1"));

        let mut forged = build_unreachable("uuid", "own", "t-2", "y", "NODE_NOT_FOUND");
        forged.routing.src_l2_name = Some("AI.other@worker1".to_string());
        assert_eq!(Undelivered::of(&forged), None);
    }

    #[test]
    fn an_agents_busy_answer_is_its_word_and_any_other_error_is_an_answer() {
        let mut answer = build_unreachable("uuid-agent", "own", "t-3", "y", "");
        answer.routing.src_l2_name = Some("AI.laura@worker1".to_string());
        answer.meta.msg_type = "user".to_string();
        answer.meta.msg = None;
        answer.payload = json!({"type": "error", "code": CODE_AI_RUNTIME_BUSY,
                                "message": "stopping", "retryable": true});
        let word = Undelivered::of(&answer).expect("the agent's word");
        assert_eq!(word.trace_id, "t-3");
        assert_eq!(word.reason, CODE_AI_RUNTIME_BUSY);
        assert!(word.passing);
        assert_eq!(word.from.as_deref(), Some("AI.laura@worker1"));

        answer.payload["code"] = json!("ai_provider_error");
        assert_eq!(Undelivered::of(&answer), None);
        answer.payload = json!({"type": "text", "content": "hola"});
        assert_eq!(Undelivered::of(&answer), None);
    }
}
