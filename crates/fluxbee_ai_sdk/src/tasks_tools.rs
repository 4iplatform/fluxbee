//! The ED's four functions over its tasks (docs/digital-executive-v1-tasks.md §3.3): `task_add`,
//! `task_list`, `task_close` and `task_move`, over the conscious's own timers on its hive's
//! SY.timer (`TaskTimers`).
//!
//! - **Offered like the own-file tools:** to a node whose config names the person it speaks as
//!   (`speaks_as`), a Digital Executive's conscious; the node makes them per turn with the ED its
//!   runtime confirms then, the ED's zone and the turn's origin (`TaskOrigin`, never the model's).
//!   While identity does not confirm the ED they answer `not_confirmed`.
//! - **They reach only the timers marked as tasks** (`crate::tasks::is_task_mark`), by their
//!   `task:` `client_ref`, through the SDK's `TimerClient` over the node's dispatcher.
//! - **The bounds** (§4): `due` from a minute to 366 days ahead, `what` 1,000 characters, `for` and
//!   `outcome` 200, 10,000 pending tasks (SY.timer's), `task_list` the 50 soonest.
//! - **A refusal names what to do;** `timer_unavailable`, SY.timer not answering, says whether to
//!   try again (`retryable`).
//! - **Their cards** say when to set a task, that `what` holds what the ED will need then, and that
//!   a due task runs as a turn in the conversation it was set in.
//! - **`task_add`'s `to`** writes first (docs/digital-executive-v1-writes-first.md): the task's
//!   conversation is a new one, opened when it is set with the person the software finds
//!   (`crate::write_first`), and with no `due` it is due now, SY.timer's minute.

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fluxbee_sdk::identity::IdentityIchOption;
use fluxbee_sdk::{
    list_ich_options_from_hive_id, timer_node_name, MissedPolicy, RouterDispatcher, TimerClient,
    TimerClientConfig, TimerClientError, TimerListFilter, TimerSchedulePayload, TimerStatus,
    TimerStatusFilter, TIMER_LIST_MAX_LIMIT,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::capabilities::CapabilityConversation;
use crate::ed_time::EdZone;
use crate::function_calling::{
    AgentTool, FunctionToolProvider, FunctionToolRegistry, ToolCard, ToolErrorCode,
};
use crate::tasks::{
    one_line, task_mark, PendingTasks, Task, TaskId, TaskOrigin, TaskPayload, TASK_DUE_MAX,
    TASK_DUE_MIN, TASK_FOR_MAX_CHARS, TASK_LIST_SHOWN, TASK_OUTCOME_MAX_CHARS, TASK_PENDING_MAX,
    TASK_READ_WITHIN, TASK_SAME_PERSON_SHOWN, TASK_TO_MAX_CHARS, TASK_TURN_SHOWN,
    TASK_WHAT_MAX_CHARS,
};
use crate::write_first::{
    mailbox_of, open_conversation, resolve_to, Recipient, ToRefused, NOT_OPENED, NOT_REGISTERED,
    NO_MAILBOX, NO_SUCH_PERSON, SEVERAL_PEOPLE, TO_PEOPLE_NAMED,
};
use crate::{AiSdkError, Result};

/// The tools' names.
pub const TASK_ADD_TOOL: &str = "task_add";
pub const TASK_LIST_TOOL: &str = "task_list";
pub const TASK_CLOSE_TOOL: &str = "task_close";
pub const TASK_MOVE_TOOL: &str = "task_move";

/// What the tools name their refusals with (their cards' `errors`).
const NOT_CONFIRMED: &str = "not_confirmed";
const INVALID_DUE: &str = "invalid_due";
const TOO_SOON: &str = "too_soon";
const TOO_FAR: &str = "too_far";
const TOO_LONG: &str = "too_long";
const LIMIT: &str = "limit";
const NOT_FOUND: &str = "not_found";
const TIMER_UNAVAILABLE: &str = "timer_unavailable";

/// How many ids `task_add` draws before it gives up: each clash with a pending timer of the
/// conscious is drawn again, and one in 33 million clashes.
const TASK_ID_DRAWS: usize = 8;

/// How far past SY.timer's minute a task that writes now is due: it reaches SY.timer a moment after
/// it is set, still a minute ahead (docs/digital-executive-v1-writes-first.md §2).
const WRITE_NOW_MARGIN: Duration = Duration::from_secs(5);

/// How many lists of up to `TIMER_LIST_MAX_LIMIT` timers `task_list` reads at most: the conscious
/// holds at most `TASK_PENDING_MAX` pending ones.
const TASK_LIST_READS_MAX: usize = TASK_PENDING_MAX / TIMER_LIST_MAX_LIMIT as usize + 1;

/// When a message gets the tools: as the own-file tools.
const TASKS_PRESENT_WHEN: &str = "the agent's config names the person it speaks as \
    (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity \
    confirms that person";

const ADD_SUMMARY: &str =
    "Set yourself a task: something to do at a date and time, kept in a fixed template.";

const ADD_WHEN: &str = "When you promise something or wait for something by a date: set it then, \
    so it comes back to you when due, even if no one writes. Write in `what` all you will need \
    then (the facts, names and numbers): the conversation's memory does not come back with it. To \
    change a pending task's time, move it (task_move, its id from task_list): never set a second \
    task for it.";

const ADD_RUNS_LIMIT: &str = "When due, it runs as a turn in the conversation it was set in, and \
    your answer goes to that person.";

const ADD_WRITTEN_LIMIT: &str = "The id, when it was set and its conversation are written for you.";

/// What `task_add` answers of the same person's other pending tasks (§3.7, FINDINGS A-408).
const ADD_SAME_PERSON_LIMIT: &str = "`same_person`: your other pending tasks for that person. If \
    one is the same thing, close it or move it: one task per thing.";

const ADD_RETURNS: &str = "`{status: \"ok\", id, task, same_person?}`: the task in its template.";

const SAME_PERSON_OUTPUT: &str =
    "Your other pending tasks for the same person, in their template, \
    the soonest first, at most 5; absent when the task names no person or they could not be read.";

const LIST_SUMMARY: &str = "List your pending tasks, the soonest first, each in its template.";

/// When `task_list` is worth a call (FINDINGS A-409): every turn already shows the
/// `TASK_TURN_SHOWN` soonest pending tasks and how many there are (`tasks::pending_tasks_block`).
const LIST_WHEN: &str = "Your turn already shows your pending tasks: how many, and the soonest \
    in their template. Answer from it. Call this only when the turn says there are more than it \
    shows, or that it could not read them, and you need the rest or the id of one it does not show.";

const LIST_PENDING_LIMIT: &str =
    "Only tasks still pending: one that was due or was closed is gone.";

const LIST_RETURNS: &str =
    "`{status: \"ok\", count, tasks}`: how many are pending, and the tasks as text.";

const CLOSE_SUMMARY: &str =
    "Close a pending task of yours: done, or no longer needed, with what came of it.";

const CLOSE_WHEN: &str = "When a task is done before it is due, or dropped. Close its line in \
    EVENTS.md too, if it has one: nothing does that on its own.";

const CLOSE_DUE_LIMIT: &str =
    "A task that was due ran once and left the list by itself: there is nothing to close then.";

const CLOSE_RETURNS: &str = "`{status: \"ok\", id, task, outcome}`: the task closed.";

const MOVE_SUMMARY: &str = "Move a pending task of yours to another date and time.";

const MOVE_WHEN: &str = "When what it waits for comes later, or someone asks for another day; in \
    the turn a task is due in, to do it later. Its id is in task_list or in the due task's block: \
    list first when you do not have it, and never set a second task instead (FINDINGS A-408).";

const MOVE_KEEPS_LIMIT: &str = "Only its time changes: what, for whom and its conversation stay.";

const MOVE_DUE_LIMIT: &str = "In the turn a task is due in, its timer has fired: the task is set \
    again at the new time, as it was.";

const MOVE_RETURNS: &str = "`{status: \"ok\", id, task}`: the task at its new time.";

const DUE_INPUT: &str = "`YYYY-MM-DD HH:MM` on your clock, in the zone of your turn's `Now:` line.";

const ADD_DUE_INPUT: &str = "`YYYY-MM-DD HH:MM` on your clock, in the zone of your turn's `Now:` \
    line. With `to`, leave it out to write now.";

/// `to`, and what goes with it (docs/digital-executive-v1-writes-first.md §2.5): in its input's
/// description, which the model reads with the card, since the card's own text is at its bound.
const TO_INPUT: &str = "Whom to write to first, a name or an address, as you know them: when \
    someone asks you to write to a person, or you must write first. A name finds only people \
    registered with one; an address, anyone who has one. The task's conversation is \
    then a new one with them, through your own mailbox; leave `due` out to write now. When it is \
    due, your answer is a new mail: its first line is `Subject: …`. An address nobody registered \
    goes only if it is written in the message you are answering. To tell whoever asked what came \
    of it, set a task in their conversation too; when the person answers, note it in EVENTS.md and \
    move that task to a minute from now (task_move). Leave `to` out for a task in this \
    conversation.";

const WHAT_INPUT: &str = "What to do, with all you will need then.";

const FOR_INPUT: &str = "Whom it concerns, as you know them: a name, an address. Leave it out for \
    a task of your own.";

const TASK_INPUT: &str = "Its id, as its template writes it: `t7k2qm`.";

const OUTCOME_INPUT: &str = "What came of it: `done: sent`, `dropped: Pedro got it elsewhere`.";

const NOT_CONFIRMED_MEANING: &str =
    "You speak as no executive that identity confirms now, so your \
    tasks cannot be reached: answer without them.";

const INVALID_DUE_MEANING: &str = "`due` is no date and time on your clock: not `YYYY-MM-DD \
    HH:MM`, no such day or hour, or one your zone's clock skips at a change of time.";

const TOO_SOON_MEANING: &str =
    "`due` is less than a minute ahead: do it now instead, or set a later time.";

const LIMIT_MEANING: &str = "You hold as many pending tasks as SY.timer keeps for you, or your \
    hive's timers are full: close those done or no longer needed first.";

const NOT_FOUND_MEANING: &str = "No pending task has that id: it was due already, was closed, or \
    never was. task_list shows yours.";

const TIMER_UNAVAILABLE_MEANING: &str = "SY.timer did not answer, or failed: nothing was changed. \
    `retryable` says whether trying again may help.";

const NO_MAILBOX_MEANING: &str = "You have no mailbox of your own that writes first, so no task \
    with `to` is set: tell whoever asked.";

const NOT_REGISTERED_MEANING: &str =
    "Nobody registered the address in `to`, and it is not written \
    in the message you are answering: ask for it to be written there.";

const NO_SUCH_PERSON_MEANING: &str = "Nobody you can write to has the name in `to` (a name finds \
    only people registered with one), or `to` is no address one writes to, yours among them. Write \
    the person's address in `to` if you know it, else ask for it.";

const NOT_OPENED_MEANING: &str = "Your mailbox did not open the conversation, or did not answer: \
    nothing was sent or set. `retryable` says whether trying again may help.";

fn several_people_meaning() -> String {
    format!(
        "Several people have the name in `to`: the message names up to {TO_PEOPLE_NAMED}, each \
         with an address. Write `to` with the address of the one you mean, or ask which one."
    )
}

/// How many days `TASK_DUE_MAX` is, as the cards say it.
fn due_max_days() -> u64 {
    TASK_DUE_MAX.as_secs() / (24 * 60 * 60)
}

/// The bounds of `due`, as the cards say them.
fn due_limit() -> String {
    format!(
        "`due` is `YYYY-MM-DD HH:MM` on your clock, the zone of your turn's `Now:` line, from {} \
         minute to {} days ahead.",
        TASK_DUE_MIN.as_secs() / 60,
        due_max_days()
    )
}

fn too_far_meaning() -> String {
    format!("`due` is more than {} days ahead.", due_max_days())
}

fn too_long_meaning() -> String {
    format!(
        "`what` is over {TASK_WHAT_MAX_CHARS} characters, or `for`, `to` or `outcome` over \
         {TASK_FOR_MAX_CHARS}: the message names which. Shorten it."
    )
}

/// How SY.timer failed a call, as the functions read it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TimerFailure {
    /// No pending timer of the conscious has that `client_ref`: it fired, was canceled, or never
    /// was.
    NotFound,
    /// `TIMER_BELOW_MINIMUM`: less than a minute ahead when SY.timer took it.
    BelowMinimum,
    /// `TIMER_ABOVE_MAXIMUM`.
    AboveMaximum,
    /// `TIMER_LIMIT_EXCEEDED`: the conscious's pending timers, or the hive's, are full.
    Limit,
    /// It did not answer, or failed: whether asking again may help, and what happened.
    Unavailable { retryable: bool, detail: String },
}

