//! Where a turn's answer goes, and an ED's choice to leave a message unanswered (FINDINGS A-457).
//!
//! What a turn writes goes to the person, so an ED with nothing to say wrote that it had nothing to
//! say, and it was sent. With `no_answer` its turn ends with nothing sent, and the node logs why. Only
//! a person's message that came through an IO, or another ED's (docs/digital-executive-v1-layer-3.md,
//! step 3), can go unanswered: a workflow waits for its agent's answer, and a capability's result or
//! a due task is something the ED told a person it would tell them.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::between_eds::says_between_eds;
use crate::capabilities::capability_result_of;
use crate::function_calling::{AgentTool, ToolCard, ToolErrorCode};
use crate::message::Message;
use crate::runtime::running_notice_kind;
use crate::tasks::{one_line, Task};
use crate::{AiSdkError, Result};

/// The tool's name.
pub const NO_ANSWER_TOOL: &str = "no_answer";

/// What the tool names its refusals with (its card's `errors`).
const ANSWER_EXPECTED: &str = "answer_expected";
const NO_REASON: &str = "no_reason";

/// The fewest characters of a `why`. A model that calls the tool by mistake fills it in with a word
/// (*"placeholder"*, FINDINGS A-464), and the person who asked would get nothing. The card does not
/// say it: a reason is always longer.
const WHY_MIN_CHARS: usize = 20;

/// The most characters of `why` the node keeps, for its log.
const WHY_MAX_CHARS: usize = 200;

/// Where a turn's answer goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Goes {
    /// To the person who wrote: it can be left out.
    #[default]
    ToThePerson,
    /// To someone who waits for it, as this says: it cannot be left out.
    ToWhoWaits(&'static str),
    /// To no one, whatever the turn writes.
    Nowhere,
}

/// One turn's answer: where it goes and, once the model left the message unanswered, why.
#[derive(Debug, Default)]
pub struct TurnAnswer {
    goes: Goes,
    left_out: Mutex<Option<String>>,
}

impl TurnAnswer {
    /// The answer of the turn `msg`: a notice's goes nowhere (docs/digital-executive-v1-memory.md §7).
    pub fn of_turn(msg: &Message) -> Self {
        let from_an_io = msg
            .routing
            .src_l2_name
            .as_deref()
            .is_some_and(|node| node.trim().starts_with("IO."));
        let names_its_form = msg
            .meta
            .context
            .as_ref()
            .is_some_and(|context| context.get("response_envelope").is_some());
        // Another ED's message may go unanswered as a person's may: a thank-you, a part already
        // done (docs/digital-executive-v1-layer-3.md, step 3).
        let from_an_ed = says_between_eds(msg);
        Self::that_goes(if capability_result_of(msg).is_some() {
            Goes::ToWhoWaits(
                "this is the result of something you asked for, and the person of this \
                 conversation waits for it: tell them what came of it",
            )
        } else if running_notice_kind(msg).is_some() {
            Goes::Nowhere
        } else if from_an_ed {
            Goes::ToThePerson
        } else if !from_an_io || names_its_form {
            Goes::ToWhoWaits("whoever sent this message waits for your answer: write it")
        } else {
            Goes::ToThePerson
        })
    }

    /// The answer of the turn `task` is due in: it goes to the task's conversation, or nowhere when
    /// it can reach no one there (docs/digital-executive-v1-tasks.md §3.4).
    pub fn of_task(task: &Task) -> Self {
        Self::that_goes(if task.answer_can_go() {
            Goes::ToWhoWaits(
                "a task of yours is due and its answer goes to a person: do it now, or move it \
                 (task_move)",
            )
        } else {
            Goes::Nowhere
        })
    }

    fn that_goes(goes: Goes) -> Self {
        Self {
            goes,
            left_out: Mutex::default(),
        }
    }

