//! A registration a capability asks for (docs/registration-by-capability-v1.md §6): what its door
//! tells the frontdesk, and what the frontdesk tells each ED that asked.
//!
//! A capability's action can say its person must be registered. Its door refuses a request for a
//! person who is not, and sends the frontdesk a `registration_request`: the router takes it there,
//! as it takes everything a person being registered writes. The frontdesk asks the person their
//! name in the conversation the request names, and tells every ED that asked how it ended with a
//! `registration_result`. The frontdesk is one node, the motherbee's.
//!
//! Both are `user` messages named by `meta.msg`. The request's payload is the request; the result
//! is in `meta.context.registration_result`, as a capability's result is in its own key, and its
//! payload is the person's last message when nobody answered it yet.
//!
//! On the ED's side (§5.5): the door's refusal `REGISTRATION_REQUIRED` holds the answer of the turn
//! that asked (`AskCapabilityTool`), and the runtime takes a result only from the frontdesk, by the
//! name its router stamps, for the ED the agent speaks as (`screen_registration_result`). It runs
//! as a turn in the conversation it names, whose answer goes to that conversation's IO node; one
//! result is kept with no turn (`RegistrationResult::runs_no_turn`).

use fluxbee_sdk::protocol::{Destination, Meta, Routing};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::capabilities::CapabilityConversation;
use crate::message::Message;

/// The frontdesk, by the name its router stamps on what it sends: a `registration_result` is the
/// frontdesk's alone.
pub const FRONTDESK_NODE: &str = "SY.frontdesk.gov@motherbee";

/// `meta.msg` of a door's message to the frontdesk.
pub const REGISTRATION_REQUEST_MSG: &str = "registration_request";
/// `meta.msg` of the frontdesk's message to an ED's conscious, and its key in `meta.context`.
pub const REGISTRATION_RESULT_MSG: &str = "registration_result";
pub const REGISTRATION_RESULT_KEY: &str = "registration_result";

/// A result's `status`: the person is registered now, or is not.
pub const REGISTERED: &str = "registered";
pub const NOT_REGISTERED: &str = "not_registered";

/// A door's refusal of an action that is for a registered person only (§5.4), as `ask_capability`
/// returns it: the conversation's person is not registered yet and the frontdesk was told to
/// register them, so the turn's answer is held; or nobody can be asked to register in the
/// conversation, and nobody was told.
pub const REGISTRATION_REQUIRED: &str = "REGISTRATION_REQUIRED";
pub const PERSON_REQUIRED: &str = "PERSON_REQUIRED";

/// Why a registration ended with nobody registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotRegistered {
    /// The person did not give their name: they said no, or wrote of something else.
    NotGiven,
    /// The person wrote in another conversation than the one they were asked in.
    WroteElsewhere,
    /// The frontdesk's question never reached the person: nobody asked them anything.
    NeverAsked,
    /// The frontdesk could not carry it through: its model or identity failed after the person
    /// was asked.
    Failed,
}

/// What a capability's door tells the frontdesk: a request it refused because its person is not
/// registered. It holds no datum of the person but their ILK, in the conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistrationRequest {
    /// The door's id of the request it refused.
    pub request_id: String,
    /// The ED the request was for.
    pub ed_ilk: String,
    /// That ED's conscious, which asked, by the name its router stamped: the result goes to it.
    pub ed_node: String,
    /// The door, by the name its router stamps on the request: whoever takes the request writes it
    /// here, never the payload.
    #[serde(default)]
    pub capability: String,
    /// The action that asks for a registered person.
    pub action: String,
    /// The person's conversation, as the refused request carried it: where the person is asked.
    pub conversation: CapabilityConversation,
}

impl RegistrationRequest {
    /// The person to register: the conversation's.
    pub fn person(&self) -> &str {
        self.conversation.person_ilk.as_deref().unwrap_or_default()
    }

    /// Whether `other` asks from the same conversation of the same ED: asked twice, it is one
    /// asker.
    pub fn same_asker(&self, other: &Self) -> bool {
        self.ed_ilk.eq_ignore_ascii_case(&other.ed_ilk)
            && same_conversation(&self.conversation, &other.conversation)
    }
}