/// What a `TimerClient` error says to the functions.
fn timer_failure(err: &TimerClientError) -> TimerFailure {
    let unavailable = |retryable: bool| TimerFailure::Unavailable {
        retryable,
        detail: err.to_string(),
    };
    match err {
        TimerClientError::ServiceError { code, .. } => match code.as_str() {
            "TIMER_NOT_FOUND" | "TIMER_ALREADY_FIRED" => TimerFailure::NotFound,
            "TIMER_BELOW_MINIMUM" => TimerFailure::BelowMinimum,
            "TIMER_ABOVE_MAXIMUM" => TimerFailure::AboveMaximum,
            "TIMER_LIMIT_EXCEEDED" => TimerFailure::Limit,
            "TIMER_UNREACHABLE"
            | "TIMER_TTL_EXCEEDED"
            | "TIMER_RPC_ERROR"
            | "TIMER_STORAGE_ERROR"
            | "TIMER_INTERNAL" => unavailable(true),
            _ => unavailable(false),
        },
        TimerClientError::Timeout { .. }
        | TimerClientError::Unreachable { .. }
        | TimerClientError::TtlExceeded { .. }
        | TimerClientError::Node(_) => unavailable(true),
        _ => unavailable(false),
    }
}

/// The ED's tasks as SY.timer keeps them (§3.1): the conscious's own one-shots marked as tasks, on
/// the SY.timer of its hive, reached with the SDK's `TimerClient` over the node's dispatcher, as
/// `get_current_time` reaches it. The node keeps one, and makes the tools with it per turn.
pub struct TaskTimers {
    router: Arc<RouterDispatcher>,
    node_name: String,
    /// `SY.timer@<the node's hive>`.
    timer: String,
    /// How long a turn, or `task_add`, waits for the pending tasks it shows (`TASK_READ_WITHIN`).
    read_within: Duration,
    /// Identity's entries, read from the shared memory of the node's hive when a task writes first
    /// (`crate::write_first`); the tests' own in the tests.
    entries: IdentityEntries,
}

/// Reads identity's ICH entries, or why not.
type IdentityEntries =
    Arc<dyn Fn() -> std::result::Result<Vec<IdentityIchOption>, String> + Send + Sync>;

impl TaskTimers {
    /// The tasks of the node named `node_name` (`AI.ed4qm7k2xa@worker1`), its own timers on
    /// SY.timer of its hive, asked over `router`. None for a name without a hive.
    pub fn new(router: Arc<RouterDispatcher>, node_name: impl Into<String>) -> Option<Self> {
        let node_name = node_name.into();
        let hive = node_name
            .rsplit_once('@')
            .map(|(_, hive)| hive.trim())
            .filter(|hive| !hive.is_empty())?;
        let timer = timer_node_name(hive).ok()?;
        let shared = hive.to_string();
        let entries: IdentityEntries =
            Arc::new(move || list_ich_options_from_hive_id(&shared).map_err(|err| err.to_string()));
        Some(Self {
            router,
            node_name,
            timer,
            read_within: TASK_READ_WITHIN,
            entries,
        })
    }

    /// The node whose tasks they are.
    pub fn node_name(&self) -> &str {
        &self.node_name
    }

    fn client(&self) -> std::result::Result<TimerClient<'static>, TimerFailure> {
        TimerClient::new_with_dispatcher(
            self.router.clone(),
            TimerClientConfig {
                timer_target: Some(self.timer.clone()),
                ..TimerClientConfig::default()
            },
        )
        .map_err(|err| timer_failure(&err))
    }

    /// Whether a pending timer of the conscious, a task or not, holds the `client_ref` of `id`: a
    /// drawn id is taken then.
    async fn taken(
        client: &mut TimerClient<'static>,
        id: &TaskId,
    ) -> std::result::Result<bool, TimerFailure> {
        match client.get_by_client_ref(id.client_ref()).await {
            Ok(_) => Ok(true),
            Err(err) => match timer_failure(&err) {
                TimerFailure::NotFound => Ok(false),
                failure => Err(failure),
            },
        }
    }

    /// The pending task `id` names: its timer, while it is pending and marked as a task.
    async fn pending(
        client: &mut TimerClient<'static>,
        id: &TaskId,
    ) -> std::result::Result<Option<Task>, TimerFailure> {
        match client.get_by_client_ref(id.client_ref()).await {
            Ok(timer) if timer.status == TimerStatus::Pending => Ok(Task::of_timer(&timer)),
            Ok(_) => Ok(None),
            Err(err) => match timer_failure(&err) {
                TimerFailure::NotFound => Ok(None),
                failure => Err(failure),
            },
        }
    }

    /// Schedules the task `id`, due at `due_utc_ms`, holding `payload` (§3.1): a one-shot of the
    /// conscious with `task:<id>` as its `client_ref`, the mark as its `metadata`, and the missed
    /// policy `fire`, so a task due while SY.timer was down fires when it starts again.
    async fn schedule(
        client: &mut TimerClient<'static>,
        id: &TaskId,
        due_utc_ms: i64,
        payload: &TaskPayload,
    ) -> std::result::Result<(), TimerFailure> {
        let user_payload =
            serde_json::to_value(payload).map_err(|err| TimerFailure::Unavailable {
                retryable: false,
                detail: format!("the task could not be written: {err}"),
            })?;
        client
            .schedule(TimerSchedulePayload {
                fire_at_utc_ms: Some(due_utc_ms),
                client_ref: Some(id.client_ref()),
                payload: user_payload,
                missed_policy: Some(MissedPolicy::Fire),
                metadata: task_mark(),
                ..TimerSchedulePayload::default()
            })
            .await
            .map(|_| ())
            .map_err(|err| timer_failure(&err))
    }

    /// Sets a task due at `due_utc_ms`, holding `payload`, under a new id (`schedule`): one a
    /// pending timer of the conscious holds is drawn again.
    async fn add(
        &self,
        due_utc_ms: i64,
        payload: TaskPayload,
    ) -> std::result::Result<Task, TimerFailure> {
        let mut client = self.client()?;
        let mut drawn = None;
        for _ in 0..TASK_ID_DRAWS {
            let id = TaskId::draw();
            if !Self::taken(&mut client, &id).await? {
                drawn = Some(id);
                break;
            }
        }
        let Some(id) = drawn else {
            return Err(TimerFailure::Unavailable {
                retryable: true,
                detail: format!("every one of {TASK_ID_DRAWS} ids drawn was taken"),
            });
        };
        Self::schedule(&mut client, &id, due_utc_ms, &payload).await?;
        Ok(Task {
            id,
            due_utc_ms,
            payload,
        })
    }

    /// Sets `task` again, the one the turn is due for, at `due_utc_ms` (§3.3): its timer fired as
    /// it fell due, so a new one-shot is scheduled under its id (`schedule`), holding its payload
    /// as it was, when it was set included. Its `client_ref` is free: SY.timer keeps one unique
    /// among the pending timers only.
    async fn set_again(
        &self,
        task: &Task,
        due_utc_ms: i64,
    ) -> std::result::Result<Task, TimerFailure> {
        let mut client = self.client()?;
        Self::schedule(&mut client, &task.id, due_utc_ms, &task.payload).await?;
        Ok(Task {
            id: task.id.clone(),
            due_utc_ms,
            payload: task.payload.clone(),
        })
    }

    /// The pending tasks `keep` takes, the soonest first: at most `max` of them, and how many it
    /// takes in all. It reads every pending timer of the conscious, a list of up to
    /// `TIMER_LIST_MAX_LIMIT` at a time, in SY.timer's order (by fire time), and looks only at those
    /// marked as tasks.
    async fn scan(
        &self,
        max: usize,
        keep: impl Fn(&Task) -> bool,
    ) -> std::result::Result<PendingTasks, TimerFailure> {
        let mut client = self.client()?;
        let (mut pending, mut cursor) = (PendingTasks::default(), None);
        for _ in 0..TASK_LIST_READS_MAX {
            let listed = client
                .list_mine(TimerListFilter {
                    status_filter: Some(TimerStatusFilter::Pending),
                    limit: Some(TIMER_LIST_MAX_LIMIT),
                    cursor: cursor.take(),
                    ..TimerListFilter::default()
                })
                .await
                .map_err(|err| timer_failure(&err))?;
            for task in listed.timers.iter().filter_map(Task::of_timer) {
                if !keep(&task) {
                    continue;
                }
                pending.count += 1;
                if pending.soonest.len() < max {
                    pending.soonest.push(task);
                }
            }
            match listed.next_cursor {
                Some(next) if !listed.timers.is_empty() => cursor = Some(next),
                _ => break,
            }
        }
        Ok(pending)
    }

    /// The pending tasks `task_list` shows: the `TASK_LIST_SHOWN` soonest, and how many there are.
    async fn list(&self) -> std::result::Result<PendingTasks, TimerFailure> {
        self.scan(TASK_LIST_SHOWN, |_| true).await
    }

    /// The pending tasks a turn shows (§3.7, FINDINGS A-408): the `TASK_TURN_SHOWN` soonest and how
    /// many there are, read as `task_list` reads them, within `TASK_READ_WITHIN`. None when
    /// SY.timer did not answer in time or failed: a WARN says so, and the turn goes on, its block
    /// saying they could not be read (`pending_tasks_block`). In a task's due turn the task has
    /// fired, so it is not among them.
    pub async fn pending_for_turn(&self) -> Option<PendingTasks> {
        let started = Instant::now();
        let read = tokio::time::timeout(self.read_within, self.scan(TASK_TURN_SHOWN, |_| true));
        let why = match read.await {
            Ok(Ok(pending)) => return Some(pending),
            Ok(Err(failure)) => format!("{failure:?}"),
            Err(_) => format!(
                "SY.timer did not answer within {} ms",
                self.read_within.as_millis()
            ),
        };
        tracing::warn!(
            node_name = %self.node_name,
            reason = %why,
            latency_ms = started.elapsed().as_millis() as u64,
            "the pending tasks could not be read for the turn: its block says so, and the turn goes \
             on"
        );
        None
    }

    /// The other pending tasks of the person `task` concerns (§3.7): those whose conversation
    /// names the same `person_ilk`, the `TASK_SAME_PERSON_SHOWN` soonest, the task itself left
    /// out, read within `TASK_READ_WITHIN`. None for a task that names no person, and when they
    /// could not be read (a WARN).
    async fn same_person(&self, task: &Task) -> Option<Vec<Task>> {
        let person = task.person()?;
        let same = |other: &Task| {
            other.id != task.id
                && other
                    .person()
                    .is_some_and(|other| other.eq_ignore_ascii_case(person))
        };
        let read = tokio::time::timeout(self.read_within, self.scan(TASK_SAME_PERSON_SHOWN, same));
        let why = match read.await {
            Ok(Ok(pending)) => return Some(pending.soonest),
            Ok(Err(failure)) => format!("{failure:?}"),
            Err(_) => format!(
                "SY.timer did not answer within {} ms",
                self.read_within.as_millis()
            ),
        };
        tracing::warn!(
            node_name = %self.node_name,
            task = %task.id,
            reason = %why,
            "the same person's other pending tasks could not be read: task_add answers without \
             them"
        );
        None
    }

    /// Cancels the pending task `id` names, and gives it; None when no pending task has that id.
    async fn close(&self, id: &TaskId) -> std::result::Result<Option<Task>, TimerFailure> {
        let mut client = self.client()?;
        let Some(task) = Self::pending(&mut client, id).await? else {
            return Ok(None);
        };
        match client.cancel_by_client_ref(id.client_ref()).await {
            Ok(response) if response.found == Some(false) => Ok(None),
            Ok(_) => Ok(Some(task)),
            Err(err) => match timer_failure(&err) {
                TimerFailure::NotFound => Ok(None),
                failure => Err(failure),
            },
        }
    }

    /// Moves the pending task `id` names to `due_utc_ms`: its timer alone, so its payload stays.
    /// None when no pending task has that id.
    async fn move_to(
        &self,
        id: &TaskId,
        due_utc_ms: i64,
    ) -> std::result::Result<Option<Task>, TimerFailure> {
        let mut client = self.client()?;
        let Some(mut task) = Self::pending(&mut client, id).await? else {
            return Ok(None);
        };
        match client
            .reschedule_by_client_ref(id.client_ref(), due_utc_ms)
            .await
        {
            Ok(_) => {
                task.due_utc_ms = due_utc_ms;
                Ok(Some(task))
            }
            Err(err) => match timer_failure(&err) {
                TimerFailure::NotFound => Ok(None),
                failure => Err(failure),
            },
        }
    }
}

/// A refusal of one of the tools, in the shape every tool's has.
fn tool_error(tool: &str, code: &str, message: &str, retryable: bool) -> Value {
    json!({
        "status": "error",
        "error_code": code,
        "message": format!("{tool}: {message}"),
        "retryable": retryable
    })
}

/// `not_found`, naming the id as the model wrote it.
fn not_found(tool: &str, task: &str) -> Value {
    let mut error = tool_error(
        tool,
        NOT_FOUND,
        &format!(
            "no pending task is {:?}: it was due already, was closed, or never was. task_list \
             shows your pending tasks; to do later a task that was due, set it again with \
             task_add.",
            task.trim()
        ),
        false,
    );
    error["task"] = json!(task.trim());
    error
}

