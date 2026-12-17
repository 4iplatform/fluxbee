//! What goes out (docs/io/io-skeleton-v1.md §4, rows 8 and 9): a message for the channel made an
//! `Outbound` and sent once at a time, and the notice a writer gets when nothing took their message
//! or whoever took it failed.

use std::time::Duration;

use fluxbee_sdk::blob::{BlobToolkit, ResolveRetryConfig};
use fluxbee_sdk::payload::TextV1Payload;
use fluxbee_sdk::protocol::Message;
use fluxbee_sdk::rpc::may_answer_not_taken;
use serde_json::Value;

use crate::channel::Channel;
use crate::message::{File, Forward, Outbound, Reply, Sent, CC_MAX};
use crate::open::OpenRequest;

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

/// The reply a message's context gives, when it names this node: the node's channel and address.
/// An answer carries back the context of the message it answers, so its reply is this node's.
pub(crate) fn own_reply(msg: &Message, channel: &str, address: &str) -> Result<Reply, Refusal> {
    let io = msg
        .meta
        .context
        .as_ref()
        .and_then(|context| context.get("io"))
        .ok_or_else(|| {
            refusal(
                "no_reply_target",
                "the message names no conversation of this node",
            )
        })?;
    let named_channel = io.get("channel").and_then(Value::as_str);
    let named_address = io.pointer("/entrypoint/id").and_then(Value::as_str);
    if named_channel != Some(channel) || named_address != Some(address) {
        return Err(refusal(
            "no_reply_target",
            format!("the message's conversation is not of {channel}://{address}"),
        ));
    }
    let target = io
        .get("reply_target")
        .ok_or_else(|| refusal("no_reply_target", "the message carries no reply_target"))?;
    let text = |key: &str| target.get(key).and_then(Value::as_str).map(str::to_string);
    match (text("kind"), text("address")) {
        (Some(kind), Some(address)) => Ok(Reply {
            kind,
            address,
            params: target.get("params").cloned().unwrap_or(Value::Null),
        }),
        _ => Err(refusal(
            "no_reply_target",
            "the reply_target has no kind or address",
        )),
    }
}

