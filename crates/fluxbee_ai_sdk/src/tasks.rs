//! A Digital Executive's tasks (docs/digital-executive-v1-tasks.md §3): a to-do with a due time,
//! which its conscious sets itself in a fixed template, each one a SY.timer one-shot of its own.
//!
//! - **A task is a timer of the conscious** (`AI.<short_id>@<hive>`) on its hive's SY.timer: its
//!   `client_ref` is `task:t<5 characters of a-z and 2-7>` (`TaskId`), its `metadata` the mark
//!   `{"kind": "task", "schema": 1}` (`task_mark`), its `payload` the task (`TaskPayload`), its
//!   missed policy `fire`, and its due time the timer's own `fire_at_utc_ms`, so moving it changes
//!   the timer alone. The four functions reach only timers with the mark
//!   (`crate::tasks_tools`).
//! - **The ED writes three things,** `due`, `what` and `for`; the software writes the rest: the id,
//!   when it was set and in which zone, and the conversation (`TaskOrigin`), never the model's.
//!   With a fourth, `to`, the task writes first: its conversation is a new one, opened with the
//!   person the software found (`crate::write_first`, docs/digital-executive-v1-writes-first.md).
//! - **It always reads the same** (`Task::render`), listed or due.
//! - **When it is due,** SY.timer's `TIMER_FIRED` brings it back (`task_fire_of`): the runtime runs
//!   it as a turn of a confirmed ED's conscious, the node shows it to the model
//!   (`task_due_prompt_block`), and its answer (`build_task_answer`) goes into the task's
//!   conversation, as a capability's result's does (`address_to_conversation`).