/// Whether two conversations are one: the same thread through the same IO node.
pub fn same_conversation(a: &CapabilityConversation, b: &CapabilityConversation) -> bool {
    a.thread_id == b.thread_id && a.io_node == b.io_node
}

/// Whether `msg` says it is a door's registration request.
pub fn is_registration_request(msg: &Message) -> bool {
    msg.meta.msg_type.eq_ignore_ascii_case("user")
        && msg.meta.msg.as_deref() == Some(REGISTRATION_REQUEST_MSG)
}

/// The request `msg` carries, with its sender as its `capability`; or what it lacks. It names a
/// request, an ED and its conscious, an action, and a conversation with a thread, an IO node
/// (`IO.<name>@<hive>`), a person and a way to answer: the person is asked there. The person it
/// names is the one the message goes by (`meta.src_ilk`), which the router read to bring it.
/// Whether the sender is a capability of that ED is identity's to say, not the message's.
pub fn registration_request_of(msg: &Message) -> std::result::Result<RegistrationRequest, String> {
    if !is_registration_request(msg) {
        return Err("it is no registration_request".to_string());
    }
    let sender = msg
        .routing
        .src_l2_name
        .as_deref()
        .map(str::trim)
        .filter(|sender| !sender.is_empty())
        .ok_or("it names no sender node")?;
    let mut request: RegistrationRequest = serde_json::from_value(msg.payload.clone())
        .map_err(|err| format!("its payload is no request: {err}"))?;
    request.capability = sender.to_string();
    for (name, value) in [
        ("request_id", &request.request_id),
        ("ed_ilk", &request.ed_ilk),
        ("ed_node", &request.ed_node),
        ("action", &request.action),
        ("conversation.thread_id", &request.conversation.thread_id),
    ] {
        if value.trim().is_empty() {
            return Err(format!("it names no {name}"));
        }
    }
    let io_node = request.conversation.io_node.trim();
    if !io_node.starts_with("IO.") || !io_node.contains('@') {
        return Err(format!(
            "its conversation names {io_node:?}, not an IO node"
        ));
    }
    let person = request.person().trim();
    if person.is_empty() {
        return Err("its conversation names no person".to_string());
    }
    if !request.conversation.takes_answer {
        return Err("its conversation takes no answer: nobody can be asked there".to_string());
    }
    let goes_by = msg.meta.src_ilk.as_deref().map(str::trim).unwrap_or(person);
    if !goes_by.eq_ignore_ascii_case(person) {
        return Err("it goes by another person than its conversation's".to_string());
    }
    Ok(request)
}

/// What the frontdesk tells an ED that asked: how the registration ended, for the request that
/// asked, in the conversation it asked from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistrationResult {
    pub request_id: String,
    pub ed_ilk: String,
    /// The door that asked, and its action: what the ED asks again once its person is registered.
    pub capability: String,
    pub action: String,
    /// `registered` or `not_registered`.
    pub status: String,
    /// Why not, when not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<NotRegistered>,
    /// Whether the person was asked in this conversation: the registration's own, the first
    /// asker's. An ED that asked from another one was never written to by the frontdesk.
    #[serde(default)]
    pub asked_here: bool,
    /// Whether the message's payload is the person's last message, which nobody answered: the ED
    /// answers it. Otherwise the payload is a line that says the result.
    #[serde(default)]
    pub carries_message: bool,
    /// The asker's conversation, as its request carried it.
    pub conversation: CapabilityConversation,
}

impl RegistrationResult {
    /// The result for `request`: `reason` is None for a person registered. `in_conversation` is
    /// the conversation the person was asked in.
    pub fn of(
        request: &RegistrationRequest,
        reason: Option<NotRegistered>,
        in_conversation: &CapabilityConversation,
    ) -> Self {
        Self {
            request_id: request.request_id.clone(),
            ed_ilk: request.ed_ilk.clone(),
            capability: request.capability.clone(),
            action: request.action.clone(),
            status: match reason {
                None => REGISTERED.to_string(),
                Some(_) => NOT_REGISTERED.to_string(),
            },
            reason,
            asked_here: same_conversation(&request.conversation, in_conversation),
            carries_message: false,
            conversation: request.conversation.clone(),
        }
    }

