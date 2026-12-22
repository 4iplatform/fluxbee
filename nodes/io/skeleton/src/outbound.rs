//! What goes out (docs/io/io-skeleton-v1.md §4, rows 8 and 9): a message for the channel made an
//! `Outbound` and sent once at a time, and the notice a writer gets when nothing took their message
//! or whoever took it failed.

use std::time::Duration;

use fluxbee_sdk::blob::{BlobToolkit, ResolveRetryConfig};
use fluxbee_sdk::identity::{REGISTRATION_STATUS_REGISTERING, REGISTRATION_STATUS_TEMPORARY};
use fluxbee_sdk::payload::TextV1Payload;
use fluxbee_sdk::protocol::Message;
use fluxbee_sdk::rpc::may_answer_not_taken;
use serde_json::Value;

use crate::channel::Channel;
use crate::conversations::{Conversations, Route};
use crate::message::{File, Forward, Outbound, Reply, Sent, CC_MAX};
use crate::open::{is_ilk_id, OpenRequest};

/// The longest a channel's `send` may take.
pub(crate) const SEND_DEADLINE: Duration = Duration::from_secs(60);
/// The most tries of one send, when the channel asks to try again.
const SEND_ATTEMPTS: u32 = 5;
/// The bounds of the wait a channel asks for between two tries.
const RETRY_WAIT_MIN: Duration = Duration::from_secs(1);
const RETRY_WAIT_MAX: Duration = Duration::from_secs(30);
/// The wait per try when the channel names none.
const RETRY_WAIT_STEP: Duration = Duration::from_secs(5);

/// The reason of a notice for what may go well later.
pub(crate) const UNAVAILABLE: &str = "unavailable";

/// The work of the send worker.
pub(crate) enum Work {
    /// A message for the channel, from a node of Fluxbee.
    Message(Message),
    /// The skeleton's notice to a writer, with the trace of their message.
    Notice(Outbound, String),
    /// A conversation to open, to write first (stage 2 §4).
    Open(OpenRequest),
}

/// Whether `msg`, on the outbound lane, is a message for the channel: one a node sent to this one,
/// neither a notice nor a reply (docs/io/io-skeleton-v1.md §4, row 8). An ED's answer has no
/// `meta.msg`, so the control lane's `is_infrastructure_message`, which takes an unnamed message for
/// a notice, is not the rule here: it dropped every answer (FINDINGS A-447).
pub(crate) fn is_for_the_channel(msg: &Message) -> bool {
    may_answer_not_taken(msg)
}

/// The fixed text of a writer's notice for `reason`. In English in v1, and in the first person: the
/// interlocutor speaks (the operator, 2026-12-01).
pub(crate) fn notice_text(reason: &str) -> &'static str {
    match reason {
        UNAVAILABLE => "I can't take your message right now. Please try again later.",
        "not_expected" | "no_conversation" | "no_thread" => {
            "I wasn't expecting this message, so I couldn't take it."
        }
        "invalid_input" => "I couldn't read your message. Please send it again.",
        _ => "I couldn't take your message.",
    }
}

/// An error a node gives for an answer: the payload `{"type": "error", "code", "message",
/// "retryable"}`, as an AI node answers a failed turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnsweredError {
    /// Its code, for the log. Its message is for who runs the hive: it never goes out.
    pub code: String,
    /// Whether the same message may go well later.
    pub retryable: bool,
}

impl AnsweredError {
    /// The reason of the writer's notice.
    pub fn reason(&self) -> &'static str {
        if self.retryable {
            UNAVAILABLE
        } else {
            "failed"
        }
    }
}

/// `msg`'s error, when that is its payload (FINDINGS A-452).
pub(crate) fn error_of(msg: &Message) -> Option<AnsweredError> {
    if msg.payload.get("type").and_then(Value::as_str) != Some("error") {
        return None;
    }
    Some(AnsweredError {
        code: msg
            .payload
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("error")
            .to_string(),
        retryable: msg.payload.get("retryable").and_then(Value::as_bool) == Some(true),
    })
}

/// Why a message for the channel is not sent: a `NOT_TAKEN` reason and its detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub reason: &'static str,
    pub detail: String,
}

fn refusal(reason: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal {
        reason,
        detail: detail.into(),
    }
}

/// Whether `msg`'s sender may make the IO `node` send (stage 2 §5, A-421): only the node its config
/// names as `io.dst_node`, compared with the name the router stamps on the message, which no node
/// writes. An IO without one sends for no node. The detail never names the `dst_node`.
pub(crate) fn may_make_it_send(
    msg: &Message,
    node: &str,
    dst_node: Option<&str>,
) -> Result<(), Refusal> {
    let sender = msg.routing.src_l2_name.as_deref().unwrap_or_default();
    match dst_node {
        Some(dst_node) if sender == dst_node => Ok(()),
        Some(_) => Err(refusal(
            "not_allowed",
            format!("{sender} does not make {node} send: it sends only for its io.dst_node"),
        )),
        None => Err(refusal(
            "not_allowed",
            format!("{node} has no io.dst_node: it sends for no node"),
        )),
    }
}

/// The frontdesk: the one node, besides an IO's `io.dst_node`, that makes the IO send, and only an
/// answer to a person it is registering (docs/registration-by-capability-v1.md §5.3). There is one,
/// the motherbee's, so its name is fixed here as identity's is (`inbound`'s `IDENTITY_TARGET`) and
/// read in no file and no config. It is compared with the name the router stamps on a message that
/// asks the IO to send, and it is never a destination: an IO sends what arrives to its `io.dst_node`,
/// and the router alone takes a registering person's message to the frontdesk (the operator,
/// 2026-12-22: *"el nombre fijo solo para dejar salir"*).
pub(crate) const FRONTDESK: &str = "SY.frontdesk.gov@motherbee";

