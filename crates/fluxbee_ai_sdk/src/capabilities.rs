//! A Digital Executive's capabilities, as its conscious uses them
//! (docs/digital-executive-v1-stage-3.md §5, §6, §6.1).
//!
//! - **Which capabilities an ED has** is identity's (`capabilities_of`): the ILKs of the identity
//!   SHM whose `work_role` is `capability` and that work for the ED, or for nobody in the tenant of
//!   the conscious's own node (a capability of every ED of that tenant). Each one's `handler_node`
//!   is its door, a WF.
//! - **`ask_capability`** (`AskCapabilityTool`), the conscious's base tool, lists them with each
//!   door's `WF_HELP` (`CapabilityDirectory`, which keeps the help until the identity region's
//!   sequence moves), and sends a door a `CAPABILITY_REQUEST` within the turn, carrying the turn's
//!   conversation (`CapabilityConversation`), which the model never writes. Its result is the
//!   door's `CAPABILITY_REQUEST_RESPONSE`, whose files join the turn's once they are in the hive's
//!   blob, and go in its answer unless a message takes them; the model reads their names, never
//!   their refs (docs/digital-executive-v1-layer-3.md §14, step 4).
//! - **Each turn of the conscious lists them** (`CapabilityDirectory::prompt_block`, FINDINGS
//!   A-479): the same list, a block ahead of the message, so the model knows what each covers
//!   without asking for the list first.
//! - **A result that comes later** is a `user` message from the door carrying
//!   `meta.context.capability_result`. The runtime takes it only from one of the ED's capabilities
//!   (`screen_capability_result`); the turn runs in the person's conversation, and its answer goes
//!   to the IO node the conversation names, never back to the door (`address_to_conversation`).
//!   From any other sender the field is taken out and the message runs as any other.
//! - **An action for a registered person only** (docs/registration-by-capability-v1.md §5.4, §5.5):
//!   a door answers `REGISTRATION_REQUIRED` for a person who is not registered, and the frontdesk
//!   asks them in the conversation. `ask_capability` then holds the turn's answer (`TurnAnswer`), so
//!   the person gets one message, the frontdesk's. How the registration ended comes as a
//!   `registration_result` (`crate::registration`), a turn in the same conversation.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use fluxbee_sdk::blob::BlobRef;
use fluxbee_sdk::identity::{list_ilks_from_hive_id, IdentityIlkOption, IdentityIlkSnapshot};
use fluxbee_sdk::protocol::{Destination, Message};
use fluxbee_sdk::{RouterDispatcher, RpcError, SystemRpcRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::between_eds::{says_between_eds, INTERNAL_CHANNEL};
use crate::function_calling::{AgentTool, ToolCard, ToolErrorCode};
use crate::no_answer::TurnAnswer;
use crate::registration::{
    registration_result_of, PERSON_REQUIRED, REGISTRATION_REQUIRED, REGISTRATION_RESULT_KEY,
    REGISTRATION_RESULT_MSG,
};
use crate::tasks::one_line;
use crate::turn_files::{TurnFiles, FILES_WAIT, MESSAGE_FILES_MAX};
use crate::{AiSdkError, Result};

/// The tool's name.
pub const ASK_CAPABILITY_TOOL: &str = "ask_capability";

/// The `work_role` of a capability's door in the identity SHM (docs/digital-executive-v1-stage-3.md
/// §2).
pub const CAPABILITY_WORK_ROLE: &str = "capability";

/// A WF's help (`handleWFHelp` in go/nodes/wf/wf-generic/node/dispatch.go).
pub const MSG_WF_HELP: &str = "WF_HELP";
pub const MSG_WF_HELP_RESPONSE: &str = "WF_HELP_RESPONSE";

/// The request to a capability's door, and its answer within the turn (stage 3 §6).
pub const MSG_CAPABILITY_REQUEST: &str = "CAPABILITY_REQUEST";
pub const MSG_CAPABILITY_REQUEST_RESPONSE: &str = "CAPABILITY_REQUEST_RESPONSE";

/// How long `ask_capability` waits for a door's answer (the operator, stage 3 §11).
pub const CAPABILITY_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// How long it waits for a door's help.
pub const CAPABILITY_HELP_TIMEOUT: Duration = Duration::from_secs(10);

/// Where a result that comes later travels: `meta.context.capability_result` (stage 3 §6.1).
pub const CAPABILITY_RESULT_KEY: &str = "capability_result";

/// How much of a result's JSON the model reads (`capability_result_prompt_block`), as a WF's vars.
pub const CAPABILITY_RESULT_PROMPT_MAX_BYTES: usize = 8 * 1024;

/// How much the head and the capabilities' lines take in the block of an ED's capabilities, in each
/// turn of its conscious (`capabilities_prompt_block`, FINDINGS A-479); past it, each capability
/// goes with its description alone. A line or two that say what was left out may follow.
pub const CAPABILITIES_PROMPT_MAX_BYTES: usize = 8 * 1024;

/// How long a turn waits for a door's help, for that block: a door that has not answered by then
/// goes by its name alone, and is asked again in the next turn.
pub const CAPABILITIES_BLOCK_HELP_TIMEOUT: Duration = Duration::from_secs(2);

/// The block's head: what the capabilities are and when the model asks one.
const CAPABILITIES_BLOCK_HEAD: &str = "Your capabilities:\nThe systems behind you, as \
    ask_capability lists them. When a message asks for what one of them holds, does or answers, \
    ask that one with ask_capability (its `capability`, and an `input` by its input_schema) \
    before you answer.";

/// What the head adds when a capability carries responsibilities (docs/digital-executive-v1-layer-3.md
/// §14, step 4): they are the ED's with it, and who approves beyond their limits, `{beyond}`.
const RESPONSIBILITIES_HEAD: &str = "A capability's `responsibilities` are yours with it: \
    within their limits you decide alone; beyond them, {beyond}";

/// What the head adds when an action of a listed capability is for a registered person only
/// (docs/registration-by-capability-v1.md §5.5). It is here and not on the tool's card, whose
/// description has no room for it (`TOOL_DESCRIPTION_MAX_CHARS`).
const REGISTRATION_HEAD: &str = "An action marked `requires_registration` is for a registered \
    person only. Ask it as any other: its capability checks the person of this conversation, and \
    the frontdesk registers them. Never ask a person for registration data yourself.";

/// What `ask_capability`'s result says, as its `note`, when a door's `REGISTRATION_REQUIRED` held
/// the turn's answer.
const REGISTRATION_REQUIRED_NOTE: &str = "The frontdesk asks this conversation's person to \
    register now, in this conversation. Nothing you write in this turn is sent: end your turn, \
    and write to them by no other tool. How it ended comes as a new message in this \
    conversation; ask the action again then.";

/// What `ask_capability`'s result says, as its `note`, on a door's `PERSON_REQUIRED`.
const PERSON_REQUIRED_NOTE: &str = "Nobody can be asked to register in this conversation. Ask \
    the action in the conversation of the person it is for, when they write to you.";

/// Who approves beyond a capability's limits when the ED's place is not read in this turn.
const BEYOND_NOT_READ: &str = "your boss approves: ask them (case_write by their name), and tell \
    the person it is being decided.";

/// A responsibility with no limits stated, as the ED's place says it.
const NO_LIMITS_STATED: &str = "none stated";

/// A capability's document in the people folder: `capability-<uuid>_<hash16>.json`, at most 64
/// KiB (docs/digital-executive-v1-layer-3.md §14, step 4).
const CAPABILITY_FILE_PREFIX: &str = "capability";
const CAPABILITY_DOCUMENT_MAX_BYTES: u64 = 64 * 1024;

/// What `ask_capability` names its failures with (its card's `errors`).
const NO_CAPABILITIES: &str = "no_capabilities";
const UNKNOWN_CAPABILITY: &str = "unknown_capability";
const NO_CONVERSATION: &str = "no_conversation";
const CAPABILITY_UNAVAILABLE: &str = "capability_unavailable";
const INVALID_CAPABILITY_ANSWER: &str = "invalid_capability_answer";

/// The most characters of the name a medium shows that a request carries (`sender_name`): a name,
/// in one line, never a text.
const SENDER_NAME_MAX_CHARS: usize = 120;

/// One capability of an ED: its door, by the node name identity gives the door's ILK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityDoor {
    /// The door's node name (`WF.billing.ed4qm7k2xa@worker1`): the name the model asks it by.
    pub node_name: String,
    /// The door's ILK.
    pub ilk_id: String,
    /// A capability of every ED of its tenant (its ILK works for nobody), not of this ED alone.
    pub for_every_ed: bool,
    /// Its document's hash in the identity SHM, 16 lowercase hex, which names its file
    /// (docs/digital-executive-v1-layer-3.md §14, step 4); `None` for none.
    pub document_hash: Option<String>,
}

/// The capabilities of the ED `ed`, for a conscious whose node is of `tenant` (stage 3 §2): the
/// active ILKs of `ilks` whose `work_role` is `capability` and that work for `ed`, or for nobody
/// and are of `tenant`, each with a node name. In the order of their names, each once.
pub fn capabilities_of(
    ilks: &[IdentityIlkOption],
    ed: &str,
    tenant: Option<&str>,
) -> Vec<CapabilityDoor> {
    let ed = ed.trim();
    let mut doors = ilks
        .iter()
        .filter(|ilk| ilk.work_role.as_deref() == Some(CAPABILITY_WORK_ROLE))
        .filter_map(|ilk| {
            let for_every_ed = match ilk.works_for.as_deref() {
                Some(person) if person.eq_ignore_ascii_case(ed) => false,
                Some(_) => return None,
                None if tenant
                    .is_some_and(|tenant| tenant.eq_ignore_ascii_case(&ilk.tenant_id)) =>
                {
                    true
                }
                None => return None,
            };
            let node_name = ilk
                .handler_node
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())?;
            Some(CapabilityDoor {
                node_name: node_name.to_string(),
                ilk_id: ilk.ilk_id.clone(),
                for_every_ed,
                document_hash: ilk
                    .document_hash
                    .as_deref()
                    .map(|hash| hash.trim().to_ascii_lowercase())
                    .filter(|hash| !hash.is_empty()),
            })
        })
        .collect::<Vec<_>>();
    doors.sort_by(|a, b| a.node_name.cmp(&b.node_name));
    doors.dedup_by(|a, b| a.node_name == b.node_name);
    doors
}

/// The tenant of the node's own ILK, `self_ilk`, in `ilks`.
fn own_tenant<'a>(ilks: &'a [IdentityIlkOption], self_ilk: Option<&str>) -> Option<&'a str> {
    let self_ilk = self_ilk.map(str::trim).filter(|ilk| !ilk.is_empty())?;
    ilks.iter()
        .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(self_ilk))
        .map(|ilk| ilk.tenant_id.as_str())
}

/// Reads the identity of a node's hive: its SHM, or a test's.
pub(crate) type IdentityRead =
    Arc<dyn Fn() -> std::result::Result<IdentityIlkSnapshot, String> + Send + Sync>;

/// The identity SHM of the hive `node_name` runs on (`<name>@<hive>`), every active ILK of it.
pub(crate) fn identity_of_node(node_name: &str) -> IdentityRead {
    let node_name = node_name.to_string();
    Arc::new(move || {
        let hive = node_name
            .rsplit_once('@')
            .map(|(_, hive)| hive.trim())
            .filter(|hive| !hive.is_empty())
            .ok_or_else(|| format!("the node's name {node_name:?} names no hive"))?;
        list_ilks_from_hive_id(hive)
            .map_err(|err| format!("the identity SHM of hive {hive} cannot be read: {err}"))
    })
}

/// The conversation a request or a task carries (stage 3 §6.1; docs/ich-and-identifiers-v1.md
/// §6.1, §6.2): the person's thread, the person's ILK, the IO node it came through, the ICH of the
/// connection it came by, the medium's type, and whether it takes an answer. It holds no address
/// and no way back: the way an answer goes is the IO node's own datum, kept in its index by the
/// thread. The IO wrote them; they are carried as it wrote them, never made here and never the
/// model's. A door keeps it, and a result that comes later carries it back; the conscious's answer
/// to that result, or to a task's fire, goes where it says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityConversation {
    pub thread_id: String,
    #[serde(default)]
    pub person_ilk: Option<String>,
    pub io_node: String,
    /// The ICH of the connection the conversation came by, `meta.ich`: its IO node's own channel,
    /// `ich:<uuid>`. A message for the conversation gives it back, and the node takes it only when
    /// it is its own. None on the internal path between EDs.
    #[serde(default)]
    pub ich: Option<String>,
    /// The medium's type, `meta.context.io.channel`: `email`, `slack`.
    #[serde(default)]
    pub channel: Option<String>,
    /// Whether an answer can reach its person, as its IO node wrote of the message it came with
    /// (`meta.context.io.message.takes_answer`): not a machine's mail, nor one the ED was only
    /// copied on.
    #[serde(default)]
    pub takes_answer: bool,
    /// Whether others read the conversation besides its person and the ED, as its IO node wrote of
    /// the message it came with (`meta.context.io.conversation.others`; docs/io/io-slack-v1.md
    /// §12.17, detail 8): a group conversation. A turn in it shows whole that conversation's cases
    /// alone (`cases_turn_block`); a case and a task keep it with their conversation, so the turn
    /// a task is due in reads the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub others_read: bool,
    /// The name the medium shows for the person, which a door's `registration_request` may carry:
    /// the frontdesk offers it to the person it registers (docs/registration-by-capability-v1.md
    /// §6, detail 8). Never an address. A turn's conversation has none (`of_turn`), so no case and
    /// no task keeps a name with its conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
}

fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

impl CapabilityConversation {
    /// The conversation of the turn `msg`, never the model's: on a capability's result (one the
    /// runtime let through, `screen_capability_result`) or a registration's
    /// (`screen_registration_result`), the conversation it carries; on any other message, the
    /// message's own: its thread (`meta.thread_id`), its sender (`meta.src_ilk`), the
    /// node it came through (`routing.src_l2_name`, as the router stamped it), the ICH it came by
    /// (`meta.ich`) and, from `meta.context.io`, its `channel`, whether its message takes an
    /// answer and whether others read the conversation, as the IO wrote them. A
    /// message between EDs (docs/digital-executive-v1-layer-3.md, step 3) is in a conversation of
    /// the channel `internal`, with the other ED's conscious as its node. None without a thread or
    /// a node.
    pub fn of_turn(msg: &Message) -> Option<Self> {
        if let Some(conversation) = result_conversation(msg) {
            return Some(conversation);
        }
        let io = msg
            .meta
            .context
            .as_ref()
            .and_then(|context| context.get("io"));
        Some(Self {
            thread_id: trimmed(msg.meta.thread_id.as_deref())?,
            person_ilk: trimmed(msg.meta.src_ilk.as_deref()),
            io_node: trimmed(msg.routing.src_l2_name.as_deref())?,
            channel: io
                .and_then(|io| io.get("channel"))
                .and_then(Value::as_str)
                .filter(|channel| !channel.trim().is_empty())
                .map(str::to_string)
                .or_else(|| says_between_eds(msg).then(|| INTERNAL_CHANNEL.to_string())),
            ich: trimmed(msg.meta.ich.as_deref()),
            takes_answer: io
                .and_then(|io| io.pointer("/message/takes_answer"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            others_read: io
                .and_then(|io| io.pointer("/conversation/others"))
                .is_some_and(Value::is_object),
            sender_name: None,
        })
    }
}

/// A result that comes later (stage 3 §6.1), as `meta.context.capability_result` carries it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CapabilityResult {
    pub request_id: String,
    /// The door that sent it: the runtime writes the sender's name here as it takes it.
    #[serde(default)]
    pub capability: String,
    pub status: String,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    pub conversation: CapabilityConversation,
}

/// The capability's result `msg` carries, a `user` message; None for any other. On the AI
/// runtime, a handler sees one only from one of its ED's capabilities: the runtime takes the field
/// out of any other (`screen_capability_result`).
pub fn capability_result_of(msg: &Message) -> Option<CapabilityResult> {
    if !msg.meta.msg_type.eq_ignore_ascii_case("user") {
        return None;
    }
    let value = msg.meta.context.as_ref()?.get(CAPABILITY_RESULT_KEY)?;
    parse_capability_result(value).ok()
}

/// A result as the contract says it: a request's id, a status, and a conversation with a thread and
/// an IO node (`IO.<name>@<hive>`). The answer to it goes to that node, so it is never another kind
/// of node: never a WF, never the door.
fn parse_capability_result(value: &Value) -> std::result::Result<CapabilityResult, String> {
    let result: CapabilityResult = serde_json::from_value(value.clone())
        .map_err(|err| format!("capability_result is not a result: {err}"))?;
    if result.request_id.trim().is_empty() || result.status.trim().is_empty() {
        return Err("capability_result names no request_id or no status".to_string());
    }
    let conversation = &result.conversation;
    if conversation.thread_id.trim().is_empty() {
        return Err("capability_result's conversation names no thread".to_string());
    }
    let io_node = conversation.io_node.trim();
    if !io_node.starts_with("IO.") || !io_node.contains('@') {
        return Err(format!(
            "capability_result's conversation names {io_node:?}, not an IO node"
        ));
    }
    Ok(result)
}

/// What the runtime does with a message that carries a capability's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResultScreen {
    /// No result in the message: it runs as any other.
    Absent,
    /// From one of the ED's capabilities: the turn runs in the person's conversation, and its
    /// answer goes to the conversation's IO node.
    Accepted {
        capability: String,
        request_id: String,
    },
    /// From any other sender, or to an agent whose config names no ED: the field is taken out, and
    /// the message runs as any other, as before stage 3.
    Ignored(String),
    /// Whose it is cannot be told now: identity does not confirm yet the ED the agent's config names,
    /// as in the seconds after a restart, or cannot be read. It goes back to its sender, which sends
    /// it again (FINDINGS A-454).
    NotNow(String),
    /// From one of the ED's capabilities but not as the contract says: never run and never answered,
    /// since a capability's door never gets an answer from the conscious (stage 3 §6.1).
    Dropped(String),
}

/// Screens `msg`, a message the runtime is about to run, for a capability's result (stage 3
/// §6.1): accepted only from one of the capabilities (`capabilities_of`) of `ed`, the person the
/// agent speaks as while identity confirms it, as identity says now (`identity`), whose sender
/// (`routing.src_l2_name`) is the door. An accepted result names its sender as its `capability`,
/// and its conversation's thread is the turn's. `names_ed` says whether the agent's config names an
/// ED, confirmed or not.
pub(crate) fn screen_capability_result(
    msg: &mut Message,
    names_ed: bool,
    ed: Option<&str>,
    self_ilk: Option<&str>,
    identity: impl FnOnce() -> std::result::Result<IdentityIlkSnapshot, String>,
) -> ResultScreen {
    if !msg.meta.msg_type.eq_ignore_ascii_case("user") {
        return ResultScreen::Absent;
    }
    let Some(context) = msg.meta.context.as_mut().and_then(Value::as_object_mut) else {
        return ResultScreen::Absent;
    };
    if !context.contains_key(CAPABILITY_RESULT_KEY) {
        return ResultScreen::Absent;
    }
    let ignore = |context: &mut Map<String, Value>, reason: String| {
        context.remove(CAPABILITY_RESULT_KEY);
        ResultScreen::Ignored(reason)
    };
    let Some(ed) = ed.map(str::trim).filter(|ed| !ed.is_empty()) else {
        return if names_ed {
            ResultScreen::NotNow(
                "identity does not confirm yet the executive this agent speaks as".to_string(),
            )
        } else {
            ignore(context, "this agent speaks as no ED".to_string())
        };
    };
    let Some(sender) = trimmed(msg.routing.src_l2_name.as_deref()) else {
        return ignore(context, "the message names no sender node".to_string());
    };
    let snapshot = match identity() {
        Ok(snapshot) => snapshot,
        Err(err) => {
            return ResultScreen::NotNow(format!(
                "whether {sender} is one of the ED's capabilities cannot be read: {err}"
            ))
        }
    };
    let tenant = own_tenant(&snapshot.ilks, self_ilk);
    let is_door = capabilities_of(&snapshot.ilks, ed, tenant)
        .iter()
        .any(|door| door.node_name == sender);
    if !is_door {
        return ignore(
            context,
            format!("{sender} is not one of the capabilities of {ed}"),
        );
    }
    let mut result = match parse_capability_result(&context[CAPABILITY_RESULT_KEY]) {
        Ok(result) => result,
        Err(reason) => return ResultScreen::Dropped(format!("from {sender}: {reason}")),
    };
    result.capability = sender.clone();
    if let Some(Value::Object(field)) = context.get_mut(CAPABILITY_RESULT_KEY) {
        field.insert("capability".to_string(), json!(sender));
    }
    msg.meta.thread_id = Some(result.conversation.thread_id.clone());
    ResultScreen::Accepted {
        capability: sender,
        request_id: result.request_id,
    }
}

/// The conversation the answer to `msg` goes to: the one its result carries, when `msg` is a
/// capability's result or a registration's that the runtime let through; None for any other
/// message. It holds no name: a conversation a case or a task keeps has none.
pub(crate) fn result_conversation(msg: &Message) -> Option<CapabilityConversation> {
    capability_result_of(msg)
        .map(|result| result.conversation)
        .or_else(|| registration_result_of(msg).map(|result| result.conversation))
        .map(|conversation| CapabilityConversation {
            sender_name: None,
            ..conversation
        })
}

/// Sends `reply`, the answer to a capability's result, to a registration's or to a task's fire,
/// into `conversation` (stage 3 §6.1): to its IO node, for its person (`dst_ilk`), by its
/// connection (`meta.ich`), in its thread, and without the result
/// (docs/ich-and-identifiers-v1.md §6.2). It names no message it
/// answers, so the node goes on in the conversation from its last message. Its `meta.context.io`
/// holds what the node asks of the IO alone, the copies; for a conversation that takes no answer,
/// no `io` at all. Its `src_ilk` stays for the runtime to stamp: the ED while identity confirms
/// it.
pub(crate) fn address_to_conversation(reply: &mut Message, conversation: &CapabilityConversation) {
    reply.routing.dst = Destination::Unicast(conversation.io_node.clone());
    reply.meta.dst_ilk = conversation.person_ilk.clone();
    reply.meta.thread_id = Some(conversation.thread_id.clone());
    reply.meta.ich = conversation.ich.clone();
    let mut context = match reply.meta.context.take() {
        Some(Value::Object(context)) => context,
        _ => Map::new(),
    };
    context.remove(CAPABILITY_RESULT_KEY);
    context.remove(REGISTRATION_RESULT_KEY);
    if reply.meta.msg.as_deref() == Some(REGISTRATION_RESULT_MSG) {
        reply.meta.msg = None;
    }
    // The copies the node asked for (`io.cc`, docs/digital-executive-v1-layer-3.md, step 3's
    // build) go with it.
    let cc = context
        .get("io")
        .and_then(|io| io.get("cc"))
        .filter(|cc| !cc.is_null())
        .cloned();
    context.remove("io");
    if let Some(cc) = cc.filter(|_| conversation.takes_answer) {
        context.insert("io".to_string(), json!({ "cc": cc }));
    }
    reply.meta.context = Some(Value::Object(context));
}