    /// Whether the ED's runtime keeps the result with no turn (§6, detail 2): the person was asked
    /// in this conversation and wrote in another one, so nothing of theirs waits for an answer
    /// here. The result stays in the conversation's history, as the router's copy of it.
    pub fn runs_no_turn(&self) -> bool {
        self.status == NOT_REGISTERED
            && self.reason == Some(NotRegistered::WroteElsewhere)
            && self.asked_here
    }

    /// The line a result's payload says when it carries no message of the person.
    pub fn line(&self) -> String {
        match self.reason {
            None => format!("registration_result: {}", self.status),
            Some(reason) => format!(
                "registration_result: {} ({})",
                self.status,
                serde_json::to_value(reason)
                    .ok()
                    .and_then(|reason| reason.as_str().map(str::to_string))
                    .unwrap_or_default()
            ),
        }
    }
}

/// The message that tells `result` to the conscious `ed_node`, on the trace `trace_id`: a `user`
/// message for the ED, in its conversation's thread, with the result in its context and `payload`
/// as its payload. Its sender's stamps are the runtime's.
pub(crate) fn registration_result_message(
    ed_node: &str,
    result: &RegistrationResult,
    payload: Value,
    trace_id: &str,
) -> Message {
    Message {
        routing: Routing {
            src: String::new(),
            src_l2_name: None,
            dst: Destination::Unicast(ed_node.to_string()),
            ttl: 16,
            trace_id: trace_id.to_string(),
        },
        meta: Meta {
            msg_type: "user".to_string(),
            msg: Some(REGISTRATION_RESULT_MSG.to_string()),
            thread_id: Some(result.conversation.thread_id.clone()),
            dst_ilk: Some(result.ed_ilk.clone()),
            context: Some(json!({ REGISTRATION_RESULT_KEY: result })),
            ..Meta::default()
        },
        payload,
    }
}

/// The registration's result `msg` carries, a `user` message named `registration_result`; None
/// for any other. Whether it is the frontdesk's is its sender's name to say
/// (`routing.src_l2_name`, `FRONTDESK_NODE`), not the message's.
pub fn registration_result_of(msg: &Message) -> Option<RegistrationResult> {
    if !msg.meta.msg_type.eq_ignore_ascii_case("user")
        || msg.meta.msg.as_deref() != Some(REGISTRATION_RESULT_MSG)
    {
        return None;
    }
    let value = msg.meta.context.as_ref()?.get(REGISTRATION_RESULT_KEY)?;
    serde_json::from_value(value.clone()).ok()
}

/// What the runtime does with a message that says it is a registration's result.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RegistrationScreen {
    /// It says no such thing: it goes on as any other message.
    Absent,
    /// The frontdesk's, for the ED this agent speaks as: a turn in the conversation it names,
    /// whose answer goes to that conversation's IO node.
    Runs { request_id: String, status: String },
    /// The frontdesk's, for this ED, and kept with no turn (`RegistrationResult::runs_no_turn`).
    Kept { request_id: String },
    /// Not the frontdesk's: what says it is a result is taken out, and the message runs as any
    /// other.
    Ignored(String),
    /// The frontdesk's, and whose it is cannot be told now: identity does not confirm yet the ED
    /// the agent's config names, as in the seconds after a restart. It goes back to the frontdesk,
    /// which sends it again.
    NotNow(String),
    /// The frontdesk's, and not one this agent takes: not as the contract says, or for another ED.
    /// Never run and never answered: the frontdesk gets no answer from a conscious.
    Dropped(String),
}