/// A message for the channel made an `Outbound`: its reply (this node's), its text (a long one read
/// from its blob) and its files. A file that cannot be read is named in a line, and the rest goes
/// (the operator, 2026-12-01). The message it forwards, when it carries one (stage 2 §10), is read
/// the same way: given to a channel that `forwards`, else folded into the text and files
/// (`fold_forward`); one that cannot be read is refused, and nothing goes. So are the copies it asks
/// for (stage 2 §11), when they cannot be read.
pub(crate) async fn outbound_of(
    msg: &Message,
    channel: &str,
    address: &str,
    forwards: bool,
    blobs: &BlobToolkit,
) -> Result<Outbound, Refusal> {
    let reply = own_reply(msg, channel, address)?;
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
            forward_of(forward, channel, address, blobs)
                .await
                .map_err(|why| refusal(NOT_FORWARDABLE, why))?,
        ),
        None => None,
    };
    let mut out = Outbound {
        text,
        files,
        reply,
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

/// The copies a message for the channel asks for, `meta.context.io.cc` (stage 2 §11): a list of
/// addresses in the channel, each trimmed and once in any case, at most `CC_MAX`; none when it is
/// absent or `null`. Why not, when it cannot be read: not a list of strings, an empty address, or
/// more than `CC_MAX`.
fn cc_of(cc: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(cc) = cc.filter(|cc| !cc.is_null()) else {
        return Ok(Vec::new());
    };
    let list = cc
        .as_array()
        .ok_or_else(|| "the copies asked for are not a list of addresses".to_string())?;
    let mut copies: Vec<String> = Vec::new();
    for address in list {
        let address = address
            .as_str()
            .map(str::trim)
            .ok_or_else(|| "a copy asked for is not an address".to_string())?;
        if address.is_empty() {
            return Err("a copy asked for is empty".to_string());
        }
        let lower = address.to_lowercase();
        if copies.iter().any(|kept| kept.to_lowercase() == lower) {
            continue;
        }
        if copies.len() == CC_MAX {
            return Err(format!(
                "the message asks to copy more than {CC_MAX} addresses"
            ));
        }
        copies.push(address.to_string());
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

/// The message `forward` names (`meta.context.io.forward`, stage 2 §10): as the ED got it, its
/// conversation's `channel` and `entrypoint`, its `sender` and `message` as its arrival gave them,
/// and its `payload`, `text/v1`. `channel` and `address` are this node's, to tell whether it came
/// by this node. Why not, when it cannot be read.
async fn forward_of(
    forward: &Value,
    channel: &str,
    address: &str,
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
    let writer = needed("/sender/id", "writer")?;
    let id = needed("/message/id", "message id")?;
    let from_channel = needed("/channel", "channel")?;
    let from_address = needed("/entrypoint/id", "node address")?;
    let payload = forward
        .get("payload")
        .ok_or_else(|| "the forward carries no message".to_string())?;
    let (text, files) = text_and_files(payload, blobs)
        .await
        .map_err(|why| match why {
            Unread::Payload(why) | Unread::Text(why) => format!("its message: {why}"),
        })?;
    Ok(Forward {
        own: from_channel == channel && from_address == address,
        writer,
        writer_name: text_at("/sender/name"),
        at: text_at("/message/timestamp"),
        channel: from_channel,
        address: from_address,
        id,
        text,
        files,
    })
}

/// The skeleton's plain forward, for a channel that makes none of its own: after the message's
/// text, `Forwarded from <writer> (<channel>), <time>:` and the forwarded text; its files after the
/// message's (stage 2 §10).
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
                thread_id: Some("thread:1".to_string()),
                context: Some(json!({"io": io})),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "Hola Ana"}),
        }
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

    #[test]
    fn an_answer_goes_back_only_through_its_own_conversation() {
        let io = json!({"channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
                        "reply_target": {"kind": "chat_post", "address": "room-1", "params": {"t": 1}}});
        let reply = own_reply(&answer(io), "chat", "room-1").expect("its own reply");
        assert_eq!(reply.kind, "chat_post");
        assert_eq!(reply.params["t"], 1);

        let other = json!({"channel": "chat", "entrypoint": {"kind": "address", "id": "room-2"},
                           "reply_target": {"kind": "chat_post", "address": "room-2"}});
        assert_eq!(
            own_reply(&answer(other), "chat", "room-1")
                .unwrap_err()
                .reason,
            "no_reply_target"
        );
        let none = json!({"channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"}});
        assert_eq!(
            own_reply(&answer(none), "chat", "room-1")
                .unwrap_err()
                .reason,
            "no_reply_target"
        );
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
        let mut msg = answer(json!({
            "channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
            "reply_target": {"kind": "chat_post", "address": "room-1"},
            "forward": forward,
        }));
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
            "channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
            "sender": {"kind": "user", "id": "carlos@acme.example", "name": "Carlos Medina"},
            "message": {"id": "m-77", "timestamp": "2026-12-11T13:30:00Z"},
            "payload": payload,
        });
        let out = outbound_of(&forwarding(forward.clone()), "chat", "room-1", true, &blobs)
            .await
            .expect("an outbound");
        assert_eq!(out.text, "Juan, Carlos mandó el remito.");
        assert!(out.files.is_empty());
        let made = out.forward.expect("its forward");
        assert_eq!(made.writer, "carlos@acme.example");
        assert_eq!(made.writer_name.as_deref(), Some("Carlos Medina"));
        assert_eq!(made.writer_line(), "Carlos Medina <carlos@acme.example>");
        assert_eq!(made.at.as_deref(), Some("2026-12-11T13:30:00Z"));
        assert_eq!(
            (made.channel.as_str(), made.address.as_str()),
            ("chat", "room-1")
        );
        assert_eq!(made.id, "m-77");
        assert!(made.own, "it came by this node");
        assert!(made.text.ends_with("Adjunto el remito."), "{}", made.text);
        assert_eq!(made.files.len(), 1);
        assert_eq!(made.files[0].name, "remito.pdf");
        assert_eq!(made.files[0].mime.as_deref(), Some("application/pdf"));

        // By another node, of another channel: not its own.
        let mut other = forward;
        other["channel"] = json!("email");
        other["entrypoint"]["id"] = json!("laura@ed.example");
        let out = outbound_of(&forwarding(other), "chat", "room-1", true, &blobs)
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
            "channel": "email", "entrypoint": {"kind": "address", "id": "laura@ed.example"},
            "sender": {"kind": "user", "id": "carlos@acme.example", "name": "Carlos Medina"},
            "message": {"id": "<r@acme.example>", "timestamp": "2026-12-11T13:30:00Z"},
            "payload": payload,
        });
        let out = outbound_of(&forwarding(forward), "chat", "room-1", false, &blobs)
            .await
            .expect("an outbound");
        assert_eq!(out.forward, None);
        assert_eq!(
            out.text,
            "Juan, Carlos mandó el remito.\n\nForwarded from Carlos Medina <carlos@acme.example> \
             (email), 2026-12-11 13:30 UTC:\nSubject: Remito\nFrom: Carlos <carlos@acme.example>\n\n\
             Adjunto el remito."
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

    /// A forward that cannot be read is refused, and nothing goes: one with no writer, and one whose
    /// message is not `text/v1`.
    #[tokio::test]
    async fn a_forward_that_cannot_be_read_is_refused() {
        let blobs = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig::default()).expect("blobs");
        let whole = json!({
            "channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
            "sender": {"kind": "user", "id": "carlos@acme.example"},
            "message": {"id": "m-77"},
            "payload": {"type": "text", "content": "hola"},
        });
        let read = outbound_of(&forwarding(whole.clone()), "chat", "room-1", true, &blobs)
            .await
            .expect("an outbound");
        assert_eq!(read.forward.expect("its forward").text, "hola");

        let mut no_writer = whole.clone();
        no_writer["sender"] = json!({"kind": "user"});
        let mut not_text = whole;
        not_text["payload"] = json!({"type": "image"});
        for forward in [no_writer, not_text] {
            let refused = outbound_of(&forwarding(forward), "chat", "room-1", true, &blobs)
                .await
                .unwrap_err();
            assert_eq!(refused.reason, NOT_FORWARDABLE, "{refused:?}");
        }
    }

    /// A message for room-1 that asks to copy `cc`.
    fn copying(cc: Value) -> Message {
        answer(json!({
            "channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
            "reply_target": {"kind": "chat_post", "address": "room-1"},
            "cc": cc,
        }))
    }

    /// The copies the agent asks for (stage 2 §11): trimmed, each once in any case, at most 5 once
    /// the repeats are out; none when absent or `null`. A list that cannot be read is refused, and
    /// nothing goes.
    #[tokio::test]
    async fn the_copies_asked_for_are_read_once_each_and_a_bad_list_is_refused() {
        let blobs = BlobToolkit::new(fluxbee_sdk::blob::BlobConfig::default()).expect("blobs");
        let cc = json!([" Sur@Lab.test ", "sur@lab.test", "carlos@acme.example"]);
        let out = outbound_of(&copying(cc), "chat", "room-1", true, &blobs)
            .await
            .expect("an outbound");
        assert_eq!(out.cc, ["Sur@Lab.test", "carlos@acme.example"]);

        let mut five: Vec<String> = (1..=CC_MAX).map(|n| format!("p{n}@acme.example")).collect();
        five.push("P1@acme.example".to_string());
        let out = outbound_of(&copying(json!(five)), "chat", "room-1", true, &blobs)
            .await
            .expect("an outbound");
        assert_eq!(out.cc.len(), CC_MAX);

        let absent = answer(json!({
            "channel": "chat", "entrypoint": {"kind": "address", "id": "room-1"},
            "reply_target": {"kind": "chat_post", "address": "room-1"},
        }));
        for msg in [absent, copying(Value::Null)] {
            let out = outbound_of(&msg, "chat", "room-1", true, &blobs)
                .await
                .expect("an outbound");
            assert!(out.cc.is_empty(), "{:?}", out.cc);
        }

        let six: Vec<String> = (1..=CC_MAX + 1)
            .map(|n| format!("p{n}@acme.example"))
            .collect();
        for cc in [
            json!("sur@lab.test"),
            json!(["sur@lab.test", 7]),
            json!(["sur@lab.test", "  "]),
            json!(six),
        ] {
            let refused = outbound_of(&copying(cc.clone()), "chat", "room-1", true, &blobs)
                .await
                .unwrap_err();
            assert_eq!(refused.reason, INVALID_CC, "{cc}: {refused:?}");
        }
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