/// A capability's result as the model reads it, ahead of the message (`meta.context.
/// capability_result`, one the runtime let through): whose it is, that it answers an earlier
/// request of this conversation, and its status, result or error; the result's JSON cut at
/// `CAPABILITY_RESULT_PROMPT_MAX_BYTES` with a line that says so. None for any other message.
pub fn capability_result_prompt_block(msg: &Message) -> Option<String> {
    let result = capability_result_of(msg)?;
    let mut lines = vec![
        "Capability result:".to_string(),
        format!(
            "Your capability {} answers your earlier request {} of this conversation, which it \
             said would come later. Your reply goes to the person of this conversation, not to \
             the capability.",
            result.capability, result.request_id
        ),
        format!("Status: {}", result.status),
    ];
    if let Some(value) = result.result.as_ref().filter(|value| !value.is_null()) {
        let mut text = value.to_string();
        let len = text.len();
        if len > CAPABILITY_RESULT_PROMPT_MAX_BYTES {
            let mut cut = CAPABILITY_RESULT_PROMPT_MAX_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str(&format!(
                "\n[cut at {CAPABILITY_RESULT_PROMPT_MAX_BYTES} of {len} bytes]"
            ));
        }
        lines.push(format!("Result: {text}"));
    }
    if result.error_code.is_some() || result.message.is_some() {
        lines.push(format!(
            "Error: {}{}",
            result.error_code.as_deref().unwrap_or("error"),
            result
                .message
                .as_deref()
                .map(|message| format!(": {}", message.replace('\n', " ")))
                .unwrap_or_default()
        ));
    }
    // Its files are the turn's, which the reply carries unless a message takes them
    // (docs/digital-executive-v1-layer-3.md §14, step 4).
    let files = fluxbee_sdk::payload::TextV1Payload::from_value(&msg.payload)
        .map(|payload| {
            payload
                .attachments
                .iter()
                .map(|file| file.filename_original.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !files.is_empty() {
        lines.push(format!(
            "Its files: {}. Your reply carries them unless case_write, case_tell or task_add \
             sends them by name.",
            files.join(", ")
        ));
    }
    Some(lines.join("\n"))
}

/// The block of an ED's capabilities that its conscious reads in each turn, ahead of the message
/// (FINDINGS A-479): the head, then each capability as `ask_capability`'s list gives it, one JSON
/// line each, with its `responsibilities` when its document has any (docs/digital-executive-v1-layer-3.md
/// §14, step 4). When one has, the head says they are the ED's and who approves beyond their
/// limits, `beyond` (its boss, named from its place; `BEYOND_NOT_READ` when its place is not read).
/// Past `CAPABILITIES_PROMPT_MAX_BYTES`, each goes with its description and its responsibilities
/// alone, and a line says the list has their inputs; past it still, each one that does not fit is
/// left out, the next ones still tried, with a line that counts them. None for an empty list.
pub fn capabilities_prompt_block(listed: &[Value], beyond: Option<&str>) -> Option<String> {
    if listed.is_empty() {
        return None;
    }
    let carries = listed.iter().any(|entry| {
        entry
            .get("responsibilities")
            .and_then(Value::as_array)
            .is_some_and(|lines| !lines.is_empty())
    });
    let mut head = if carries {
        format!(
            "{CAPABILITIES_BLOCK_HEAD}\n{}",
            RESPONSIBILITIES_HEAD.replace("{beyond}", beyond.unwrap_or(BEYOND_NOT_READ))
        )
    } else {
        CAPABILITIES_BLOCK_HEAD.to_string()
    };
    let asks_registration = listed.iter().any(|entry| {
        entry
            .get("actions")
            .and_then(Value::as_array)
            .is_some_and(|actions| {
                actions
                    .iter()
                    .any(|action| action.get("requires_registration") == Some(&Value::Bool(true)))
            })
    });
    if asks_registration {
        head.push('\n');
        head.push_str(REGISTRATION_HEAD);
    }
    let whole = listed.iter().map(Value::to_string).collect::<Vec<_>>();
    let fits = |lines: &[String]| {
        head.len() + lines.iter().map(|line| line.len() + 1).sum::<usize>()
            <= CAPABILITIES_PROMPT_MAX_BYTES
    };
    let (lines, short) = if fits(&whole) {
        (whole, false)
    } else {
        let short = listed
            .iter()
            .map(|entry| {
                let mut kept = Map::new();
                for key in [
                    "capability",
                    "description",
                    "responsibilities",
                    "help_error",
                ] {
                    if let Some(value) = entry.get(key) {
                        kept.insert(key.to_string(), value.clone());
                    }
                }
                Value::Object(kept).to_string()
            })
            .collect::<Vec<_>>();
        (short, true)
    };
    let mut block = head;
    let mut left_out = 0;
    for line in lines {
        if block.len() + 1 + line.len() > CAPABILITIES_PROMPT_MAX_BYTES {
            left_out += 1;
            continue;
        }
        block.push('\n');
        block.push_str(&line);
    }
    if short {
        block.push_str(
            "\nTheir inputs are left out here: ask_capability without `capability` lists them.",
        );
    }
    if left_out > 0 {
        block.push_str(&format!(
            "\n{left_out} more left out here: ask_capability without `capability` lists them all."
        ));
    }
    Some(block)
}

/// Whether a turn's block of capabilities carries responsibilities: its head says so only then.
pub fn carries_responsibilities(block: &str) -> bool {
    let start = RESPONSIBILITIES_HEAD
        .split("{beyond}")
        .next()
        .unwrap_or(RESPONSIBILITIES_HEAD);
    block.contains(start)
}

/// A capability's document (docs/digital-executive-v1-layer-3.md §14, step 4): its particular
/// responsibilities, which SY.deploy writes from its package as its door's ILK's document, and
/// only the EDs it works for read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CapabilityDocument {
    /// Its package's id.
    pub capability: String,
    #[serde(default)]
    pub responsibilities: Vec<CapabilityResponsibility>,
}

/// One of a capability's responsibilities: what it is about, and what the ED decides alone.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CapabilityResponsibility {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub limits: String,
}

impl CapabilityDocument {
    /// Its responsibilities as a capability's line carries them: each id as `<capability>/<id>`,
    /// and its limits, none stated when it has none, as the ED's place says it.
    pub fn lines(&self) -> Vec<Value> {
        self.responsibilities
            .iter()
            .map(|responsibility| {
                let limits = responsibility.limits.trim();
                let limits = if limits.is_empty() {
                    NO_LIMITS_STATED
                } else {
                    limits
                };
                json!({
                    "id": format!("{}/{}", self.capability, responsibility.id),
                    "text": responsibility.text,
                    "limits": limits,
                })
            })
            .collect()
    }
}

/// A capability's file, at most `CAPABILITY_DOCUMENT_MAX_BYTES`, whose SHA-256 starts with
/// `hash16`, the name identity gave it.
fn read_capability_file(
    path: &Path,
    hash16: &str,
) -> std::result::Result<CapabilityDocument, String> {
    let file = std::fs::File::open(path).map_err(|err| format!("cannot be opened: {err}"))?;
    let mut bytes = Vec::new();
    file.take(CAPABILITY_DOCUMENT_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("cannot be read: {err}"))?;
    if bytes.len() as u64 > CAPABILITY_DOCUMENT_MAX_BYTES {
        return Err("is past its bound of 64 KiB".to_string());
    }
    let hex: String = Sha256::digest(&bytes)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if hex != hash16 {
        return Err("its bytes are not the ones its name says".to_string());
    }
    serde_json::from_slice(&bytes).map_err(|err| format!("is not a capability's document: {err}"))
}

/// What `ask_capability` keeps across turns: the node's link to its router, its name and its own
/// ILK, and each door's help, kept until the identity region's sequence moves or the ED changes.
/// A help that could not be read is asked again at the next listing.
pub struct CapabilityDirectory {
    router: Arc<RouterDispatcher>,
    node_name: String,
    self_ilk: Option<String>,
    identity: IdentityRead,
    help_timeout: Duration,
    request_timeout: Duration,
    cache: Mutex<HelpCache>,
    /// The people folder its hive receives (`with_people_dir`), where each door's document is;
    /// none, and the block carries no responsibilities.
    people_dir: Option<PathBuf>,
    /// Each door's document by its ILK, with the hash it was read at: the last one read stays
    /// while a newer one has not reached this hive.
    documents: Mutex<HashMap<String, (String, CapabilityDocument)>>,
}

#[derive(Default)]
struct HelpCache {
    /// The identity region's sequence and the ED the help was read for.
    seq: Option<u64>,
    ed: String,
    /// Each door's help, by its node name, as the model reads it.
    help: HashMap<String, Map<String, Value>>,
}

impl CapabilityDirectory {
    /// The directory of the node `node_name` (`AI.ed4qm7k2xa@worker1`), whose own ILK is
    /// `self_ilk`: it reads the identity SHM of the node's hive and asks over `router`.
    pub fn new(
        router: Arc<RouterDispatcher>,
        node_name: impl Into<String>,
        self_ilk: Option<String>,
    ) -> Self {
        let node_name = node_name.into();
        Self {
            router,
            identity: identity_of_node(&node_name),
            node_name,
            self_ilk,
            help_timeout: CAPABILITY_HELP_TIMEOUT,
            request_timeout: CAPABILITY_REQUEST_TIMEOUT,
            cache: Mutex::default(),
            people_dir: None,
            documents: Mutex::default(),
        }
    }

    /// The same, reading each door's document in `people_dir` (`<blob_root>/people`), whose
    /// responsibilities the block carries (docs/digital-executive-v1-layer-3.md §14, step 4).
    pub fn with_people_dir(mut self, people_dir: PathBuf) -> Self {
        self.people_dir = Some(people_dir);
        self
    }

    /// The responsibilities of `door`'s document as its line carries them: its file read by its
    /// SHM hash, and kept by it. One not on this hive yet leaves the last one read in force (none,
    /// the first time).
    fn responsibilities(&self, door: &CapabilityDoor) -> Vec<Value> {
        let (Some(dir), Some(hash16)) = (self.people_dir.as_ref(), door.document_hash.as_deref())
        else {
            return Vec::new();
        };
        let mut documents = self
            .documents
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((hash, document)) = documents.get(&door.ilk_id) {
            if hash == hash16 {
                return document.lines();
            }
        }
        let uuid = door
            .ilk_id
            .trim()
            .strip_prefix("ilk:")
            .unwrap_or(door.ilk_id.as_str())
            .to_ascii_lowercase();
        let file = format!("{CAPABILITY_FILE_PREFIX}-{uuid}_{hash16}.json");
        match read_capability_file(&dir.join(&file), hash16) {
            Ok(document) => {
                let lines = document.lines();
                documents.insert(door.ilk_id.clone(), (hash16.to_string(), document));
                lines
            }
            Err(reason) => {
                tracing::debug!(
                    node_name = %self.node_name,
                    capability = %door.node_name,
                    file = %file,
                    reason = %reason,
                    "a capability's document is not readable on this hive yet: the last one read stays"
                );
                documents
                    .get(&door.ilk_id)
                    .map(|(_, document)| document.lines())
                    .unwrap_or_default()
            }
        }
    }

    /// Each capability's responsibilities on its line of `listed`, from its document.
    fn add_responsibilities(&self, ed: &str, listed: &mut [Value]) {
        if self.people_dir.is_none() {
            return;
        }
        let Ok((_, doors)) = self.doors(ed) else {
            return;
        };
        for entry in listed.iter_mut() {
            let Some(door) = entry
                .get("capability")
                .and_then(Value::as_str)
                .and_then(|name| doors.iter().find(|door| door.node_name == name))
            else {
                continue;
            };
            let lines = self.responsibilities(door);
            if let (false, Some(object)) = (lines.is_empty(), entry.as_object_mut()) {
                object.insert("responsibilities".to_string(), Value::Array(lines));
            }
        }
    }

    /// The ED's capabilities now, and the identity region's sequence they were read at.
    fn doors(&self, ed: &str) -> std::result::Result<(u64, Vec<CapabilityDoor>), String> {
        let snapshot = (self.identity)()?;
        let tenant = own_tenant(&snapshot.ilks, self.self_ilk.as_deref());
        Ok((snapshot.seq, capabilities_of(&snapshot.ilks, ed, tenant)))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HelpCache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The block of `ed`'s capabilities for a turn of its conscious (`capabilities_prompt_block`,
    /// FINDINGS A-479), from the list `ask_capability` gives, each door's help waited for at most
    /// `CAPABILITIES_BLOCK_HELP_TIMEOUT`, and each one's responsibilities; `beyond` says who
    /// approves beyond their limits. None when the ED has none, or identity cannot be read (a
    /// WARN).
    pub async fn prompt_block(&self, ed: &str, beyond: Option<&str>) -> Option<String> {
        let help_timeout = self.help_timeout.min(CAPABILITIES_BLOCK_HELP_TIMEOUT);
        match self.listing_within(ed, help_timeout).await {
            Ok(mut listed) => {
                self.add_responsibilities(ed, &mut listed);
                capabilities_prompt_block(&listed, beyond)
            }
            Err(reason) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    reason = %reason,
                    "the ED's capabilities could not be read: this turn goes without their block"
                );
                None
            }
        }
    }

    /// Every capability of `ed`, each with its help (its description, input schema and actions),
    /// or why its help could not be read.
    async fn listing(&self, ed: &str) -> std::result::Result<Vec<Value>, String> {
        self.listing_within(ed, self.help_timeout).await
    }

    /// `listing`, each door's help waited for at most `help_timeout`.
    async fn listing_within(
        &self,
        ed: &str,
        help_timeout: Duration,
    ) -> std::result::Result<Vec<Value>, String> {
        let (seq, doors) = self.doors(ed)?;
        let (mut known, missing) = {
            let mut cache = self.lock();
            if cache.seq != Some(seq) || cache.ed != ed {
                *cache = HelpCache {
                    seq: Some(seq),
                    ed: ed.to_string(),
                    help: HashMap::new(),
                };
            }
            let known: HashMap<String, std::result::Result<Map<String, Value>, String>> = doors
                .iter()
                .filter_map(|door| {
                    cache
                        .help
                        .get(&door.node_name)
                        .map(|help| (door.node_name.clone(), Ok(help.clone())))
                })
                .collect();
            let missing = doors
                .iter()
                .filter(|door| !known.contains_key(&door.node_name))
                .map(|door| door.node_name.clone())
                .collect::<Vec<_>>();
            (known, missing)
        };
        let mut asks = JoinSet::new();
        for door in missing {
            let router = self.router.clone();
            let timeout = help_timeout;
            asks.spawn(async move {
                let help = ask_help(&router, &door, timeout).await;
                (door, help)
            });
        }
        let mut read = Vec::new();
        while let Some(asked) = asks.join_next().await {
            let Ok((door, help)) = asked else {
                continue;
            };
            if let Err(reason) = &help {
                tracing::warn!(
                    node_name = %self.node_name,
                    capability = %door,
                    reason = %reason,
                    "ask_capability: a capability's help could not be read; asked again next time"
                );
            }
            if let Ok(help) = &help {
                read.push((door.clone(), help.clone()));
            }
            known.insert(door, help);
        }
        {
            let mut cache = self.lock();
            if cache.seq == Some(seq) && cache.ed == ed {
                cache.help.extend(read);
            }
        }
        Ok(doors
            .iter()
            .map(|door| {
                let mut entry = Map::new();
                entry.insert("capability".to_string(), json!(door.node_name));
                match known.remove(&door.node_name) {
                    Some(Ok(help)) => entry.extend(help),
                    Some(Err(reason)) => {
                        entry.insert("help_error".to_string(), json!(reason));
                    }
                    None => {
                        entry.insert("help_error".to_string(), json!("not asked"));
                    }
                }
                Value::Object(entry)
            })
            .collect())
    }

    /// Sends `door` a `CAPABILITY_REQUEST` and waits for its answer, as the tool gives it.
    async fn request(&self, door: &str, payload: Value, request_id: &str) -> Value {
        let started = Instant::now();
        let answer = self
            .router
            .send_system_rpc(SystemRpcRequest {
                target: door,
                request_msg: MSG_CAPABILITY_REQUEST,
                response_msg: MSG_CAPABILITY_REQUEST_RESPONSE,
                payload,
                timeout: self.request_timeout,
            })
            .await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        match answer {
            Ok(msg) => {
                let answer = capability_answer(door, request_id, msg.payload);
                let field = |key: &str| answer.get(key).and_then(Value::as_str).unwrap_or("");
                let (status, error_code) = (field("status"), field("error_code"));
                tracing::info!(
                    node_name = %self.node_name,
                    capability = %door,
                    request_id = %request_id,
                    trace_id = %msg.routing.trace_id,
                    status = %status,
                    error_code = %error_code,
                    elapsed_ms,
                    "ask_capability: the capability answered"
                );
                answer
            }
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name,
                    capability = %door,
                    request_id = %request_id,
                    error = %err,
                    elapsed_ms,
                    "ask_capability: the capability did not answer"
                );
                unavailable(door, request_id, &err, self.request_timeout)
            }
        }
    }
}