use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use fluxbee_sdk::protocol::{is_system_kind, Message};
use fluxbee_sdk::{
    parse_timer_fired_event, timer_node_name, TimerInfo, MSG_TIMER_FIRED, TIMER_MIN_DURATION_MS,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::capabilities::{capability_result_of, CapabilityConversation};
use crate::ed_time::EdZone;
use crate::message::build_reply_message_runtime_src;

/// The start of a task's timer's `client_ref`: `task:t7k2qm`.
pub const TASK_CLIENT_REF_PREFIX: &str = "task:";

/// The `kind` of a task's mark, the timer's `metadata` the functions and the runtime look for.
pub const TASK_KIND: &str = "task";

/// The `schema` of a task's mark: the shape of its payload (§3.1).
pub const TASK_SCHEMA: u64 = 1;

/// A task's `what`, in characters: it holds what the ED will need then (§4).
pub const TASK_WHAT_MAX_CHARS: usize = 1_000;

/// A task's `for`, in characters: a name and an address (§4).
pub const TASK_FOR_MAX_CHARS: usize = 200;

/// `task_add`'s `to`, in characters, as `for` (docs/digital-executive-v1-writes-first.md §6).
pub const TASK_TO_MAX_CHARS: usize = 200;

/// `task_close`'s `outcome`, in characters: a line in the log (§4).
pub const TASK_OUTCOME_MAX_CHARS: usize = 200;

/// How soon a task may be due: SY.timer's minimum for a one-shot (§4).
pub const TASK_DUE_MIN: Duration = Duration::from_millis(TIMER_MIN_DURATION_MS);

/// How far ahead a task may be due: SY.timer's maximum for a one-shot, 366 days (§4).
pub const TASK_DUE_MAX: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// The most pending tasks a conscious holds: SY.timer's most pending timers per owner (§4).
pub const TASK_PENDING_MAX: usize = 10_000;

/// The most tasks `task_list` shows, the soonest; a line counts the rest (§4).
pub const TASK_LIST_SHOWN: usize = 50;

/// Past this, a task's turn says how late it fires (§3.4).
pub const TASK_LATE_AFTER: Duration = Duration::from_secs(60);

/// How many pending tasks every turn of a confirmed ED's conscious shows, the soonest (§3.7,
/// FINDINGS A-408).
pub const TASK_TURN_SHOWN: usize = 5;

/// How many of the same person's other pending tasks `task_add` answers, the soonest (§3.7).
pub const TASK_SAME_PERSON_SHOWN: usize = 5;

/// How long a turn, or `task_add`, waits for the pending tasks it shows (§3.7): past it the turn
/// goes on without them.
pub const TASK_READ_WITHIN: Duration = Duration::from_secs(2);

/// What a template writes for a `for` there is none of.
const NONE: &str = "none";

/// The characters of a task's id after its `t`: base32's, lowercase. A case's id and reference
/// are of them too (`crate::cases`).
pub(crate) const TASK_ID_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// A task's id, `t` and 5 characters of a-z and 2-7: `t7k2qm`. Its timer's `client_ref` is
/// `task:<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TaskId(String);

impl TaskId {
    /// A new id, drawn at random: one of 32^5, about 33 million. A clash with a pending one is
    /// drawn again (`crate::tasks_tools`).
    pub fn draw() -> Self {
        let random = uuid::Uuid::new_v4().into_bytes();
        let mut id = String::with_capacity(6);
        id.push('t');
        for byte in &random[..5] {
            id.push(char::from(TASK_ID_ALPHABET[usize::from(byte % 32)]));
        }
        Self(id)
    }

    /// The id `text` names, trimmed and in any case: `t7k2qm`, as a template writes it, or its
    /// timer's `task:t7k2qm`. None for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        let id = text.strip_prefix(TASK_CLIENT_REF_PREFIX).unwrap_or(&text);
        let valid = id.len() == 6
            && id.starts_with('t')
            && id
                .bytes()
                .skip(1)
                .all(|byte| TASK_ID_ALPHABET.contains(&byte));
        valid.then(|| Self(id.to_string()))
    }

    /// The id a task's timer's `client_ref` holds, `task:<id>` exactly; None for any other.
    pub fn of_client_ref(client_ref: &str) -> Option<Self> {
        client_ref
            .strip_prefix(TASK_CLIENT_REF_PREFIX)
            .filter(|id| *id == id.trim() && *id == id.to_ascii_lowercase())
            .and_then(Self::parse)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Its timer's `client_ref`: `task:t7k2qm`.
    pub fn client_ref(&self) -> String {
        format!("{TASK_CLIENT_REF_PREFIX}{}", self.0)
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A task's mark, its timer's `metadata` (§3.1).
pub fn task_mark() -> Value {
    json!({"kind": TASK_KIND, "schema": TASK_SCHEMA})
}

/// Whether a timer's `metadata` is a task's mark: its `kind` is `task`.
pub fn is_task_mark(metadata: &Value) -> bool {
    metadata.get("kind").and_then(Value::as_str) == Some(TASK_KIND)
}

/// What a task's timer holds as its payload (§3.1): what the ED wrote, `what` and `for`, and what
/// the software wrote, when it was set, the zone and the conversation. Its due time is the timer's
/// own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskPayload {
    pub what: String,
    #[serde(rename = "for")]
    pub for_whom: Option<String>,
    pub set_at_utc_ms: i64,
    /// The ED's zone when it was set (`EdZone::name`).
    pub zone: String,
    /// The conversation it was set in, its answer's when it is due; None for a task of the ED's
    /// own.
    pub conversation: Option<CapabilityConversation>,
    /// Whom it writes to first, as the software found them, `Ana Lopez (ana@papelera.example)`:
    /// its conversation is the one opened with them when it was set
    /// (docs/digital-executive-v1-writes-first.md §2.4). None for any other task, and absent then
    /// from what SY.timer holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl TaskPayload {
    /// The payload as SY.timer holds it, read field by field, so a task always reads: a field that
    /// is missing or of another shape reads as absent, and one it no longer has (a task's `from`,
    /// before FINDINGS A-422) is passed over. A conversation is one only with a thread and an IO
    /// node (`IO.<name>@<hive>`), as a capability's result's is: the answer goes to that node, never
    /// to another kind of node.
    pub fn read(value: &Value) -> Self {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        };
        let conversation = value
            .get("conversation")
            .filter(|conversation| !conversation.is_null())
            .and_then(|conversation| {
                serde_json::from_value::<CapabilityConversation>(conversation.clone()).ok()
            })
            .filter(names_an_io_node);
        Self {
            what: text("what").unwrap_or_default(),
            for_whom: text("for"),
            set_at_utc_ms: value
                .get("set_at_utc_ms")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
            zone: text("zone").unwrap_or_default(),
            conversation,
            to: text("to"),
        }
    }
}

/// Whether `conversation` is one a task's answer may go into: it names a thread and an IO node.
fn names_an_io_node(conversation: &CapabilityConversation) -> bool {
    let io_node = conversation.io_node.trim();
    !conversation.thread_id.trim().is_empty() && io_node.starts_with("IO.") && io_node.contains('@')
}

/// A task: its id, when it is due (its timer's time) and what its timer holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: TaskId,
    /// When it is due, its timer's `fire_at_utc_ms`.
    pub due_utc_ms: i64,
    pub payload: TaskPayload,
}

/// `ms` since the epoch as an instant; the epoch for one out of range.
fn instant(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
}