/// `too_long` when `text`, the field `field`, is past `bound` characters.
fn within(tool: &str, field: &str, text: &str, bound: usize) -> std::result::Result<(), Value> {
    let chars = text.chars().count();
    if chars <= bound {
        return Ok(());
    }
    let mut error = tool_error(
        tool,
        TOO_LONG,
        &format!(
            "`{field}` has {chars} characters, past its bound of {bound}: nothing was changed. \
             Shorten it, keeping what you will need."
        ),
        false,
    );
    error["field"] = json!(field);
    error["chars"] = json!(chars);
    error["bound"] = json!(bound);
    Err(error)
}

/// `due`, written on the ED's clock in `zone`, as the time a task is due at, from a minute to 366
/// days after `now`; or the refusal.
fn due_at(
    tool: &str,
    zone: EdZone,
    due: &str,
    now: DateTime<Utc>,
) -> std::result::Result<i64, Value> {
    let at = zone.instant_of(due).map_err(|err| {
        tool_error(
            tool,
            INVALID_DUE,
            &format!(
                "{:?} is no date and time on your clock ({}): {err}. Write `YYYY-MM-DD HH:MM`; \
                 it is now {}.",
                due.trim(),
                zone.name(),
                zone.date_time(now)
            ),
            false,
        )
    })?;
    let ahead_ms = at.timestamp_millis().saturating_sub(now.timestamp_millis());
    if ahead_ms < TASK_DUE_MIN.as_millis() as i64 {
        return Err(tool_error(
            tool,
            TOO_SOON,
            &format!(
                "{} is less than a minute after now, {}: do it now instead, or set a later time.",
                zone.stamp(at),
                zone.date_time(now)
            ),
            false,
        ));
    }
    if ahead_ms > TASK_DUE_MAX.as_millis() as i64 {
        return Err(tool_error(
            tool,
            TOO_FAR,
            &format!(
                "{} is more than {} days ahead: a task is due within {} days.",
                zone.stamp(at),
                due_max_days(),
                due_max_days()
            ),
            false,
        ));
    }
    Ok(at.timestamp_millis())
}

/// A failure of SY.timer, as `tool` answers it: `not_found` for `task`, `too_soon`, `too_far`,
/// `limit` or `timer_unavailable`.
fn failure_error(tool: &str, failure: &TimerFailure, task: Option<&str>) -> Value {
    match failure {
        TimerFailure::NotFound => not_found(tool, task.unwrap_or_default()),
        TimerFailure::BelowMinimum => tool_error(
            tool,
            TOO_SOON,
            "SY.timer took the time as less than a minute ahead: do it now instead, or set a later \
             time.",
            false,
        ),
        TimerFailure::AboveMaximum => tool_error(
            tool,
            TOO_FAR,
            &format!(
                "SY.timer took the time as more than {} days ahead.",
                due_max_days()
            ),
            false,
        ),
        TimerFailure::Limit => tool_error(
            tool,
            LIMIT,
            &format!(
                "SY.timer keeps no more of your timers: you hold {TASK_PENDING_MAX} pending, or \
                 your hive's timers are full. Close the tasks done or no longer needed first."
            ),
            false,
        ),
        TimerFailure::Unavailable { retryable, detail } => tool_error(
            tool,
            TIMER_UNAVAILABLE,
            &format!("SY.timer did not answer, or failed, and nothing was changed: {detail}"),
            *retryable,
        ),
    }
}

/// The tasks of one turn: the node's `TaskTimers`, the ED it speaks as when the turn starts (None
/// while identity does not confirm it), the ED's zone, and where a task set now comes from.
#[derive(Clone)]
struct TaskAccess {
    timers: Arc<TaskTimers>,
    ed: Option<String>,
    zone: EdZone,
    origin: TaskOrigin,
}

impl TaskAccess {
    /// Whether the tools reach the tasks, or the tool's `not_confirmed`.
    fn confirmed(&self, tool: &str) -> std::result::Result<(), Value> {
        match &self.ed {
            Some(_) => Ok(()),
            None => Err(tool_error(
                tool,
                NOT_CONFIRMED,
                "you speak as no executive that identity confirms now, so your tasks cannot be \
                 reached",
                false,
            )),
        }
    }

    fn node_name(&self) -> &str {
        self.timers.node_name()
    }

    /// The conversation a task with `to` is set in (docs/digital-executive-v1-writes-first.md §2):
    /// the ED's mailbox and whom `to` names, read from identity's shared memory, and the
    /// conversation opened with them through the mailbox; or why not.
    async fn write_first(
        &self,
        to: &str,
    ) -> std::result::Result<(CapabilityConversation, Recipient), ToRefused> {
        let ed = self.ed.as_deref().unwrap_or_default();
        let entries = (self.timers.entries)().map_err(|err| ToRefused {
            code: NOT_OPENED,
            message: format!(
                "identity's shared memory was not read: {err}. Nothing was opened; try again."
            ),
            retryable: true,
        })?;
        let mailbox = mailbox_of(&entries, ed)?;
        let recipient = resolve_to(&entries, ed, &mailbox, to, self.origin.written.as_deref())?;
        let conversation = open_conversation(&self.timers.router, &mailbox, &recipient).await?;
        tracing::info!(
            node_name = %self.node_name(),
            op = TASK_ADD_TOOL,
            mailbox = %mailbox.io_node,
            by_address = recipient.by_address,
            registered = recipient.person.is_some(),
            "a conversation was opened to write first"
        );
        Ok((conversation, recipient))
    }
}

/// `task_add`: sets a task.
#[derive(Clone)]
pub struct TaskAddTool {
    access: TaskAccess,
}

/// `task_list`: the pending tasks.
#[derive(Clone)]
pub struct TaskListTool {
    access: TaskAccess,
}

/// `task_close`: closes a pending task.
#[derive(Clone)]
pub struct TaskCloseTool {
    access: TaskAccess,
}

/// `task_move`: moves a pending task.
#[derive(Clone)]
pub struct TaskMoveTool {
    access: TaskAccess,
}

/// The four tools over the node's tasks, for one turn: `ed` is the ED the agent speaks as when the
/// turn starts, None while identity does not confirm it; `zone` the ED's (the store's,
/// `OwnFiles::zone`); `origin` the turn's (`TaskOrigin::of_turn`, or on a task's own turn
/// `TaskOrigin::of_task`).
#[derive(Clone)]
pub struct TaskToolsProvider {
    access: TaskAccess,
}

impl TaskToolsProvider {
    pub fn new(
        timers: Arc<TaskTimers>,
        ed: Option<String>,
        zone: EdZone,
        origin: TaskOrigin,
    ) -> Self {
        Self {
            access: TaskAccess {
                timers,
                ed: ed
                    .map(|ed| ed.trim().to_string())
                    .filter(|ed| !ed.is_empty()),
                zone,
                origin,
            },
        }
    }
}

