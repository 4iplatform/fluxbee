//! Where a turn comes from (docs/digital-executive-v1-tasks.md §3.2, docs/digital-executive-v1-cases.md
//! §3): the conversation the turn is in, never the model's; on a task's due turn, that task and its
//! case; and the message as its IO wrote it. The tools of tasks and of cases share it.

use fluxbee_sdk::blob::BlobRef;
use fluxbee_sdk::payload::TextV1Payload;
use fluxbee_sdk::protocol::MemoryTurn;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::between_eds::{between_eds_of, BetweenEdsTurn};
use crate::capabilities::{capability_result_of, CapabilityConversation};
use crate::cases::{AlarmKept, CaseId};
use crate::message::Message;
use crate::runtime::notice_kind;
use crate::tasks::Task;

/// Where a turn comes from: the conversation of the turn, never the model's, with the three its IO
/// takes an answer by (FINDINGS A-422); on the turn a task is due in, that task (`due`), which
/// `task_move` sets again, its timer having fired (docs/digital-executive-v1-tasks.md §3.3), and the
/// case it was an alarm of (`due_case`); and the message as its IO wrote it (`written`). A subject
/// links nothing (docs/io/io-skeleton-v1-stage-2.md §1).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnOrigin {
    pub conversation: Option<CapabilityConversation>,
    /// The task this turn is due for, on its own turn (`of_task`); None on any other turn.
    pub due: Option<Task>,
    /// The case the due task was an alarm of, as the turn found it before the alarm left the case
    /// (`CaseStore::alarm_gone`): `task_move` sets the alarm in it again. None on any other turn.
    pub due_case: Option<CaseId>,
    /// The message of the turn as an IO wrote it, a person's (its subject, `From`, `To`, `Cc` and
    /// body), where an address nobody registered may be written for `case_write`'s `to`
    /// (docs/digital-executive-v1-cases.md §3.2): kept by `set_written`. None on a task's own turn,
    /// and on a turn no IO wrote.
    pub written: Option<String>,
    /// Whether the message is a notice (`meta.context.io.notice`: a copy, a machine's mail, a
    /// bounce), whose turn's answer is never sent (docs/digital-executive-v1-memory.md §7).
    pub notice: bool,
    /// The message of the turn as `case_write` and `case_tell` forward it
    /// (docs/digital-executive-v1-forwards.md §2): a person's message an IO wrote, no notice, in a
    /// conversation that takes an answer; on the turn a task is due in, the one its alarm kept
    /// (`hold`, docs/digital-executive-v1-files.md §3). None on any other turn.
    pub forwardable: Option<Forwardable>,
    /// The files of the turn's message, its `text/v1` attachments: files of the turn the case
    /// tools and `task_add` name (docs/digital-executive-v1-files.md §2). None on a capability's
    /// result, whose attachments are `returned`.
    pub received: Vec<BlobRef>,
    /// On the turn a task is due in, the files its alarm kept (`hold`); none on any other turn.
    pub held: Vec<BlobRef>,
    /// On a capability's result that comes later, the files it returned, its `text/v1` attachments
    /// (docs/digital-executive-v1-layer-3.md §14, step 4): its turn's answer carries them unless a
    /// message takes them. None on any other turn.
    pub returned: Vec<BlobRef>,
    /// The message between EDs the turn is (docs/digital-executive-v1-layer-3.md, step 3): what it
    /// is, its case, its sender ED. None on any other turn.
    pub between: Option<BetweenEdsTurn>,
    /// The conversation's last turns as its memory package brought them, oldest first: what a pass
    /// carries. None on a turn with no package.
    pub recent: Vec<MemoryTurn>,
    /// The name the medium showed of whoever wrote the turn's message, a person's an IO wrote
    /// (`meta.context.io.sender.name`), unverified: how a case names a person identity has no
    /// name for (docs/ich-and-identifiers-v1.md §6.3). None on any other turn.
    pub shown_name: Option<String>,
}