/// How long a frontdesk's message waits for this hive's copy of identity to say its person is
/// `registering`: the frontdesk writes the status on the motherbee, and its message can reach the IO
/// before the status reaches the IO's hive (§5.3; the operator: *"el IO espera a su copia"*).
pub(crate) const REGISTERING_WAIT: Duration = Duration::from_secs(10);
/// How often the copy is read again meanwhile.
pub(crate) const REGISTERING_LOOK: Duration = Duration::from_millis(250);

/// Who asks the IO to send a message for its channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asker {
    /// The node its config names as `io.dst_node`.
    DstNode,
    /// The frontdesk: its message goes only by `frontdesk_leave`.
    Frontdesk,
}

/// Who asks the IO `node` to send `msg`, a message for its channel: its `io.dst_node`
/// (`may_make_it_send`), or the frontdesk. Any other node is refused as it ever was. Opening a
/// conversation stays the `io.dst_node`'s alone: `may_make_it_send` is its rule.
pub(crate) fn who_asks(
    msg: &Message,
    node: &str,
    dst_node: Option<&str>,
) -> Result<Asker, Refusal> {
    match may_make_it_send(msg, node, dst_node) {
        Ok(()) => Ok(Asker::DstNode),
        Err(_) if msg.routing.src_l2_name.as_deref() == Some(FRONTDESK) => Ok(Asker::Frontdesk),
        Err(refusal) => Err(refusal),
    }
}

/// What the IO says of a message the frontdesk asks it to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Leave {
    /// The person it names is `registering`: it goes.
    Goes,
    /// This hive's copy of identity does not say so yet: it may be behind the frontdesk's write.
    NotYet,
    /// It does not go.
    Refused(Refusal),
}

/// The refusal of a frontdesk's message whose person is not being registered.
pub(crate) fn not_registering(node: &str) -> Refusal {
    refusal(
        "not_allowed",
        format!(
            "{node} sends for the frontdesk only to a person it is registering: the one this \
             message names is not"
        ),
    )
}

/// Whether the frontdesk's `msg` goes out by the IO `node`
/// (docs/registration-by-capability-v1.md §5.3). It is an answer in a conversation and nothing
/// else: one that asks for a copy or carries a forward would write to somebody else, and is
/// refused. Its person is the one it names, `meta.dst_ilk`, which the frontdesk's runtime copies
/// from the message it answers; `status_of` reads that person's registration status in this hive's
/// copy of identity:
///
/// - `registering`: it goes;
/// - `temporary`, or a person the copy does not hold or could not be read: the copy may be behind
///   (`NotYet`), and the caller reads again for a while (`settled_leave`);
/// - any other status: never, since nobody goes back to `registering` from it.
///
/// The IO does not tie the conversation to that person: its index keeps no writer (the operator's
/// decision, 2026-12-22). That the conversation is this node's is `own_route`'s, as for any message.
pub(crate) fn frontdesk_leave(
    msg: &Message,
    node: &str,
    status_of: impl FnOnce(&str) -> Option<String>,
) -> Leave {
    let asks = |pointer: &str| {
        msg.meta
            .context
            .as_ref()
            .and_then(|context| context.pointer(pointer))
            .is_some_and(|asked| !asked.is_null())
    };
    if asks("/io/cc") || asks("/io/forward") {
        return Leave::Refused(refusal(
            "not_allowed",
            format!(
                "{node} sends for the frontdesk only an answer in a conversation: this message \
                 asks for a copy or carries a forward"
            ),
        ));
    }
    let Some(person) = msg
        .meta
        .dst_ilk
        .as_deref()
        .map(str::trim)
        .filter(|person| !person.is_empty())
    else {
        return Leave::Refused(refusal(
            "not_allowed",
            format!(
                "{node} sends for the frontdesk only to a person it is registering: this message \
                 names no person"
            ),
        ));
    };
    match status_of(person).as_deref() {
        Some(REGISTRATION_STATUS_REGISTERING) => Leave::Goes,
        Some(REGISTRATION_STATUS_TEMPORARY) | None => Leave::NotYet,
        Some(_) => Leave::Refused(not_registering(node)),
    }
}

/// `read`, a `frontdesk_leave`, asked again every `look` until it is settled or `limit` passes: a
/// `NotYet` it still gives then is the answer.
pub(crate) async fn settled_leave(
    mut read: impl FnMut() -> Leave,
    look: Duration,
    limit: Duration,
) -> Leave {
    let until = tokio::time::Instant::now() + limit;
    loop {
        match read() {
            Leave::NotYet if tokio::time::Instant::now() + look <= until => {
                tokio::time::sleep(look).await;
            }
            settled => return settled,
        }
    }
}

/// The reason a message for no conversation of this node is refused with.
pub(crate) const NO_CONVERSATION: &str = "no_conversation";

/// How a message for the channel goes (docs/ich-and-identifiers-v1.md §6.1, §6.2). It is this
/// node's when `meta.ich` is the node's own ICH, the connection the conversation came by. Its way
/// is the node's own datum, read in its index by the message's thread: the reply of the message it
/// answers (`meta.context.io.in_reply_to`, the id the node gave that message), with that id; else
/// the one the conversation goes on by, from its last message, with no id.
pub(crate) fn own_route(
    msg: &Message,
    own_ich: &str,
    conversations: &Conversations,
) -> Result<(Reply, Option<String>), Refusal> {
    if msg.meta.ich.as_deref().map(str::trim) != Some(own_ich) {
        return Err(refusal(
            NO_CONVERSATION,
            "the message's ICH is not this node's: its conversation came by another connection",
        ));
    }
    let named = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let thread_id = named(msg.meta.thread_id.as_deref())
        .ok_or_else(|| refusal(NO_CONVERSATION, "the message names no thread"))?;
    let answers = named(
        msg.meta
            .context
            .as_ref()
            .and_then(|context| context.pointer("/io/in_reply_to"))
            .and_then(Value::as_str),
    );
    match conversations.route(&thread_id, answers.as_deref()) {
        Route::Answer(reply) => Ok((reply, answers)),
        Route::GoesOn(reply) => Ok((reply, None)),
        Route::Unknown => Err(refusal(
            NO_CONVERSATION,
            "this node has no such conversation: it did not come by it, or its last message is \
             older than 400 days",
        )),
        Route::NoAnswer => Err(refusal(
            NO_CONVERSATION,
            "no message of the conversation takes an answer",
        )),
        Route::Unread(why) => Err(refusal(
            NO_CONVERSATION,
            format!("the node's index of conversations was not read: {why}"),
        )),
    }
}