/// `text` on one line: every run of whitespace or control characters, line ends among them, one
/// space, and none at either end. A template always reads the same.
pub fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Task {
    /// The person it concerns, as its conversation names them (`person_ilk`), trimmed; None for a
    /// task set in no conversation or one that names no person.
    pub fn person(&self) -> Option<&str> {
        self.payload
            .conversation
            .as_ref()
            .and_then(|conversation| conversation.person_ilk.as_deref())
            .map(str::trim)
            .filter(|person| !person.is_empty())
    }

    /// Whether the answer of the turn it is due in can reach a person (§3.4): it was set in a
    /// conversation that names an IO node and carries that IO's `reply_target`.
    pub fn answer_can_go(&self) -> bool {
        self.payload
            .conversation
            .as_ref()
            .is_some_and(|conversation| {
                names_an_io_node(conversation) && conversation.reply_target.is_some()
            })
    }

    /// The task a timer of the conscious holds: one marked as a task, whose `client_ref` names
    /// its id. None for any other timer.
    pub fn of_timer(timer: &TimerInfo) -> Option<Self> {
        if !is_task_mark(&timer.metadata) {
            return None;
        }
        Some(Self {
            id: TaskId::of_client_ref(timer.client_ref.as_deref()?)?,
            due_utc_ms: timer.fire_at_utc_ms,
            payload: TaskPayload::read(&timer.payload),
        })
    }

    /// Its template (§3.2), its times in `zone`, the ED's, which its due time's line names; a task
    /// that writes first has a fourth line, whom to, written by the software
    /// (docs/digital-executive-v1-writes-first.md §2.4):
    ///
    /// ```text
    /// Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25
    /// What: send Pedro the updated quote for 40 licenses, after Juan's OK
    /// For: Pedro (pedro@client.example)
    /// To: Pedro (pedro@client.example), a new mail
    /// ```
    pub fn render(&self, zone: EdZone) -> String {
        let for_whom = self
            .payload
            .for_whom
            .as_deref()
            .map(one_line)
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| NONE.to_string());
        let mut text = format!(
            "Task {} · due {} ({}) · set {}\nWhat: {}\nFor: {}",
            self.id,
            zone.day_date_time(instant(self.due_utc_ms)),
            zone.name(),
            zone.day_date_time(instant(self.payload.set_at_utc_ms)),
            one_line(&self.payload.what),
            for_whom,
        );
        if let Some(to) = self.to() {
            text.push_str(&format!("\nTo: {to}, {}", self.first_writing()));
        }
        text
    }

    /// Whom it writes to first (`TaskPayload::to`), on one line; None for any other task.
    pub fn to(&self) -> Option<String> {
        self.payload
            .to
            .as_deref()
            .map(one_line)
            .filter(|to| !to.is_empty())
    }

    /// What a task that writes first writes: a new mail on mail, a new conversation on any other
    /// channel.
    fn first_writing(&self) -> &'static str {
        let mail = self
            .payload
            .conversation
            .as_ref()
            .and_then(|conversation| conversation.channel.as_deref())
            .is_some_and(|channel| channel.eq_ignore_ascii_case("email"));
        if mail {
            "a new mail"
        } else {
            "a new conversation"
        }
    }
}

/// Where a task is set (§3.2): the conversation of the turn, never the model's, with the three its
/// IO takes the answer by (FINDINGS A-422); and, on the turn a task is due in, that task (`due`),
/// which `task_move` sets again, its timer having fired (§3.3). A subject links nothing: the task
/// does not write where it was set (docs/io/io-skeleton-v1-stage-2.md §1).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskOrigin {
    pub conversation: Option<CapabilityConversation>,
    /// The task this turn is due for, on its own turn (`of_task`); None on any other turn.
    pub due: Option<Task>,
    /// The message of the turn as an IO wrote it, a person's (its subject, `From`, `To`, `Cc` and
    /// body), where an address nobody registered may be written for `task_add`'s `to`
    /// (docs/digital-executive-v1-writes-first.md §2.2): kept by `set_written`. None on a task's
    /// own turn, and on a turn no IO wrote.
    pub written: Option<String>,
}

impl TaskOrigin {
    /// The origin of a task set in the turn `msg`: its conversation
    /// (`CapabilityConversation::of_turn`).
    pub fn of_turn(msg: &Message) -> Self {
        Self {
            conversation: CapabilityConversation::of_turn(msg),
            due: None,
            written: None,
        }
    }

    /// Keeps `text`, the message of the turn `msg` as the node read it, where an address nobody
    /// registered may be written (`written`): only a person's message an IO wrote, never a
    /// capability's result or another node's message.
    pub fn set_written(&mut self, msg: &Message, text: &str) {
        let by_an_io = msg.meta.msg_type.eq_ignore_ascii_case("user")
            && capability_result_of(msg).is_none()
            && msg
                .routing
                .src_l2_name
                .as_deref()
                .is_some_and(|node| node.trim().starts_with("IO."));
        self.written = by_an_io.then(|| text.to_string());
    }

    /// The origin on the turn a task is due in: the task's own, so a task set or a capability
    /// asked then belongs to the same conversation, and the task itself, which `task_move` sets
    /// again.
    pub fn of_task(task: &Task) -> Self {
        Self {
            conversation: task.payload.conversation.clone(),
            due: Some(task.clone()),
            written: None,
        }
    }
}

/// Pending tasks as a read finds them, in SY.timer's order, the soonest first: those it keeps, at
/// most as many as it was asked for, and how many there are in all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PendingTasks {
    pub soonest: Vec<Task>,
    pub count: usize,
}

/// The pending tasks every turn of a confirmed ED's conscious shows (§3.7, FINDINGS A-408), right
/// after the `Now:` line of its MEMORY.md block, in `zone`: a header that counts them, the
/// `TASK_TURN_SHOWN` soonest in their template, and a line that counts the rest; `You have no
/// pending tasks.` with none. `pending` None: they could not be read now, and the line says
/// `task_list` shows them.
///
/// ```text
/// Your pending tasks (7, the soonest first):
/// Task t7k2qm · due Tue 2026-12-01 10:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 17:56
/// What: remind Ana to review Acme's contract
/// For: Ana (ana@lab.test)
/// …
/// and 2 more: task_list shows them
/// ```
pub fn pending_tasks_block(pending: Option<&PendingTasks>, zone: EdZone) -> String {
    let Some(pending) = pending else {
        return "Your pending tasks could not be read now: task_list shows them.".to_string();
    };
    if pending.count == 0 {
        return "You have no pending tasks.".to_string();
    }
    let shown = &pending.soonest[..pending.soonest.len().min(TASK_TURN_SHOWN)];
    let mut lines = vec![format!(
        "Your pending tasks ({}, the soonest first):",
        pending.count
    )];
    lines.extend(shown.iter().map(|task| task.render(zone)));
    let rest = pending.count.saturating_sub(shown.len());
    if rest > 0 {
        lines.push(format!("and {rest} more: task_list shows them"));
    }
    lines.join("\n")
}