/// A door's help (`WF_HELP_RESPONSE`), as the model reads it: its workflow type, description,
/// input schema and, when it names them, its actions.
async fn ask_help(
    router: &RouterDispatcher,
    door: &str,
    timeout: Duration,
) -> std::result::Result<Map<String, Value>, String> {
    let answer = router
        .send_system_rpc(SystemRpcRequest {
            target: door,
            request_msg: MSG_WF_HELP,
            response_msg: MSG_WF_HELP_RESPONSE,
            payload: json!({}),
            timeout,
        })
        .await
        .map_err(|err| format!("it did not answer its help: {err}"))?;
    let payload = answer.payload;
    if payload.get("ok").and_then(Value::as_bool) != Some(true) {
        let code = payload
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("not ok");
        let detail = payload.get("detail").and_then(Value::as_str).unwrap_or("");
        return Err(format!("its help answered {code}: {detail}"));
    }
    let mut help = Map::new();
    for key in ["workflow_type", "description", "input_schema", "actions"] {
        if let Some(value) = payload.get(key).filter(|value| !value.is_null()) {
            help.insert(key.to_string(), value.clone());
        }
    }
    Ok(help)
}

/// The tool's result for a door's `CAPABILITY_REQUEST_RESPONSE` payload: the payload as the door
/// answered it, naming the capability (stage 3 §6). A WF engine's own refusal (`{ok: false, error,
/// detail}`, before its definition runs) reads as an error of the same shape; an answer with no
/// status is `invalid_capability_answer`.
fn capability_answer(door: &str, request_id: &str, payload: Value) -> Value {
    match payload {
        Value::Object(mut answer)
            if answer
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|status| !status.trim().is_empty()) =>
        {
            answer.insert("capability".to_string(), json!(door));
            answer
                .entry("request_id".to_string())
                .or_insert_with(|| json!(request_id));
            Value::Object(answer)
        }
        Value::Object(answer) if answer.get("ok") == Some(&Value::Bool(false)) => json!({
            "status": "error",
            "request_id": request_id,
            "capability": door,
            "error_code": answer.get("error").and_then(Value::as_str).unwrap_or("error"),
            "message": answer.get("detail").and_then(Value::as_str).unwrap_or(""),
        }),
        _ => tool_error(
            INVALID_CAPABILITY_ANSWER,
            &format!("{door} answered without a status; its answer is not used"),
            false,
            Some((door, request_id)),
        ),
    }
}

/// The tool's error for a request that got no answer.
fn unavailable(door: &str, request_id: &str, err: &RpcError, timeout: Duration) -> Value {
    let (message, retryable) = match err {
        RpcError::Timeout { .. } => (
            format!(
                "{door} did not answer within {} s. It may still be working on the request: do \
                 not ask again now; tell the person you could not get the answer yet",
                timeout.as_secs()
            ),
            false,
        ),
        RpcError::NotTaken { retryable, .. } => {
            (format!("{door} did not take the request"), *retryable)
        }
        RpcError::Unreachable { .. } | RpcError::TtlExceeded { .. } | RpcError::Disconnected => {
            (format!("{door} cannot be reached now"), true)
        }
        other => (format!("{door} could not be asked: {other}"), false),
    };
    tool_error(
        CAPABILITY_UNAVAILABLE,
        &message,
        retryable,
        Some((door, request_id)),
    )
}

/// A failure of `ask_capability`, in the shape every tool's has, naming the capability and the
/// request when there is one.
fn tool_error(code: &str, message: &str, retryable: bool, request: Option<(&str, &str)>) -> Value {
    let mut error = json!({
        "status": "error",
        "error_code": code,
        "message": format!("{ASK_CAPABILITY_TOOL}: {message}"),
        "retryable": retryable
    });
    if let Some((door, request_id)) = request {
        error["capability"] = json!(door);
        error["request_id"] = json!(request_id);
    }
    error
}

/// `ask_capability` for one turn: the directory the node keeps, the ED the agent speaks as when the
/// turn starts (None while identity does not confirm it), the turn's conversation, and the turn's
/// files, which those a capability returns join (docs/digital-executive-v1-layer-3.md §14, step 4).
pub struct AskCapabilityTool {
    directory: Arc<CapabilityDirectory>,
    ed: Option<String>,
    conversation: Option<CapabilityConversation>,
    files: Arc<TurnFiles>,
    /// How long it waits for the files of an answer, for all of them (`FILES_WAIT`).
    files_wait: Duration,
    /// The turn's answer, which a door's `REGISTRATION_REQUIRED` holds (`holding`).
    answer: Option<Arc<TurnAnswer>>,
    /// The name the medium showed of whoever wrote the turn's message (`shown_as`).
    shown_name: Option<String>,
}

impl AskCapabilityTool {
    pub fn new(
        directory: Arc<CapabilityDirectory>,
        ed: Option<String>,
        conversation: Option<CapabilityConversation>,
        files: Arc<TurnFiles>,
    ) -> Self {
        Self {
            directory,
            ed: ed
                .map(|ed| ed.trim().to_string())
                .filter(|ed| !ed.is_empty()),
            conversation,
            files,
            files_wait: FILES_WAIT,
            answer: None,
            shown_name: None,
        }
    }

    /// The turn's answer, which the tool holds when a door answers `REGISTRATION_REQUIRED`
    /// (docs/registration-by-capability-v1.md §2, step 4): the frontdesk writes to the person then,
    /// and nothing the turn writes is sent.
    pub fn holding(mut self, answer: Arc<TurnAnswer>) -> Self {
        self.answer = Some(answer);
        self
    }

    /// The name the medium showed of whoever wrote the turn's message, unverified
    /// (`TurnOrigin::shown_name`): a request carries it beside its conversation (`sender_name`),
    /// in one line of `SENDER_NAME_MAX_CHARS` at most, and its door gives it to the frontdesk alone,
    /// which offers it to the person it registers (§6, detail 8). Never an address, and never the
    /// model's.
    pub fn shown_as(mut self, name: Option<&str>) -> Self {
        self.shown_name = name
            .map(|name| {
                one_line(name)
                    .chars()
                    .take(SENDER_NAME_MAX_CHARS)
                    .collect::<String>()
            })
            .filter(|name| !name.is_empty());
        self
    }

    /// What the model reads of `files`, those `door`'s answer to `request_id` carries
    /// (docs/digital-executive-v1-layer-3.md §14, step 4): `files`, the name, type and size of each
    /// one that is in the hive's blob within `files_wait`, which joins the turn's files
    /// (`TurnFiles::join_returned`) and goes in its answer unless a message takes it;
    /// `files_missing`, the names of those that are not, or whose ref is no blob's, past
    /// `MESSAGE_FILES_MAX` as well; and a `note` on what it may do with them, which names those the
    /// answer has no room for. Never their refs: the case tools name a file of the turn, and the
    /// blob's name is the permission to read it (FINDINGS A-106).
    async fn returned_files(
        &self,
        door: &str,
        request_id: &str,
        files: Value,
    ) -> Map<String, Value> {
        let entries = match files {
            Value::Null => Vec::new(),
            Value::Array(entries) => entries,
            other => vec![other],
        };
        if entries.is_empty() {
            return Map::new();
        }
        let mut refs = Vec::new();
        let mut missing = Vec::new();
        for (at, entry) in entries.iter().enumerate() {
            match serde_json::from_value::<BlobRef>(entry.clone()) {
                Ok(file) if at < MESSAGE_FILES_MAX && file.validate().is_ok() => refs.push(file),
                _ => missing.push(
                    entry
                        .get("filename_original")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .unwrap_or("a file with no name")
                        .to_string(),
                ),
            }
        }
        let refused = missing.len();
        let joined = self.files.join_returned(refs, self.files_wait).await;
        missing.extend(
            joined
                .missing
                .iter()
                .map(|file| file.filename_original.trim().to_string()),
        );
        // Their number alone: their names are the person's, their blobs' the permission to read
        // them (FINDINGS A-106).
        if missing.is_empty() {
            tracing::info!(
                node_name = %self.directory.node_name,
                capability = %door,
                request_id = %request_id,
                files = joined.arrived.len(),
                left_out = joined.left_out.len(),
                "ask_capability: the capability's files joined the turn's"
            );
        } else {
            tracing::warn!(
                node_name = %self.directory.node_name,
                capability = %door,
                request_id = %request_id,
                files = joined.arrived.len(),
                left_out = joined.left_out.len(),
                refused,
                not_arrived = joined.missing.len(),
                wait_ms = self.files_wait.as_millis() as u64,
                "ask_capability: some of the capability's files are not the turn's"
            );
        }
        let mut view = Map::new();
        let mut note = Vec::new();
        if !joined.arrived.is_empty() {
            let listed = joined
                .arrived
                .iter()
                .map(|file| {
                    json!({
                        "name": file.filename_original.trim(),
                        "mime": file.mime,
                        "size": file.size,
                    })
                })
                .collect::<Vec<_>>();
            view.insert("files".to_string(), Value::Array(listed));
            note.push(
                "Its files are your turn's now: your answer carries them unless case_write, \
                 case_tell or task_add sends them by name."
                    .to_string(),
            );
        }
        if !joined.left_out.is_empty() {
            let names = joined
                .left_out
                .iter()
                .map(|file| file.filename_original.trim())
                .collect::<Vec<_>>();
            note.push(format!(
                "Your answer carries {MESSAGE_FILES_MAX} files at most, so it leaves out {}: only \
                 a message that names them sends them.",
                names.join(", ")
            ));
        }
        if !missing.is_empty() {
            view.insert("files_missing".to_string(), json!(missing));
            note.push(
                "`files_missing` did not reach this hive's blob: they cannot be sent.".to_string(),
            );
        }
        if !note.is_empty() {
            view.insert("note".to_string(), json!(note.join(" ")));
        }
        view
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskCapabilityArgs {
    #[serde(default)]
    capability: Option<String>,
    #[serde(default)]
    input: Option<Value>,
}

#[async_trait]
impl AgentTool for AskCapabilityTool {
    fn card() -> ToolCard {
        ToolCard {
            name: ASK_CAPABILITY_TOOL.to_string(),
            summary: "Ask one of your executive's capabilities for data or an action, and get its \
                answer."
                .to_string(),
            when_to_use: "When the person asks for something a system behind you holds, does or \
                answers (an invoice, an order, a record, a support answer): your turn lists your \
                capabilities, what each does and its input; call it with one of them and that \
                input. Without `capability`, it lists them again."
                .to_string(),
            limits: [
                "Only the capabilities of the executive you speak as, while identity confirms \
                 it.",
                "It waits up to 60 s. `pending` means the result comes later, as a new message \
                 in this conversation: tell the person you will let them know.",
                "The request carries this conversation by itself: `input` holds only what the \
                 capability's `input_schema` asks.",
            ]
            .map(String::from)
            .into(),
            present_when: "the agent's config names the person it speaks as (`speaks_as`), a \
                Digital Executive's conscious; it lists or asks a capability only while identity \
                confirms that person"
                .to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "capability": {
                        "type": "string",
                        "minLength": 1,
                        "description": "The capability, by the name the list gives it: its \
                            door's node name, such as WF.billing.ed4qm7k2xa@worker1. Leave it out \
                            to list your capabilities."
                    },
                    "input": {
                        "type": "object",
                        "description": "What the capability takes, by its input_schema. Only \
                            with `capability`; {} when absent."
                    }
                },
                "additionalProperties": false
            }),
            output: json!({
                "description": "Without `capability`: `{status: \"ok\", capabilities: \
                    [{capability, description, input_schema, actions?}]}`. With one: its \
                    answer, `{status: \"done\" | \"pending\" | \"error\", request_id, \
                    capability, result?, error_code?, message?, files?, files_missing?, \
                    note?}`.",
                "oneOf": [
                    {
                        "type": "object",
                        "properties": {
                            "status": { "const": "ok" },
                            "capabilities": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "capability": { "type": "string" },
                                        "workflow_type": { "type": "string" },
                                        "description": { "type": "string" },
                                        "input_schema": {
                                            "description": "What its `input` takes, as a JSON \
                                                schema."
                                        },
                                        "actions": {
                                            "description": "Its actions and what each does, \
                                                when it names them."
                                        },
                                        "help_error": {
                                            "type": "string",
                                            "description": "Why its help could not be read now."
                                        }
                                    },
                                    "required": ["capability"]
                                }
                            }
                        },
                        "required": ["status", "capabilities"]
                    },
                    {
                        "type": "object",
                        "properties": {
                            "status": { "enum": ["done", "pending", "error"] },
                            "request_id": { "type": "string" },
                            "capability": { "type": "string" },
                            "result": { "description": "What the capability answered." },
                            "error_code": { "type": "string" },
                            "message": { "type": "string" },
                            "files": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "name": { "type": "string" },
                                        "mime": { "type": "string" },
                                        "size": { "type": "integer" }
                                    }
                                },
                                "description": "The files it returned, once in this hive's blob \
                                    (it waits up to 20 s for them): your turn's now. Your answer \
                                    carries them unless case_write, case_tell or task_add sends \
                                    them by name."
                            },
                            "files_missing": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "The names of the files it returned that did not \
                                    reach this hive's blob: they cannot be sent."
                            },
                            "note": {
                                "type": "string",
                                "description": "What you may do with its files, or what its \
                                    refusal for a registered person means for this turn."
                            }
                        },
                        "required": ["status", "request_id", "capability"]
                    },
                    {
                        "type": "object",
                        "properties": {
                            "status": { "const": "error" },
                            "error_code": {
                                "enum": [
                                    NO_CAPABILITIES,
                                    UNKNOWN_CAPABILITY,
                                    NO_CONVERSATION,
                                    CAPABILITY_UNAVAILABLE,
                                    INVALID_CAPABILITY_ANSWER
                                ]
                            },
                            "message": { "type": "string" },
                            "retryable": { "type": "boolean" }
                        },
                        "required": ["status", "error_code", "message", "retryable"]
                    }
                ]
            }),
            errors: vec![
                ToolErrorCode::new(
                    NO_CAPABILITIES,
                    "You speak as no executive that identity confirms now, so you have no \
                     capabilities: answer without them.",
                ),
                ToolErrorCode::new(
                    UNKNOWN_CAPABILITY,
                    "No capability of yours has that name; the message names the ones you have.",
                ),
                ToolErrorCode::new(
                    NO_CONVERSATION,
                    "The current message names no thread or no node it came through, which a \
                     request carries: nothing was asked.",
                ),
                ToolErrorCode::new(
                    CAPABILITY_UNAVAILABLE,
                    "The capability did not answer: it cannot be reached, did not take the \
                     request, or took more than 60 s. A request that timed out may still run: \
                     do not ask again at once. `retryable` says whether asking again may help.",
                ),
                ToolErrorCode::new(
                    INVALID_CAPABILITY_ANSWER,
                    "The capability answered without a status: its answer is not used.",
                ),
                ToolErrorCode::new(
                    "INVALID_INPUT",
                    "The capability's own: `input` does not follow its input_schema. Fix it and \
                     ask again.",
                ),
                ToolErrorCode::new(
                    "UNAUTHORIZED",
                    "The capability's own: it does not take requests from you.",
                ),
                ToolErrorCode::new(
                    REGISTRATION_REQUIRED,
                    "The capability's own: the action is for a registered person, and the person \
                     of this conversation is not registered yet. The frontdesk asks them to \
                     register now, in this conversation, and nothing you write in this turn is \
                     sent: end your turn, and do not write to them by another tool. How it \
                     ended comes as a new message in this conversation; ask the action again \
                     then.",
                ),
                ToolErrorCode::new(
                    PERSON_REQUIRED,
                    "The capability's own: the action is for a registered person, and nobody \
                     can be asked to register in this conversation (it names no person, it is \
                     with another executive, or it takes no answer; the message says which). \
                     Ask it in the conversation of the person it is for, when they write to you.",
                ),
            ],
        }
    }

    async fn call(&self, arguments: Value) -> Result<Value> {
        let args: AskCapabilityArgs = serde_json::from_value(arguments).map_err(|err| {
            AiSdkError::Protocol(format!("{ASK_CAPABILITY_TOOL}: invalid arguments: {err}"))
        })?;
        let Some(ed) = self.ed.as_deref() else {
            return Ok(tool_error(
                NO_CAPABILITIES,
                "this agent speaks as no executive that identity confirms, so it has no \
                 capabilities",
                false,
                None,
            ));
        };
        let directory = &self.directory;
        let Some(name) = trimmed(args.capability.as_deref()) else {
            if args.input.is_some() {
                return Err(AiSdkError::Protocol(format!(
                    "{ASK_CAPABILITY_TOOL}: `input` goes with `capability`; without it the tool \
                     lists the capabilities"
                )));
            }
            return Ok(match directory.listing(ed).await {
                Ok(capabilities) => json!({"status": "ok", "capabilities": capabilities}),
                Err(reason) => tool_error(CAPABILITY_UNAVAILABLE, &reason, true, None),
            });
        };
        let input = match args.input {
            None => json!({}),
            Some(input @ Value::Object(_)) => input,
            Some(_) => {
                return Err(AiSdkError::Protocol(format!(
                    "{ASK_CAPABILITY_TOOL}: `input` must be an object"
                )))
            }
        };
        let doors = match directory.doors(ed) {
            Ok((_, doors)) => doors,
            Err(reason) => return Ok(tool_error(CAPABILITY_UNAVAILABLE, &reason, true, None)),
        };
        let Some(door) = doors
            .iter()
            .find(|door| door.node_name.eq_ignore_ascii_case(&name))
        else {
            let names = doors
                .iter()
                .map(|door| door.node_name.as_str())
                .collect::<Vec<_>>();
            let have = if names.is_empty() {
                "you have none".to_string()
            } else {
                format!("yours: {}", names.join(", "))
            };
            return Ok(tool_error(
                UNKNOWN_CAPABILITY,
                &format!("no capability named {name:?}; {have}"),
                false,
                None,
            ));
        };
        let Some(conversation) = self.conversation.as_ref() else {
            return Ok(tool_error(
                NO_CONVERSATION,
                "the current message names no thread or no node it came through",
                false,
                None,
            ));
        };
        let request_id = uuid::Uuid::new_v4().to_string();
        let mut payload = json!({
            "request_id": request_id,
            "ed_ilk": ed,
            "input": input,
            "conversation": conversation,
        });
        if let Some(name) = &self.shown_name {
            payload["sender_name"] = json!(name);
        }
        tracing::info!(
            node_name = %directory.node_name,
            capability = %door.node_name,
            request_id = %request_id,
            thread_id = %conversation.thread_id,
            io_node = %conversation.io_node,
            "ask_capability: asking a capability"
        );
        let mut answer = directory
            .request(&door.node_name, payload, &request_id)
            .await;
        let files = answer
            .as_object_mut()
            .and_then(|answer| answer.remove("files"));
        if let (Some(files), Value::Object(answer)) = (files, &mut answer) {
            let view = self
                .returned_files(&door.node_name, &request_id, files)
                .await;
            answer.extend(view);
        }
        let refused = answer
            .get("error_code")
            .and_then(Value::as_str)
            .map(str::to_string);
        if refused.as_deref() == Some(PERSON_REQUIRED) {
            add_note(&mut answer, PERSON_REQUIRED_NOTE);
        }
        if refused.as_deref() == Some(REGISTRATION_REQUIRED) {
            match &self.answer {
                Some(turn) => {
                    turn.hold_for_registration();
                    add_note(&mut answer, REGISTRATION_REQUIRED_NOTE);
                    tracing::info!(
                        node_name = %directory.node_name,
                        capability = %door.node_name,
                        request_id = %request_id,
                        thread_id = %conversation.thread_id,
                        "ask_capability: the conversation's person is not registered; the \
                         frontdesk asks them, and this turn's answer is held"
                    );
                }
                None => tracing::warn!(
                    node_name = %directory.node_name,
                    capability = %door.node_name,
                    request_id = %request_id,
                    "ask_capability: a capability answered REGISTRATION_REQUIRED to a turn \
                     whose answer this tool cannot hold: the person may get two messages"
                ),
            }
        }
        Ok(answer)
    }
}

