//! The node's side of its channel's shared door (docs/io/io-skeleton-v1.md row 11,
//! docs/edge-ingress-spec-v6.md §18.12): the ask for the door, made by the skeleton until SY.admin
//! says yes, and the count of the door's calls.
//!
//! The door is one public address of SY.edge for every node of the channel. A node never holds
//! that address: it asks that the door be open, and learns only that it is.

use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use fluxbee_sdk::managed_control_plane::ControlPlaneErrorInfo;
use fluxbee_sdk::protocol::PRIMARY_HIVE_ID;
use fluxbee_sdk::{AdminCommandRequest, AdminCommandResult, RouterDispatcher, RpcError};
use serde_json::{json, Value};

use crate::control::problem;

/// SY.admin's action a node asks for its channel's door with: `externalize {channel}`.
const ASK_ACTION: &str = "externalize";
/// How long one ask waits for SY.admin. SY.admin opens one door at a time, reads the asker's
/// contract and waits for the edge: many nodes that start together are served in a row.
const ASK_WAIT: Duration = Duration::from_secs(60);
/// The waits before the door is asked for again, after the first refusals; then `ASK_EVERY`.
const ASK_AGAIN: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
];
/// The wait between two asks from the fifth refusal on, for as long as the node runs.
const ASK_EVERY: Duration = Duration::from_secs(60);
/// The code of an ask SY.admin did not answer.
const NO_ANSWER: &str = "NO_ANSWER";
/// The code of an answer that is neither a yes nor a refusal with a code.
const NOT_UNDERSTOOD: &str = "ANSWER_NOT_UNDERSTOOD";

/// How long the node waits before it asks again, after its `refusals`-th refusal in a row: 5, 10,
/// 20 and 40 seconds, then every minute. No refusal ends the asking.
pub(crate) fn ask_again_after(refusals: u32) -> Duration {
    let index = refusals.saturating_sub(1) as usize;
    ASK_AGAIN.get(index).copied().unwrap_or(ASK_EVERY)
}

/// What an ask for the door came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    /// SY.admin says the door is open.
    Open,
    /// It is not, with SY.admin's code and words, or why no answer came.
    Refused { code: String, detail: String },
}

#[derive(Debug, Default)]
struct State {
    open: bool,
    /// Why the last ask did not open the door; none before the first answer and once it is open.
    refusal: Option<ControlPlaneErrorInfo>,
    /// The door's calls that reached the node since it started.
    reached: u64,
    /// Those the channel said passed its check (its provider's signature).
    passed: u64,
    last_passed: Option<Instant>,
}

/// The channel's door as this node knows it: whether it is open, and the calls it brought.
#[derive(Debug, Default)]
pub(crate) struct Door(Mutex<State>);

impl Door {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// SY.admin said the door is open.
    pub(crate) fn opened(&self) {
        let mut state = self.state();
        state.open = true;
        state.refusal = None;
    }

    /// An ask did not open the door: why, for the status, until the next answer.
    pub(crate) fn refused(&self, code: &str, detail: &str) {
        self.state().refusal = Some(problem(code, detail));
    }

    /// A call of the door reached the node.
    pub fn call_reached(&self) {
        let mut state = self.state();
        state.reached = state.reached.saturating_add(1);
    }

    /// The channel said a call passed its check.
    pub fn call_passed(&self, now: Instant) {
        let mut state = self.state();
        state.passed = state.passed.saturating_add(1);
        state.last_passed = Some(now);
    }

    /// While the door is not open, the words the node's connection says: the last refusal's code
    /// and words. None once it is open.
    pub fn waiting(&self) -> Option<String> {
        let state = self.state();
        if state.open {
            return None;
        }
        Some(match &state.refusal {
            Some(refusal) => format!(
                "its channel's door is not open: {}: {} (the node asks again by itself)",
                refusal.code, refusal.message
            ),
            None => "its channel's door is not open yet: the node asked for it and waits for \
                     SY.admin's answer"
                .to_string(),
        })
    }

    /// `extensions.door` of the status: whether the door is open, the last refusal while it is
    /// not, and its calls. Whether the provider calls is a datum, never a state. No address and
    /// no key: a node holds neither.
    pub fn status(&self, now: Instant) -> Value {
        let state = self.state();
        json!({
            "open": state.open,
            "last_refusal": state.refusal,
            "calls": {
                "reached": state.reached,
                "passed": state.passed,
                "last_passed_ms_ago": state
                    .last_passed
                    .map(|at| now.saturating_duration_since(at).as_millis() as u64),
            },
        })
    }
}