/// The task SY.timer brings due (§3.4): a `system` `TIMER_FIRED` whose sender, as the router stamps
/// it (`routing.src_l2_name`), is SY.timer of the hive of `node_name`, the node it reached, marked
/// as a task, with the task's id in its `client_ref`. The task its `user_payload` holds, due at its
/// scheduled time. None for any other message, any other `TIMER_FIRED` among them.
pub fn task_fire_of(msg: &Message, node_name: &str) -> Option<Task> {
    if !is_system_kind(&msg.meta.msg_type) || msg.meta.msg.as_deref() != Some(MSG_TIMER_FIRED) {
        return None;
    }
    let hive = node_name
        .rsplit_once('@')
        .map(|(_, hive)| hive.trim())
        .filter(|hive| !hive.is_empty())?;
    let own_timer = timer_node_name(hive).ok()?;
    if msg.routing.src_l2_name.as_deref().map(str::trim) != Some(own_timer.as_str()) {
        return None;
    }
    let fired = parse_timer_fired_event(msg).ok()?;
    if !is_task_mark(&fired.metadata) {
        return None;
    }
    Some(Task {
        id: TaskId::of_client_ref(fired.client_ref.as_deref()?)?,
        due_utc_ms: fired.scheduled_fire_at_utc_ms,
        payload: TaskPayload::read(&fired.user_payload),
    })
}

/// How late `late_ms` is, as a task's turn says it: `12 min`, `2 h 5 min`, `3 d 4 h`.
fn lateness(late_ms: i64) -> String {
    let minutes = late_ms.max(0) / 60_000;
    let (days, hours, minutes) = (minutes / (24 * 60), minutes / 60 % 24, minutes % 60);
    match (days, hours, minutes) {
        (0, 0, minutes) => format!("{minutes} min"),
        (0, hours, 0) => format!("{hours} h"),
        (0, hours, minutes) => format!("{hours} h {minutes} min"),
        (days, 0, _) => format!("{days} d"),
        (days, hours, _) => format!("{days} d {hours} h"),
    }
}

/// The task's block in the turn it is due in (§3.4), after MEMORY.md's: the task in its template,
/// in `zone`; how late it is, past `TASK_LATE_AFTER`, by the node's clock `now`; and where the
/// answer goes: into the task's conversation when it can reach a person there
/// (`Task::answer_can_go`), or else to no one. With `to`, the answer is the first message of a new
/// conversation, sent as written: that message alone, the model's notes in EVENTS.md (FINDINGS
/// A-476).
///
/// ```text
/// A task of yours is due now:
/// Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25
/// What: send Pedro the updated quote for 40 licenses, after Juan's OK
/// For: Pedro (pedro@client.example)
/// Your answer goes to that conversation. Do the task now, or move it (task_move).
/// ```
pub fn task_due_prompt_block(task: &Task, zone: EdZone, now: DateTime<Utc>) -> String {
    let late_ms = now.timestamp_millis().saturating_sub(task.due_utc_ms);
    let first = if late_ms > TASK_LATE_AFTER.as_millis() as i64 {
        format!("A task of yours is due now, {} late:", lateness(late_ms))
    } else {
        "A task of yours is due now:".to_string()
    };
    let last = if task.answer_can_go() && task.to().is_some() {
        "Your answer is the first message in that conversation, sent as you write it: on mail, a \
         new mail whose first line is `Subject: …`. Write only that message, with no note of \
         yours before or after it: your notes go in EVENTS.md. Do the task now, or move it \
         (task_move)."
    } else if task.answer_can_go() {
        "Your answer goes to that conversation. Do the task now, or move it (task_move)."
    } else {
        "Nothing you write here is sent to anyone: this task has no conversation an answer can \
         reach. Do the task now, or move it (task_move)."
    };
    format!("{first}\n{}\n{last}", task.render(zone))
}

/// The answer to a task's fire, as a node gives it back to the runtime (§3.4): a `user` message,
/// built from `fire` so it keeps the fire's trace, with `payload`, the turn's answer. The runtime
/// sends it into the task's conversation (`address_to_conversation`), stamped as the ED.
pub fn build_task_answer(fire: &Message, payload: Value) -> Message {
    let mut answer = build_reply_message_runtime_src(fire, payload);
    answer.meta.msg_type = "user".to_string();
    answer.meta.msg = None;
    answer.meta.action = None;
    answer
}