/// Screens `msg`, a message the runtime is about to run, for a registration's result
/// (docs/registration-by-capability-v1.md §5.5): taken only from the frontdesk, by the name its
/// router stamped (`routing.src_l2_name`, `FRONTDESK_NODE`), for `ed`, the person the agent speaks
/// as while identity confirms it. `names_ed` says whether the agent's config names an ED,
/// confirmed or not. One that runs takes its conversation's thread as the turn's.
pub(crate) fn screen_registration_result(
    msg: &mut Message,
    names_ed: bool,
    ed: Option<&str>,
) -> RegistrationScreen {
    if !msg.meta.msg_type.eq_ignore_ascii_case("user") {
        return RegistrationScreen::Absent;
    }
    let named = msg.meta.msg.as_deref() == Some(REGISTRATION_RESULT_MSG);
    let carried = msg
        .meta
        .context
        .as_ref()
        .and_then(Value::as_object)
        .is_some_and(|context| context.contains_key(REGISTRATION_RESULT_KEY));
    if !named && !carried {
        return RegistrationScreen::Absent;
    }
    let sender = msg
        .routing
        .src_l2_name
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    if sender != FRONTDESK_NODE {
        if let Some(context) = msg.meta.context.as_mut().and_then(Value::as_object_mut) {
            context.remove(REGISTRATION_RESULT_KEY);
        }
        if named {
            msg.meta.msg = None;
        }
        return RegistrationScreen::Ignored(format!(
            "{sender:?} is not the frontdesk ({FRONTDESK_NODE})"
        ));
    }
    let Some(ed) = ed.map(str::trim).filter(|ed| !ed.is_empty()) else {
        return if names_ed {
            RegistrationScreen::NotNow(
                "identity does not confirm yet the executive this agent speaks as".to_string(),
            )
        } else {
            RegistrationScreen::Dropped("this agent speaks as no ED".to_string())
        };
    };
    let Some(result) = registration_result_of(msg) else {
        return RegistrationScreen::Dropped("its result cannot be read".to_string());
    };
    if !result.ed_ilk.trim().eq_ignore_ascii_case(ed) {
        return RegistrationScreen::Dropped("it is for another ED than this agent's".to_string());
    }
    if result.status != REGISTERED && result.status != NOT_REGISTERED {
        return RegistrationScreen::Dropped(format!("its status is {:?}", result.status));
    }
    let thread_id = result.conversation.thread_id.trim();
    let io_node = result.conversation.io_node.trim();
    if thread_id.is_empty() || !io_node.starts_with("IO.") || !io_node.contains('@') {
        return RegistrationScreen::Dropped(
            "its conversation names no thread or no IO node".to_string(),
        );
    }
    if result.runs_no_turn() {
        return RegistrationScreen::Kept {
            request_id: result.request_id,
        };
    }
    msg.meta.thread_id = Some(thread_id.to_string());
    RegistrationScreen::Runs {
        request_id: result.request_id,
        status: result.status,
    }
}