/// A message that may be forwarded, in a message's shape (docs/ich-and-identifiers-v1.md §7.2):
/// the ICH it came by, its writer's ILK, what its IO wrote of it in `meta.context.io` (its medium's
/// type, its `sender` by kind and name, and its `message`'s `id` and `timestamp`), and its `text/v1`
/// payload, whose files are blobs already. It holds no address: the IO node tells by the ICH whether
/// the message came by itself, and folds any other into the text with its writer's name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forwardable {
    /// What the forward carries of the message: `ich`, `src_ilk`, `channel`, `sender` and
    /// `message`.
    pub io: Map<String, Value>,
    /// Its payload, `text/v1`.
    pub payload: Value,
    /// Its writer as a case's line names them, by name alone: `Juan Perez`, as their medium showed
    /// it; `someone` for a message that showed none.
    pub writer: String,
}

/// How a line names the writer of a message whose medium showed no name.
const UNNAMED_WRITER: &str = "someone";

impl Forwardable {
    /// The message of `msg`, when it may be forwarded: a person's an IO wrote (`by_a_person`), no
    /// notice, that takes an answer, that names the ICH it came by, its id and its medium's type,
    /// and whose payload is `text/v1`.
    pub fn of_turn(msg: &Message) -> Option<Self> {
        if !TurnOrigin::by_a_person(msg) || notice_kind(msg) != Ok(None) {
            return None;
        }
        let io = msg.meta.context.as_ref()?.get("io")?;
        if io.pointer("/message/takes_answer").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let text = |pointer: &str| {
            io.pointer(pointer)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        let named = |value: Option<&str>| {
            value
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        let ich = named(msg.meta.ich.as_deref())?;
        text("/message/id")?;
        text("/channel")?;
        TextV1Payload::from_value(&msg.payload).ok()?;
        let writer = text("/sender/name").unwrap_or(UNNAMED_WRITER).to_string();
        let mut message = Map::new();
        for key in ["id", "timestamp"] {
            if let Some(value) = io.pointer(&format!("/message/{key}")) {
                message.insert(key.to_string(), value.clone());
            }
        }
        let mut kept = Map::new();
        kept.insert("ich".to_string(), json!(ich));
        if let Some(ilk) = named(msg.meta.src_ilk.as_deref()) {
            kept.insert("src_ilk".to_string(), json!(ilk));
        }
        for key in ["channel", "sender"] {
            if let Some(value) = io.get(key) {
                kept.insert(key.to_string(), value.clone());
            }
        }
        kept.insert("message".to_string(), Value::Object(message));
        Some(Self {
            io: kept,
            payload: msg.payload.clone(),
            writer,
        })
    }
}

impl TurnOrigin {
    /// The origin of the turn `msg`: its conversation (`CapabilityConversation::of_turn`).
    pub fn of_turn(msg: &Message) -> Self {
        let attachments = TextV1Payload::from_value(&msg.payload)
            .map(|payload| payload.attachments)
            .unwrap_or_default();
        let (received, returned) = if capability_result_of(msg).is_some() {
            (Vec::new(), attachments)
        } else {
            (attachments, Vec::new())
        };
        Self {
            conversation: CapabilityConversation::of_turn(msg),
            notice: matches!(notice_kind(msg), Ok(Some(_))),
            forwardable: Forwardable::of_turn(msg),
            received,
            returned,
            between: between_eds_of(msg),
            recent: msg
                .meta
                .memory_package
                .as_ref()
                .map(|package| package.turns.clone())
                .unwrap_or_default(),
            shown_name: Self::by_a_person(msg)
                .then(|| {
                    msg.meta
                        .context
                        .as_ref()
                        .and_then(|context| context.pointer("/io/sender/name"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .map(str::to_string)
                })
                .flatten(),
            ..Self::default()
        }
    }

    /// Whether `msg` renews the cases that hold its conversation (docs/digital-executive-v1-cases.md
    /// §2.1): a person's message an IO wrote (`by_a_person`), or another ED's.
    pub fn renews_cases(msg: &Message) -> bool {
        Self::by_a_person(msg) || between_eds_of(msg).is_some()
    }

    /// On the turn a task is due in, what its alarm kept (`AlarmKept`): its files, and the message
    /// it forwards, which the turn holds as its own. A message the node cannot read back is left
    /// out, with a WARN.
    pub fn hold(&mut self, kept: AlarmKept) {
        let task = self.due.as_ref().map(|task| task.id.to_string());
        self.held = kept.files;
        self.forwardable = kept.forward.and_then(|forward| {
            serde_json::from_value(forward)
                .inspect_err(|err| {
                    tracing::warn!(
                        task = ?task,
                        error = %err,
                        "a due task's alarm kept a message to forward that cannot be read: its \
                         turn has none"
                    );
                })
                .ok()
        });
    }

    /// What the alarm of the task this turn is due for keeps when it is set again in it
    /// (`task_move`): the files and the message the turn holds from it. Nothing on any other turn.
    pub fn held_by_alarm(&self) -> AlarmKept {
        if self.due.is_none() {
            return AlarmKept::default();
        }
        AlarmKept {
            files: self.held.clone(),
            forward: self
                .forwardable
                .as_ref()
                .and_then(|forwardable| serde_json::to_value(forwardable).ok()),
        }
    }

    /// The conversation the turn's answer goes to: the turn's, unless the message is a notice or
    /// the conversation takes no answer (`takes_answer`, its IO node's datum). Then the answer
    /// reaches no one, and
    /// what the ED has for that person goes by `case_tell` (docs/digital-executive-v1-cases.md
    /// §3.2).
    pub fn answered(&self) -> Option<&CapabilityConversation> {
        self.conversation
            .as_ref()
            .filter(|conversation| !self.notice && conversation.takes_answer)
    }

    /// Whether `msg` is a person's message an IO wrote: a `user` message whose sender, as the router
    /// stamps it, is an IO node, and no capability's result. Only such a message may hold an
    /// address for `case_write` (`set_written`), and only it renews a case's conversation
    /// (docs/digital-executive-v1-cases.md §2.1).
    pub fn by_a_person(msg: &Message) -> bool {
        msg.meta.msg_type.eq_ignore_ascii_case("user")
            && capability_result_of(msg).is_none()
            && msg
                .routing
                .src_l2_name
                .as_deref()
                .is_some_and(|node| node.trim().starts_with("IO."))
    }

    /// Keeps `text`, the message of the turn `msg` as the node read it, where an address nobody
    /// registered may be written (`written`): only a person's message an IO wrote (`by_a_person`).
    pub fn set_written(&mut self, msg: &Message, text: &str) {
        self.written = Self::by_a_person(msg).then(|| text.to_string());
    }

    /// The origin on the turn a task is due in: the task's own, so a task set, a case opened or a
    /// capability asked then belongs to the same conversation, and the task itself, which
    /// `task_move` sets again. Its case is the node's to find (`due_case`).
    pub fn of_task(task: &Task) -> Self {
        Self {
            conversation: task.payload.conversation.clone(),
            due: Some(task.clone()),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use serde_json::{json, Value};

    use super::*;
    use crate::tasks::{TaskId, TaskPayload};

    /// The ICH of the ED's mailbox, the connection the conversation came by.
    const ICH: &str = "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab";

    fn conversation() -> CapabilityConversation {
        CapabilityConversation {
            thread_id: "thread:sha256:cotizacion".to_string(),
            person_ilk: Some("ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab".to_string()),
            io_node: "IO.imap.ed4qm7k2xa@worker1".to_string(),
            ich: Some(ICH.to_string()),
            channel: Some("email".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    fn task() -> Task {
        Task {
            id: TaskId::parse("t7k2qm").expect("an id"),
            due_utc_ms: 1_796_385_600_000,
            payload: TaskPayload {
                what: "send Pedro the updated quote".to_string(),
                set_at_utc_ms: 1_796_052_300_000,
                zone: "America/Argentina/Buenos_Aires".to_string(),
                conversation: Some(conversation()),
            },
        }
    }

    fn turn_with(context: Option<Value>) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-io".to_string(),
                src_l2_name: Some("IO.imap.ed4qm7k2xa@worker1".to_string()),
                dst: Destination::Unicast("uuid-of-the-conscious".to_string()),
                ttl: 16,
                trace_id: "trace-pedro".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                src_ilk: Some("ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab".to_string()),
                thread_id: Some("thread:sha256:cotizacion".to_string()),
                ich: Some(ICH.to_string()),
                context,
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "the quote, by Friday?"}),
        }
    }

    /// Where a turn comes from is the turn's, never the model's: its conversation, with the ICH it
    /// came by, its medium's type and whether it takes an answer, as the IO wrote them
    /// (docs/ich-and-identifiers-v1.md §6.1).
    #[test]
    fn a_turns_origin_is_its_conversation() {
        let mail = turn_with(Some(json!({"io": {
            "channel": "email",
            "conversation": {"kind": "thread"},
            "sender": {"kind": "user", "name": "Pedro Díaz"},
            "message": {"id": "q@x", "parts": 1, "takes_answer": true}
        }})));
        let origin = TurnOrigin::of_turn(&mail);
        assert_eq!(origin.conversation, Some(conversation()));
        assert_eq!(origin.answered(), Some(&conversation()));
        assert_eq!(origin.shown_name.as_deref(), Some("Pedro Díaz"));
        assert_eq!((origin.due, origin.due_case), (None, None));
        // No conversation: none.
        let mut threadless = turn_with(None);
        threadless.meta.thread_id = None;
        assert_eq!(TurnOrigin::of_turn(&threadless), TurnOrigin::default());
        // On a task's own turn, the task's, and the task; its case is the node's to find.
        assert_eq!(
            TurnOrigin::of_task(&task()),
            TurnOrigin {
                conversation: Some(conversation()),
                due: Some(task()),
                due_case: None,
                written: None,
                notice: false,
                forwardable: None,
                received: Vec::new(),
                held: Vec::new(),
                returned: Vec::new(),
                between: None,
                recent: Vec::new(),
                shown_name: None,
            }
        );
    }

    /// Step 4 (docs/digital-executive-v1-layer-3.md §14): the attachments of a person's message are
    /// its turn's received files, which never go in the answer by themselves; those of a
    /// capability's result are the files it returned, which the answer carries unless a message
    /// takes them.
    #[test]
    fn a_capabilitys_result_brings_the_files_it_returned() {
        let informe = BlobRef {
            ref_type: "blob_ref".to_string(),
            blob_name: "informe_0123456789abcdef.pdf".to_string(),
            size: 9,
            mime: "application/pdf".to_string(),
            filename_original: "informe.pdf".to_string(),
            spool_day: "2026-12-13".to_string(),
        };
        let payload =
            json!({"type": "text", "content": "Files: informe.pdf", "attachments": [informe]});
        let mut mail = turn_with(None);
        mail.payload = payload.clone();
        let origin = TurnOrigin::of_turn(&mail);
        assert_eq!(
            (origin.received.clone(), origin.returned.clone()),
            (vec![informe.clone()], Vec::new())
        );
        assert!(crate::turn_files::TurnFiles::of_turn(&origin)
            .take()
            .is_empty());

        let mut result = turn_with(Some(json!({"capability_result": {
            "request_id": "req-1",
            "capability": "WF.pdf-maker.ed4qm7k2xa@worker1",
            "status": "done",
            "conversation": conversation()
        }})));
        result.routing.src_l2_name = Some("WF.pdf-maker.ed4qm7k2xa@worker1".to_string());
        result.payload = payload;
        let origin = TurnOrigin::of_turn(&result);
        assert_eq!(
            (origin.received.clone(), origin.returned.clone()),
            (Vec::new(), vec![informe.clone()])
        );
        assert_eq!(
            crate::turn_files::TurnFiles::of_turn(&origin)
                .take()
                .returned,
            [informe]
        );
    }

    /// docs/digital-executive-v1-memory.md §7: a notice's turn is in its conversation, and its
    /// answer reaches no one; nor does one whose conversation takes none.
    #[test]
    fn a_notices_answer_reaches_no_one() {
        let io = |notice: Value, takes_answer: bool| {
            TurnOrigin::of_turn(&turn_with(Some(json!({"io": {
                "channel": "email",
                "message": {"id": "q@x", "parts": 1, "takes_answer": takes_answer},
                "notice": notice
            }}))))
        };
        let copy = io(json!({"kind": "copy"}), true);
        assert_eq!(copy.conversation, Some(conversation()));
        assert_eq!(copy.answered(), None);
        let machine = io(json!({"kind": "machine"}), false);
        assert!(machine.conversation.is_some());
        assert_eq!(machine.answered(), None);
        assert_eq!(io(Value::Null, false).answered(), None);
        assert_eq!(io(Value::Null, true).answered(), Some(&conversation()));
    }

    /// docs/digital-executive-v1-cases.md §3.2: the text an address nobody registered may be written
    /// in is a person's message an IO wrote, never another node's.
    #[test]
    fn the_written_text_is_a_persons_message_an_io_wrote() {
        let mail = turn_with(None);
        assert!(TurnOrigin::by_a_person(&mail));
        let mut origin = TurnOrigin::of_turn(&mail);
        origin.set_written(&mail, "Pedile presupuesto a ventas@papelera.example");
        assert_eq!(
            origin.written.as_deref(),
            Some("Pedile presupuesto a ventas@papelera.example")
        );
        let mut other = turn_with(None);
        other.routing.src_l2_name = Some("WF.billing.ed4qm7k2xa@worker1".to_string());
        assert!(!TurnOrigin::by_a_person(&other));
        origin.set_written(&other, "ventas@papelera.example");
        assert_eq!(origin.written, None);
        let mut control = turn_with(None);
        control.meta.msg_type = "system".to_string();
        assert!(!TurnOrigin::by_a_person(&control));
    }

    /// docs/digital-executive-v1-forwards.md §0, point 3: only a person's message that takes an
    /// answer may be forwarded; a notice (a copy, a bounce, a machine's mail) never, nor a message
    /// another node wrote.
    #[test]
    fn only_a_persons_message_that_takes_an_answer_is_forwardable() {
        let io = |notice: Value, takes_answer: bool| {
            turn_with(Some(json!({"io": {
                "channel": "email",
                "conversation": {"kind": "thread"},
                "sender": {"kind": "user", "name": "Pedro Díaz"},
                "message": {"id": "q@x", "parts": 1, "timestamp": "2026-12-11T13:30:00Z",
                            "takes_answer": takes_answer},
                "notice": notice
            }})))
        };
        let mail = io(Value::Null, true);
        let forwardable = TurnOrigin::of_turn(&mail)
            .forwardable
            .expect("a person's mail");
        // By name alone, and with no address in it (docs/ich-and-identifiers-v1.md §6.3, §7.2).
        assert_eq!(forwardable.writer, "Pedro Díaz");
        assert_eq!(forwardable.payload, mail.payload);
        assert_eq!(
            Value::Object(forwardable.io),
            json!({
                "ich": ICH,
                "src_ilk": "ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab",
                "channel": "email",
                "sender": {"kind": "user", "name": "Pedro Díaz"},
                "message": {"id": "q@x", "timestamp": "2026-12-11T13:30:00Z"}
            })
        );
        for (why, msg) in [
            ("a copy", io(json!({"kind": "copy"}), true)),
            ("a bounce", io(json!({"kind": "bounce"}), false)),
            ("a machine's mail", io(json!({"kind": "machine"}), false)),
            ("no answer taken", io(Value::Null, false)),
        ] {
            assert_eq!(TurnOrigin::of_turn(&msg).forwardable, None, "{why}");
        }
        let mut nameless = io(Value::Null, true);
        nameless.meta.context.as_mut().expect("a context")["io"]["sender"] =
            json!({"kind": "user"});
        assert_eq!(
            TurnOrigin::of_turn(&nameless)
                .forwardable
                .expect("a mail that showed no name")
                .writer,
            "someone"
        );
        let mut by_no_connection = io(Value::Null, true);
        by_no_connection.meta.ich = None;
        assert_eq!(
            TurnOrigin::of_turn(&by_no_connection).forwardable,
            None,
            "no ICH it came by"
        );
        let mut other = io(Value::Null, true);
        other.routing.src_l2_name = Some("WF.billing.ed4qm7k2xa@worker1".to_string());
        assert_eq!(
            TurnOrigin::of_turn(&other).forwardable,
            None,
            "another node's"
        );
        let mut image = io(Value::Null, true);
        image.payload = json!({"type": "image"});
        assert_eq!(TurnOrigin::of_turn(&image).forwardable, None, "no text/v1");
        assert_eq!(
            TurnOrigin::of_task(&task()).forwardable,
            None,
            "a task's turn"
        );
    }
}