/// Whether `answer`, a node's answer to a task's fire, is one the runtime sends into the task's
/// conversation: a `user` message whose payload is no error.
pub(crate) fn is_task_answer(answer: &Message) -> bool {
    answer.meta.msg_type.eq_ignore_ascii_case("user")
        && answer.payload.get("type").and_then(Value::as_str) != Some("error")
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use fluxbee_sdk::protocol::{Destination, Meta, Routing};
    use fluxbee_sdk::{FiredEvent, MissedPolicy, TimerId, TimerKind, TimerStatus};

    use super::*;

    const BUENOS_AIRES: &str = "America/Argentina/Buenos_Aires";
    const CONSCIOUS_NODE: &str = "AI.ed4qm7k2xa@worker1";

    fn zone() -> EdZone {
        EdZone::named(Some(BUENOS_AIRES)).expect("a zone")
    }

    fn ms(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        Utc.with_ymd_and_hms(year, month, day, hour, minute, 0)
            .unwrap()
            .timestamp_millis()
    }

    fn conversation() -> CapabilityConversation {
        CapabilityConversation {
            thread_id: "thread:sha256:cotizacion".to_string(),
            person_ilk: Some("ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab".to_string()),
            io_node: "IO.imap.ed4qm7k2xa@worker1".to_string(),
            channel: Some("email".to_string()),
            entrypoint: Some(json!({"kind": "address", "id": "laura@acme.example"})),
            reply_target: Some(json!({"kind": "mail_reply", "params": {"message_id": "<q@x>"}})),
        }
    }

    /// The task of §3.2's sample: set Monday 2026-11-30 12:25 in Buenos Aires, due Friday 09:00.
    fn pedros_quote() -> Task {
        Task {
            id: TaskId::parse("t7k2qm").expect("an id"),
            due_utc_ms: ms(2026, 12, 4, 12, 0),
            payload: TaskPayload {
                what: "send Pedro the updated quote for 40 licenses, after Juan's OK".to_string(),
                for_whom: Some("Pedro (pedro@client.example)".to_string()),
                set_at_utc_ms: ms(2026, 11, 30, 15, 25),
                zone: BUENOS_AIRES.to_string(),
                conversation: Some(conversation()),
                to: None,
            },
        }
    }

    /// The task `index` of a list: Pedro's quote under an id of its own, due `index` hours after
    /// it.
    fn nth_task(index: usize) -> Task {
        let mut task = pedros_quote();
        task.id =
            TaskId::parse(&format!("t{}aaaa", char::from(b'a' + index as u8))).expect("an id");
        task.due_utc_ms += index as i64 * 3_600_000;
        task.payload.what = format!("task number {index}");
        task
    }

    /// §3.7 (FINDINGS A-408): a turn shows its pending tasks after its `Now:` line: a header that
    /// counts them, the 5 soonest in their template, and a line that counts the rest; a line of its
    /// own with none, and another when they could not be read.
    #[test]
    fn a_turn_shows_its_pending_tasks_the_soonest_five() {
        let pending = |count: usize| PendingTasks {
            soonest: (0..count).map(nth_task).collect(),
            count,
        };
        assert_eq!(
            pending_tasks_block(Some(&pending(0)), zone()),
            "You have no pending tasks."
        );
        assert_eq!(
            pending_tasks_block(Some(&pending(3)), zone()),
            format!(
                "Your pending tasks (3, the soonest first):\n{}\n{}\n{}",
                nth_task(0).render(zone()),
                nth_task(1).render(zone()),
                nth_task(2).render(zone())
            )
        );
        let seven = pending_tasks_block(Some(&pending(7)), zone());
        let lines = seven.lines().collect::<Vec<_>>();
        assert_eq!(lines[0], "Your pending tasks (7, the soonest first):");
        assert_eq!(lines.len(), 1 + TASK_TURN_SHOWN * 3 + 1, "{seven}");
        assert_eq!(lines.last(), Some(&"and 2 more: task_list shows them"));
        assert!(seven.contains("\nWhat: task number 4\n"), "{seven}");
        assert!(!seven.contains("task number 5"), "{seven}");
        // A read that kept the five soonest of seven reads the same.
        let kept = PendingTasks {
            soonest: (0..5).map(nth_task).collect(),
            count: 7,
        };
        assert_eq!(pending_tasks_block(Some(&kept), zone()), seven);
        assert_eq!(
            pending_tasks_block(None, zone()),
            "Your pending tasks could not be read now: task_list shows them."
        );
    }

    #[test]
    fn a_tasks_person_is_its_conversations() {
        assert_eq!(
            pedros_quote().person(),
            Some("ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab")
        );
        let mut own = pedros_quote();
        own.payload.conversation = None;
        assert_eq!(own.person(), None);
        let mut nameless = pedros_quote();
        if let Some(conversation) = nameless.payload.conversation.as_mut() {
            conversation.person_ilk = Some(" ".to_string());
        }
        assert_eq!(nameless.person(), None);
    }

    #[test]
    fn an_id_is_t_and_five_of_base32() {
        for _ in 0..200 {
            let id = TaskId::draw();
            assert_eq!(TaskId::parse(id.as_str()), Some(id.clone()), "{id}");
            assert_eq!(id.client_ref(), format!("task:{id}"));
            assert_eq!(TaskId::of_client_ref(&id.client_ref()), Some(id));
        }
        let id = TaskId::parse("t7k2qm").expect("an id");
        for spelled in ["t7k2qm", " T7K2QM ", "task:t7k2qm", "TASK:t7k2qm"] {
            assert_eq!(TaskId::parse(spelled).as_ref(), Some(&id), "{spelled}");
        }
        for not_one in [
            "", "t", "t7k2", "t7k2q1", "x7k2q", "t7k1q", "t7k8q", "t7k-q", "7k2qt",
        ] {
            assert_eq!(TaskId::parse(not_one), None, "{not_one}");
        }
        // A timer's client_ref is exactly `task:<id>`.
        for not_one in [
            "t7k2qm",
            "task: t7k2qm",
            "task:T7K2QM",
            "wf:i::task:t7k2qm",
            "task:",
        ] {
            assert_eq!(TaskId::of_client_ref(not_one), None, "{not_one}");
        }
    }

    /// §3.2: the template, as the design writes it.
    #[test]
    fn a_task_reads_in_its_template() {
        assert_eq!(
            pedros_quote().render(zone()),
            "Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon \
             2026-11-30 12:25\n\
             What: send Pedro the updated quote for 40 licenses, after Juan's OK\n\
             For: Pedro (pedro@client.example)"
        );
        // For no one, in no conversation, on lines that stay three.
        let mut own = pedros_quote();
        own.payload.what = "check the stock\nof the 40 licenses\t\u{7}now".to_string();
        own.payload.for_whom = None;
        own.payload.conversation = None;
        assert_eq!(
            own.render(EdZone::UTC),
            "Task t7k2qm · due Fri 2026-12-04 12:00 (UTC) · set Mon 2026-11-30 15:25\n\
             What: check the stock of the 40 licenses now\n\
             For: none"
        );
    }

    /// §3.1: the payload as SY.timer keeps it, and read back field by field.
    #[test]
    fn a_payload_is_the_designs_and_reads_back() {
        let payload = pedros_quote().payload;
        let value = serde_json::to_value(&payload).expect("json");
        assert_eq!(
            value,
            json!({
                "what": "send Pedro the updated quote for 40 licenses, after Juan's OK",
                "for": "Pedro (pedro@client.example)",
                "set_at_utc_ms": ms(2026, 11, 30, 15, 25),
                "zone": BUENOS_AIRES,
                "conversation": {
                    "thread_id": "thread:sha256:cotizacion",
                    "person_ilk": "ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab",
                    "io_node": "IO.imap.ed4qm7k2xa@worker1",
                    "channel": "email",
                    "entrypoint": {"kind": "address", "id": "laura@acme.example"},
                    "reply_target": {"kind": "mail_reply", "params": {"message_id": "<q@x>"}}
                }
            })
        );
        assert_eq!(TaskPayload::read(&value), payload);
        // A task set before FINDINGS A-422 reads too: its `from` passed over, its conversation
        // without the IO's channel and address.
        let mut before = value.clone();
        before["from"] = json!("email, \"Cotización\"");
        for field in ["channel", "entrypoint"] {
            before["conversation"]
                .as_object_mut()
                .expect("a conversation")
                .remove(field);
        }
        let read = TaskPayload::read(&before);
        assert_eq!(read.what, payload.what);
        let kept = read.conversation.expect("its conversation");
        assert_eq!((kept.channel, kept.entrypoint), (None, None));
        assert_eq!(kept.reply_target, conversation().reply_target);

        // Whatever is missing or of another shape reads as absent; a conversation that names no IO
        // node, or no thread, is none.
        let read = TaskPayload::read(&json!({"what": 7, "for": " ", "conversation": "thread-1"}));
        assert_eq!(
            read,
            TaskPayload {
                what: String::new(),
                for_whom: None,
                set_at_utc_ms: 0,
                zone: String::new(),
                conversation: None,
                to: None,
            }
        );
        for (field, value) in [
            ("io_node", "WF.billing.ed4qm7k2xa@worker1"),
            ("thread_id", " "),
        ] {
            let mut with = serde_json::to_value(pedros_quote().payload).unwrap();
            with["conversation"][field] = json!(value);
            assert_eq!(TaskPayload::read(&with).conversation, None, "{field}");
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
                context,
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "the quote, by Friday?"}),
        }
    }

    /// §3.2: where a task is set is the turn's, never the model's: its conversation, with the three
    /// its IO takes the answer by (FINDINGS A-422), as the IO wrote them; its subject links nothing.
    #[test]
    fn a_tasks_origin_is_the_turns() {
        let mail = turn_with(Some(json!({"io": {
            "channel": "email",
            "entrypoint": {"kind": "address", "id": "laura@acme.example"},
            "conversation": {"thread_id": "thread:sha256:cotizacion", "subject": "Cotización\n 40"},
            "reply_target": {"kind": "mail_reply", "params": {"message_id": "<q@x>"}}
        }})));
        let origin = TaskOrigin::of_turn(&mail);
        assert_eq!(origin.conversation, Some(conversation()));
        assert_eq!(origin.due, None);
        // No conversation: none.
        let mut threadless = turn_with(None);
        threadless.meta.thread_id = None;
        assert_eq!(
            TaskOrigin::of_turn(&threadless),
            TaskOrigin {
                conversation: None,
                due: None,
                written: None,
            }
        );
        // On a task's own turn, the task's, and the task.
        assert_eq!(
            TaskOrigin::of_task(&pedros_quote()),
            TaskOrigin {
                conversation: Some(conversation()),
                due: Some(pedros_quote()),
                written: None,
            }
        );
    }

    /// docs/digital-executive-v1-writes-first.md §2.2: the text an address nobody registered may be
    /// written in is a person's message an IO wrote, never another node's.
    #[test]
    fn the_written_text_is_a_persons_message_an_io_wrote() {
        let mail = turn_with(None);
        let mut origin = TaskOrigin::of_turn(&mail);
        origin.set_written(&mail, "Pedile presupuesto a ventas@papelera.example");
        assert_eq!(
            origin.written.as_deref(),
            Some("Pedile presupuesto a ventas@papelera.example")
        );
        let mut other = turn_with(None);
        other.routing.src_l2_name = Some("WF.billing.ed4qm7k2xa@worker1".to_string());
        origin.set_written(&other, "ventas@papelera.example");
        assert_eq!(origin.written, None);
    }

    /// docs/digital-executive-v1-writes-first.md §2.4: a task that writes first names whom to, a
    /// fourth line the software writes, and its due turn says the answer is a new mail.
    #[test]
    fn a_task_that_writes_first_names_whom_to() {
        let mut task = pedros_quote();
        task.payload.to = Some("Pedro (pedro@client.example)".to_string());
        assert!(
            task.render(zone()).ends_with(
                "\nFor: Pedro (pedro@client.example)\nTo: Pedro (pedro@client.example), a new mail"
            ),
            "{}",
            task.render(zone())
        );
        let value = serde_json::to_value(&task.payload).expect("json");
        assert_eq!(value["to"], json!("Pedro (pedro@client.example)"));
        assert_eq!(TaskPayload::read(&value), task.payload);
        let other = serde_json::to_value(pedros_quote().payload).expect("json");
        assert!(other.get("to").is_none(), "absent for any other task");
        let block = task_due_prompt_block(&task, zone(), instant(task.due_utc_ms));
        assert!(block.contains("`Subject: …`"), "{block}");
        // FINDINGS A-476: the message alone, as written; the model's notes elsewhere.
        assert!(block.contains("sent as you write it"), "{block}");
        assert!(
            block.contains("Write only that message, with no note of yours before or after it"),
            "{block}"
        );
    }

    fn timer_of(task: &Task, metadata: Value) -> TimerInfo {
        TimerInfo {
            uuid: TimerId::new("9d8c6f4b-2f4d-4ad4-b5f4-8d8d9d9d0001"),
            owner_l2_name: CONSCIOUS_NODE.to_string(),
            target_l2_name: CONSCIOUS_NODE.to_string(),
            client_ref: Some(task.id.client_ref()),
            kind: TimerKind::Oneshot,
            fire_at_utc_ms: task.due_utc_ms,
            missed_policy: MissedPolicy::Fire,
            status: TimerStatus::Pending,
            created_at_utc_ms: task.payload.set_at_utc_ms,
            payload: serde_json::to_value(&task.payload).unwrap(),
            metadata,
            ..TimerInfo::default()
        }
    }

    #[test]
    fn a_timer_is_a_task_only_with_the_mark() {
        let task = pedros_quote();
        assert_eq!(task_mark(), json!({"kind": "task", "schema": 1}));
        assert_eq!(
            Task::of_timer(&timer_of(&task, task_mark())),
            Some(task.clone())
        );
        for metadata in [
            Value::Null,
            json!({}),
            json!({"kind": "wf"}),
            json!({"kind": "Task"}),
            json!("task"),
        ] {
            assert_eq!(
                Task::of_timer(&timer_of(&task, metadata.clone())),
                None,
                "{metadata}"
            );
        }
        let mut other_ref = timer_of(&task, task_mark());
        other_ref.client_ref = Some("wf:instance::idle".to_string());
        assert_eq!(Task::of_timer(&other_ref), None);
        other_ref.client_ref = None;
        assert_eq!(Task::of_timer(&other_ref), None);
    }

    /// SY.timer's `TIMER_FIRED` for `task`, as the router delivers it from `sender`.
    fn fire(task: &Task, sender: &str, metadata: Value) -> Message {
        let event = FiredEvent {
            timer_uuid: TimerId::new("9d8c6f4b-2f4d-4ad4-b5f4-8d8d9d9d0001"),
            owner_l2_name: CONSCIOUS_NODE.to_string(),
            client_ref: Some(task.id.client_ref()),
            kind: TimerKind::Oneshot,
            scheduled_fire_at_utc_ms: task.due_utc_ms,
            actual_fire_at_utc_ms: task.due_utc_ms + 120,
            fire_count: 1,
            is_last_fire: true,
            user_payload: serde_json::to_value(&task.payload).unwrap(),
            metadata,
            ..FiredEvent::default()
        };
        Message {
            routing: Routing {
                src: "uuid-of-sy-timer".to_string(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast("uuid-of-the-conscious".to_string()),
                ttl: 16,
                trace_id: "trace-fire".to_string(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some(MSG_TIMER_FIRED.to_string()),
                ..Meta::default()
            },
            payload: serde_json::to_value(event).unwrap(),
        }
    }

    /// §3.4: a task's fire is SY.timer's of the node's own hive, marked as a task; any other
    /// `TIMER_FIRED` is none.
    #[test]
    fn a_tasks_fire_comes_from_sy_timer_of_the_nodes_hive_with_the_mark() {
        let task = pedros_quote();
        assert_eq!(
            task_fire_of(
                &fire(&task, "SY.timer@worker1", task_mark()),
                CONSCIOUS_NODE
            ),
            Some(task.clone())
        );
        for (sender, metadata) in [
            ("SY.timer@motherbee", task_mark()),
            ("SY.timer.x@worker1", task_mark()),
            ("WF.billing.ed4qm7k2xa@worker1", task_mark()),
            ("SY.timer@worker1", json!({"kind": "wf"})),
            ("SY.timer@worker1", Value::Null),
        ] {
            assert_eq!(
                task_fire_of(&fire(&task, sender, metadata.clone()), CONSCIOUS_NODE),
                None,
                "{sender} {metadata}"
            );
        }
        let mut no_sender = fire(&task, "SY.timer@worker1", task_mark());
        no_sender.routing.src_l2_name = None;
        assert_eq!(task_fire_of(&no_sender, CONSCIOUS_NODE), None);
        let mut a_user_message = fire(&task, "SY.timer@worker1", task_mark());
        a_user_message.meta.msg_type = "user".to_string();
        assert_eq!(task_fire_of(&a_user_message, CONSCIOUS_NODE), None);
        let mut another_verb = fire(&task, "SY.timer@worker1", task_mark());
        another_verb.meta.msg = Some("TIMER_RESPONSE".to_string());
        assert_eq!(task_fire_of(&another_verb, CONSCIOUS_NODE), None);
        assert_eq!(
            task_fire_of(&fire(&task, "SY.timer@worker1", task_mark()), "AI.nameless"),
            None
        );
    }

    /// §3.4: the task's block, as the design writes it; past a minute late it says by how much,
    /// and when no answer can reach a person (no conversation, or one with no `reply_target`, as a
    /// copy's) its last line says nothing written here is sent.
    #[test]
    fn the_task_block_says_where_the_answer_goes_and_how_late() {
        let task = pedros_quote();
        let due = instant(task.due_utc_ms);
        let template = task.render(zone());
        assert_eq!(
            task_due_prompt_block(&task, zone(), due + chrono::Duration::seconds(59)),
            format!(
                "A task of yours is due now:\n{template}\nYour answer goes to that conversation. \
                 Do the task now, or move it (task_move)."
            )
        );
        for (late, said) in [
            (chrono::Duration::seconds(61), "1 min"),
            (chrono::Duration::minutes(12), "12 min"),
            (chrono::Duration::minutes(120), "2 h"),
            (chrono::Duration::minutes(125), "2 h 5 min"),
            (chrono::Duration::hours(24 * 3), "3 d"),
            (
                chrono::Duration::hours(24 * 3 + 4) + chrono::Duration::minutes(9),
                "3 d 4 h",
            ),
        ] {
            let block = task_due_prompt_block(&task, zone(), due + late);
            assert!(
                block.starts_with(&format!("A task of yours is due now, {said} late:\n")),
                "{said}: {block}"
            );
        }

        assert!(task.answer_can_go());
        let mut own = task.clone();
        own.payload.conversation = None;
        let mut copy = task;
        if let Some(conversation) = copy.payload.conversation.as_mut() {
            conversation.reply_target = None;
        }
        for cannot_go in [own, copy] {
            assert!(!cannot_go.answer_can_go());
            let block = task_due_prompt_block(&cannot_go, zone(), due);
            assert!(
                block.ends_with(
                    "\nNothing you write here is sent to anyone: this task has no conversation an \
                     answer can reach. Do the task now, or move it (task_move)."
                ),
                "{block}"
            );
        }
    }

    /// §3.4: the answer is a `user` message on the fire's trace, which the runtime sends into the
    /// conversation; an error is none to send.
    #[test]
    fn the_answer_to_a_fire_is_a_user_message_on_its_trace() {
        let fired = fire(&pedros_quote(), "SY.timer@worker1", task_mark());
        let answer = build_task_answer(&fired, json!({"type": "text", "content": "sent"}));
        assert_eq!(answer.meta.msg_type, "user");
        assert_eq!(answer.meta.msg, None);
        assert_eq!(answer.meta.action, None);
        assert_eq!(answer.routing.trace_id, "trace-fire");
        assert!(is_task_answer(&answer));
        let error = build_task_answer(&fired, json!({"type": "error", "code": "x"}));
        assert_eq!(error.meta.msg, None);
        assert!(!is_task_answer(&error));
        let mut control = answer;
        control.meta.msg_type = "system".to_string();
        assert!(!is_task_answer(&control));
    }
}