/// A registration's result as the model reads it, ahead of the message
/// (`meta.context.registration_result`, one the runtime let through): what asked for it, that the
/// answer of the turn that asked was never sent, how it ended, and what is the ED's to do now. None
/// for any other message.
pub fn registration_result_prompt_block(msg: &Message) -> Option<String> {
    let result = registration_result_of(msg)?;
    let mut lines = vec![
        "Registration result:".to_string(),
        format!(
            "This comes from the frontdesk, not from the person. Your capability {} refused its \
             action {} in this conversation (request {}) because the person was not registered, \
             and the frontdesk took the registration. Your answer of that turn was not sent to \
             anyone.",
            result.capability, result.action, result.request_id
        ),
    ];
    let asked = if result.asked_here {
        "in this conversation"
    } else {
        "in another conversation of theirs"
    };
    let again = "Asking the action again has the frontdesk ask them again; never ask a person \
                 for registration data yourself.";
    let registered = result.status == REGISTERED;
    lines.push(match (registered, result.reason) {
        (true, _) => format!(
            "Status: registered. The frontdesk asked the person {asked}, and they are registered \
             now. Ask the action again now, with what this conversation says, and tell them what \
             came of it."
        ),
        (false, Some(NotRegistered::NotGiven)) => format!(
            "Status: not_registered (not_given). The frontdesk asked the person {asked}, and \
             they did not give their name: the action stays refused. {again}"
        ),
        (false, Some(NotRegistered::WroteElsewhere)) => format!(
            "Status: not_registered (wrote_elsewhere). The frontdesk asked the person {asked}, \
             and before answering they wrote in a conversation other than that one, which ended \
             the registration: the action stays refused. {again}"
        ),
        (false, Some(NotRegistered::NeverAsked)) => format!(
            "Status: not_registered (never_asked). The frontdesk could not write to the person: \
             nobody asked them anything, and the action stays refused. {again}"
        ),
        (false, Some(NotRegistered::Failed) | None) => format!(
            "Status: not_registered (failed). The frontdesk asked the person {asked} and could \
             not carry the registration through: the action stays refused. {again}"
        ),
    });
    lines.push(
        if result.carries_message {
            "The message below is the person's last one, which nobody answered: answer it."
        } else if registered {
            "The line below only names this result: it is no message of the person."
        } else {
            "The line below only names this result: it is no message of the person. Their \
             message of the turn you asked in is still unanswered: answer it now."
        }
        .to_string(),
    );
    lines.push(
        "Your reply goes to the person of this conversation, not to the frontdesk.".to_string(),
    );
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOOR: &str = "WF.imprenta.ed33nqduod@worker1";
    const ED: &str = "ilk:11111111-1111-4111-8111-111111111111";
    const BRUNO: &str = "ilk:22222222-2222-4222-8222-222222222222";

    fn conversation(thread_id: &str) -> CapabilityConversation {
        CapabilityConversation {
            thread_id: thread_id.to_string(),
            person_ilk: Some(BRUNO.to_string()),
            io_node: "IO.imap.ed33nqduod@worker1".to_string(),
            ich: Some("ich:33333333-3333-4333-8333-333333333333".to_string()),
            channel: Some("email".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    fn request_message(payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-door".to_string(),
                src_l2_name: Some(DOOR.to_string()),
                dst: Destination::Resolve,
                ttl: 16,
                trace_id: "t-1".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                msg: Some(REGISTRATION_REQUEST_MSG.to_string()),
                src_ilk: Some(BRUNO.to_string()),
                thread_id: Some("thread:a".to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    fn request_payload() -> Value {
        json!({
            "request_id": "req-1",
            "ed_ilk": ED,
            "ed_node": "AI.ed33nqduod@worker1",
            "action": "emitir_orden",
            "conversation": conversation("thread:a"),
        })
    }

    #[test]
    fn a_request_is_read_with_its_sender_as_its_capability() {
        let mut payload = request_payload();
        payload["capability"] = json!("WF.other@worker1");
        let request = registration_request_of(&request_message(payload)).expect("a request");
        assert_eq!(
            request.capability, DOOR,
            "the router's name, never the payload's"
        );
        assert_eq!(request.person(), BRUNO);
        assert_eq!(request.action, "emitir_orden");
    }

    #[test]
    fn a_request_that_lacks_a_part_is_none() {
        let refused = |change: &dyn Fn(&mut Message)| {
            let mut msg = request_message(request_payload());
            change(&mut msg);
            registration_request_of(&msg).expect_err("refused")
        };
        assert!(refused(&|msg| msg.meta.msg = None).contains("no registration_request"));
        assert!(refused(&|msg| msg.routing.src_l2_name = None).contains("no sender"));
        assert!(refused(&|msg| msg.payload["ed_node"] = json!(" ")).contains("ed_node"));
        assert!(refused(&|msg| msg.payload["action"] = json!("")).contains("action"));
        assert!(
            refused(&|msg| msg.payload["conversation"]["io_node"] = json!("AI.x@worker1"))
                .contains("not an IO node")
        );
        assert!(
            refused(&|msg| msg.payload["conversation"]["person_ilk"] = Value::Null)
                .contains("no person")
        );
        assert!(
            refused(&|msg| msg.payload["conversation"]["takes_answer"] = json!(false))
                .contains("takes no answer")
        );
        assert!(refused(&|msg| msg.meta.src_ilk = Some(ED.to_string())).contains("another person"));
    }

    #[test]
    fn a_result_says_whether_the_person_was_asked_in_its_conversation() {
        let request = registration_request_of(&request_message(request_payload())).unwrap();
        let here = RegistrationResult::of(&request, None, &conversation("thread:a"));
        assert_eq!(here.status, REGISTERED);
        assert!(here.asked_here && here.reason.is_none());
        assert_eq!(here.line(), "registration_result: registered");

        let elsewhere = RegistrationResult::of(
            &request,
            Some(NotRegistered::WroteElsewhere),
            &conversation("thread:b"),
        );
        assert_eq!(elsewhere.status, NOT_REGISTERED);
        assert!(!elsewhere.asked_here);
        assert_eq!(
            elsewhere.line(),
            "registration_result: not_registered (wrote_elsewhere)"
        );
    }

    #[test]
    fn a_result_travels_in_its_message_and_is_read_back() {
        let request = registration_request_of(&request_message(request_payload())).unwrap();
        let result = RegistrationResult::of(
            &request,
            Some(NotRegistered::NotGiven),
            &conversation("thread:a"),
        );
        let msg = registration_result_message(
            &request.ed_node,
            &result,
            json!({"type": "text", "content": result.line()}),
            "t-9",
        );
        assert!(matches!(
            &msg.routing.dst,
            Destination::Unicast(node) if node == "AI.ed33nqduod@worker1"
        ));
        assert_eq!(msg.routing.trace_id, "t-9");
        assert_eq!(msg.meta.thread_id.as_deref(), Some("thread:a"));
        assert_eq!(msg.meta.dst_ilk.as_deref(), Some(ED));
        assert_eq!(registration_result_of(&msg), Some(result));

        let mut other = msg.clone();
        other.meta.msg = None;
        assert_eq!(registration_result_of(&other), None);
        assert_eq!(
            msg.meta.context.unwrap()[REGISTRATION_RESULT_KEY]["reason"],
            json!("not_given")
        );
    }

    /// The frontdesk's word to the ED's conscious, as its router delivers it.
    fn result_message(reason: Option<NotRegistered>, asked_in: &str) -> Message {
        let request = registration_request_of(&request_message(request_payload())).unwrap();
        let result = RegistrationResult::of(&request, reason, &conversation(asked_in));
        let mut msg = registration_result_message(
            &request.ed_node,
            &result,
            json!({"type": "text", "content": result.line()}),
            "t-9",
        );
        msg.routing.src = "uuid-frontdesk".to_string();
        msg.routing.src_l2_name = Some(FRONTDESK_NODE.to_string());
        msg
    }

    #[test]
    fn a_result_is_taken_only_from_the_frontdesk_for_the_agents_ed() {
        let screen = |msg: &mut Message| screen_registration_result(msg, true, Some(ED));

        // Any other message goes on.
        let mut plain = result_message(None, "thread:a");
        plain.meta.msg = None;
        plain.meta.context = None;
        assert_eq!(screen(&mut plain), RegistrationScreen::Absent);
        let mut control = result_message(None, "thread:a");
        control.meta.msg_type = "system".to_string();
        assert_eq!(screen(&mut control), RegistrationScreen::Absent);

        // The frontdesk's, for this ED: a turn in the conversation it names.
        let mut registered = result_message(None, "thread:a");
        registered.meta.thread_id = None;
        assert_eq!(
            screen(&mut registered),
            RegistrationScreen::Runs {
                request_id: "req-1".to_string(),
                status: REGISTERED.to_string()
            }
        );
        assert_eq!(registered.meta.thread_id.as_deref(), Some("thread:a"));
        assert!(registration_result_of(&registered).is_some());

        // Kept with no turn only when the person, asked here, wrote elsewhere.
        let mut kept = result_message(Some(NotRegistered::WroteElsewhere), "thread:a");
        assert_eq!(
            screen(&mut kept),
            RegistrationScreen::Kept {
                request_id: "req-1".to_string()
            }
        );
        for (reason, asked_in) in [
            (NotRegistered::WroteElsewhere, "thread:b"),
            (NotRegistered::NotGiven, "thread:a"),
            (NotRegistered::NeverAsked, "thread:a"),
            (NotRegistered::Failed, "thread:a"),
        ] {
            assert_eq!(
                screen(&mut result_message(Some(reason), asked_in)),
                RegistrationScreen::Runs {
                    request_id: "req-1".to_string(),
                    status: NOT_REGISTERED.to_string()
                },
                "{reason:?} asked in {asked_in}"
            );
        }

        // From anyone else, what says it is a result is taken out, and the message goes on.
        let mut forged = result_message(None, "thread:a");
        forged.routing.src_l2_name = Some("AI.other@worker1".to_string());
        assert!(matches!(
            screen(&mut forged),
            RegistrationScreen::Ignored(_)
        ));
        assert_eq!(forged.meta.msg, None);
        assert_eq!(registration_result_of(&forged), None);
        assert!(forged
            .meta
            .context
            .unwrap()
            .get(REGISTRATION_RESULT_KEY)
            .is_none());

        // The frontdesk's, with the ED not confirmed yet: it sends it again. For an agent of no
        // ED, for another ED, or not as the contract says: neither run nor answered.
        let mut early = result_message(None, "thread:a");
        assert!(matches!(
            screen_registration_result(&mut early, true, None),
            RegistrationScreen::NotNow(_)
        ));
        assert!(registration_result_of(&early).is_some(), "kept as it came");
        assert!(matches!(
            screen_registration_result(&mut result_message(None, "thread:a"), false, None),
            RegistrationScreen::Dropped(_)
        ));
        assert!(matches!(
            screen_registration_result(&mut result_message(None, "thread:a"), true, Some(BRUNO)),
            RegistrationScreen::Dropped(_)
        ));
        let dropped = |change: &dyn Fn(&mut Value)| {
            let mut msg = result_message(None, "thread:a");
            change(&mut msg.meta.context.as_mut().unwrap()[REGISTRATION_RESULT_KEY]);
            matches!(screen(&mut msg), RegistrationScreen::Dropped(_))
        };
        assert!(dropped(&|result| result["status"] = json!("done")));
        assert!(dropped(
            &|result| result["conversation"]["io_node"] = json!("AI.x@worker1")
        ));
        assert!(dropped(
            &|result| result["conversation"]["thread_id"] = json!(" ")
        ));
        assert!(dropped(&|result| *result = json!("registered")));
    }

    #[test]
    fn the_model_reads_how_the_registration_ended_and_what_is_its_to_do() {
        let block = |msg: &Message| registration_result_prompt_block(msg).expect("a block");

        let registered = block(&result_message(None, "thread:a"));
        assert!(registered.starts_with("Registration result:\n"));
        assert!(registered.contains(DOOR) && registered.contains("emitir_orden"));
        assert!(registered.contains("Your answer of that turn was not sent"));
        assert!(registered.contains("Status: registered."));
        assert!(registered.contains("asked the person in this conversation"));
        assert!(registered.contains("Ask the action again now"));
        assert!(registered.contains("it is no message of the person."));
        assert!(!registered.contains("still unanswered"));
        assert!(registered.ends_with("not to the frontdesk."));

        let elsewhere = block(&result_message(None, "thread:b"));
        assert!(elsewhere.contains("asked the person in another conversation of theirs"));

        let mut declined = result_message(Some(NotRegistered::NotGiven), "thread:a");
        declined.meta.context.as_mut().unwrap()[REGISTRATION_RESULT_KEY]["carries_message"] =
            json!(true);
        let declined = block(&declined);
        assert!(declined.contains("Status: not_registered (not_given)."));
        assert!(declined.contains("the action stays refused"));
        assert!(declined.contains("never ask a person for registration data yourself"));
        assert!(declined.contains("the person's last one, which nobody answered: answer it."));

        let never = block(&result_message(Some(NotRegistered::NeverAsked), "thread:a"));
        assert!(never.contains("Status: not_registered (never_asked)."));
        assert!(never.contains("nobody asked them anything"));
        assert!(never.contains("is still unanswered: answer it now."));

        let mut plain = result_message(None, "thread:a");
        plain.meta.msg = None;
        assert_eq!(registration_result_prompt_block(&plain), None);
    }
}