/// Adds `text` to a result's `note`, after what it already says.
fn add_note(answer: &mut Value, text: &str) {
    let Value::Object(answer) = answer else {
        return;
    };
    let note = match answer.get("note").and_then(Value::as_str) {
        Some(said) if !said.trim().is_empty() => format!("{said} {text}"),
        _ => text.to_string(),
    };
    answer.insert("note".to_string(), Value::String(note));
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use fluxbee_sdk::blob::{BlobConfig, BlobToolkit};
    use fluxbee_sdk::protocol::{Meta, Routing};
    use fluxbee_sdk::{
        OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcherTestHarness,
    };

    use super::*;

    const ED: &str = "ilk:7a1f0c3e-1111-4c2b-9d3e-0123456789ab";
    const OTHER_ED: &str = "ilk:7a1f0c3e-2222-4c2b-9d3e-0123456789ab";
    const CONSCIOUS: &str = "ilk:7a1f0c3e-3333-4c2b-9d3e-0123456789ab";
    const ACME: &str = "tnt:00000000-0000-4000-8000-00000000000a";
    const OTHER_TENANT: &str = "tnt:00000000-0000-4000-8000-00000000000b";
    const DOOR: &str = "WF.billing.ed4qm7k2xa@worker1";
    /// The ICH of the connection the person's conversation came by: its IO node's own.
    const ICH: &str = "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab";
    const DOOR_FOR_ALL: &str = "WF.calendar.acme@worker1";

    fn ilk(
        ilk_id: &str,
        node: Option<&str>,
        tenant: &str,
        works_for: Option<&str>,
        work_role: Option<&str>,
    ) -> IdentityIlkOption {
        IdentityIlkOption {
            ilk_id: ilk_id.to_string(),
            tenant_id: tenant.to_string(),
            display_name: node.map(str::to_string),
            handler_node: node.map(str::to_string),
            registration_status: "complete".to_string(),
            ilk_type: "agent".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: false,
            works_for: works_for.map(str::to_string),
            work_role: work_role.map(str::to_string),
            document_hash: None,
        }
    }

    /// The ED's conscious, its two capabilities (its own and its tenant's), and what is not one of
    /// them: another ED's capability, another tenant's capability for all, a connector, a
    /// capability with no node.
    fn identity(seq: u64) -> IdentityIlkSnapshot {
        IdentityIlkSnapshot {
            seq,
            ilks: vec![
                ilk(
                    CONSCIOUS,
                    Some("AI.ed4qm7k2xa@worker1"),
                    ACME,
                    Some(ED),
                    Some("conscious"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000001",
                    Some(DOOR),
                    ACME,
                    Some(ED),
                    Some("capability"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000002",
                    Some(DOOR_FOR_ALL),
                    ACME,
                    None,
                    Some("capability"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000003",
                    Some("WF.billing.other@worker1"),
                    ACME,
                    Some(OTHER_ED),
                    Some("capability"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000004",
                    Some("WF.calendar.beta@worker1"),
                    OTHER_TENANT,
                    None,
                    Some("capability"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000005",
                    Some("IO.crm.ed4qm7k2xa@worker1"),
                    ACME,
                    Some(ED),
                    Some("connector"),
                ),
                ilk(
                    "ilk:00000000-0000-4000-8000-000000000006",
                    None,
                    ACME,
                    Some(ED),
                    Some("capability"),
                ),
            ],
        }
    }

    #[test]
    fn an_eds_capabilities_are_its_own_and_its_tenants_for_every_ed() {
        let snapshot = identity(1);
        let doors = capabilities_of(&snapshot.ilks, ED, Some(ACME));
        assert_eq!(
            doors,
            vec![
                CapabilityDoor {
                    node_name: DOOR.to_string(),
                    ilk_id: "ilk:00000000-0000-4000-8000-000000000001".to_string(),
                    for_every_ed: false,
                    document_hash: None,
                },
                CapabilityDoor {
                    node_name: DOOR_FOR_ALL.to_string(),
                    ilk_id: "ilk:00000000-0000-4000-8000-000000000002".to_string(),
                    for_every_ed: true,
                    document_hash: None,
                },
            ]
        );
        // Without the node's tenant, only the ED's own; another ED has its own.
        let names = |doors: Vec<CapabilityDoor>| {
            doors
                .into_iter()
                .map(|door| door.node_name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(capabilities_of(&snapshot.ilks, ED, None)), [DOOR]);
        assert_eq!(
            names(capabilities_of(&snapshot.ilks, OTHER_ED, Some(ACME))),
            ["WF.billing.other@worker1", DOOR_FOR_ALL]
        );
        assert_eq!(own_tenant(&snapshot.ilks, Some(CONSCIOUS)), Some(ACME));
        assert_eq!(
            own_tenant(&snapshot.ilks, Some(&CONSCIOUS.to_ascii_uppercase())),
            Some(ACME),
            "the spelling of the node's own ILK does not matter"
        );
        assert_eq!(own_tenant(&snapshot.ilks, None), None);
    }

    fn person_message() -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-io".to_string(),
                src_l2_name: Some("IO.wapp.ed4qm7k2xa@worker1".to_string()),
                dst: Destination::Unicast("uuid-of-the-conscious".to_string()),
                ttl: 16,
                trace_id: "trace-person".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                src_ilk: Some("ilk:00000000-0000-4000-8000-0000000000aa".to_string()),
                dst_ilk: Some(ED.to_string()),
                thread_id: Some("thread-ana".to_string()),
                ich: Some(ICH.to_string()),
                context: Some(json!({
                    "io": {
                        "channel": "whatsapp",
                        "conversation": {"kind": "pair"},
                        "sender": {"kind": "user", "name": "Ana"},
                        "message": {"id": "wamid.1", "parts": 1, "takes_answer": true}
                    }
                })),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "how is invoice A-1032?"}),
        }
    }

    fn conversation() -> CapabilityConversation {
        CapabilityConversation {
            thread_id: "thread-ana".to_string(),
            person_ilk: Some("ilk:00000000-0000-4000-8000-0000000000aa".to_string()),
            io_node: "IO.wapp.ed4qm7k2xa@worker1".to_string(),
            ich: Some(ICH.to_string()),
            channel: Some("whatsapp".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    fn result_message(sender: &str, result: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-door".to_string(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast("uuid-of-the-conscious".to_string()),
                ttl: 16,
                trace_id: "trace-notify".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                msg: Some("capability_result".to_string()),
                src_ilk: Some("ilk:00000000-0000-4000-8000-000000000001".to_string()),
                thread_id: Some("thread-ana".to_string()),
                context: Some(json!({ CAPABILITY_RESULT_KEY: result })),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "Invoice A-1032 is paid."}),
        }
    }

    fn done_result() -> Value {
        json!({
            "request_id": "req-1",
            "capability": DOOR,
            "status": "done",
            "result": {"state": "paid", "date": "2026-11-12"},
            "conversation": conversation(),
        })
    }

    #[test]
    fn a_turns_conversation_is_the_messages_or_the_results_never_the_models() {
        assert_eq!(
            CapabilityConversation::of_turn(&person_message()),
            Some(conversation())
        );
        // A conversation others read, as its IO wrote of it (docs/io/io-slack-v1.md §12.17): the
        // conversation keeps the fact, on the wire only when it is so, and one kept before reads
        // as read by nobody else.
        let mut group = person_message();
        if let Some(context) = group.meta.context.as_mut() {
            context["io"]["conversation"] =
                json!({"kind": "channel", "others": {"count": 2, "names": ["Pedro", "Tania"]}});
        }
        let group = CapabilityConversation::of_turn(&group).expect("a conversation");
        assert!(group.others_read);
        assert_eq!(serde_json::to_value(&group).unwrap()["others_read"], true);
        let kept = serde_json::to_value(conversation()).unwrap();
        assert!(kept.get("others_read").is_none(), "{kept}");
        let read: CapabilityConversation = serde_json::from_value(kept).unwrap();
        assert!(!read.others_read);
        // Without the IO's context or a person: null on the wire, as the contract says.
        let mut bare = person_message();
        bare.meta.context = None;
        bare.meta.src_ilk = None;
        let bare = CapabilityConversation::of_turn(&bare).expect("a conversation");
        assert_eq!(
            serde_json::to_value(&bare).unwrap(),
            json!({"thread_id": "thread-ana", "person_ilk": null,
                   "io_node": "IO.wapp.ed4qm7k2xa@worker1", "ich": ICH, "channel": null,
                   "takes_answer": false})
        );
        // One kept in the shape before (a route in it, no ICH) is no conversation an answer goes
        // by: nothing of the old shape is read (docs/ich-and-identifiers-v1.md §11).
        let kept: CapabilityConversation = serde_json::from_value(json!({
            "thread_id": "thread-ana", "io_node": "IO.wapp.ed4qm7k2xa@worker1",
            "reply_target": {"kind": "wapp_post", "address": "5491100000000"}
        }))
        .expect("a conversation");
        assert_eq!((kept.ich, kept.takes_answer), (None, false));
        // No thread, or no node it came through: none.
        let mut threadless = person_message();
        threadless.meta.thread_id = Some(" ".to_string());
        assert_eq!(CapabilityConversation::of_turn(&threadless), None);
        let mut nodeless = person_message();
        nodeless.routing.src_l2_name = None;
        assert_eq!(CapabilityConversation::of_turn(&nodeless), None);
        // A result's turn is in the result's conversation, not the door's.
        assert_eq!(
            CapabilityConversation::of_turn(&result_message(DOOR, done_result())),
            Some(conversation())
        );
    }

    fn screen(msg: &mut Message, ed: Option<&str>) -> ResultScreen {
        screen_capability_result(msg, false, ed, Some(CONSCIOUS), || Ok(identity(7)))
    }

    #[test]
    fn a_result_is_taken_only_from_one_of_the_eds_capabilities() {
        // From the ED's own door, and from its tenant's door for every ED.
        for door in [DOOR, DOOR_FOR_ALL] {
            let mut msg = result_message(door, done_result());
            msg.meta.thread_id = Some("another-thread".to_string());
            assert_eq!(
                screen(&mut msg, Some(ED)),
                ResultScreen::Accepted {
                    capability: door.to_string(),
                    request_id: "req-1".to_string()
                }
            );
            // The sender is the capability, and the conversation's thread the turn's.
            let result = capability_result_of(&msg).expect("kept");
            assert_eq!(result.capability, door);
            assert_eq!(msg.meta.thread_id.as_deref(), Some("thread-ana"));
            assert_eq!(result_conversation(&msg), Some(conversation()));
        }

        // From any other sender, or to an agent that speaks as no ED: the field goes, and the message
        // runs.
        for (sender, ed) in [
            ("WF.billing.other@worker1", Some(ED)),
            ("WF.calendar.beta@worker1", Some(ED)),
            ("IO.crm.ed4qm7k2xa@worker1", Some(ED)),
            ("AI.someone@worker1", Some(ED)),
            (DOOR, None),
            (DOOR, Some("  ")),
        ] {
            let mut msg = result_message(sender, done_result());
            assert!(
                matches!(screen(&mut msg, ed), ResultScreen::Ignored(_)),
                "{sender} {ed:?}"
            );
            assert!(msg.meta.context.as_ref().unwrap()[CAPABILITY_RESULT_KEY].is_null());
            assert_eq!(capability_result_of(&msg), None);
            assert_eq!(result_conversation(&msg), None);
        }
        let mut senderless = result_message(DOOR, done_result());
        senderless.routing.src_l2_name = None;
        assert!(matches!(
            screen(&mut senderless, Some(ED)),
            ResultScreen::Ignored(_)
        ));

        // From one of them, but not as the contract says: never run.
        let mut odd = done_result();
        odd["conversation"]["io_node"] = json!(DOOR);
        let mut no_thread = done_result();
        no_thread["conversation"]["thread_id"] = json!("");
        let mut no_request = done_result();
        no_request["request_id"] = json!(" ");
        for result in [odd, no_thread, no_request, json!("done")] {
            let mut msg = result_message(DOOR, result.clone());
            assert!(
                matches!(screen(&mut msg, Some(ED)), ResultScreen::Dropped(_)),
                "{result}"
            );
        }
        // With the ED not confirmed yet, or identity not readable: not now, and it keeps its field.
        for (ed, identity) in [
            (None, Ok(identity(7))),
            (Some(ED), Err("no region".to_string())),
        ] {
            let mut msg = result_message(DOOR, done_result());
            let screen = screen_capability_result(&mut msg, true, ed, Some(CONSCIOUS), || identity);
            assert!(matches!(screen, ResultScreen::NotNow(_)), "{screen:?}");
            assert_eq!(result_conversation(&msg), Some(conversation()));
        }

        // A message without the field, or that is not a user message, is not screened.
        let mut plain = person_message();
        assert_eq!(screen(&mut plain, Some(ED)), ResultScreen::Absent);
        let mut control = result_message(DOOR, done_result());
        control.meta.msg_type = "system".to_string();
        assert_eq!(screen(&mut control, Some(ED)), ResultScreen::Absent);
        assert_eq!(capability_result_of(&control), None);
    }

    #[test]
    fn the_answer_to_a_result_goes_to_the_persons_io_never_to_the_door() {
        let msg = result_message(DOOR, done_result());
        let mut reply = crate::message::build_reply_message_runtime_src(
            &msg,
            json!({"type": "text", "content": "Your invoice is paid."}),
        );
        assert!(matches!(
            &reply.routing.dst,
            Destination::Unicast(dst) if dst == "uuid-of-the-door"
        ));
        address_to_conversation(&mut reply, &conversation());
        assert!(matches!(
            &reply.routing.dst,
            Destination::Unicast(dst) if dst == "IO.wapp.ed4qm7k2xa@worker1"
        ));
        assert_eq!(
            reply.meta.dst_ilk.as_deref(),
            Some("ilk:00000000-0000-4000-8000-0000000000aa")
        );
        assert_eq!(reply.meta.thread_id.as_deref(), Some("thread-ana"));
        assert_eq!(reply.meta.src_ilk, None, "the runtime stamps the ED");
        // By the connection the conversation came by, and with no way back in it: the node goes on
        // from the conversation's last message (docs/ich-and-identifiers-v1.md §6.2).
        assert_eq!(reply.meta.ich.as_deref(), Some(ICH));
        assert_eq!(reply.meta.context, Some(json!({})));
        // The copies the node asked for go with it, and nothing else of the door's.
        let mut reply = crate::message::build_reply_message_runtime_src(&msg, json!({}));
        reply.meta.context =
            Some(json!({"io": {"cc": ["ilk:marta"], "in_reply_to": "the door's"}, "trace": []}));
        address_to_conversation(&mut reply, &conversation());
        assert_eq!(
            reply.meta.context,
            Some(json!({"io": {"cc": ["ilk:marta"]}, "trace": []}))
        );
        // A conversation that takes no answer: no io block of the door's either.
        let mut reply = crate::message::build_reply_message_runtime_src(&msg, json!({}));
        reply.meta.context = Some(json!({"io": {"in_reply_to": "the door's"}, "trace": []}));
        let mut no_answer = conversation();
        no_answer.takes_answer = false;
        address_to_conversation(&mut reply, &no_answer);
        assert_eq!(reply.meta.context, Some(json!({"trace": []})));
    }

    #[test]
    fn the_model_reads_the_result_ahead_of_the_message() {
        let mut msg = result_message(DOOR, done_result());
        assert_eq!(
            screen(&mut msg, Some(ED)),
            ResultScreen::Accepted {
                capability: DOOR.to_string(),
                request_id: "req-1".to_string()
            }
        );
        let block = capability_result_prompt_block(&msg).expect("a block");
        assert!(block.starts_with("Capability result:\n"), "{block}");
        assert!(block.contains(&format!(
            "Your capability {DOOR} answers your earlier request req-1"
        )));
        assert!(block.contains("Status: done"));
        let result_line = block
            .lines()
            .find(|line| line.starts_with("Result: {"))
            .expect("the result's line");
        assert!(result_line.contains(r#""state":"paid""#), "{block}");
        assert!(result_line.contains(r#""date":"2026-11-12""#), "{block}");
        assert!(!block.contains("Error:"));
        assert!(!block.contains("Its files:"), "{block}");
        // Its files: the reply carries them unless a message takes them (step 4).
        let mut with_files = result_message(DOOR, done_result());
        with_files.payload["attachments"] = json!([{
            "type": "blob_ref",
            "blob_name": "factura_0123456789abcdef.pdf",
            "size": 9,
            "mime": "application/pdf",
            "filename_original": "factura.pdf",
            "spool_day": "2026-12-13"
        }]);
        let block = capability_result_prompt_block(&with_files).expect("a block");
        assert!(
            block.contains("Its files: factura.pdf. Your reply carries them unless case_write"),
            "{block}"
        );

        let mut failed = done_result();
        failed["status"] = json!("error");
        failed["result"] = Value::Null;
        failed["error_code"] = json!("CRM_DOWN");
        failed["message"] = json!("the CRM\ndid not answer");
        let block = capability_result_prompt_block(&result_message(DOOR, failed)).unwrap();
        assert!(block.contains("Status: error"));
        assert!(!block.contains("Result:"));
        assert!(block.contains("Error: CRM_DOWN: the CRM did not answer"));

        let mut large = done_result();
        large["result"] = json!("é".repeat(CAPABILITY_RESULT_PROMPT_MAX_BYTES));
        let block = capability_result_prompt_block(&result_message(DOOR, large)).unwrap();
        assert!(block.contains(&format!("[cut at {CAPABILITY_RESULT_PROMPT_MAX_BYTES} of")));

        assert_eq!(capability_result_prompt_block(&person_message()), None);
    }

    #[test]
    fn the_card_says_all_it_has_to() {
        let card = AskCapabilityTool::card();
        assert_eq!(card.validate(), Ok(()));
        assert_eq!(card.name, ASK_CAPABILITY_TOOL);
    }

    fn profile() -> OperationalRouteProfile {
        OperationalRouteProfile::builder()
            .command_channel("incoming")
            .post_pending_rule(RouteMatch::Any, RouteTarget::Command("incoming"))
            .build()
            .expect("profile")
    }

    /// A directory over a test router, whose identity is `identity`'s, at a sequence the test moves.
    fn directory(
        router: Arc<RouterDispatcher>,
        seq: Arc<std::sync::atomic::AtomicU64>,
    ) -> Arc<CapabilityDirectory> {
        let mut directory =
            CapabilityDirectory::new(router, "AI.ed4qm7k2xa@worker1", Some(CONSCIOUS.to_string()));
        directory.identity =
            Arc::new(move || Ok(identity(seq.load(std::sync::atomic::Ordering::SeqCst))));
        directory.help_timeout = Duration::from_secs(2);
        directory.request_timeout = Duration::from_millis(300);
        Arc::new(directory)
    }

    /// The files of a turn that has none.
    fn no_files() -> Arc<TurnFiles> {
        Arc::new(TurnFiles::default())
    }

    /// A blob store under `root`.
    fn store(root: &Path) -> BlobConfig {
        BlobConfig {
            blob_root: root.to_path_buf(),
            ..BlobConfig::default()
        }
    }

    /// A PDF, `name`, written to the blob store under `root` as a capability's agent writes it.
    fn pdf_in(root: &Path, name: &str) -> BlobRef {
        let blob = BlobToolkit::new(store(root)).expect("a blob store");
        let written = blob
            .put_bytes(
                format!("%PDF-1.7 {name}").as_bytes(),
                name,
                "application/pdf",
            )
            .expect("put");
        blob.promote(&written).expect("promote");
        written
    }

    fn answer_to(request: &Message, msg: &str, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-door".to_string(),
                src_l2_name: request.routing.dst_name(),
                dst: Destination::Unicast(request.routing.src.clone()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    trait DstName {
        fn dst_name(&self) -> Option<String>;
    }

    impl DstName for Routing {
        fn dst_name(&self) -> Option<String> {
            match &self.dst {
                Destination::Unicast(name) => Some(name.clone()),
                _ => None,
            }
        }
    }

    fn help_of(workflow_type: &str) -> Value {
        json!({
            "ok": true,
            "workflow_type": workflow_type,
            "description": format!("{workflow_type}: what it does"),
            "states": ["start", "done"],
            "terminal_states": ["done"],
            "input_schema": {"type": "object", "properties": {"number": {"type": "string"}}},
            "idle_timeout": "1h",
            "actions": null
        })
    }

    #[tokio::test]
    async fn without_a_confirmed_ed_there_are_no_capabilities() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let tool = AskCapabilityTool::new(
            directory(router, seq),
            None,
            Some(conversation()),
            no_files(),
        );
        for arguments in [json!({}), json!({"capability": DOOR, "input": {}})] {
            let out = AgentTool::call(&tool, arguments).await.expect("a result");
            assert_eq!(out["status"], json!("error"));
            assert_eq!(out["error_code"], json!(NO_CAPABILITIES));
        }
        assert!(harness
            .next_outgoing_within(Duration::from_millis(50))
            .await
            .is_none());
    }

    /// The list reads each door's help once while the identity region stays, asks again a help that
    /// failed, and asks every one again once the region moves.
    #[tokio::test]
    async fn the_list_keeps_each_help_until_identity_moves() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let directory = directory(router, seq.clone());
        let tool = Arc::new(AskCapabilityTool::new(
            directory.clone(),
            Some(ED.to_string()),
            Some(conversation()),
            no_files(),
        ));

        // The first list asks both doors; the tenant's one refuses.
        let call = {
            let tool = tool.clone();
            tokio::spawn(async move { AgentTool::call(tool.as_ref(), json!({})).await })
        };
        for _ in 0..2 {
            let ask = harness.next_outgoing().await.expect("a help request");
            assert_eq!(ask.meta.msg_type, "system");
            assert_eq!(ask.meta.msg.as_deref(), Some(MSG_WF_HELP));
            let door = ask.routing.dst_name().expect("a door");
            let payload = if door == DOOR {
                help_of("billing")
            } else {
                json!({"ok": false, "error": "UNAUTHORIZED", "detail": "not yours"})
            };
            harness
                .inject(answer_to(&ask, MSG_WF_HELP_RESPONSE, payload))
                .await
                .unwrap();
        }
        let listed = call.await.unwrap().expect("a list");
        assert_eq!(
            listed,
            json!({"status": "ok", "capabilities": [
                {"capability": DOOR, "workflow_type": "billing",
                 "description": "billing: what it does",
                 "input_schema": {"type": "object", "properties": {"number": {"type": "string"}}}},
                {"capability": DOOR_FOR_ALL,
                 "help_error": "its help answered UNAUTHORIZED: not yours"}
            ]})
        );

        // The same region: the help kept, the one that failed asked again.
        let call = {
            let tool = tool.clone();
            tokio::spawn(async move { AgentTool::call(tool.as_ref(), json!({})).await })
        };
        let ask = harness.next_outgoing().await.expect("the failed one again");
        assert_eq!(ask.routing.dst_name().as_deref(), Some(DOOR_FOR_ALL));
        harness
            .inject(answer_to(&ask, MSG_WF_HELP_RESPONSE, help_of("calendar")))
            .await
            .unwrap();
        let listed = call.await.unwrap().expect("a list");
        assert_eq!(
            listed["capabilities"][1]["workflow_type"],
            json!("calendar")
        );

        // Both kept now: nothing is asked.
        let listed = AgentTool::call(tool.as_ref(), json!({}))
            .await
            .expect("a list");
        assert_eq!(listed["capabilities"][0]["workflow_type"], json!("billing"));
        assert!(harness
            .next_outgoing_within(Duration::from_millis(50))
            .await
            .is_none());

        // The region moves: both are asked again.
        seq.store(2, std::sync::atomic::Ordering::SeqCst);
        let call = {
            let tool = tool.clone();
            tokio::spawn(async move { AgentTool::call(tool.as_ref(), json!({})).await })
        };
        for _ in 0..2 {
            let ask = harness.next_outgoing().await.expect("asked again");
            harness
                .inject(answer_to(&ask, MSG_WF_HELP_RESPONSE, help_of("again")))
                .await
                .unwrap();
        }
        let listed = call.await.unwrap().expect("a list");
        assert_eq!(listed["capabilities"][0]["workflow_type"], json!("again"));
    }

    /// The request carries the ED, the model's input and the turn's conversation, and the tool's
    /// result is the door's answer naming the capability.
    #[tokio::test]
    async fn a_request_carries_the_turns_conversation_and_returns_the_doors_answer() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let tool = Arc::new(AskCapabilityTool::new(
            directory(router, seq),
            Some(ED.to_string()),
            Some(conversation()),
            no_files(),
        ));
        for (answer, expected) in [
            (
                json!({"status": "done", "result": {"state": "paid"}}),
                json!({"status": "done", "result": {"state": "paid"}}),
            ),
            (json!({"status": "pending"}), json!({"status": "pending"})),
            (
                json!({"status": "error", "error_code": "INVALID_INPUT", "message": "number"}),
                json!({"status": "error", "error_code": "INVALID_INPUT", "message": "number"}),
            ),
            // A WF engine's own refusal, before its definition runs.
            (
                json!({"ok": false, "error": "UNAUTHORIZED", "detail": "not a conscious"}),
                json!({"status": "error", "error_code": "UNAUTHORIZED",
                       "message": "not a conscious"}),
            ),
        ] {
            let call = {
                let tool = tool.clone();
                tokio::spawn(async move {
                    AgentTool::call(
                        tool.as_ref(),
                        json!({"capability": DOOR.to_ascii_lowercase(),
                               "input": {"number": "A-1032"}}),
                    )
                    .await
                })
            };
            let request = harness.next_outgoing().await.expect("a request");
            assert_eq!(request.meta.msg_type, "system");
            assert_eq!(request.meta.msg.as_deref(), Some(MSG_CAPABILITY_REQUEST));
            assert_eq!(request.routing.dst_name().as_deref(), Some(DOOR));
            let payload = &request.payload;
            let request_id = payload["request_id"].as_str().expect("an id").to_string();
            assert!(uuid::Uuid::parse_str(&request_id).is_ok());
            assert_eq!(payload["ed_ilk"], json!(ED));
            assert_eq!(payload["input"], json!({"number": "A-1032"}));
            assert_eq!(
                payload["conversation"],
                serde_json::to_value(conversation()).unwrap()
            );
            harness
                .inject(answer_to(&request, MSG_CAPABILITY_REQUEST_RESPONSE, {
                    let mut answer = answer.clone();
                    if answer.get("status").is_some() {
                        answer["request_id"] = json!(request_id);
                    }
                    answer
                }))
                .await
                .unwrap();
            let mut expected = expected;
            expected["request_id"] = json!(request_id);
            expected["capability"] = json!(DOOR);
            assert_eq!(call.await.unwrap().expect("a result"), expected);
        }

        // No answer within the bound: the tool's error, which says not to ask again at once.
        let out = AgentTool::call(tool.as_ref(), json!({"capability": DOOR}))
            .await
            .expect("a result");
        let request = harness.next_outgoing().await.expect("a request");
        assert_eq!(request.payload["input"], json!({}));
        assert_eq!(out["status"], json!("error"));
        assert_eq!(out["error_code"], json!(CAPABILITY_UNAVAILABLE));
        assert_eq!(out["retryable"], json!(false));
        assert_eq!(out["capability"], json!(DOOR));
    }

    /// An action for a registered person only (docs/registration-by-capability-v1.md §5.5): the
    /// request carries the name the medium showed beside its conversation, in one line, never in
    /// it; a door's `REGISTRATION_REQUIRED` holds the turn's answer, and no other answer does.
    #[tokio::test]
    async fn a_doors_registration_required_holds_the_turns_answer() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let turn = Arc::new(TurnAnswer::default());
        let tool = Arc::new(
            AskCapabilityTool::new(
                directory(router, seq),
                Some(ED.to_string()),
                Some(conversation()),
                no_files(),
            )
            .holding(turn.clone())
            .shown_as(Some(&format!(" Bruno\n Diaz {}", "x".repeat(200)))),
        );
        for (code, held) in [("PERSON_REQUIRED", false), ("REGISTRATION_REQUIRED", true)] {
            let call = {
                let tool = tool.clone();
                tokio::spawn(async move {
                    AgentTool::call(
                        tool.as_ref(),
                        json!({"capability": DOOR, "input": {"action": "issue_order"}}),
                    )
                    .await
                })
            };
            let request = harness.next_outgoing().await.expect("a request");
            let name = request.payload["sender_name"].as_str().expect("a name");
            assert!(name.starts_with("Bruno Diaz x") && name.chars().count() == 120);
            assert_eq!(
                request.payload["conversation"],
                serde_json::to_value(conversation()).unwrap(),
                "the conversation holds no name"
            );
            harness
                .inject(answer_to(
                    &request,
                    MSG_CAPABILITY_REQUEST_RESPONSE,
                    json!({
                        "status": "error",
                        "request_id": request.payload["request_id"],
                        "error_code": code,
                        "message": "for a registered person",
                    }),
                ))
                .await
                .unwrap();
            let out = call.await.unwrap().expect("a result");
            assert_eq!(
                out["error_code"],
                json!(code),
                "the door's answer, as it is"
            );
            assert_eq!(turn.held_for_registration(), held, "{code}");
            assert_eq!(turn.may_be_none(), held, "{code}");
            let note = out["note"].as_str().expect("a note");
            if held {
                assert_eq!(note, REGISTRATION_REQUIRED_NOTE);
            } else {
                assert_eq!(note, PERSON_REQUIRED_NOTE);
            }
        }
    }

    /// The turn's block says what `requires_registration` means only when an action of a listed
    /// capability carries it, and the tool's card stays within a provider's limit without it.
    #[test]
    fn the_block_says_what_a_registered_action_is_only_when_one_is_listed() {
        let plain = json!({
            "capability": DOOR,
            "description": "Orders.",
            "actions": [{"name": "price"}, {"name": "issue_order", "requires_registration": false}],
        });
        let block = capabilities_prompt_block(std::slice::from_ref(&plain), None).expect("a block");
        assert_eq!(block, format!("{CAPABILITIES_BLOCK_HEAD}\n{plain}"));

        let asks = json!({
            "capability": DOOR,
            "description": "Orders.",
            "actions": [{"name": "price"}, {"name": "issue_order", "requires_registration": true}],
        });
        let block = capabilities_prompt_block(std::slice::from_ref(&asks), None).expect("a block");
        assert_eq!(
            block,
            format!("{CAPABILITIES_BLOCK_HEAD}\n{REGISTRATION_HEAD}\n{asks}")
        );
        assert!(
            AskCapabilityTool::card()
                .model_definition()
                .description
                .chars()
                .count()
                <= crate::TOOL_DESCRIPTION_MAX_CHARS
        );
    }

    /// A registration's result the runtime let through is a turn in the conversation it names
    /// (docs/registration-by-capability-v1.md §5.5): the turn's conversation is the result's,
    /// without the name its door's request carried, and its answer goes to that conversation's IO
    /// node, saying nothing of the result.
    #[test]
    fn a_registrations_result_is_a_turn_in_the_conversation_it_names() {
        let mut named = conversation();
        named.sender_name = Some("Bruno Diaz".to_string());
        let mut msg = result_message(crate::registration::FRONTDESK_NODE, json!(null));
        msg.meta.msg = Some(REGISTRATION_RESULT_MSG.to_string());
        msg.meta.context = Some(json!({
            REGISTRATION_RESULT_KEY: {
                "request_id": "req-1",
                "ed_ilk": ED,
                "capability": DOOR,
                "action": "issue_order",
                "status": "registered",
                "asked_here": true,
                "conversation": named,
            }
        }));
        assert_eq!(CapabilityConversation::of_turn(&msg), Some(conversation()));
        assert_eq!(result_conversation(&msg), Some(conversation()));

        let mut reply = crate::message::build_reply_message_runtime_src(
            &msg,
            json!({"type": "text", "content": "done"}),
        );
        address_to_conversation(&mut reply, &conversation());
        assert!(
            matches!(&reply.routing.dst, Destination::Unicast(node) if *node == conversation().io_node)
        );
        assert_eq!(reply.meta.dst_ilk, conversation().person_ilk);
        assert_eq!(reply.meta.msg, None, "it names no result");
        assert!(reply
            .meta
            .context
            .as_ref()
            .is_some_and(|context| context.get(REGISTRATION_RESULT_KEY).is_none()));
    }

    /// Step 4 (docs/digital-executive-v1-layer-3.md §14): the files of a door's answer join the
    /// turn's once they are in the hive's blob, waited for; the model reads their names, types and
    /// sizes, never their refs, with what it may do with them, and the names of those that did not
    /// arrive or whose ref is no blob's. A case tool finds them by name, and the answer carries
    /// those no message took.
    #[tokio::test]
    async fn the_files_of_an_answer_join_the_turns_once_in_the_blob() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let here = std::env::temp_dir().join(format!("fluxbee-capability-files-{tag}"));
        let other_hive = std::env::temp_dir().join(format!("fluxbee-capability-elsewhere-{tag}"));
        let informe = pdf_in(&here, "informe.pdf");
        let late = pdf_in(&other_hive, "anexo.pdf");
        let mut no_blob = serde_json::to_value(pdf_in(&here, "roto.pdf")).expect("a ref");
        no_blob["blob_name"] = json!("../roto.pdf");
        let files = Arc::new(TurnFiles::default().in_blob(store(&here)));
        let mut tool = AskCapabilityTool::new(
            directory(router, seq),
            Some(ED.to_string()),
            Some(conversation()),
            files.clone(),
        );
        tool.files_wait = Duration::from_millis(300);
        let tool = Arc::new(tool);

        let call = {
            let tool = tool.clone();
            tokio::spawn(async move {
                AgentTool::call(tool.as_ref(), json!({"capability": DOOR, "input": {}})).await
            })
        };
        let request = harness.next_outgoing().await.expect("a request");
        let request_id = request.payload["request_id"]
            .as_str()
            .expect("an id")
            .to_string();
        harness
            .inject(answer_to(
                &request,
                MSG_CAPABILITY_REQUEST_RESPONSE,
                json!({"request_id": request_id, "status": "done", "result": {"state": "paid"},
                       "files": [informe, late, no_blob]}),
            ))
            .await
            .unwrap();
        let out = call.await.unwrap().expect("a result");
        assert_eq!(out["status"], json!("done"));
        assert_eq!(out["result"], json!({"state": "paid"}));
        assert_eq!(
            out["files"],
            json!([{"name": "informe.pdf", "mime": "application/pdf", "size": informe.size}])
        );
        assert_eq!(out["files_missing"], json!(["roto.pdf", "anexo.pdf"]));
        let note = out["note"].as_str().expect("a note");
        assert!(
            note.contains("your answer carries them unless case_write, case_tell or task_add")
                && note.contains("`files_missing`")
                && !note.contains("leaves out"),
            "{note}"
        );
        let text = out.to_string();
        assert!(
            !text.contains(&informe.blob_name) && !text.contains("blob_ref"),
            "{text}"
        );

        let named = files
            .named("case_write", &["informe.pdf".to_string()])
            .expect("arguments")
            .expect("found");
        assert_eq!(named.blobs, std::slice::from_ref(&informe));
        assert!(files
            .named("case_tell", &["anexo.pdf".to_string()])
            .expect("arguments")
            .is_err());
        // A name alone takes none: until a message takes it, the answer carries it.
        assert_eq!(files.take().returned, [informe]);
        let _ = std::fs::remove_dir_all(&here);
        let _ = std::fs::remove_dir_all(&other_hive);
    }

    #[tokio::test]
    async fn a_request_names_a_capability_of_the_ed_and_goes_with_a_conversation() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let seq = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let directory = directory(router, seq);
        let tool = AskCapabilityTool::new(
            directory.clone(),
            Some(ED.to_string()),
            Some(conversation()),
            no_files(),
        );
        for name in ["WF.billing.other@worker1", "billing"] {
            let out = AgentTool::call(&tool, json!({"capability": name, "input": {}}))
                .await
                .expect("a result");
            assert_eq!(out["error_code"], json!(UNKNOWN_CAPABILITY), "{name}");
            let message = out["message"].as_str().unwrap();
            assert!(
                message.contains(DOOR) && message.contains(DOOR_FOR_ALL),
                "{message}"
            );
        }
        let tool = AskCapabilityTool::new(directory, Some(ED.to_string()), None, no_files());
        let out = AgentTool::call(&tool, json!({"capability": DOOR, "input": {}}))
            .await
            .expect("a result");
        assert_eq!(out["error_code"], json!(NO_CONVERSATION));
        // The model's arguments: an object input, and input only with a capability.
        for arguments in [
            json!({"capability": DOOR, "input": "A-1032"}),
            json!({"input": {"number": "A-1032"}}),
            json!({"capability": DOOR, "ed_ilk": OTHER_ED}),
        ] {
            assert!(
                AgentTool::call(&tool, arguments.clone()).await.is_err(),
                "{arguments}"
            );
        }
        assert!(harness
            .next_outgoing_within(Duration::from_millis(50))
            .await
            .is_none());
    }

    /// FINDINGS A-479: the turn's block lists each capability as the tool's list gives it; past
    /// its bound, each with its description alone; past it still, the last ones are counted.
    #[test]
    fn the_turns_block_lists_each_capability_within_its_bound() {
        assert_eq!(capabilities_prompt_block(&[], None), None);
        let billing = json!({"capability": DOOR, "workflow_type": "billing",
            "description": "billing: what it does",
            "input_schema": {"type": "object", "properties": {"number": {"type": "string"}}}});
        let failed = json!({"capability": DOOR_FOR_ALL,
            "help_error": "it did not answer its help: timeout"});
        let block =
            capabilities_prompt_block(&[billing.clone(), failed.clone()], None).expect("a block");
        assert_eq!(
            block,
            format!("{CAPABILITIES_BLOCK_HEAD}\n{billing}\n{failed}")
        );
        assert!(block.starts_with("Your capabilities:\n"), "{block}");

        // Past the bound: each with its description alone, and a line that says so.
        let mut big = billing.clone();
        big["input_schema"]["description"] = json!("x".repeat(CAPABILITIES_PROMPT_MAX_BYTES));
        let block = capabilities_prompt_block(&[big, failed.clone()], None).expect("a block");
        let short = json!({"capability": DOOR, "description": "billing: what it does"});
        assert!(block.contains(&format!("\n{short}\n{failed}\n")), "{block}");
        assert!(!block.contains("\"input_schema\""), "{block}");
        assert!(
            block.ends_with(
                "\nTheir inputs are left out here: ask_capability without `capability` lists them."
            ),
            "{block}"
        );

        // A capability too large alone is left out, and counted; the next ones still go.
        let huge = json!({"capability": "WF.a.ed4qm7k2xa@worker1",
            "description": "h".repeat(CAPABILITIES_PROMPT_MAX_BYTES)});
        let small = json!({"capability": "WF.b.ed4qm7k2xa@worker1", "description": "small"});
        let block = capabilities_prompt_block(&[huge, small.clone()], None).expect("a block");
        assert!(block.contains(&format!("\n{small}\n")), "{block}");
        assert!(!block.contains("hhhh"), "{block}");
        assert!(
            block.ends_with(
                "\n1 more left out here: ask_capability without `capability` lists them all."
            ),
            "{block}"
        );

        // Past it still: those that do not fit are left out, and counted.
        let many = (0..100)
            .map(|n| {
                json!({"capability": format!("WF.c{n}.ed4qm7k2xa@worker1"),
                    "description": "d".repeat(200)})
            })
            .collect::<Vec<_>>();
        let block = capabilities_prompt_block(&many, None).expect("a block");
        let listed = block.lines().filter(|line| line.starts_with('{')).count();
        let last = block.lines().last().expect("a last line");
        assert!(
            last.ends_with(
                " more left out here: ask_capability without `capability` lists them all."
            ),
            "{last}"
        );
        let left_out: usize = last.split(' ').next().unwrap().parse().expect("a count");
        assert_eq!(listed + left_out, 100);
        assert!(listed > 0 && left_out > 0, "{listed} {left_out}");
        let kept = block
            .lines()
            .filter(|line| !line.ends_with("lists them.") && !line.ends_with("lists them all."))
            .map(|line| line.len() + 1)
            .sum::<usize>();
        assert!(kept <= CAPABILITIES_PROMPT_MAX_BYTES + 1, "{kept}");
    }

    /// Step 4 (docs/digital-executive-v1-layer-3.md §14): a capability's responsibilities go on its
    /// line, the head says they are the ED's and who approves beyond them, and past the bound the
    /// short line keeps them; a list with none leaves the head as it was.
    #[test]
    fn a_capabilitys_responsibilities_go_on_its_line() {
        let document = CapabilityDocument {
            capability: "oeeasy-support".to_string(),
            responsibilities: vec![
                CapabilityResponsibility {
                    id: "support".to_string(),
                    text: "Answer OEEasy questions".to_string(),
                    limits: "Never promise a date".to_string(),
                },
                CapabilityResponsibility {
                    id: "tickets".to_string(),
                    text: "Open a ticket".to_string(),
                    limits: " ".to_string(),
                },
            ],
        };
        let lines = document.lines();
        assert_eq!(
            lines,
            vec![
                json!({"id": "oeeasy-support/support", "text": "Answer OEEasy questions",
                    "limits": "Never promise a date"}),
                json!({"id": "oeeasy-support/tickets", "text": "Open a ticket",
                    "limits": NO_LIMITS_STATED}),
            ]
        );
        let mut support = json!({"capability": DOOR, "description": "OEEasy's support",
            "input_schema": {"type": "object"}});
        support["responsibilities"] = Value::Array(lines);
        let beyond = "your boss approves: Carlos Medina (Compras).";
        let block = capabilities_prompt_block(std::slice::from_ref(&support), Some(beyond))
            .expect("a block");
        assert_eq!(
            block,
            format!(
                "{CAPABILITIES_BLOCK_HEAD}\n{}\n{support}",
                RESPONSIBILITIES_HEAD.replace("{beyond}", beyond)
            )
        );
        assert!(carries_responsibilities(&block), "{block}");
        // Its place not read: who approves, in general.
        let block =
            capabilities_prompt_block(std::slice::from_ref(&support), None).expect("a block");
        assert!(block.contains(BEYOND_NOT_READ), "{block}");
        // Past the bound, the short line keeps them.
        let mut big = support.clone();
        big["input_schema"]["description"] = json!("x".repeat(CAPABILITIES_PROMPT_MAX_BYTES));
        let block = capabilities_prompt_block(&[big], Some(beyond)).expect("a block");
        assert!(block.contains("\"oeeasy-support/support\""), "{block}");
        assert!(!block.contains("\"input_schema\""), "{block}");
        // None carried: the head as it was.
        let plain = json!({"capability": DOOR, "description": "billing"});
        let block =
            capabilities_prompt_block(std::slice::from_ref(&plain), Some(beyond)).expect("a block");
        assert_eq!(block, format!("{CAPABILITIES_BLOCK_HEAD}\n{plain}"));
        assert!(!carries_responsibilities(&block), "{block}");
    }

    /// Step 4: a door's document is read in the people folder by its SHM hash, and kept by it; a
    /// file whose bytes are not the ones its name says is not read, and a newer one not on this
    /// hive yet leaves the last one read in force.
    #[tokio::test]
    async fn a_doors_document_is_read_by_its_hash() {
        let (router, _harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-capability-documents-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("a folder");
        let directory =
            CapabilityDirectory::new(router, "AI.ed4qm7k2xa@worker1", Some(CONSCIOUS.to_string()))
                .with_people_dir(dir.clone());
        let uuid = "00000000-0000-4000-8000-000000000001";
        let bytes = serde_json::to_vec(&json!({"schema": 1, "capability": "oeeasy-support",
            "version": "3", "responsibilities": [{"id": "support", "text": "Answer",
            "limits": "No dates"}]}))
        .expect("bytes");
        let hash16: String = Sha256::digest(&bytes)
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        std::fs::write(dir.join(format!("capability-{uuid}_{hash16}.json")), &bytes)
            .expect("its file");
        let door = |hash: Option<&str>| CapabilityDoor {
            node_name: DOOR.to_string(),
            ilk_id: format!("ilk:{uuid}"),
            for_every_ed: false,
            document_hash: hash.map(str::to_string),
        };
        let lines = directory.responsibilities(&door(Some(&hash16)));
        assert_eq!(
            lines,
            vec![json!({"id": "oeeasy-support/support", "text": "Answer", "limits": "No dates"})]
        );
        // A newer one not here yet: the last one read stays.
        assert_eq!(
            directory.responsibilities(&door(Some("ffffffffffffffff"))),
            lines
        );
        // Bytes that are not their name's are not read.
        let other = CapabilityDoor {
            ilk_id: "ilk:00000000-0000-4000-8000-000000000009".to_string(),
            ..door(Some("0000000000000000"))
        };
        std::fs::write(
            dir.join("capability-00000000-0000-4000-8000-000000000009_0000000000000000.json"),
            b"{}",
        )
        .expect("its file");
        assert!(directory.responsibilities(&other).is_empty());
        // No document, none.
        assert!(directory.responsibilities(&door(None)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// FINDINGS A-479: a turn's block reads each door's help as the list does, keeps it while the
    /// identity region stays, waits for a door no longer than it should, and asks it again in the
    /// next turn.
    #[tokio::test]
    async fn a_turns_block_reads_the_helps_as_the_list_does() {
        let (router, mut harness) =
            RouterDispatcherTestHarness::new("AI.ed4qm7k2xa@worker1", profile());
        let mut directory =
            CapabilityDirectory::new(router, "AI.ed4qm7k2xa@worker1", Some(CONSCIOUS.to_string()));
        directory.identity = Arc::new(|| Ok(identity(1)));
        directory.help_timeout = Duration::from_millis(500);
        let directory = Arc::new(directory);

        // The first turn asks both doors; the tenant's one does not answer in time.
        let block = {
            let directory = directory.clone();
            tokio::spawn(async move { directory.prompt_block(ED, None).await })
        };
        for _ in 0..2 {
            let ask = harness.next_outgoing().await.expect("a help request");
            assert_eq!(ask.meta.msg.as_deref(), Some(MSG_WF_HELP));
            if ask.routing.dst_name().as_deref() == Some(DOOR) {
                harness
                    .inject(answer_to(&ask, MSG_WF_HELP_RESPONSE, help_of("billing")))
                    .await
                    .unwrap();
            }
        }
        let block = block.await.unwrap().expect("a block");
        assert!(block.starts_with(CAPABILITIES_BLOCK_HEAD), "{block}");
        assert!(
            block.contains(r#""description":"billing: what it does""#),
            "{block}"
        );
        assert!(
            block.contains(DOOR_FOR_ALL) && block.contains("help_error"),
            "{block}"
        );

        // The next turn asks only the door that did not answer.
        let block = {
            let directory = directory.clone();
            tokio::spawn(async move { directory.prompt_block(ED, None).await })
        };
        let ask = harness.next_outgoing().await.expect("the one that failed");
        assert_eq!(ask.routing.dst_name().as_deref(), Some(DOOR_FOR_ALL));
        harness
            .inject(answer_to(&ask, MSG_WF_HELP_RESPONSE, help_of("calendar")))
            .await
            .unwrap();
        let block = block.await.unwrap().expect("a block");
        assert!(
            block.contains(r#""description":"calendar: what it does""#),
            "{block}"
        );
        assert!(!block.contains("help_error"), "{block}");

        // Both kept: a turn asks nothing.
        assert!(directory.prompt_block(ED, None).await.is_some());
        assert!(harness
            .next_outgoing_within(Duration::from_millis(50))
            .await
            .is_none());
    }
}