/// Asks for the channel's door until it is open, then ends: the node asks no more in this run.
/// `ask` is one ask; after each refusal the node waits `again_after(refusals in a row)` and asks
/// again, whatever the refusal says.
pub(crate) async fn ask_until_open<A, F>(
    node: &str,
    channel: &str,
    door: &Door,
    ask: A,
    again_after: fn(u32) -> Duration,
) where
    A: Fn() -> F,
    F: Future<Output = Asked>,
{
    let mut refusals = 0u32;
    loop {
        match ask().await {
            Asked::Open => {
                door.opened();
                tracing::info!(node_name = %node, channel = %channel, asks = refusals + 1,
                    "the channel's shared door is open");
                return;
            }
            Asked::Refused { code, detail } => {
                refusals = refusals.saturating_add(1);
                let wait = again_after(refusals);
                door.refused(&code, &detail);
                tracing::warn!(node_name = %node, channel = %channel, code = %code, detail = %detail,
                    again_in_s = wait.as_secs(),
                    "the channel's shared door is not open: the node asks again by itself");
                tokio::time::sleep(wait).await;
            }
        }
    }
}

/// One ask: `externalize {channel}` to SY.admin on the motherbee, with the channel alone. SY.admin
/// admits a node for its own channel, builds the door from this node's contract, which it reads
/// from the node while this ask waits (`CONFIG_GET`), and answers `{channel, open: true}`.
pub(crate) async fn ask_admin(dispatcher: &RouterDispatcher, channel: &str) -> Asked {
    let admin = format!("SY.admin@{PRIMARY_HIVE_ID}");
    let answer = dispatcher
        .send_admin_rpc(AdminCommandRequest {
            admin_target: &admin,
            action: ASK_ACTION,
            target: None,
            params: json!({ "channel": channel }),
            request_id: None,
            timeout: ASK_WAIT,
        })
        .await;
    asked_of(answer)
}