impl FunctionToolProvider for TaskToolsProvider {
    fn register_tools(&self, registry: &mut FunctionToolRegistry) -> Result<()> {
        let access = || self.access.clone();
        registry.register(Arc::new(TaskAddTool { access: access() }))?;
        registry.register(Arc::new(TaskListTool { access: access() }))?;
        registry.register(Arc::new(TaskCloseTool { access: access() }))?;
        registry.register(Arc::new(TaskMoveTool { access: access() }))?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskAddArgs {
    #[serde(default)]
    due: Option<String>,
    what: String,
    #[serde(rename = "for", default)]
    for_whom: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskListArgs {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskCloseArgs {
    task: String,
    outcome: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskMoveArgs {
    task: String,
    due: String,
}

/// The arguments of `tool`, or the error result a call whose arguments do not fit its input is.
fn arguments<T: serde::de::DeserializeOwned>(
    tool: &str,
    expected: &str,
    value: Value,
) -> Result<T> {
    let value = if value.is_null() { json!({}) } else { value };
    serde_json::from_value(value).map_err(|err| {
        AiSdkError::Protocol(format!(
            "{tool}: invalid arguments (expected {expected}): {err}"
        ))
    })
}

fn not_confirmed_error() -> ToolErrorCode {
    ToolErrorCode::new(NOT_CONFIRMED, NOT_CONFIRMED_MEANING)
}

fn timer_unavailable_error() -> ToolErrorCode {
    ToolErrorCode::new(TIMER_UNAVAILABLE, TIMER_UNAVAILABLE_MEANING)
}

fn due_input() -> Value {
    json!({"type": "string", "description": DUE_INPUT})
}

fn task_input() -> Value {
    json!({"type": "string", "minLength": 1, "description": TASK_INPUT})
}

/// The output of a function that answers one task.
fn one_task_output(returns: &str, with_outcome: bool) -> Value {
    let mut properties = json!({
        "status": { "const": "ok" },
        "id": { "type": "string" },
        "task": { "type": "string", "description": "The task in its template." }
    });
    let mut required = vec!["status", "id", "task"];
    if with_outcome {
        properties["outcome"] = json!({ "type": "string" });
        required.push("outcome");
    }
    json!({
        "description": returns,
        "type": "object",
        "properties": properties,
        "required": required
    })
}

#[async_trait]
impl AgentTool for TaskAddTool {
    fn card() -> ToolCard {
        ToolCard {
            name: TASK_ADD_TOOL.to_string(),
            summary: ADD_SUMMARY.to_string(),
            when_to_use: ADD_WHEN.to_string(),
            limits: vec![
                format!(
                    "{} `what` up to {TASK_WHAT_MAX_CHARS} characters, `for` and `to` up to \
                     {TASK_FOR_MAX_CHARS}.",
                    due_limit()
                ),
                ADD_RUNS_LIMIT.to_string(),
                ADD_WRITTEN_LIMIT.to_string(),
                ADD_SAME_PERSON_LIMIT.to_string(),
            ],
            present_when: TASKS_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "due": {"type": "string", "description": ADD_DUE_INPUT},
                    "what": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": TASK_WHAT_MAX_CHARS,
                        "description": WHAT_INPUT
                    },
                    "for": {
                        "type": "string",
                        "maxLength": TASK_FOR_MAX_CHARS,
                        "description": FOR_INPUT
                    },
                    "to": {
                        "type": "string",
                        "maxLength": TASK_TO_MAX_CHARS,
                        "description": TO_INPUT
                    }
                },
                "required": ["what"],
                "additionalProperties": false
            }),
            output: {
                let mut output = one_task_output(ADD_RETURNS, false);
                output["properties"]["same_person"] = json!({
                    "type": "array",
                    "items": { "type": "string" },
                    "description": SAME_PERSON_OUTPUT
                });
                output
            },
            errors: vec![
                not_confirmed_error(),
                ToolErrorCode::new(INVALID_DUE, INVALID_DUE_MEANING),
                ToolErrorCode::new(TOO_SOON, TOO_SOON_MEANING),
                ToolErrorCode::new(TOO_FAR, too_far_meaning()),
                ToolErrorCode::new(TOO_LONG, too_long_meaning()),
                ToolErrorCode::new(LIMIT, LIMIT_MEANING),
                timer_unavailable_error(),
                ToolErrorCode::new(NO_MAILBOX, NO_MAILBOX_MEANING),
                ToolErrorCode::new(NOT_REGISTERED, NOT_REGISTERED_MEANING),
                ToolErrorCode::new(SEVERAL_PEOPLE, several_people_meaning()),
                ToolErrorCode::new(NO_SUCH_PERSON, NO_SUCH_PERSON_MEANING),
                ToolErrorCode::new(NOT_OPENED, NOT_OPENED_MEANING),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let args: TaskAddArgs =
            arguments(TASK_ADD_TOOL, "{due?, what, for?, to?}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(TASK_ADD_TOOL) {
            return Ok(error);
        }
        let what = one_line(&args.what);
        if what.is_empty() {
            return Err(AiSdkError::Protocol(format!(
                "{TASK_ADD_TOOL}: `what` is empty: say what to do"
            )));
        }
        let written = |text: &Option<String>| {
            text.as_deref()
                .map(one_line)
                .filter(|text| !text.is_empty())
        };
        let for_whom = written(&args.for_whom);
        let to = written(&args.to);
        let checked = within(TASK_ADD_TOOL, "what", &what, TASK_WHAT_MAX_CHARS)
            .and_then(|()| {
                within(
                    TASK_ADD_TOOL,
                    "for",
                    for_whom.as_deref().unwrap_or_default(),
                    TASK_FOR_MAX_CHARS,
                )
            })
            .and_then(|()| {
                within(
                    TASK_ADD_TOOL,
                    "to",
                    to.as_deref().unwrap_or_default(),
                    TASK_TO_MAX_CHARS,
                )
            });
        let now = Utc::now();
        // `due` as written; with `to` it may be left out, and the task is due now, SY.timer's
        // minute, counted once its conversation is open.
        let due = match checked.and_then(|()| {
            match args
                .due
                .as_deref()
                .map(str::trim)
                .filter(|due| !due.is_empty())
            {
                Some(due) => due_at(TASK_ADD_TOOL, access.zone, due, now).map(Some),
                None if to.is_some() => Ok(None),
                None => Err(tool_error(
                    TASK_ADD_TOOL,
                    INVALID_DUE,
                    "`due` is missing: write when the task is due, or name `to` to write now.",
                    false,
                )),
            }
        }) {
            Ok(due) => due,
            Err(error) => return Ok(refused(access, TASK_ADD_TOOL, None, error, started)),
        };
        // A task that writes first: its conversation is a new one, opened now with the person the
        // software finds (docs/digital-executive-v1-writes-first.md §2).
        let (conversation, recipient) = match to.as_deref() {
            Some(to) => match access.write_first(to).await {
                Ok((conversation, recipient)) => (Some(conversation), Some(recipient)),
                Err(refusal) => {
                    let error = tool_error(
                        TASK_ADD_TOOL,
                        refusal.code,
                        &refusal.message,
                        refusal.retryable,
                    );
                    return Ok(refused(access, TASK_ADD_TOOL, None, error, started));
                }
            },
            None => (access.origin.conversation.clone(), None),
        };
        // A task that writes first is due SY.timer's minute after its conversation opened at the
        // soonest: the open may take a while.
        let soonest =
            Utc::now().timestamp_millis() + (TASK_DUE_MIN + WRITE_NOW_MARGIN).as_millis() as i64;
        let due = match (due, recipient.is_some()) {
            (Some(due), false) => due,
            (Some(due), true) => due.max(soonest),
            (None, _) => soonest,
        };
        let to = recipient.as_ref().map(Recipient::line);
        let payload = TaskPayload {
            what,
            for_whom: for_whom.or_else(|| to.clone()),
            set_at_utc_ms: now.timestamp_millis(),
            zone: access.zone.name().to_string(),
            conversation,
            to,
        };
        match access.timers.add(due, payload).await {
            Ok(task) => {
                // The same person's other pending tasks, so the ED sees one that is the same thing
                // (§3.7, FINDINGS A-408). Nothing is closed by itself.
                let same_person = access.timers.same_person(&task).await;
                tracing::info!(
                    node_name = %access.node_name(),
                    op = TASK_ADD_TOOL,
                    task = %task.id,
                    due = %access.zone.stamp(DateTime::<Utc>::from_timestamp_millis(due).unwrap_or_default()),
                    conversation = task.payload.conversation.is_some(),
                    writes_first = task.payload.to.is_some(),
                    same_person = ?same_person.as_ref().map(Vec::len),
                    latency_ms = started.elapsed().as_millis() as u64,
                    "a task set"
                );
                let mut answer = json!({
                    "status": "ok",
                    "id": task.id.as_str(),
                    "task": task.render(access.zone),
                });
                if let Some(same_person) = same_person {
                    answer["same_person"] = json!(same_person
                        .iter()
                        .map(|other| other.render(access.zone))
                        .collect::<Vec<_>>());
                }
                Ok(answer)
            }
            Err(failure) => {
                let error = failure_error(TASK_ADD_TOOL, &failure, None);
                Ok(refused(access, TASK_ADD_TOOL, None, error, started))
            }
        }
    }
}

/// A refusal's line in the log, and the refusal.
fn refused(
    access: &TaskAccess,
    tool: &str,
    task: Option<&str>,
    error: Value,
    started: Instant,
) -> Value {
    tracing::info!(
        node_name = %access.node_name(),
        op = tool,
        task = ?task,
        refused = %error["error_code"].as_str().unwrap_or_default(),
        latency_ms = started.elapsed().as_millis() as u64,
        "a task function was refused"
    );
    error
}

#[async_trait]
impl AgentTool for TaskListTool {
    fn card() -> ToolCard {
        ToolCard {
            name: TASK_LIST_TOOL.to_string(),
            summary: LIST_SUMMARY.to_string(),
            when_to_use: LIST_WHEN.to_string(),
            limits: vec![
                format!("The {TASK_LIST_SHOWN} soonest, then a line that counts the rest."),
                LIST_PENDING_LIMIT.to_string(),
            ],
            present_when: TASKS_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            output: json!({
                "description": LIST_RETURNS,
                "type": "object",
                "properties": {
                    "status": { "const": "ok" },
                    "count": { "type": "integer" },
                    "tasks": { "type": "string" }
                },
                "required": ["status", "count", "tasks"]
            }),
            errors: vec![not_confirmed_error(), timer_unavailable_error()],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let _: TaskListArgs = arguments(TASK_LIST_TOOL, "{}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(TASK_LIST_TOOL) {
            return Ok(error);
        }
        match access.timers.list().await {
            Ok(pending) => {
                tracing::info!(
                    node_name = %access.node_name(),
                    op = TASK_LIST_TOOL,
                    count = pending.count,
                    latency_ms = started.elapsed().as_millis() as u64,
                    "the tasks listed"
                );
                Ok(json!({
                    "status": "ok",
                    "count": pending.count,
                    "tasks": tasks_text(&pending, access.zone),
                }))
            }
            Err(failure) => {
                let error = failure_error(TASK_LIST_TOOL, &failure, None);
                Ok(refused(access, TASK_LIST_TOOL, None, error, started))
            }
        }
    }
}

/// The tasks `task_list` shows, each in its template, a blank line between two, and a line that
/// counts the pending ones not shown.
fn tasks_text(pending: &PendingTasks, zone: EdZone) -> String {
    let tasks = &pending.soonest;
    if tasks.is_empty() {
        return "You have no pending tasks.".to_string();
    }
    let mut text = tasks
        .iter()
        .map(|task| task.render(zone))
        .collect::<Vec<_>>()
        .join("\n\n");
    let rest = pending.count.saturating_sub(tasks.len());
    if rest > 0 {
        text.push_str(&format!(
            "\n\n{rest} more pending tasks, due later, are not shown."
        ));
    }
    text
}

#[async_trait]
impl AgentTool for TaskCloseTool {
    fn card() -> ToolCard {
        ToolCard {
            name: TASK_CLOSE_TOOL.to_string(),
            summary: CLOSE_SUMMARY.to_string(),
            when_to_use: CLOSE_WHEN.to_string(),
            limits: vec![
                format!(
                    "`task` is its id, such as `t7k2qm`; `outcome` up to {TASK_OUTCOME_MAX_CHARS} \
                     characters, such as \"done: sent\" or \"dropped: Pedro got it elsewhere\"."
                ),
                CLOSE_DUE_LIMIT.to_string(),
            ],
            present_when: TASKS_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "task": task_input(),
                    "outcome": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": TASK_OUTCOME_MAX_CHARS,
                        "description": OUTCOME_INPUT
                    }
                },
                "required": ["task", "outcome"],
                "additionalProperties": false
            }),
            output: one_task_output(CLOSE_RETURNS, true),
            errors: vec![
                not_confirmed_error(),
                ToolErrorCode::new(NOT_FOUND, NOT_FOUND_MEANING),
                ToolErrorCode::new(TOO_LONG, too_long_meaning()),
                timer_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let args: TaskCloseArgs = arguments(TASK_CLOSE_TOOL, "{task, outcome}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(TASK_CLOSE_TOOL) {
            return Ok(error);
        }
        let outcome = one_line(&args.outcome);
        if outcome.is_empty() {
            return Err(AiSdkError::Protocol(format!(
                "{TASK_CLOSE_TOOL}: `outcome` is empty: say what came of it"
            )));
        }
        let task = args.task.trim();
        if let Err(error) = within(TASK_CLOSE_TOOL, "outcome", &outcome, TASK_OUTCOME_MAX_CHARS) {
            return Ok(refused(access, TASK_CLOSE_TOOL, Some(task), error, started));
        }
        let Some(id) = TaskId::parse(task) else {
            let error = not_found(TASK_CLOSE_TOOL, task);
            return Ok(refused(access, TASK_CLOSE_TOOL, Some(task), error, started));
        };
        match access.timers.close(&id).await {
            Ok(Some(closed)) => {
                tracing::info!(
                    node_name = %access.node_name(),
                    op = TASK_CLOSE_TOOL,
                    task = %id,
                    outcome = %outcome,
                    latency_ms = started.elapsed().as_millis() as u64,
                    "a task closed: its timer canceled"
                );
                Ok(json!({
                    "status": "ok",
                    "id": id.as_str(),
                    "task": closed.render(access.zone),
                    "outcome": outcome,
                }))
            }
            Ok(None) => {
                let error = not_found(TASK_CLOSE_TOOL, task);
                Ok(refused(access, TASK_CLOSE_TOOL, Some(task), error, started))
            }
            Err(failure) => {
                let error = failure_error(TASK_CLOSE_TOOL, &failure, Some(task));
                Ok(refused(access, TASK_CLOSE_TOOL, Some(task), error, started))
            }
        }
    }
}

#[async_trait]
impl AgentTool for TaskMoveTool {
    fn card() -> ToolCard {
        ToolCard {
            name: TASK_MOVE_TOOL.to_string(),
            summary: MOVE_SUMMARY.to_string(),
            when_to_use: MOVE_WHEN.to_string(),
            limits: vec![
                format!("`task` is its id, such as `t7k2qm`. {}", due_limit()),
                MOVE_KEEPS_LIMIT.to_string(),
                MOVE_DUE_LIMIT.to_string(),
            ],
            present_when: TASKS_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "task": task_input(),
                    "due": due_input()
                },
                "required": ["task", "due"],
                "additionalProperties": false
            }),
            output: one_task_output(MOVE_RETURNS, false),
            errors: vec![
                not_confirmed_error(),
                ToolErrorCode::new(NOT_FOUND, NOT_FOUND_MEANING),
                ToolErrorCode::new(INVALID_DUE, INVALID_DUE_MEANING),
                ToolErrorCode::new(TOO_SOON, TOO_SOON_MEANING),
                ToolErrorCode::new(TOO_FAR, too_far_meaning()),
                ToolErrorCode::new(LIMIT, LIMIT_MEANING),
                timer_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let args: TaskMoveArgs = arguments(TASK_MOVE_TOOL, "{task, due}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(TASK_MOVE_TOOL) {
            return Ok(error);
        }
        let task = args.task.trim();
        let Some(id) = TaskId::parse(task) else {
            let error = not_found(TASK_MOVE_TOOL, task);
            return Ok(refused(access, TASK_MOVE_TOOL, Some(task), error, started));
        };
        let due = match due_at(TASK_MOVE_TOOL, access.zone, &args.due, Utc::now()) {
            Ok(due) => due,
            Err(error) => return Ok(refused(access, TASK_MOVE_TOOL, Some(task), error, started)),
        };
        let moved = |moved: Task, set_again: bool| {
            tracing::info!(
                node_name = %access.node_name(),
                op = TASK_MOVE_TOOL,
                task = %id,
                due = %access.zone.stamp(DateTime::<Utc>::from_timestamp_millis(due).unwrap_or_default()),
                set_again,
                latency_ms = started.elapsed().as_millis() as u64,
                "a task moved"
            );
            json!({
                "status": "ok",
                "id": id.as_str(),
                "task": moved.render(access.zone),
            })
        };
        let failed = |failure: TimerFailure| {
            let error = failure_error(TASK_MOVE_TOOL, &failure, Some(task));
            refused(access, TASK_MOVE_TOOL, Some(task), error, started)
        };
        match access.timers.move_to(&id, due).await {
            Ok(Some(task)) => Ok(moved(task, false)),
            // No pending timer has it. The task this turn is due for fired as it fell due: it is
            // set again, under its id, as it was (§3.3). Any other is not found.
            Ok(None) => match access
                .origin
                .due
                .as_ref()
                .filter(|due_task| due_task.id == id)
            {
                Some(due_task) => match access.timers.set_again(due_task, due).await {
                    Ok(task) => Ok(moved(task, true)),
                    Err(failure) => Ok(failed(failure)),
                },
                None => {
                    let error = not_found(TASK_MOVE_TOOL, task);
                    Ok(refused(access, TASK_MOVE_TOOL, Some(task), error, started))
                }
            },
            Err(failure) => Ok(failed(failure)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
    use fluxbee_sdk::{
        OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcherTestHarness, TimerId,
        TimerInfo, TimerKind, DEFAULT_ROOT_TENANT_ID, MSG_TIMER_RESPONSE,
    };

    use super::*;
    use crate::function_calling::TOOL_DESCRIPTION_MAX_CHARS;
    use crate::write_first::{MSG_CONVERSATION_OPEN, MSG_CONVERSATION_OPEN_RESPONSE};

    const NODE: &str = "AI.ed4qm7k2xa@worker1";
    const ED: &str = "ilk:7a1f0c3e-1111-4c2b-9d3e-0123456789ab";
    const BUENOS_AIRES: &str = "America/Argentina/Buenos_Aires";
    /// The ED's tenant, and its mailbox: the IO node that owns its address.
    const TENANT: &str = "tnt:7a1f0c3e-2222-4c2b-9d3e-0123456789ab";
    const MAILBOX: &str = "IO.imap.ed4qm7k2xa@worker1";
    /// Ana López, of the ED's tenant.
    const ANA: &str = "ilk:7a1f0c3e-5555-4c2b-9d3e-0123456789ab";
    /// The person the mailbox provisions for an address nobody registered.
    const PROVISIONED: &str = "ilk:7a1f0c3e-9999-4c2b-9d3e-0123456789ab";

    fn zone() -> EdZone {
        EdZone::named(Some(BUENOS_AIRES)).expect("a zone")
    }

    fn profile() -> OperationalRouteProfile {
        OperationalRouteProfile::builder()
            .command_channel("incoming")
            .post_pending_rule(RouteMatch::Any, RouteTarget::Command("incoming"))
            .build()
            .expect("profile")
    }

    /// What the scripted SY.timer holds and is told to do.
    #[derive(Default)]
    struct SyTimerState {
        /// The timers of the conscious.
        timers: Vec<TimerInfo>,
        /// Every request it got, in order.
        requests: Vec<Message>,
        /// A verb it refuses, and the code it refuses it with.
        refuse: Option<(String, String)>,
        /// It answers nothing itself: the router answers UNREACHABLE.
        unreachable: bool,
        /// How many `TIMER_GET`s it answers with a pending timer of another kind, whatever their
        /// `client_ref`: a drawn id that clashes.
        clashes: usize,
        /// How many timers a list page holds at most, as a frame cuts one.
        page: usize,
        /// It takes the requests and answers none, as a SY.timer that hangs.
        silent: bool,
        /// Identity's entries, as the tools read them when a task writes first.
        entries: Vec<IdentityIchOption>,
        /// What the ED's mailbox answers a `CONVERSATION_OPEN` with, when scripted; else it opens a
        /// conversation with whom the request names (`opened`).
        open: Option<Value>,
    }

    /// SY.timer as the tests script it (docs/nodes/sy-timer.md, "Messages"): the timers of the
    /// conscious, answered as SY.timer answers `TIMER_*` over the node's dispatcher. A pending
    /// `client_ref` is unique, a list goes by fire time a page at a time with a cursor, a cancel of
    /// no pending timer is `found: false`, a get or a move of none `TIMER_NOT_FOUND`.
    #[derive(Clone)]
    struct SyTimer(Arc<Mutex<SyTimerState>>);

    impl SyTimer {
        fn new() -> Self {
            Self(Arc::new(Mutex::new(SyTimerState {
                page: 1_000,
                ..SyTimerState::default()
            })))
        }

        fn state(&self) -> std::sync::MutexGuard<'_, SyTimerState> {
            self.0.lock().unwrap()
        }

        /// The tools of a turn whose ED is `ed`, from `origin`, over a dispatcher this SY.timer
        /// answers.
        fn tools(&self, ed: Option<&str>, zone: EdZone, origin: TaskOrigin) -> TaskAccess {
            let timers = self.timers(TASK_READ_WITHIN);
            TaskToolsProvider::new(timers, ed.map(str::to_string), zone, origin).access
        }

        /// The conscious's `TaskTimers` over a dispatcher this SY.timer answers, waiting
        /// `read_within` for the pending tasks a turn or `task_add` shows.
        fn timers(&self, read_within: Duration) -> Arc<TaskTimers> {
            let (router, mut harness) = RouterDispatcherTestHarness::new(NODE, profile());
            let sy_timer = self.clone();
            tokio::spawn(async move {
                while let Some(request) = harness.next_outgoing().await {
                    let Some(answer) = sy_timer.answer(&request) else {
                        continue;
                    };
                    if harness.inject(answer).await.is_err() {
                        break;
                    }
                }
            });
            let mut timers = TaskTimers::new(router, NODE).expect("timers");
            timers.read_within = read_within;
            let identity = self.clone();
            timers.entries = Arc::new(move || Ok(identity.state().entries.clone()));
            Arc::new(timers)
        }

        fn requests(&self, verb: &str) -> Vec<Message> {
            self.state()
                .requests
                .iter()
                .filter(|request| request.meta.msg.as_deref() == Some(verb))
                .cloned()
                .collect()
        }

        /// SY.timer's answer to `request`, or none from a silent one.
        fn answer(&self, request: &Message) -> Option<Message> {
            let mut state = self.state();
            state.requests.push(request.clone());
            let verb = request.meta.msg.clone().unwrap_or_default();
            if state.silent {
                return None;
            }
            if state.unreachable {
                return Some(unreachable(request));
            }
            // The ED's mailbox, over the same dispatcher.
            if verb == MSG_CONVERSATION_OPEN {
                let answer = state
                    .open
                    .clone()
                    .unwrap_or_else(|| opened(&state.entries, &request.payload));
                return Some(open_response(request, answer));
            }
            let refused = |code: &str| json!({"ok": false, "verb": verb, "error": {"code": code, "message": "scripted"}});
            if let Some((_, code)) = state.refuse.clone().filter(|(refused, _)| *refused == verb) {
                return Some(timer_response(request, refused(&code)));
            }
            let payload = &request.payload;
            let client_ref = payload["client_ref"].as_str().map(str::to_string);
            let pending = |state: &SyTimerState| {
                state.timers.iter().position(|timer| {
                    timer.status == TimerStatus::Pending && timer.client_ref == client_ref
                })
            };
            let answer = match verb.as_str() {
                "TIMER_GET" if state.clashes > 0 => {
                    state.clashes -= 1;
                    let mut other = timer(client_ref.as_deref().unwrap_or("x"), 0, "");
                    other.metadata = json!({"kind": "wf"});
                    json!({"ok": true, "verb": verb, "timer": other})
                }
                "TIMER_GET" => match pending(&state) {
                    Some(at) => json!({"ok": true, "verb": verb, "timer": state.timers[at]}),
                    None => refused("TIMER_NOT_FOUND"),
                },
                "TIMER_SCHEDULE" => match pending(&state) {
                    Some(at) => json!({"ok": true, "verb": verb,
                        "timer_uuid": state.timers[at].uuid, "already_existed": true}),
                    None => {
                        let mut new = timer(
                            client_ref.as_deref().unwrap_or_default(),
                            payload["fire_at_utc_ms"].as_i64().unwrap_or_default(),
                            "",
                        );
                        new.uuid = TimerId::new(format!("timer-{}", state.timers.len() + 1));
                        new.payload = payload["payload"].clone();
                        new.metadata = payload["metadata"].clone();
                        new.missed_policy =
                            serde_json::from_value(payload["missed_policy"].clone())
                                .unwrap_or(MissedPolicy::Drop);
                        let answer = json!({"ok": true, "verb": verb, "timer_uuid": new.uuid,
                            "fire_at_utc_ms": new.fire_at_utc_ms});
                        state.timers.push(new);
                        answer
                    }
                },
                "TIMER_LIST" => {
                    let mut listed = state
                        .timers
                        .iter()
                        .filter(|timer| timer.status == TimerStatus::Pending)
                        .filter(|timer| {
                            payload["owner_l2_name"].as_str() == Some(&timer.owner_l2_name)
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    listed.sort_by(|a, b| {
                        (a.fire_at_utc_ms, a.uuid.as_str())
                            .cmp(&(b.fire_at_utc_ms, b.uuid.as_str()))
                    });
                    let from = payload["cursor"]
                        .as_str()
                        .and_then(|cursor| cursor.parse::<usize>().ok())
                        .unwrap_or(0);
                    let limit = payload["limit"].as_u64().unwrap_or(100) as usize;
                    let page = listed
                        .iter()
                        .skip(from)
                        .take(limit.min(state.page))
                        .cloned()
                        .collect::<Vec<_>>();
                    let next = from + page.len();
                    let next_cursor = (next < listed.len()).then(|| next.to_string());
                    json!({"ok": true, "verb": verb, "count": page.len(), "timers": page,
                        "next_cursor": next_cursor})
                }
                "TIMER_CANCEL" => match pending(&state) {
                    Some(at) => {
                        state.timers[at].status = TimerStatus::Canceled;
                        json!({"ok": true, "verb": verb, "timer_uuid": state.timers[at].uuid,
                            "status": "canceled"})
                    }
                    None => json!({"ok": true, "verb": verb, "found": false}),
                },
                "TIMER_RESCHEDULE" => match pending(&state) {
                    Some(at) => {
                        let due = payload["new_fire_at_utc_ms"].as_i64().unwrap_or_default();
                        state.timers[at].fire_at_utc_ms = due;
                        json!({"ok": true, "verb": verb, "timer_uuid": state.timers[at].uuid,
                            "fire_at_utc_ms": due})
                    }
                    None => refused("TIMER_NOT_FOUND"),
                },
                _ => refused("TIMER_UNKNOWN_VERB"),
            };
            Some(timer_response(request, answer))
        }
    }

    fn timer_response(request: &Message, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-sy-timer".to_string(),
                src_l2_name: Some("SY.timer@worker1".to_string()),
                dst: Destination::Unicast(request.routing.src.clone()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some(MSG_TIMER_RESPONSE.to_string()),
                action: Some(MSG_TIMER_RESPONSE.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    /// The ED's mailbox's answer to `request`, a `CONVERSATION_OPEN`.
    fn open_response(request: &Message, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: "uuid-of-the-mailbox".to_string(),
                src_l2_name: Some(MAILBOX.to_string()),
                dst: Destination::Unicast(request.routing.src.clone()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some(MSG_CONVERSATION_OPEN_RESPONSE.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    /// A new conversation the mailbox opens with whom `request` names: the person, the holder of
    /// the address in `entries`, or the one it provisions for an address nobody registered
    /// (docs/io/io-skeleton-v1-stage-2.md §4).
    fn opened(entries: &[IdentityIchOption], request: &Value) -> Value {
        let holder = request["address"].as_str().and_then(|address| {
            entries
                .iter()
                .find(|entry| entry.address.eq_ignore_ascii_case(address))
                .and_then(|entry| entry.ilks.first())
                .map(|ilk| ilk.ilk_id.as_str())
        });
        json!({
            "ok": true,
            "thread_id": "thread:sha256:nueva",
            "person_ilk": request["person_ilk"].as_str().or(holder).unwrap_or(PROVISIONED),
            "context": {"io": {
                "channel": "email",
                "entrypoint": {"kind": "address", "id": "laura@acme.example"},
                "conversation": {"kind": "thread", "id": "thread:sha256:nueva"},
                "reply_target": {"kind": "mail_new", "params": {"thread": "thread:sha256:nueva"}}
            }}
        })
    }

    /// Identity's entries: the ED's own address, which its mailbox owns, and Ana López's, of the
    /// ED's tenant.
    fn entries() -> Vec<IdentityIchOption> {
        let holder = |ilk: &str, name: &str, is_virtual: bool| {
            json!({"ilk_id": ilk, "tenant_id": TENANT, "display_name": name,
                   "handler_node": null, "registration_status": "complete",
                   "ilk_type": "human", "virtual": is_virtual})
        };
        [
            json!({"ich_id": "ich:laura", "channel_type": "email", "address": "laura@acme.example",
                   "scope": DEFAULT_ROOT_TENANT_ID, "is_primary": true, "owner_l2_name": MAILBOX,
                   "enabled": true, "ilks": [holder(ED, "Laura Gómez", true)]}),
            json!({"ich_id": "ich:ana", "channel_type": "email", "address": "ana@papelera.example",
                   "scope": TENANT, "is_primary": true, "owner_l2_name": null,
                   "enabled": false, "ilks": [holder(ANA, "Ana López", false)]}),
        ]
        .into_iter()
        .map(|entry| serde_json::from_value(entry).expect("an ICH option"))
        .collect()
    }

    /// The router's UNREACHABLE for `request`: SY.timer is not there.
    fn unreachable(request: &Message) -> Message {
        Message {
            routing: Routing {
                src: "router".to_string(),
                src_l2_name: None,
                dst: Destination::Unicast(request.routing.src.clone()),
                ttl: 1,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: "system".to_string(),
                msg: Some("UNREACHABLE".to_string()),
                ..Meta::default()
            },
            payload: json!({"original_dst": "SY.timer@worker1", "reason": "NODE_NOT_FOUND"}),
        }
    }

    /// A pending one-shot of the conscious with `client_ref`, due at `due_utc_ms`, holding a
    /// task's payload whose `what` is `what`, marked as a task.
    fn timer(client_ref: &str, due_utc_ms: i64, what: &str) -> TimerInfo {
        TimerInfo {
            uuid: TimerId::new(format!("uuid-{client_ref}")),
            owner_l2_name: NODE.to_string(),
            target_l2_name: NODE.to_string(),
            client_ref: Some(client_ref.to_string()),
            kind: TimerKind::Oneshot,
            fire_at_utc_ms: due_utc_ms,
            missed_policy: MissedPolicy::Fire,
            status: TimerStatus::Pending,
            payload: json!({
                "what": what, "for": null, "set_at_utc_ms": 1_796_052_300_000_i64,
                "zone": BUENOS_AIRES, "conversation": null
            }),
            metadata: task_mark(),
            ..TimerInfo::default()
        }
    }

    /// `timer`, set in a conversation with `person` when there is one.
    fn person_timer(
        client_ref: &str,
        due_utc_ms: i64,
        what: &str,
        person: Option<&str>,
    ) -> TimerInfo {
        let mut timer = timer(client_ref, due_utc_ms, what);
        timer.payload["conversation"] = json!({
            "thread_id": format!("thread-of-{client_ref}"),
            "person_ilk": person,
            "io_node": "IO.imap.ed4qm7k2xa@worker1",
            "reply_target": {"kind": "mail_reply", "params": {"message_id": "<x@y>"}}
        });
        timer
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

    fn mail_origin() -> TaskOrigin {
        TaskOrigin {
            conversation: Some(conversation()),
            due: None,
            written: None,
        }
    }

    /// The ED's wall clock in `zone`, `ahead` from now, as the model writes a due time.
    fn due_ahead(zone: EdZone, ahead: chrono::Duration) -> String {
        zone.date_time(Utc::now() + ahead)
    }

    async fn call<T: AgentTool>(tool: &T, arguments: Value) -> Value {
        AgentTool::call(tool, arguments).await.expect("a result")
    }

    #[test]
    fn the_cards_are_complete_and_fit_the_model_apis() {
        for card in [
            TaskAddTool::card(),
            TaskListTool::card(),
            TaskCloseTool::card(),
            TaskMoveTool::card(),
        ] {
            assert_eq!(card.validate(), Ok(()), "{}", card.name);
            assert!(
                card.model_definition().description.chars().count() <= TOOL_DESCRIPTION_MAX_CHARS
            );
            assert_eq!(card.present_when, TASKS_PRESENT_WHEN);
            assert_eq!(card.errors[0].code, NOT_CONFIRMED);
        }
        let codes = |card: ToolCard| {
            card.errors
                .into_iter()
                .map(|error| error.code)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            codes(TaskAddTool::card()),
            [
                NOT_CONFIRMED,
                INVALID_DUE,
                TOO_SOON,
                TOO_FAR,
                TOO_LONG,
                LIMIT,
                TIMER_UNAVAILABLE,
                NO_MAILBOX,
                NOT_REGISTERED,
                SEVERAL_PEOPLE,
                NO_SUCH_PERSON,
                NOT_OPENED
            ]
        );
        assert_eq!(
            codes(TaskListTool::card()),
            [NOT_CONFIRMED, TIMER_UNAVAILABLE]
        );
        assert_eq!(
            codes(TaskCloseTool::card()),
            [NOT_CONFIRMED, NOT_FOUND, TOO_LONG, TIMER_UNAVAILABLE]
        );
        assert_eq!(
            codes(TaskMoveTool::card()),
            [
                NOT_CONFIRMED,
                NOT_FOUND,
                INVALID_DUE,
                TOO_SOON,
                TOO_FAR,
                LIMIT,
                TIMER_UNAVAILABLE
            ]
        );
    }

    /// §3.3: the cards say when to set a task, that `what` holds what the ED will need then, that
    /// a due task runs in the conversation it was set in, its bounds from the code's, and that
    /// closing a task asks to close its EVENTS.md line too.
    #[test]
    fn the_cards_say_when_to_set_a_task_and_where_it_runs() {
        let add = TaskAddTool::card().model_definition().description;
        for said in [
            "When you promise something or wait for something by a date",
            "Write in `what` all you will need then",
            "it runs as a turn in the conversation it was set in",
            "`YYYY-MM-DD HH:MM` on your clock",
            "from 1 minute to 366 days ahead",
            "`what` up to 1000 characters, `for` and `to` up to 200",
        ] {
            assert!(add.contains(said), "{said}: {add}");
        }
        let close = TaskCloseTool::card().model_definition().description;
        assert!(close.contains("Close its line in EVENTS.md too"), "{close}");
        assert!(close.contains("`outcome` up to 200 characters"), "{close}");
        let list = TaskListTool::card().model_definition().description;
        assert!(list.contains("The 50 soonest"), "{list}");
    }

    /// §3.3: until identity confirms the ED, nothing reaches SY.timer.
    #[tokio::test]
    async fn the_tools_answer_not_confirmed_until_identity_confirms_the_ed() {
        let sy_timer = SyTimer::new();
        let access = sy_timer.tools(Some("  "), zone(), mail_origin());
        let due = due_ahead(zone(), chrono::Duration::days(2));
        for answer in [
            call(
                &TaskAddTool {
                    access: access.clone(),
                },
                json!({"due": due, "what": "send the quote"}),
            )
            .await,
            call(
                &TaskListTool {
                    access: access.clone(),
                },
                json!({}),
            )
            .await,
            call(
                &TaskCloseTool {
                    access: access.clone(),
                },
                json!({"task": "t7k2qm", "outcome": "done"}),
            )
            .await,
            call(
                &TaskMoveTool { access },
                json!({"task": "t7k2qm", "due": due}),
            )
            .await,
        ] {
            assert_eq!(answer["status"], json!("error"));
            assert_eq!(answer["error_code"], json!(NOT_CONFIRMED));
            assert_eq!(answer["retryable"], json!(false));
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(sy_timer.state().requests.is_empty());
    }

    /// §3.1: a task is a one-shot of the conscious, its `client_ref` `task:t<5>`, the mark as its
    /// metadata, missed policy `fire`, due at `due` on the ED's clock, holding what the ED wrote and
    /// the turn's conversation; the answer is the task in its template.
    #[tokio::test]
    async fn a_task_is_a_marked_one_shot_of_the_conscious_with_the_turns_conversation() {
        let sy_timer = SyTimer::new();
        let access = sy_timer.tools(Some(ED), zone(), mail_origin());
        let due = due_ahead(zone(), chrono::Duration::days(4));
        let before = Utc::now().timestamp_millis();
        let answer = call(
            &TaskAddTool { access },
            json!({
                "due": due,
                "what": "send Pedro the updated quote\nfor 40 licenses, after Juan's OK",
                "for": " Pedro (pedro@client.example) "
            }),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let id = answer["id"].as_str().expect("an id").to_string();
        assert!(
            TaskId::parse(&id).is_some_and(|parsed| parsed.as_str() == id),
            "{id}"
        );

        let scheduled = sy_timer.requests("TIMER_SCHEDULE");
        assert_eq!(scheduled.len(), 1);
        let request = &scheduled[0].payload;
        assert!(matches!(
            &scheduled[0].routing.dst,
            Destination::Unicast(dst) if dst == "SY.timer@worker1"
        ));
        assert_eq!(request["client_ref"], json!(format!("task:{id}")));
        assert_eq!(request["metadata"], json!({"kind": "task", "schema": 1}));
        assert_eq!(request["missed_policy"], json!("fire"));
        assert_eq!(
            request.get("target_l2_name"),
            None,
            "a node schedules for itself"
        );
        let due_ms = zone().instant_of(&due).unwrap().timestamp_millis();
        assert_eq!(request["fire_at_utc_ms"], json!(due_ms));
        let payload = &request["payload"];
        assert_eq!(
            payload["what"],
            json!("send Pedro the updated quote for 40 licenses, after Juan's OK")
        );
        assert_eq!(payload["for"], json!("Pedro (pedro@client.example)"));
        assert_eq!(payload["zone"], json!(BUENOS_AIRES));
        assert_eq!(payload.get("from"), None, "a subject links nothing");
        // The turn's conversation, with the three its IO takes the answer by (FINDINGS A-422).
        assert_eq!(
            payload["conversation"],
            serde_json::to_value(conversation()).unwrap()
        );
        assert_eq!(payload["conversation"]["channel"], json!("email"));
        assert_eq!(
            payload["conversation"]["entrypoint"],
            json!({"kind": "address", "id": "laura@acme.example"})
        );
        let set_at = payload["set_at_utc_ms"].as_i64().expect("set_at");
        assert!(set_at >= before && set_at <= Utc::now().timestamp_millis());

        let task = Task::of_timer(&sy_timer.state().timers[0]).expect("a task");
        assert_eq!(answer["task"], json!(task.render(zone())));
        let template = answer["task"].as_str().unwrap();
        assert!(
            template.starts_with(&format!("Task {id} · due ")),
            "{template}"
        );
        assert!(
            template.contains(&format!("{due} (America/Argentina/Buenos_Aires) · set ")),
            "{template}"
        );
        assert!(template.ends_with(
            "\nWhat: send Pedro the updated quote for 40 licenses, after Juan's OK\n\
             For: Pedro (pedro@client.example)"
        ));
    }

    /// A task of the ED's own: set where there is no conversation, `for` left out.
    #[tokio::test]
    async fn a_task_of_the_eds_own_has_no_conversation() {
        let sy_timer = SyTimer::new();
        let access = sy_timer.tools(
            Some(ED),
            EdZone::UTC,
            TaskOrigin {
                conversation: None,
                due: None,
                written: None,
            },
        );
        let answer = call(
            &TaskAddTool { access },
            json!({"due": due_ahead(EdZone::UTC, chrono::Duration::hours(3)), "what": "check the stock"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let payload = &sy_timer.requests("TIMER_SCHEDULE")[0].payload["payload"];
        assert_eq!(payload["for"], Value::Null);
        assert_eq!(payload["conversation"], Value::Null);
        assert_eq!(payload["zone"], json!("UTC"));
        assert_eq!(answer.get("same_person"), None, "it names no person");
        assert!(answer["task"]
            .as_str()
            .unwrap()
            .ends_with("\nWhat: check the stock\nFor: none"));
    }

    /// §3.3, §4: a due time that is no date and time on the ED's clock, one the clock skips, one
    /// less than a minute ahead or more than 366 days, none with no `to`, and a `what`, a `for` or
    /// a `to` past its bound are refused before SY.timer is asked; an empty `what` is an argument
    /// error.
    #[tokio::test]
    async fn task_add_refuses_a_due_out_of_bounds_and_a_text_too_long() {
        let sy_timer = SyTimer::new();
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let good_due = due_ahead(zone(), chrono::Duration::days(2));
        for (arguments, code) in [
            (json!({"due": "tomorrow at 9", "what": "x"}), INVALID_DUE),
            (json!({"due": "2026-02-30 09:00", "what": "x"}), INVALID_DUE),
            (json!({"due": "2026-12-04T09:00", "what": "x"}), INVALID_DUE),
            (
                json!({"due": due_ahead(zone(), chrono::Duration::seconds(20)), "what": "x"}),
                TOO_SOON,
            ),
            (
                json!({"due": due_ahead(zone(), -chrono::Duration::days(1)), "what": "x"}),
                TOO_SOON,
            ),
            (
                json!({"due": due_ahead(zone(), chrono::Duration::days(367)), "what": "x"}),
                TOO_FAR,
            ),
            (
                json!({"due": good_due, "what": "x".repeat(TASK_WHAT_MAX_CHARS + 1)}),
                TOO_LONG,
            ),
            (
                json!({"due": good_due, "what": "x", "for": "y".repeat(TASK_FOR_MAX_CHARS + 1)}),
                TOO_LONG,
            ),
            (json!({"what": "x"}), INVALID_DUE),
            (json!({"due": " ", "what": "x"}), INVALID_DUE),
            (
                json!({"what": "x", "to": "y".repeat(TASK_TO_MAX_CHARS + 1)}),
                TOO_LONG,
            ),
        ] {
            let answer = call(&add, arguments.clone()).await;
            assert_eq!(answer["error_code"], json!(code), "{arguments}: {answer}");
            assert_eq!(answer["retryable"], json!(false));
        }
        let answer = call(
            &add,
            json!({"due": good_due, "what": "é".repeat(TASK_WHAT_MAX_CHARS)}),
        )
        .await;
        assert_eq!(
            answer["status"],
            json!("ok"),
            "characters, not bytes: {answer}"
        );

        // A time New York's clock skips when it moves forward (2027-03-14, 02:00 to 03:00).
        let new_york = TaskAddTool {
            access: sy_timer.tools(
                Some(ED),
                EdZone::named(Some("America/New_York")).unwrap(),
                mail_origin(),
            ),
        };
        let answer = call(&new_york, json!({"due": "2027-03-14 02:30", "what": "x"})).await;
        assert_eq!(answer["error_code"], json!(INVALID_DUE), "{answer}");
        assert!(
            answer["message"]
                .as_str()
                .unwrap()
                .contains("the zone's clock skips that time"),
            "{answer}"
        );
        let too_long = call(
            &add,
            json!({"due": good_due, "what": "x".repeat(TASK_WHAT_MAX_CHARS + 1)}),
        )
        .await;
        assert_eq!(too_long["field"], json!("what"));
        assert_eq!(too_long["chars"], json!(TASK_WHAT_MAX_CHARS + 1));
        assert_eq!(too_long["bound"], json!(TASK_WHAT_MAX_CHARS));
        assert_eq!(
            sy_timer.requests("TIMER_SCHEDULE").len(),
            1,
            "only the valid one"
        );

        for wrong in [
            json!({"due": good_due, "what": " \n "}),
            json!({"due": good_due}),
            json!({"due": good_due, "what": "x", "when": "now"}),
        ] {
            assert!(
                AgentTool::call(&add, wrong.clone()).await.is_err(),
                "{wrong}"
            );
        }
    }

    /// §3.1: an id a pending timer of the conscious holds is drawn again.
    #[tokio::test]
    async fn task_add_draws_again_an_id_a_pending_timer_holds() {
        let sy_timer = SyTimer::new();
        sy_timer.state().clashes = 2;
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let answer = call(
            &add,
            json!({"due": due_ahead(zone(), chrono::Duration::days(1)), "what": "x"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let gets = sy_timer
            .requests("TIMER_GET")
            .iter()
            .map(|get| get.payload["client_ref"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(gets.len(), 3);
        let scheduled = sy_timer.requests("TIMER_SCHEDULE");
        assert_eq!(scheduled.len(), 1);
        assert_eq!(scheduled[0].payload["client_ref"], json!(gets[2]));
        assert_eq!(answer["id"], json!(gets[2].trim_start_matches("task:")));
    }

    /// §3.3: SY.timer's limit is `limit`; a SY.timer that does not answer is `timer_unavailable`,
    /// retryable, and one that fails for another reason too, not retryable.
    #[tokio::test]
    async fn task_add_says_the_limit_and_a_sy_timer_that_does_not_answer() {
        let arguments = json!({"due": due_ahead(zone(), chrono::Duration::days(1)), "what": "x"});
        for (refuse, unreachable, code, retryable) in [
            (Some("TIMER_LIMIT_EXCEEDED"), false, LIMIT, false),
            (Some("TIMER_BELOW_MINIMUM"), false, TOO_SOON, false),
            (Some("TIMER_ABOVE_MAXIMUM"), false, TOO_FAR, false),
            (Some("TIMER_STORAGE_ERROR"), false, TIMER_UNAVAILABLE, true),
            (
                Some("TIMER_INVALID_PAYLOAD"),
                false,
                TIMER_UNAVAILABLE,
                false,
            ),
            (None, true, TIMER_UNAVAILABLE, true),
        ] {
            let sy_timer = SyTimer::new();
            {
                let mut state = sy_timer.state();
                state.refuse = refuse.map(|code| ("TIMER_SCHEDULE".to_string(), code.to_string()));
                state.unreachable = unreachable;
            }
            let add = TaskAddTool {
                access: sy_timer.tools(Some(ED), zone(), mail_origin()),
            };
            let answer = call(&add, arguments.clone()).await;
            assert_eq!(answer["error_code"], json!(code), "{refuse:?}: {answer}");
            assert_eq!(
                answer["retryable"],
                json!(retryable),
                "{refuse:?}: {answer}"
            );
            assert!(sy_timer.state().timers.is_empty());
        }
    }

    /// §3.3, §4: the pending tasks, the soonest first, at most 50 and a line that counts the rest;
    /// a timer that is no task is neither shown nor counted, nor is a task no longer pending.
    #[tokio::test]
    async fn task_list_shows_the_50_soonest_and_counts_the_rest() {
        let sy_timer = SyTimer::new();
        let empty = call(
            &TaskListTool {
                access: sy_timer.tools(Some(ED), zone(), mail_origin()),
            },
            json!({}),
        )
        .await;
        assert_eq!(
            empty,
            json!({"status": "ok", "count": 0, "tasks": "You have no pending tasks."})
        );

        let base = Utc::now().timestamp_millis() + 86_400_000;
        {
            let mut state = sy_timer.state();
            state.page = 7;
            // Set in reverse: SY.timer lists them by fire time.
            for index in (0..53_usize).rev() {
                // `task:t` and the index in base 26, in a-z.
                let id = (0..5)
                    .map(|place| char::from(b'a' + (index / 26_usize.pow(place) % 26) as u8))
                    .collect::<String>();
                state.timers.push(timer(
                    &format!("task:t{id}"),
                    base + index as i64 * 60_000,
                    &format!("task number {index}"),
                ));
            }
            let mut wf = timer("wf:instance::idle", base - 1, "");
            wf.metadata = json!({"kind": "wf"});
            state.timers.push(wf);
            let mut closed = timer("task:tzzzzz", base - 2, "closed");
            closed.status = TimerStatus::Canceled;
            state.timers.push(closed);
        }
        let listed = call(
            &TaskListTool {
                access: sy_timer.tools(Some(ED), zone(), mail_origin()),
            },
            json!(null),
        )
        .await;
        assert_eq!(listed["status"], json!("ok"), "{listed}");
        assert_eq!(listed["count"], json!(53));
        let text = listed["tasks"].as_str().unwrap();
        let shown = text.matches("\nWhat: task number ").count();
        assert_eq!(shown, TASK_LIST_SHOWN);
        assert!(
            text.contains("\nWhat: task number 0\n"),
            "the soonest first"
        );
        assert!(text.contains("\nWhat: task number 49\n"));
        assert!(!text.contains("task number 50"));
        assert!(text.ends_with("\n\n3 more pending tasks, due later, are not shown."));
        assert!(!text.contains("closed") && !text.contains("wf:"));
        let first = text.find("task number 0\n").unwrap();
        let second = text.find("task number 1\n").unwrap();
        assert!(first < second);
    }

    /// §3.3: `task_close` cancels a pending task's timer and answers the task with its outcome;
    /// any other id, a timer of the conscious that is no task among them, is `not_found`.
    #[tokio::test]
    async fn task_close_cancels_a_pending_task_and_says_its_outcome() {
        let sy_timer = SyTimer::new();
        let due = Utc::now().timestamp_millis() + 86_400_000;
        {
            let mut state = sy_timer.state();
            state
                .timers
                .push(timer("task:t7k2qm", due, "send Pedro the quote"));
            let mut unmarked = timer("task:tqqqqq", due, "a timer with no mark");
            unmarked.metadata = json!({"kind": "wf"});
            state.timers.push(unmarked);
        }
        let close = TaskCloseTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let answer = call(
            &close,
            json!({"task": " T7K2QM ", "outcome": "done:\nsent"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["id"], json!("t7k2qm"));
        assert_eq!(answer["outcome"], json!("done: sent"));
        assert!(answer["task"]
            .as_str()
            .unwrap()
            .contains("\nWhat: send Pedro the quote\n"));
        assert_eq!(sy_timer.state().timers[0].status, TimerStatus::Canceled);
        assert_eq!(sy_timer.requests("TIMER_CANCEL").len(), 1);

        for task in ["t7k2qm", "tqqqqq", "t2222", "not an id", ""] {
            let answer = call(&close, json!({"task": task, "outcome": "done"})).await;
            assert_eq!(answer["error_code"], json!(NOT_FOUND), "{task}: {answer}");
            assert_eq!(answer["task"], json!(task));
        }
        assert_eq!(sy_timer.state().timers[1].status, TimerStatus::Pending);
        let answer = call(
            &close,
            json!({"task": "tqqqqq", "outcome": "x".repeat(TASK_OUTCOME_MAX_CHARS + 1)}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(TOO_LONG));
        assert_eq!(answer["field"], json!("outcome"));
        assert!(
            AgentTool::call(&close, json!({"task": "t7k2qm", "outcome": " "}))
                .await
                .is_err()
        );
        assert_eq!(sy_timer.requests("TIMER_CANCEL").len(), 1);
    }

    /// §3.3: `task_move` moves the timer alone, on the same checks as `task_add`; a task no longer
    /// pending is `not_found`.
    #[tokio::test]
    async fn task_move_moves_only_the_timer() {
        let sy_timer = SyTimer::new();
        sy_timer.state().timers.push(timer(
            "task:t7k2qm",
            Utc::now().timestamp_millis() + 86_400_000,
            "send Pedro the quote",
        ));
        let payload_before = sy_timer.state().timers[0].payload.clone();
        let move_tool = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let due = due_ahead(zone(), chrono::Duration::days(6));
        let answer = call(&move_tool, json!({"task": "t7k2qm", "due": due})).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let due_ms = zone().instant_of(&due).unwrap().timestamp_millis();
        assert_eq!(sy_timer.state().timers[0].fire_at_utc_ms, due_ms);
        assert_eq!(sy_timer.state().timers[0].payload, payload_before);
        assert_eq!(
            sy_timer.requests("TIMER_RESCHEDULE")[0].payload["new_fire_at_utc_ms"],
            json!(due_ms)
        );
        assert!(answer["task"]
            .as_str()
            .unwrap()
            .contains(&format!("{due} (America/Argentina/Buenos_Aires)")));

        for (arguments, code) in [
            (json!({"task": "t2222", "due": due}), NOT_FOUND),
            (
                json!({"task": "t7k2qm", "due": due_ahead(zone(), chrono::Duration::seconds(10))}),
                TOO_SOON,
            ),
            (json!({"task": "t7k2qm", "due": "Friday"}), INVALID_DUE),
        ] {
            let answer = call(&move_tool, arguments.clone()).await;
            assert_eq!(answer["error_code"], json!(code), "{arguments}: {answer}");
        }
        assert_eq!(sy_timer.requests("TIMER_RESCHEDULE").len(), 1);
    }

    /// The coordinator's call (b), §3.3: in the turn a task is due in, its timer fired, `task_move`
    /// sets that task again under its id, as it was (its payload, when it was set included, with
    /// the mark), at the new time, on `task_add`'s checks; a second move in the same turn moves the
    /// new timer. A task that fired, outside its own turn, is `not_found`.
    #[tokio::test]
    async fn task_move_sets_again_the_task_its_turn_is_due_for() {
        let sy_timer = SyTimer::new();
        let mut fired = timer(
            "task:t7k2qm",
            Utc::now().timestamp_millis() - 60_000,
            "send Pedro the quote",
        );
        fired.status = TimerStatus::Fired;
        sy_timer.state().timers.push(fired.clone());
        let due_task = Task::of_timer(&fired).expect("a task");
        let due = due_ahead(zone(), chrono::Duration::days(1));
        let due_ms = zone().instant_of(&due).unwrap().timestamp_millis();

        let elsewhere = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let answer = call(&elsewhere, json!({"task": "t7k2qm", "due": due})).await;
        assert_eq!(answer["error_code"], json!(NOT_FOUND), "{answer}");
        assert!(sy_timer.requests("TIMER_SCHEDULE").is_empty());

        let own_turn = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), TaskOrigin::of_task(&due_task)),
        };
        let answer = call(
            &own_turn,
            json!({"task": "t7k2qm", "due": due_ahead(zone(), chrono::Duration::seconds(10))}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(TOO_SOON), "{answer}");
        assert!(sy_timer.requests("TIMER_SCHEDULE").is_empty());

        let answer = call(&own_turn, json!({"task": "T7K2QM", "due": due})).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["id"], json!("t7k2qm"));
        assert!(answer["task"]
            .as_str()
            .unwrap()
            .contains(&format!("{due} (America/Argentina/Buenos_Aires)")));
        let scheduled = sy_timer.requests("TIMER_SCHEDULE");
        assert_eq!(scheduled.len(), 1);
        let request = &scheduled[0].payload;
        assert_eq!(request["client_ref"], json!("task:t7k2qm"));
        assert_eq!(request["metadata"], json!({"kind": "task", "schema": 1}));
        assert_eq!(request["missed_policy"], json!("fire"));
        assert_eq!(request["fire_at_utc_ms"], json!(due_ms));
        assert_eq!(
            request["payload"], fired.payload,
            "as it was, when it was set included"
        );

        let later = due_ahead(zone(), chrono::Duration::days(2));
        let answer = call(&own_turn, json!({"task": "t7k2qm", "due": later})).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(sy_timer.requests("TIMER_SCHEDULE").len(), 1);
        assert_eq!(sy_timer.requests("TIMER_RESCHEDULE").len(), 1);
        let pending = sy_timer
            .state()
            .timers
            .iter()
            .filter(|timer| timer.status == TimerStatus::Pending)
            .map(|timer| timer.fire_at_utc_ms)
            .collect::<Vec<_>>();
        assert_eq!(
            pending,
            [zone().instant_of(&later).unwrap().timestamp_millis()]
        );

        // SY.timer's limit is `limit`, as for task_add.
        let full = SyTimer::new();
        full.state().timers.push(fired);
        full.state().refuse = Some((
            "TIMER_SCHEDULE".to_string(),
            "TIMER_LIMIT_EXCEEDED".to_string(),
        ));
        let own_turn = TaskMoveTool {
            access: full.tools(Some(ED), zone(), TaskOrigin::of_task(&due_task)),
        };
        let answer = call(&own_turn, json!({"task": "t7k2qm", "due": due})).await;
        assert_eq!(answer["error_code"], json!(LIMIT), "{answer}");
    }

    /// §3.7 (FINDINGS A-408): a turn reads its pending tasks as `task_list` reads them: the five
    /// soonest of those marked as tasks, and how many there are in all; none when there are none.
    /// When SY.timer does not answer within the bound, or cannot be reached, there is nothing, and
    /// the turn goes on.
    #[tokio::test]
    async fn a_turns_pending_tasks_are_read_as_task_list_reads_them() {
        let sy_timer = SyTimer::new();
        assert_eq!(
            sy_timer.timers(TASK_READ_WITHIN).pending_for_turn().await,
            Some(PendingTasks::default())
        );

        let base = Utc::now().timestamp_millis() + 86_400_000;
        {
            let mut state = sy_timer.state();
            state.page = 3;
            // Set in reverse: SY.timer lists them by fire time.
            for index in (0..7_u8).rev() {
                state.timers.push(timer(
                    &format!("task:t{}aaaa", char::from(b'a' + index)),
                    base + i64::from(index) * 3_600_000,
                    &format!("task number {index}"),
                ));
            }
            let mut wf = timer("wf:instance::idle", base - 1, "");
            wf.metadata = json!({"kind": "wf"});
            state.timers.push(wf);
            let mut closed = timer("task:tzzzzz", base - 2, "closed");
            closed.status = TimerStatus::Canceled;
            state.timers.push(closed);
        }
        let pending = sy_timer
            .timers(TASK_READ_WITHIN)
            .pending_for_turn()
            .await
            .expect("read");
        assert_eq!(pending.count, 7);
        assert_eq!(
            pending
                .soonest
                .iter()
                .map(|task| task.id.as_str())
                .collect::<Vec<_>>(),
            ["taaaaa", "tbaaaa", "tcaaaa", "tdaaaa", "teaaaa"]
        );

        let silent = SyTimer::new();
        silent.state().silent = true;
        let started = std::time::Instant::now();
        assert_eq!(
            silent
                .timers(Duration::from_millis(200))
                .pending_for_turn()
                .await,
            None
        );
        assert!(
            started.elapsed() < TASK_READ_WITHIN,
            "it waits its bound only"
        );
        assert_eq!(silent.requests("TIMER_LIST").len(), 1);

        let unreachable = SyTimer::new();
        unreachable.state().unreachable = true;
        assert_eq!(
            unreachable
                .timers(TASK_READ_WITHIN)
                .pending_for_turn()
                .await,
            None
        );
    }

    /// §3.7 (FINDINGS A-408): `task_add` answers the other pending tasks of the person its task
    /// concerns, `same_person`, in their template, the soonest first, at most 5: never the new task
    /// itself, nor another person's, nor a task of no one's. Nothing is closed.
    #[tokio::test]
    async fn task_add_answers_the_same_persons_other_pending_tasks() {
        let sy_timer = SyTimer::new();
        let pedro = conversation().person_ilk.expect("a person");
        let base = Utc::now().timestamp_millis() + 86_400_000;
        {
            let mut state = sy_timer.state();
            state.page = 3;
            for index in 0..6_u8 {
                state.timers.push(person_timer(
                    &format!("task:tp{}aaa", char::from(b'a' + index)),
                    base + i64::from(index) * 3_600_000,
                    &format!("for Pedro, number {index}"),
                    Some(&pedro.to_ascii_uppercase()),
                ));
            }
            state.timers.push(person_timer(
                "task:tqaaaa",
                base,
                "for Ana",
                Some("ilk:7a1f0c3e-5555-4c2b-9d3e-0123456789ab"),
            ));
            state
                .timers
                .push(person_timer("task:traaaa", base, "for no one", None));
        }
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        // Due between Pedro's first two, so it would be among them were it not left out.
        let due = due_ahead(zone(), chrono::Duration::minutes(24 * 60 + 30));
        let answer = call(&add, json!({"due": due, "what": "the new one"})).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let same = answer["same_person"]
            .as_array()
            .expect("same_person")
            .iter()
            .map(|task| task.as_str().expect("a template").to_string())
            .collect::<Vec<_>>();
        assert_eq!(same.len(), TASK_SAME_PERSON_SHOWN, "{same:?}");
        for (index, template) in same.iter().enumerate() {
            assert!(
                template.starts_with(&format!(
                    "Task tp{}aaa · due ",
                    char::from(b'a' + index as u8)
                )),
                "{template}"
            );
            assert!(template.contains(&format!("\nWhat: for Pedro, number {index}\n")));
        }
        let all = same.join("\n");
        for never in [
            "for Pedro, number 5",
            "for Ana",
            "for no one",
            "the new one",
        ] {
            assert!(!all.contains(never), "{never}: {all}");
        }
        assert!(sy_timer
            .state()
            .timers
            .iter()
            .all(|timer| timer.status == TimerStatus::Pending));
        assert!(sy_timer.requests("TIMER_CANCEL").is_empty());

        // A person with no other pending task: an empty list.
        let alone = SyTimer::new();
        let answer = call(
            &TaskAddTool {
                access: alone.tools(Some(ED), zone(), mail_origin()),
            },
            json!({"due": due, "what": "the only one"}),
        )
        .await;
        assert_eq!(answer["same_person"], json!([]), "{answer}");

        // A task that names no person: no same_person at all.
        let mut nameless = mail_origin();
        if let Some(conversation) = nameless.conversation.as_mut() {
            conversation.person_ilk = None;
        }
        let answer = call(
            &TaskAddTool {
                access: sy_timer.tools(Some(ED), zone(), nameless),
            },
            json!({"due": due, "what": "for someone unnamed"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer.get("same_person"), None, "{answer}");
    }

    /// docs/digital-executive-v1-writes-first.md §2: a task with `to` is set in a new conversation,
    /// opened through the ED's mailbox with the person its name finds; with no `due` it is due
    /// SY.timer's minute from now, its `for` is whom it writes to, and its template says it writes a
    /// new mail. A due written with it is kept.
    #[tokio::test]
    async fn a_task_with_to_writes_first_through_the_eds_mailbox() {
        let sy_timer = SyTimer::new();
        sy_timer.state().entries = entries();
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let before = Utc::now().timestamp_millis();
        let answer = call(
            &add,
            json!({"what": "ask for the signed quote, as Pedro asked", "to": " ana lopez "}),
        )
        .await;
        let after = Utc::now().timestamp_millis();
        assert_eq!(answer["status"], json!("ok"), "{answer}");

        let opened = sy_timer.requests(MSG_CONVERSATION_OPEN);
        assert_eq!(opened.len(), 1);
        assert!(matches!(
            &opened[0].routing.dst,
            Destination::Unicast(dst) if dst == MAILBOX
        ));
        assert_eq!(opened[0].payload, json!({"person_ilk": ANA}));

        let scheduled = sy_timer.requests("TIMER_SCHEDULE");
        assert_eq!(scheduled.len(), 1);
        let soonest = (TASK_DUE_MIN + WRITE_NOW_MARGIN).as_millis() as i64;
        let due = scheduled[0].payload["fire_at_utc_ms"]
            .as_i64()
            .expect("a due");
        assert!(due >= before + soonest && due <= after + soonest, "{due}");
        let payload = &scheduled[0].payload["payload"];
        assert_eq!(payload["to"], json!("Ana López (ana@papelera.example)"));
        assert_eq!(payload["for"], payload["to"], "whom it writes to");
        let conversation = &payload["conversation"];
        assert_eq!(conversation["thread_id"], json!("thread:sha256:nueva"));
        assert_eq!(conversation["person_ilk"], json!(ANA));
        assert_eq!(conversation["io_node"], json!(MAILBOX));
        assert_eq!(conversation["channel"], json!("email"));
        assert_eq!(
            conversation["reply_target"],
            json!({"kind": "mail_new", "params": {"thread": "thread:sha256:nueva"}})
        );
        let template = answer["task"].as_str().unwrap();
        assert!(
            template.ends_with(
                "\nFor: Ana López (ana@papelera.example)\n\
                 To: Ana López (ana@papelera.example), a new mail"
            ),
            "{template}"
        );

        let later = due_ahead(zone(), chrono::Duration::days(2));
        let answer = call(
            &add,
            json!({"due": later, "what": "ask again if she did not answer", "to": "Ana"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            sy_timer.requests("TIMER_SCHEDULE")[1].payload["fire_at_utc_ms"],
            json!(zone().instant_of(&later).unwrap().timestamp_millis())
        );
        assert_eq!(
            answer["same_person"].as_array().map(Vec::len),
            Some(1),
            "the first one, to the same person: {answer}"
        );
    }

    /// §2.2: an address someone holds is theirs, and goes as it is written; one nobody registered
    /// goes only when it is written in the message the ED answers. Otherwise nothing is opened or
    /// set.
    #[tokio::test]
    async fn an_address_in_to_is_its_holders_or_written_in_the_message() {
        let sy_timer = SyTimer::new();
        sy_timer.state().entries = entries();
        let mut asked = mail_origin();
        asked.written = Some(
            "Subject: the quote Please write to Ventas@Papelera.example for the signed copy."
                .to_string(),
        );
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), asked),
        };
        let answer = call(
            &add,
            json!({"what": "ask for the signed copy", "to": "ventas@papelera.example"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            sy_timer.requests(MSG_CONVERSATION_OPEN)[0].payload,
            json!({"address": "ventas@papelera.example"})
        );
        let payload = &sy_timer.requests("TIMER_SCHEDULE")[0].payload["payload"];
        assert_eq!(payload["to"], json!("ventas@papelera.example"));
        assert_eq!(payload["conversation"]["person_ilk"], json!(PROVISIONED));

        let answer = call(
            &add,
            json!({"what": "send her the copy", "to": "<Ana@Papelera.example>"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            sy_timer.requests(MSG_CONVERSATION_OPEN)[1].payload,
            json!({"address": "Ana@Papelera.example"})
        );
        let payload = &sy_timer.requests("TIMER_SCHEDULE")[1].payload["payload"];
        assert_eq!(payload["to"], json!("Ana López (Ana@Papelera.example)"));
        assert_eq!(payload["conversation"]["person_ilk"], json!(ANA));

        let unasked = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        for (add, to) in [
            (&add, "compras@papelera.example"),
            (&unasked, "ventas@papelera.example"),
        ] {
            let answer = call(add, json!({"what": "x", "to": to})).await;
            assert_eq!(
                answer["error_code"],
                json!(NOT_REGISTERED),
                "{to}: {answer}"
            );
            assert_eq!(answer["retryable"], json!(false));
        }
        assert_eq!(sy_timer.requests(MSG_CONVERSATION_OPEN).len(), 2);
        assert_eq!(sy_timer.requests("TIMER_SCHEDULE").len(), 2);
    }

    /// §2.4: with no mailbox of the ED's, a name nobody has, the ED's own address, and a mailbox
    /// that refuses, answers no conversation or is not there, nothing is set: the refusal says why,
    /// and whether trying again may help.
    #[tokio::test]
    async fn task_add_with_to_says_why_it_did_not_write() {
        let no_mailbox = entries()
            .into_iter()
            .filter(|entry| entry.owner_l2_name.is_none())
            .collect::<Vec<_>>();
        let refusal =
            |code: &str| Some(json!({"ok": false, "error": {"code": code, "message": "scripted"}}));
        for (entries, open, unreachable, to, code, retryable) in [
            (no_mailbox, None, false, "Ana López", NO_MAILBOX, false),
            (entries(), None, false, "Mariana", NO_SUCH_PERSON, false),
            (
                entries(),
                None,
                false,
                "laura@acme.example",
                NO_SUCH_PERSON,
                false,
            ),
            (
                entries(),
                refusal("no_address"),
                false,
                "Ana",
                NOT_REGISTERED,
                false,
            ),
            (
                entries(),
                refusal("not_allowed"),
                false,
                "Ana",
                NOT_OPENED,
                false,
            ),
            (
                entries(),
                refusal("node_busy"),
                false,
                "Ana",
                NOT_OPENED,
                true,
            ),
            (
                entries(),
                Some(json!({"ok": true})),
                false,
                "Ana",
                NOT_OPENED,
                true,
            ),
            (entries(), None, true, "Ana", NOT_OPENED, true),
        ] {
            let sy_timer = SyTimer::new();
            {
                let mut state = sy_timer.state();
                state.entries = entries;
                state.open = open;
                state.unreachable = unreachable;
            }
            let add = TaskAddTool {
                access: sy_timer.tools(Some(ED), zone(), mail_origin()),
            };
            let answer = call(&add, json!({"what": "ask for the signed quote", "to": to})).await;
            assert_eq!(answer["status"], json!("error"), "{to}: {answer}");
            assert_eq!(answer["error_code"], json!(code), "{to}: {answer}");
            assert_eq!(answer["retryable"], json!(retryable), "{to}: {answer}");
            assert!(
                sy_timer
                    .state()
                    .requests
                    .iter()
                    .all(|request| request.meta.msg.as_deref() == Some(MSG_CONVERSATION_OPEN)),
                "nothing reaches SY.timer: {to}"
            );
        }
    }
}