/// A message for the channel made an `Outbound`: how it goes (`own_route`), its text (a long one
/// read from its blob) and its files. A file that cannot be read is named in a line, and the rest goes
/// (the operator, 2026-12-01). The message it forwards, when it carries one (stage 2 §10), is read
/// the same way: given to a channel that `forwards`, else folded into the text and files
/// (`fold_forward`); one that cannot be read is refused, and nothing goes. So are the copies it asks
/// for (stage 2 §11), when they cannot be read, or one of them has no address here: `copy_address`
/// gives the address of the channel's type a person is written to at
/// (docs/ich-and-identifiers-v1.md §3.5), or why none.
pub(crate) async fn outbound_of(
    msg: &Message,
    own_ich: &str,
    conversations: &Conversations,
    forwards: bool,
    blobs: &BlobToolkit,
    copy_address: impl Fn(&str) -> Result<String, String>,
) -> Result<Outbound, Refusal> {
    let (reply, answers) = own_route(msg, own_ich, conversations)?;
    let (text, files) = text_and_files(&msg.payload, blobs)
        .await
        .map_err(|why| match why {
            Unread::Payload(why) => refusal("unsupported_payload", why),
            Unread::Text(why) => refusal("not_sent", why),
        })?;
    let cc = cc_of(
        msg.meta
            .context
            .as_ref()
            .and_then(|context| context.pointer("/io/cc")),
        copy_address,
    )
    .map_err(|why| refusal(INVALID_CC, why))?;
    let forward = match msg
        .meta
        .context
        .as_ref()
        .and_then(|context| context.pointer("/io/forward"))
        .filter(|forward| !forward.is_null())
    {
        Some(forward) => Some(
            forward_of(forward, own_ich, blobs)
                .await
                .map_err(|why| refusal(NOT_FORWARDABLE, why))?,
        ),
        None => None,
    };
    let mut out = Outbound {
        text,
        files,
        reply,
        answers,
        thread_id: msg.meta.thread_id.clone(),
        notice: None,
        person_name: None,
        forward,
        cc,
    };
    if !forwards {
        fold_forward(&mut out);
    }
    Ok(out)
}

/// The reason a message whose forward cannot be read is refused with (stage 2 §10).
pub(crate) const NOT_FORWARDABLE: &str = "not_forwardable";

/// The reason a message whose copies cannot be read is refused with (stage 2 §11).
pub(crate) const INVALID_CC: &str = "invalid_cc";

/// The copies a message for the channel asks for, `meta.context.io.cc` (stage 2 §11;
/// docs/ich-and-identifiers-v1.md §7.2): a list of people, each by ILK (`ilk:<uuid>`), at most
/// `CC_MAX`; none when it is absent or `null`. Each one's address in the channel is `copy_address`'s,
/// once in any case. Why not, when it cannot be read: not a list of ILKs, more than `CC_MAX`, or a
/// person with no address here, with `copy_address`'s reason.
fn cc_of(
    cc: Option<&Value>,
    copy_address: impl Fn(&str) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    let Some(cc) = cc.filter(|cc| !cc.is_null()) else {
        return Ok(Vec::new());
    };
    let list = cc
        .as_array()
        .ok_or_else(|| "the copies asked for are not a list of people's ILKs".to_string())?;
    let mut people: Vec<String> = Vec::new();
    for person in list {
        let person = person
            .as_str()
            .map(|person| person.trim().to_ascii_lowercase())
            .filter(|person| is_ilk_id(person))
            .ok_or_else(|| "a copy asked for is not a person's ILK ('ilk:<uuid>')".to_string())?;
        if people.contains(&person) {
            continue;
        }
        if people.len() == CC_MAX {
            return Err(format!(
                "the message asks to copy more than {CC_MAX} people"
            ));
        }
        people.push(person);
    }
    let mut copies: Vec<String> = Vec::new();
    for person in &people {
        let address = copy_address(person).map_err(|why| format!("a copy cannot go: {why}"))?;
        let lower = address.to_lowercase();
        if !copies.iter().any(|kept| kept.to_lowercase() == lower) {
            copies.push(address);
        }
    }
    Ok(copies)
}

/// Why a `text/v1` payload was not read.
enum Unread {
    /// It is not one.
    Payload(String),
    /// The blob of its text was not read.
    Text(String),
}

/// A `text/v1` payload's text, a long one read from its blob, and its files. A file that cannot be
/// read is named in a line of the text.
async fn text_and_files(
    payload: &Value,
    blobs: &BlobToolkit,
) -> Result<(String, Vec<File>), Unread> {
    let payload = TextV1Payload::from_value(payload)
        .map_err(|error| Unread::Payload(format!("not text/v1: {error}")))?;
    let mut text = match (&payload.content, &payload.content_ref) {
        (Some(content), _) => content.clone(),
        (None, Some(content_ref)) => {
            let bytes = blobs
                .read_blob_with_retry(content_ref, ResolveRetryConfig::default())
                .await
                .map_err(|error| Unread::Text(format!("the text's blob was not read: {error}")))?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        (None, None) => String::new(),
    };
    let mut files = Vec::new();
    for attachment in &payload.attachments {
        match blobs
            .read_blob_with_retry(attachment, ResolveRetryConfig::default())
            .await
        {
            Ok(bytes) => files.push(File {
                name: attachment.filename_original.clone(),
                mime: Some(attachment.mime.clone()).filter(|mime| !mime.is_empty()),
                bytes,
            }),
            Err(error) => {
                tracing::warn!(file = %attachment.filename_original, error = %error, "a file to send was not read");
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&format!(
                    "[The file '{}' could not be attached.]",
                    attachment.filename_original
                ));
            }
        }
    }
    Ok((text, files))
}