/// SY.admin's answer to an ask, read: a yes is `status: ok` with `open: true`.
fn asked_of(answer: Result<AdminCommandResult, RpcError>) -> Asked {
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => {
            return Asked::Refused {
                code: NO_ANSWER.to_string(),
                detail: error.to_string(),
            }
        }
    };
    if answer.status == "ok" {
        if answer.payload.get("open").and_then(Value::as_bool) == Some(true) {
            return Asked::Open;
        }
        return Asked::Refused {
            code: NOT_UNDERSTOOD.to_string(),
            detail: "SY.admin answered ok and did not say the door is open".to_string(),
        };
    }
    let detail = match answer.error_detail {
        Some(Value::String(words)) => words,
        Some(Value::Null) | None => "SY.admin gave no reason".to_string(),
        Some(other) => other
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    };
    Asked::Refused {
        code: answer
            .error_code
            .filter(|code| !code.trim().is_empty())
            .unwrap_or_else(|| NOT_UNDERSTOOD.to_string()),
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn answer(
        status: &str,
        payload: Value,
        code: Option<&str>,
        detail: Option<Value>,
    ) -> AdminCommandResult {
        AdminCommandResult {
            status: status.to_string(),
            action: ASK_ACTION.to_string(),
            payload,
            action_result: None,
            result_origin: None,
            error_code: code.map(str::to_string),
            error_detail: detail,
            request_id: None,
            trace_id: "t-1".to_string(),
        }
    }

    #[test]
    fn the_door_is_asked_again_after_5_10_20_and_40_seconds_then_every_minute() {
        let waits: Vec<u64> = (1..=7)
            .map(|refusals| ask_again_after(refusals).as_secs())
            .collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(ask_again_after(0).as_secs(), 5);
        assert_eq!(ask_again_after(u32::MAX).as_secs(), 60);
    }

    #[test]
    fn a_yes_is_ok_with_open_and_anything_else_is_a_refusal_with_its_code() {
        let yes = answer("ok", json!({"channel": "chat", "open": true}), None, None);
        assert_eq!(asked_of(Ok(yes)), Asked::Open);

        let token = answer(
            "error",
            Value::Null,
            Some("DOOR_TOKEN_NOT_SET"),
            Some(json!(
                "the chat channel's door greets its provider with a token"
            )),
        );
        assert_eq!(
            asked_of(Ok(token)),
            Asked::Refused {
                code: "DOOR_TOKEN_NOT_SET".to_string(),
                detail: "the chat channel's door greets its provider with a token".to_string(),
            }
        );

        let object = answer(
            "error",
            Value::Null,
            Some("EDGE_UNREACHABLE"),
            Some(json!({"message": "SY.edge@ingress1 did not answer"})),
        );
        assert_eq!(
            asked_of(Ok(object)),
            Asked::Refused {
                code: "EDGE_UNREACHABLE".to_string(),
                detail: "SY.edge@ingress1 did not answer".to_string(),
            }
        );

        // An ok that does not say the door is open opens nothing, and neither does an error
        // with no code.
        for not_a_yes in [
            answer("ok", json!({"channel": "chat"}), None, None),
            answer("ok", json!({"open": "true"}), None, None),
            answer("error", Value::Null, None, None),
            answer("error", Value::Null, Some("  "), Some(Value::Null)),
        ] {
            let Asked::Refused { code, detail } = asked_of(Ok(not_a_yes)) else {
                panic!("it opened the door");
            };
            assert_eq!(code, NOT_UNDERSTOOD);
            assert!(!detail.is_empty());
        }

        // No answer at all (SY.admin is not reached, or the ask's time ran out).
        let Asked::Refused { code, detail } =
            asked_of(Err(RpcError::InvalidRequest("no router".to_string())))
        else {
            panic!("it opened the door");
        };
        assert_eq!(code, NO_ANSWER);
        assert!(detail.contains("no router"), "{detail}");
    }

    /// Every refusal is tried again and none stops the asking; the yes ends it, and the door's
    /// words go from "asked" to the last refusal to none.
    #[tokio::test]
    async fn the_door_is_asked_until_a_yes_and_no_more() {
        let door = Door::default();
        assert!(!door.status(Instant::now())["open"].as_bool().unwrap());
        assert!(door
            .waiting()
            .unwrap()
            .contains("waits for SY.admin's answer"));

        let asks = AtomicU32::new(0);
        let seen = Mutex::new(Vec::new());
        ask_until_open(
            "IO.chat.main@worker1",
            "chat",
            &door,
            || async {
                // What the status says while each ask is made.
                seen.lock().unwrap().push(door.waiting());
                match asks.fetch_add(1, Ordering::SeqCst) {
                    0 => Asked::Refused {
                        code: "NO_NODE_ANSWERED".to_string(),
                        detail: "it did not answer the read of its contract".to_string(),
                    },
                    1 => Asked::Refused {
                        code: "EDGE_UNREACHABLE".to_string(),
                        detail: "SY.edge@ingress1 did not answer".to_string(),
                    },
                    _ => Asked::Open,
                }
            },
            |_| Duration::from_millis(1),
        )
        .await;

        assert_eq!(
            asks.load(Ordering::SeqCst),
            3,
            "asked until the yes, then no more"
        );
        let seen = seen.into_inner().unwrap();
        assert!(seen[0]
            .as_ref()
            .unwrap()
            .contains("waits for SY.admin's answer"));
        assert!(seen[1].as_ref().unwrap().contains("NO_NODE_ANSWERED"));
        let second = seen[2].as_ref().unwrap();
        assert!(
            second.contains("EDGE_UNREACHABLE: SY.edge@ingress1 did not answer"),
            "{second}"
        );
        assert!(
            !second.contains("NO_NODE_ANSWERED"),
            "the last refusal alone"
        );
        assert_eq!(door.waiting(), None);
        let status = door.status(Instant::now());
        assert_eq!(status["open"], true);
        assert_eq!(status["last_refusal"], Value::Null);
    }

    #[test]
    fn the_status_counts_the_calls_that_reached_the_node_and_those_that_passed() {
        let door = Door::default();
        let start = Instant::now();
        assert_eq!(
            door.status(start),
            json!({
                "open": false,
                "last_refusal": null,
                "calls": {"reached": 0, "passed": 0, "last_passed_ms_ago": null},
            })
        );
        door.refused("DOOR_TOKEN_NOT_SET", "the operator opens the door once");
        for _ in 0..3 {
            door.call_reached();
        }
        door.call_passed(start);
        // The whole of it: no address and no key, a node holds neither.
        assert_eq!(
            door.status(start + Duration::from_millis(1_500)),
            json!({
                "open": false,
                "last_refusal": {
                    "code": "DOOR_TOKEN_NOT_SET",
                    "message": "the operator opens the door once",
                },
                "calls": {"reached": 3, "passed": 1, "last_passed_ms_ago": 1_500},
            })
        );
    }
}