    /// Why the message is left unanswered, once the model chose so.
    pub fn left_out(&self) -> Option<String> {
        self.left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the turn can end with nothing to send.
    pub fn may_be_none(&self) -> bool {
        self.goes == Goes::Nowhere || self.left_out().is_some()
    }
}

/// `no_answer` for one turn, whose answer it can leave out.
pub struct NoAnswerTool {
    answer: Arc<TurnAnswer>,
}

impl NoAnswerTool {
    pub fn new(answer: Arc<TurnAnswer>) -> Self {
        Self { answer }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoAnswerArgs {
    why: String,
}

#[async_trait]
impl AgentTool for NoAnswerTool {
    fn card() -> ToolCard {
        ToolCard {
            name: NO_ANSWER_TOOL.to_string(),
            summary: "Leave this message unanswered: nothing is sent to anyone.".to_string(),
            when_to_use:
                "When it needs no answer from you: a thank-you or an acknowledgement that \
                closes the matter, a message that asks for no answer, or one that others got too \
                and is theirs to deal with. Do and note first what it leaves for you. Never write \
                that you are not answering: what you write is sent."
                    .to_string(),
            limits: [
                "Written to you alone about something that is not yours to deal with: do not call \
                 it, say so in one line.",
                "Only for a person's message or another ED's. A workflow's request, a \
                 capability's result and a due task are answered.",
                "After it, no text or file of this turn is sent.",
            ]
            .map(String::from)
            .into(),
            present_when: "the agent's config names the person it speaks as (`speaks_as`), a \
                Digital Executive's conscious"
                .to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "why": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Why it needs no answer from you, in a few words. It stays \
                            in your log: no one is sent it."
                    }
                },
                "required": ["why"],
                "additionalProperties": false
            }),
            output: json!({
                "description": "`{status: \"ok\", answered: false}`: nothing will be sent. End \
                    your turn.",
                "type": "object",
                "properties": {
                    "status": { "const": "ok" },
                    "answered": { "const": false }
                },
                "required": ["status", "answered"]
            }),
            errors: vec![
                ToolErrorCode::new(
                    ANSWER_EXPECTED,
                    "Someone waits for this turn's answer, and the message says who: write it.",
                ),
                ToolErrorCode::new(
                    NO_REASON,
                    "`why` gives no reason, so the message is not left unanswered: write your \
                     answer, or call it again with the reason.",
                ),
            ],
        }
    }

    async fn call(&self, arguments: Value) -> Result<Value> {
        let invalid =
            |problem: String| AiSdkError::Protocol(format!("{NO_ANSWER_TOOL}: {problem}"));
        let args: NoAnswerArgs = serde_json::from_value(arguments)
            .map_err(|err| invalid(format!("invalid arguments (expected {{why}}): {err}")))?;
        let refused = |code: &str, message: &str| {
            json!({
                "status": "error",
                "error_code": code,
                "message": format!("{NO_ANSWER_TOOL}: {message}"),
                "retryable": false
            })
        };
        if let Goes::ToWhoWaits(waits) = self.answer.goes {
            return Ok(refused(ANSWER_EXPECTED, waits));
        }
        let why: String = one_line(&args.why).chars().take(WHY_MAX_CHARS).collect();
        if why.chars().count() < WHY_MIN_CHARS {
            return Ok(refused(
                NO_REASON,
                "`why` gives no reason, so the message is not left unanswered. If it needs an \
                 answer, write it now; if it needs none, call this again and say why",
            ));
        }
        *self
            .answer
            .left_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(why);
        Ok(json!({"status": "ok", "answered": false}))
    }
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};

    use super::*;

    const IO: &str = "IO.email.imap.laura@worker1";

    fn message(sender: &str, context: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-sender".to_string(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast("uuid-agent".to_string()),
                ttl: 16,
                trace_id: "t-1".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                thread_id: Some("thread:1".to_string()),
                context: Some(context),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "gracias!"}),
        }
    }

    /// Only a person's message can be left unanswered; a notice's turn has no answer to send.
    #[tokio::test]
    async fn a_persons_message_can_be_left_unanswered_and_no_other() {
        let person = Arc::new(TurnAnswer::of_turn(&message(IO, json!({}))));
        assert!(!person.may_be_none());
        let tool = NoAnswerTool::new(person.clone());
        for no_reason in [" \n", "placeholder"] {
            let refused = tool.call(json!({ "why": no_reason })).await.unwrap();
            assert_eq!(refused["error_code"], json!(NO_REASON));
            assert_eq!(person.left_out(), None);
        }
        let answer = tool
            .call(json!({"why": "a thank-you\nthat closes it"}))
            .await;
        assert_eq!(answer.unwrap(), json!({"status": "ok", "answered": false}));
        assert_eq!(person.left_out().unwrap(), "a thank-you that closes it");
        assert!(person.may_be_none());

        let result = json!({
            "capability_result": {
                "request_id": "r-1",
                "status": "done",
                "conversation": {"thread_id": "thread:1", "io_node": IO}
            }
        });
        for waited_for in [
            message("WF.orders@worker1", json!({})),
            message(IO, json!({"response_envelope": {"kind": "json_object_v1"}})),
            message("WF.billing.ed4qm7k2xa@worker1", result),
        ] {
            let answer = Arc::new(TurnAnswer::of_turn(&waited_for));
            let refused = NoAnswerTool::new(answer.clone())
                .call(json!({"why": "nothing to say"}))
                .await
                .unwrap();
            assert_eq!(refused["error_code"], json!(ANSWER_EXPECTED));
            assert!(!answer.may_be_none());
        }

        let copy = message(IO, json!({"io": {"notice": {"kind": "copy"}}}));
        assert!(TurnAnswer::of_turn(&copy).may_be_none());

        // Another ED's message, as a person's: a thank-you needs no answer
        // (docs/digital-executive-v1-layer-3.md, step 3).
        let from_an_ed = message(
            "AI.ed4vapijnu@worker1",
            json!({"between_eds": {"kind": "answer"}, "case": {"ref": "c1", "root": "c1"}}),
        );
        let answer = Arc::new(TurnAnswer::of_turn(&from_an_ed));
        assert!(!answer.may_be_none());
        let left = NoAnswerTool::new(answer.clone())
            .call(json!({"why": "their thank-you closes the matter"}))
            .await;
        assert_eq!(left.unwrap(), json!({"status": "ok", "answered": false}));
        assert!(answer.may_be_none());
    }
}