/// The message `forward` names (`meta.context.io.forward`, stage 2 §10), in a message's shape
/// (docs/ich-and-identifiers-v1.md §7.2): the ICH it came by (`ich`), its medium (`channel`), its
/// `sender`'s name and its `message`'s id and time as its arrival gave them, and its `payload`,
/// `text/v1`. `own_ich` is this node's, to tell whether it came by this node. Why not, when it
/// cannot be read.
async fn forward_of(
    forward: &Value,
    own_ich: &str,
    blobs: &BlobToolkit,
) -> Result<Forward, String> {
    let text_at = |pointer: &str| {
        forward
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let needed = |pointer: &str, what: &str| {
        text_at(pointer).ok_or_else(|| format!("the forward names no {what}"))
    };
    let id = needed("/message/id", "message id")?;
    let from_channel = needed("/channel", "channel")?;
    let from_ich = needed("/ich", "ICH")?;
    let payload = forward
        .get("payload")
        .ok_or_else(|| "the forward carries no message".to_string())?;
    let (text, files) = text_and_files(payload, blobs)
        .await
        .map_err(|why| match why {
            Unread::Payload(why) | Unread::Text(why) => format!("its message: {why}"),
        })?;
    Ok(Forward {
        own: from_ich == own_ich,
        writer_name: text_at("/sender/name"),
        at: text_at("/message/timestamp"),
        channel: from_channel,
        id,
        text,
        files,
    })
}

/// The skeleton's plain forward, for a channel that makes none of its own: after the message's
/// text, `Forwarded from <the writer's name> (<channel>), <time>:` and the forwarded text; its files
/// after the message's (stage 2 §10).
pub(crate) fn fold_forward(out: &mut Outbound) {
    let Some(forward) = out.forward.take() else {
        return;
    };
    let mut line = format!(
        "Forwarded from {} ({})",
        forward.writer_line(),
        forward.channel
    );
    if let Some(at) = forward.at.as_deref() {
        line.push_str(&format!(", {}", shown_time(at)));
    }
    line.push(':');
    let mut text = out.text.trim_end().to_string();
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(&line);
    let forwarded = forward.text.trim();
    if !forwarded.is_empty() {
        text.push('\n');
        text.push_str(forwarded);
    }
    out.text = text;
    out.files.extend(forward.files);
}

/// An RFC 3339 time in UTC as a line shows it, `2026-12-11 13:30 UTC`; any other as it is.
fn shown_time(at: &str) -> String {
    let utc = at.strip_suffix('Z').or_else(|| at.strip_suffix("+00:00"));
    match utc.and_then(|at| at.split_once('T')) {
        Some((day, time)) if day.len() == 10 && time.len() >= 5 => {
            format!("{day} {} UTC", &time[..5])
        }
        _ => at.to_string(),
    }
}

/// Why a message did not go out through the channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotSent {
    pub why: String,
    /// It did not go, and the same message may go later (FINDINGS A-459): the channel asked to try
    /// again at every try, or said it waits for a fix (`Sent::Later`). Not so one the channel refused
    /// for good, nor one past its time, which may have gone.
    pub may_go_later: bool,
}

/// Sends `out` through `instance`: each try within `deadline`, tried again when the channel asks, five
/// tries at most. One the channel says waits for a fix is given back at once.
pub(crate) async fn send_through<C: Channel>(
    instance: &C,
    out: &Outbound,
    deadline: Duration,
) -> Result<Option<String>, NotSent> {
    let not_sent = |why: String, may_go_later: bool| NotSent { why, may_go_later };
    let mut attempt = 0;
    loop {
        attempt += 1;
        match tokio::time::timeout(deadline, instance.send(out.clone())).await {
            Err(_) => {
                let why = format!("the send took longer than {} s", deadline.as_secs());
                return Err(not_sent(why, false));
            }
            Ok(Sent::Done(id)) => return Ok(id),
            Ok(Sent::Later(reason)) => return Err(not_sent(reason, true)),
            Ok(Sent::Failed(reason)) => return Err(not_sent(reason, false)),
            Ok(Sent::Retry(after)) => {
                if attempt >= SEND_ATTEMPTS {
                    let why = format!("the channel asked to try again {SEND_ATTEMPTS} times");
                    return Err(not_sent(why, true));
                }
                let wait = after
                    .map(|wait| wait.clamp(RETRY_WAIT_MIN, RETRY_WAIT_MAX))
                    .unwrap_or(RETRY_WAIT_STEP * attempt);
                tokio::time::sleep(wait).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::contract::Contract;
    use crate::listen::Listen;
    use async_trait::async_trait;
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use serde_json::json;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A channel whose sends answer what its text asks for.
    struct Scripted {
        tries: AtomicU32,
    }

    #[async_trait]
    impl Channel for Scripted {
        fn contract() -> Contract {
            Contract::new("chat", "chat")
        }
        async fn start(_config: &Config, _dir: &Path) -> anyhow::Result<Self> {
            Ok(Scripted {
                tries: AtomicU32::new(0),
            })
        }
        fn address(&self) -> Option<String> {
            Some("room-1".to_string())
        }
        async fn listen(&self, _io: Listen) -> anyhow::Result<()> {
            Ok(())
        }
        async fn send(&self, out: Outbound) -> Sent {
            let tries = self.tries.fetch_add(1, Ordering::SeqCst) + 1;
            match out.text.as_str() {
                "fails" => Sent::Failed("the channel refused it".to_string()),
                "later" => Sent::Later("the server refused the login".to_string()),
                "retries" => Sent::Retry(Some(Duration::from_millis(1))),
                "second" if tries < 2 => Sent::Retry(Some(Duration::from_millis(1))),
                "slow" => {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    Sent::Done(None)
                }
                _ => Sent::Done(Some(format!("id-{tries}"))),
            }
        }
    }

    fn out(text: &str) -> Outbound {
        Outbound {
            text: text.to_string(),
            files: vec![],
            reply: Reply {
                kind: "chat_post".to_string(),
                address: "room-1".to_string(),
                params: Value::Null,
            },
            answers: None,
            thread_id: None,
            notice: None,
            person_name: None,
            forward: None,
            cc: Vec::new(),
        }
    }

    fn scripted() -> Scripted {
        Scripted {
            tries: AtomicU32::new(0),
        }
    }

    /// Only a message the channel asked to try again at every try, or said waits for a fix, may go
    /// later (FINDINGS A-459): one past its time may have gone.
    #[tokio::test]
    async fn a_send_is_tried_again_and_a_failure_says_why() {
        let deadline = Duration::from_secs(1);
        assert_eq!(
            send_through(&scripted(), &out("hello"), deadline).await,
            Ok(Some("id-1".to_string()))
        );
        assert_eq!(
            send_through(&scripted(), &out("second"), deadline).await,
            Ok(Some("id-2".to_string()))
        );
        assert_eq!(
            send_through(&scripted(), &out("fails"), deadline).await,
            Err(NotSent {
                why: "the channel refused it".to_string(),
                may_go_later: false,
            })
        );
        // Given back at once: one try, none of the five.
        let waiting = scripted();
        assert_eq!(
            send_through(&waiting, &out("later"), deadline).await,
            Err(NotSent {
                why: "the server refused the login".to_string(),
                may_go_later: true,
            })
        );
        assert_eq!(waiting.tries.load(Ordering::SeqCst), 1);
        let retried = send_through(&scripted(), &out("retries"), deadline)
            .await
            .unwrap_err();
        assert!(retried.why.contains("5 times"), "{retried:?}");
        assert!(retried.may_go_later);
        let slow = send_through(&scripted(), &out("slow"), Duration::from_millis(20))
            .await
            .unwrap_err();
        assert!(slow.why.contains("longer than"), "{slow:?}");
        assert!(!slow.may_go_later);
    }

    fn answer(io: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-ai".to_string(),
                src_l2_name: Some("AI.sales@motherbee".to_string()),
                dst: Destination::Unicast("uuid-io".to_string()),
                ttl: 16,
                trace_id: "trace-1".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                ich: Some(OWN_ICH.to_string()),
                thread_id: Some("thread:1".to_string()),
                context: Some(json!({"io": io})),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "Hola Ana"}),
        }
    }

    /// This node's ICH in these tests.
    const OWN_ICH: &str = "ich:0a0a0a0a-0000-5000-8000-000000000001";

    const BRUNO: &str = "ilk:0b0b0b0b-0000-4000-8000-000000000001";

    /// What the frontdesk sends the IO for Bruno: an answer in the conversation, with its person.
    fn from_the_frontdesk(io: Value) -> Message {
        let mut msg = answer(io);
        msg.routing.src_l2_name = Some(FRONTDESK.to_string());
        msg.meta.dst_ilk = Some(BRUNO.to_string());
        msg
    }

    /// The IO sends for its `io.dst_node` and for the frontdesk, the motherbee's alone; any other
    /// node is refused as before, a frontdesk of another hive among them.
    #[test]
    fn the_io_dst_node_and_the_frontdesk_ask_it_to_send() {
        let node = "IO.fake.main@worker1";
        let ed = Some("AI.sales@motherbee");
        assert_eq!(who_asks(&answer(Value::Null), node, ed), Ok(Asker::DstNode));
        let frontdesk = from_the_frontdesk(Value::Null);
        assert_eq!(who_asks(&frontdesk, node, ed), Ok(Asker::Frontdesk));
        assert_eq!(
            who_asks(&frontdesk, node, None),
            Ok(Asker::Frontdesk),
            "an IO with no io.dst_node"
        );
        // The frontdesk opens no conversation and passes for nobody's dst_node.
        let strict = may_make_it_send(&frontdesk, node, ed).expect_err("the dst_node's rule");
        assert_eq!(strict.reason, "not_allowed");
        for other in [
            "SY.frontdesk.gov@worker1",
            "SY.frontdesk.gov",
            "AI.frontdesk.gov@motherbee",
            "SY.frontdesk.gov@motherbee.x",
            "AI.other@motherbee",
        ] {
            let mut msg = from_the_frontdesk(Value::Null);
            msg.routing.src_l2_name = Some(other.to_string());
            let refused = who_asks(&msg, node, ed).expect_err(other);
            assert_eq!(refused.reason, "not_allowed", "{other}");
            assert!(!refused.detail.contains("AI.sales"), "{}", refused.detail);
        }
        let mut unnamed = from_the_frontdesk(Value::Null);
        unnamed.routing.src_l2_name = None;
        assert!(
            who_asks(&unnamed, node, ed).is_err(),
            "no router-stamped name"
        );
        // The node an IO names as its dst_node is that, whatever its name.
        assert_eq!(
            who_asks(&frontdesk, node, Some(FRONTDESK)),
            Ok(Asker::DstNode)
        );
    }

    /// A frontdesk's message goes to the person it names while identity says they are
    /// `registering`; a copy that may be behind is read again; anybody else never.
    #[test]
    fn a_frontdesk_s_message_goes_only_to_a_person_it_is_registering() {
        let node = "IO.fake.main@worker1";
        let leave = |msg: &Message, status: Option<&str>| {
            frontdesk_leave(msg, node, |person| {
                assert_eq!(person, BRUNO, "the person the message names");
                status.map(str::to_string)
            })
        };
        let msg = from_the_frontdesk(Value::Null);
        assert_eq!(leave(&msg, Some("registering")), Leave::Goes);
        assert_eq!(leave(&msg, Some("temporary")), Leave::NotYet);
        assert_eq!(
            leave(&msg, None),
            Leave::NotYet,
            "not in the copy, or unread"
        );
        for registered in ["complete", "partial", "unknown"] {
            let Leave::Refused(refused) = leave(&msg, Some(registered)) else {
                panic!("{registered} goes");
            };
            assert_eq!(refused, not_registering(node), "{registered}");
            assert_eq!(refused.reason, "not_allowed");
        }

        // No person named: nobody to read, and nothing goes.
        for unnamed in [None, Some(""), Some("  ")] {
            let mut msg = from_the_frontdesk(Value::Null);
            msg.meta.dst_ilk = unnamed.map(str::to_string);
            let read = frontdesk_leave(&msg, node, |_| panic!("no person to read"));
            let Leave::Refused(refused) = read else {
                panic!("a message with no person goes");
            };
            assert!(
                refused.detail.contains("names no person"),
                "{}",
                refused.detail
            );
        }

        // An answer and nothing else: a copy or a forward would write to somebody else.
        for io in [
            json!({"cc": ["ilk:0c0c0c0c-0000-4000-8000-000000000002"]}),
            json!({"cc": []}),
            json!({"forward": {"text": "the order"}}),
        ] {
            let msg = from_the_frontdesk(io.clone());
            let read = frontdesk_leave(&msg, node, |_| panic!("refused before any read"));
            let Leave::Refused(refused) = read else {
                panic!("{io} goes");
            };
            assert_eq!(refused.reason, "not_allowed");
            assert!(
                refused.detail.contains("a copy or carries a forward"),
                "{io}"
            );
        }
        // Asked for as none, they are none.
        let none = from_the_frontdesk(json!({"cc": null, "forward": null, "in_reply_to": "m-1"}));
        assert_eq!(leave(&none, Some("registering")), Leave::Goes);
    }

    /// The IO waits for its copy: a status that arrives within the wait lets the message go, and
    /// one that does not leaves it not yet; a settled answer is given at once.
    #[tokio::test]
    async fn a_frontdesk_s_message_waits_for_identity_s_copy() {
        let look = Duration::from_millis(2);
        let mut reads = 0;
        let arrives = settled_leave(
            || {
                reads += 1;
                if reads < 4 {
                    Leave::NotYet
                } else {
                    Leave::Goes
                }
            },
            look,
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(arrives, Leave::Goes);
        assert_eq!(reads, 4, "read again until the copy says so");

        let mut reads = 0;
        let started = std::time::Instant::now();
        let never = settled_leave(
            || {
                reads += 1;
                Leave::NotYet
            },
            look,
            Duration::from_millis(30),
        )
        .await;
        assert_eq!(never, Leave::NotYet);
        assert!(reads >= 2, "{reads} reads");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "it ends at its limit"
        );

        let mut reads = 0;
        let refused = settled_leave(
            || {
                reads += 1;
                Leave::Refused(not_registering("IO.fake.main@worker1"))
            },
            look,
            Duration::from_secs(5),
        )
        .await;
        assert!(matches!(refused, Leave::Refused(_)));
        assert_eq!(reads, 1, "a settled answer is not read again");
    }

    fn chat_post(address: &str, params: Value) -> Reply {
        Reply {
            kind: "chat_post".to_string(),
            address: address.to_string(),
            params,
        }
    }

    /// The node's index with the conversation `thread:1`, whose message `m-1` is answered in room-1.
    fn index() -> Conversations {
        let index = Conversations::open(None);
        index.came(
            "thread:1",
            "m-1",
            Some(&chat_post("room-1", json!({"t": 1}))),
            1,
        );
        index
    }

    #[test]
    fn an_unnamed_answer_is_for_the_channel_and_a_notice_is_not() {
        let unnamed = answer(Value::Null);
        assert_eq!(unnamed.meta.msg, None, "as ai.generic answers");
        assert!(is_for_the_channel(&unnamed));

        for name in ["HELLO", "UNREACHABLE", "NOT_TAKEN", "X_RESPONSE", "X.error"] {
            let mut named = answer(Value::Null);
            named.meta.msg = Some(name.to_string());
            assert!(!is_for_the_channel(&named), "{name}");
        }
        let mut system = answer(Value::Null);
        system.meta.msg_type = "system".to_string();
        assert!(!is_for_the_channel(&system), "an unnamed system message");
        let mut routers = answer(Value::Null);
        routers.routing.src_l2_name = None;
        assert!(!is_for_the_channel(&routers), "the router's own");
        let mut broadcast = answer(Value::Null);
        broadcast.routing.dst = Destination::Broadcast;
        assert!(!is_for_the_channel(&broadcast), "a broadcast");
    }

    /// A message for the channel is the node's by its ICH, and goes by what the node's index has
    /// for its thread: the reply of the message it answers, else the conversation's last. The
    /// message itself carries no way back.
    #[test]
    fn an_answer_finds_its_way_in_the_nodes_index() {
        let index = index();
        index.came(
            "thread:1",
            "m-2",
            Some(&chat_post("room-1", json!({"t": 2}))),
            2,
        );
        let answers = |id: Value| answer(json!({"in_reply_to": id}));
        let (reply, answered) =
            own_route(&answers(json!("m-1")), OWN_ICH, &index).expect("its way");
        assert_eq!(
            (reply.kind.as_str(), &reply.params["t"]),
            ("chat_post", &json!(1))
        );
        assert_eq!(answered.as_deref(), Some("m-1"));
        // One that answers no message, or one the index does not have, goes on from the last.
        for msg in [
            answer(Value::Null),
            answers(json!("lost")),
            answers(Value::Null),
        ] {
            let (reply, answered) = own_route(&msg, OWN_ICH, &index).expect("its way");
            assert_eq!((&reply.params["t"], answered), (&json!(2), None));
        }

        // Another connection's, or with no ICH: not this node's.
        let mut others = answer(Value::Null);
        others.meta.ich = Some("ich:0a0a0a0a-0000-5000-8000-000000000002".to_string());
        let mut none = answer(Value::Null);
        none.meta.ich = None;
        // A thread the node never had, and no thread.
        let mut unknown = answer(Value::Null);
        unknown.meta.thread_id = Some("thread:9".to_string());
        let mut threadless = answer(Value::Null);
        threadless.meta.thread_id = None;
        for msg in [others, none, unknown, threadless] {
            assert_eq!(
                own_route(&msg, OWN_ICH, &index).unwrap_err().reason,
                NO_CONVERSATION
            );
        }
        // A conversation whose only message takes no answer.
        index.came("thread:2", "bounce", None, 3);
        let mut to_a_bounce = answer(Value::Null);
        to_a_bounce.meta.thread_id = Some("thread:2".to_string());
        let refused = own_route(&to_a_bounce, OWN_ICH, &index).unwrap_err();
        assert!(refused.detail.contains("takes an answer"), "{refused:?}");
    }

    /// A blob store of its own in the temp dir, and a `text/v1` payload in it: a long text by its
    /// blob, and a PDF.
    fn forwarded_payload(tag: &str) -> (BlobToolkit, std::path::PathBuf, Value) {
        let root =
            std::env::temp_dir().join(format!("io-skeleton-forward-{tag}-{}", std::process::id()));
        let blobs = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig {
            blob_root: root.clone(),
            ..fluxbee_sdk::blob::BlobConfig::default()
        })
        .expect("a blob store");
        let text = blobs
            .put_bytes(
                "Subject: Remito\nFrom: Carlos <carlos@acme.example>\n\nAdjunto el remito."
                    .as_bytes(),
                "content.txt",
                "text/plain",
            )
            .expect("the text");
        blobs.promote(&text).expect("promoted");
        let pdf = blobs
            .put_bytes(b"%PDF-1.4 remito", "remito.pdf", "application/pdf")
            .expect("the PDF");
        blobs.promote(&pdf).expect("promoted");
        let payload = fluxbee_sdk::payload::TextV1Payload::with_content_ref(text, vec![pdf])
            .to_value()
            .expect("a payload");
        (blobs, root, payload)
    }

    fn forwarding(forward: Value) -> Message {
        let mut msg = answer(json!({"in_reply_to": "m-1", "forward": forward}));
        msg.payload = json!({"type": "text", "content": "Juan, Carlos mandó el remito."});
        msg
    }

    /// A message the ED was answering, forwarded (stage 2 §10): a channel that makes its own forwards
    /// gets it whole, its long text and its files read from their blobs, and whether it came by this
    /// node; the message's own text stays as it is.
    #[tokio::test]
    async fn a_forward_reaches_a_channel_that_makes_its_own_whole() {
        let (blobs, root, payload) = forwarded_payload("own");
        let forward = json!({
            "channel": "chat", "ich": OWN_ICH,
            "sender": {"kind": "user", "name": "Carlos Medina"},
            "message": {"id": "m-77", "timestamp": "2026-12-11T13:30:00Z"},
            "payload": payload,
        });
        let index = index();
        let out = outbound_of(
            &forwarding(forward.clone()),
            OWN_ICH,
            &index,
            true,
            &blobs,
            nobody,
        )
        .await
        .expect("an outbound");
        assert_eq!(out.text, "Juan, Carlos mandó el remito.");
        assert!(out.files.is_empty());
        let made = out.forward.expect("its forward");
        assert_eq!(made.writer_name.as_deref(), Some("Carlos Medina"));
        assert_eq!(made.writer_line(), "Carlos Medina");
        assert_eq!(made.at.as_deref(), Some("2026-12-11T13:30:00Z"));
        assert_eq!(made.channel, "chat");
        assert_eq!(made.id, "m-77");
        assert!(made.own, "it came by this node");
        assert!(made.text.ends_with("Adjunto el remito."), "{}", made.text);
        assert_eq!(made.files.len(), 1);
        assert_eq!(made.files[0].name, "remito.pdf");
        assert_eq!(made.files[0].mime.as_deref(), Some("application/pdf"));

        // By another node, of another channel: not its own.
        let mut other = forward;
        other["channel"] = json!("email");
        other["ich"] = json!("ich:0a0a0a0a-0000-5000-8000-000000000002");
        let out = outbound_of(&forwarding(other), OWN_ICH, &index, true, &blobs, nobody)
            .await
            .expect("an outbound");
        assert!(!out.forward.expect("its forward").own);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A channel that makes no forward of its own gets the skeleton's plain one: after the message's
    /// text, who wrote it, on which channel and when, then its text; its files after the message's.
    #[tokio::test]
    async fn a_channel_with_no_forward_of_its_own_gets_the_plain_one() {
        let (blobs, root, payload) = forwarded_payload("plain");
        let forward = json!({
            "channel": "email", "ich": "ich:0a0a0a0a-0000-5000-8000-000000000002",
            "sender": {"kind": "user", "name": "Carlos Medina"},
            "message": {"id": "<r@acme.example>", "timestamp": "2026-12-11T13:30:00Z"},
            "payload": payload,
        });
        let out = outbound_of(
            &forwarding(forward),
            OWN_ICH,
            &index(),
            false,
            &blobs,
            nobody,
        )
        .await
        .expect("an outbound");
        assert_eq!(out.forward, None);
        assert_eq!(
            out.text,
            "Juan, Carlos mandó el remito.\n\nForwarded from Carlos Medina (email), 2026-12-11 \
             13:30 UTC:\nSubject: Remito\nFrom: Carlos <carlos@acme.example>\n\nAdjunto el remito."
        );
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.files[0].name, "remito.pdf");
        let _ = std::fs::remove_dir_all(root);

        assert_eq!(
            shown_time("2026-12-11T13:30:00+00:00"),
            "2026-12-11 13:30 UTC"
        );
        assert_eq!(
            shown_time("2026-12-11T10:30:00-03:00"),
            "2026-12-11T10:30:00-03:00"
        );
    }

    /// A forward that cannot be read is refused, and nothing goes: one that names no ICH it came
    /// by, and one whose message is not `text/v1`. One whose writer has no name is read: its line
    /// says `someone`.
    #[tokio::test]
    async fn a_forward_that_cannot_be_read_is_refused() {
        let blobs = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig::default()).expect("blobs");
        let whole = json!({
            "channel": "chat", "ich": OWN_ICH,
            "sender": {"kind": "user"},
            "message": {"id": "m-77"},
            "payload": {"type": "text", "content": "hola"},
        });
        let index = index();
        let read = outbound_of(
            &forwarding(whole.clone()),
            OWN_ICH,
            &index,
            true,
            &blobs,
            nobody,
        )
        .await
        .expect("an outbound");
        let made = read.forward.expect("its forward");
        assert_eq!(
            (made.text.as_str(), made.writer_line().as_str()),
            ("hola", "someone")
        );

        let mut no_ich = whole.clone();
        no_ich.as_object_mut().expect("an object").remove("ich");
        let mut not_text = whole;
        not_text["payload"] = json!({"type": "image"});
        for forward in [no_ich, not_text] {
            let refused = outbound_of(&forwarding(forward), OWN_ICH, &index, true, &blobs, nobody)
                .await
                .unwrap_err();
            assert_eq!(refused.reason, NOT_FORWARDABLE, "{refused:?}");
        }
    }

    /// A message for room-1 that asks to copy `cc`.
    fn copying(cc: Value) -> Message {
        answer(json!({"in_reply_to": "m-1", "cc": cc}))
    }

    /// A copies' lookup that knows nobody: for a message that asks for no copy.
    fn nobody(person: &str) -> Result<String, String> {
        Err(format!("{person} has no address here"))
    }

    /// The ILK of the test person `n`.
    fn person(n: usize) -> String {
        format!("ilk:5d1f0c3e-0000-4c2b-9d3e-{n:012}")
    }

    /// A copies' lookup of the test people: person `n` is written to at `p<n>@acme.example`, but
    /// 2, written to where 1 is, and 9, who has no address here.
    fn in_acme(ilk: &str) -> Result<String, String> {
        let n = (1..=9)
            .find(|n| person(*n) == ilk)
            .ok_or("not a test person")?;
        match n {
            2 => Ok("P1@acme.example".to_string()),
            9 => Err(format!("{ilk} has no address in chat this IO can write to")),
            n => Ok(format!("p{n}@acme.example")),
        }
    }

    /// The copies the agent asks for (stage 2 §11; docs/ich-and-identifiers-v1.md §7.2): people by
    /// ILK, each one's address found here and written once in any case, at most 5 people once the
    /// repeats are out; none when absent or `null`. A list that cannot be read is refused, and so
    /// is one that names a person with no address here, with the reason; nothing goes.
    #[tokio::test]
    async fn the_copies_asked_for_name_people_and_a_bad_list_is_refused() {
        let blobs = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig::default()).expect("blobs");
        let index = index();
        let cc = json!([
            format!(" {} ", person(1)),
            person(1).to_uppercase().replace("ILK:", "ilk:"),
            person(2),
            person(3)
        ]);
        let out = outbound_of(&copying(cc), OWN_ICH, &index, true, &blobs, in_acme)
            .await
            .expect("an outbound");
        assert_eq!(out.cc, ["p1@acme.example", "p3@acme.example"]);

        let mut five: Vec<String> = (3..=CC_MAX + 2).map(person).collect();
        five.push(person(3));
        let out = outbound_of(
            &copying(json!(five)),
            OWN_ICH,
            &index,
            true,
            &blobs,
            in_acme,
        )
        .await
        .expect("an outbound");
        assert_eq!(out.cc.len(), CC_MAX);

        let absent = answer(json!({"in_reply_to": "m-1"}));
        for msg in [absent, copying(Value::Null)] {
            let out = outbound_of(&msg, OWN_ICH, &index, true, &blobs, nobody)
                .await
                .expect("an outbound");
            assert!(out.cc.is_empty(), "{:?}", out.cc);
        }

        let six: Vec<String> = (3..=CC_MAX + 3).map(person).collect();
        for cc in [
            json!(person(1)),
            json!([person(1), 7]),
            json!([person(1), "  "]),
            json!(["sur@lab.test"]),
            json!(six),
        ] {
            let refused = outbound_of(&copying(cc.clone()), OWN_ICH, &index, true, &blobs, in_acme)
                .await
                .unwrap_err();
            assert_eq!(refused.reason, INVALID_CC, "{cc}: {refused:?}");
        }
        // A person with no address here refuses the message, with the reason.
        let refused = outbound_of(
            &copying(json!([person(1), person(9)])),
            OWN_ICH,
            &index,
            true,
            &blobs,
            in_acme,
        )
        .await
        .unwrap_err();
        assert_eq!(refused.reason, INVALID_CC, "{refused:?}");
        assert!(
            refused.detail.contains("has no address in chat"),
            "{refused:?}"
        );
    }

    #[test]
    fn an_error_payload_gives_its_code_and_the_notices_reason() {
        let mut msg = answer(Value::Null);
        assert_eq!(error_of(&msg), None, "a text");
        msg.payload = json!({"type": "error", "code": "invalid_payload", "message": "inner",
                             "retryable": false});
        let error = error_of(&msg).expect("an error");
        assert_eq!(error.code, "invalid_payload");
        assert_eq!(notice_text(error.reason()), "I couldn't take your message.");
        msg.payload["retryable"] = json!(true);
        let error = error_of(&msg).expect("an error");
        assert!(notice_text(error.reason()).ends_with("Please try again later."));
    }

    #[test]
    fn a_notice_speaks_as_the_interlocutor() {
        assert!(notice_text(UNAVAILABLE).starts_with("I can't"));
        assert!(notice_text("no_thread").starts_with("I wasn't"));
        assert!(notice_text("something_new").starts_with("I couldn't"));
    }
}
