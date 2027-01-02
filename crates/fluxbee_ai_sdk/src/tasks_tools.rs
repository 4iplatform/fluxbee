//! The ED's four functions over its tasks (docs/digital-executive-v1-tasks.md §3.3): `task_add`,
//! `task_list`, `task_close` and `task_move`, over the conscious's own timers on its hive's
//! SY.timer (`TaskTimers`). Each task is an alarm of one of the ED's cases
//! (docs/digital-executive-v1-cases.md §3.4), and its case keeps it (`crate::cases`).
//!
//! - **Offered like the own-file tools:** to a node whose config names the person it speaks as
//!   (`speaks_as`), a Digital Executive's conscious; the node makes them per turn with the ED its
//!   runtime confirms then, the ED's zone and the turn's origin (`TurnOrigin`, never the model's).
//!   While identity does not confirm the ED they answer `not_confirmed`.
//! - **They reach only the timers marked as tasks** (`crate::tasks::is_task_mark`), by their
//!   `task:` `client_ref`, through the SDK's `TimerClient` over the node's dispatcher.
//! - **The bounds** (§4): `due` from a minute to 366 days ahead, `what` 1,000 characters,
//!   `outcome` 200, 10,000 pending tasks (SY.timer's), `task_list` the 50 soonest.
//! - **A refusal names what to do;** `timer_unavailable`, SY.timer not answering, says whether to
//!   try again (`retryable`).
//! - **Their cards** say when to set a task, that `what` holds what the ED will need then, and that
//!   a due task runs as a turn in the conversation it was set in.
//! - **A task's case** (cases §3.4, §9.1): `task_add` names it, or opens one in this conversation
//!   for its person and says so. The task is set first, then its case keeps it in one write; one
//!   its case did not keep is canceled. `task_move` and `task_close` keep the case's alarm as
//!   SY.timer has it, with a line in its log. SY.timer changes in nothing.
//! - **An alarm keeps files and a message** (docs/digital-executive-v1-files.md §3): `task_add`'s
//!   `files`, files of the turn written to the blob then, and `forward`, the turn's message, are
//!   kept beside the alarm in the ED's cases, never in SY.timer's payload; its due turn holds them.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fluxbee_sdk::identity::IdentityDirectory;
use fluxbee_sdk::{
    read_identity_directory_from_hive_id, timer_node_name, MissedPolicy, RouterDispatcher,
    TimerClient, TimerClientConfig, TimerClientError, TimerListFilter, TimerSchedulePayload,
    TimerStatus, TimerStatusFilter, TIMER_LIST_MAX_LIMIT,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::cases::{AlarmKept, CaseAlarm, CaseId, Cases};
use crate::cases_tools::{
    case_named, cases_unavailable_error, no_such_case_error, not_forwardable,
    not_forwardable_error, opened_sentence, read_directory, refusal_error, reopened_sentence,
    room_for_a_case, store_error, too_many_cases_error, turn_case, CASE_INPUT,
};
use crate::ed_time::EdZone;
use crate::function_calling::{
    AgentTool, FunctionToolProvider, FunctionToolRegistry, ToolCard, ToolErrorCode,
};
use crate::tasks::{
    one_line, task_mark, PendingTasks, Task, TaskId, TaskPayload, TASK_DUE_MAX, TASK_DUE_MIN,
    TASK_LIST_SHOWN, TASK_OUTCOME_MAX_CHARS, TASK_PENDING_MAX, TASK_WHAT_MAX_CHARS,
};
use crate::turn_files::{files_errors, files_input, TurnFiles};
use crate::turn_origin::TurnOrigin;
use crate::{AiSdkError, Result};

/// The tools' names.
pub const TASK_ADD_TOOL: &str = "task_add";
pub const TASK_LIST_TOOL: &str = "task_list";
pub const TASK_CLOSE_TOOL: &str = "task_close";
pub const TASK_MOVE_TOOL: &str = "task_move";

/// What the tools name their refusals with (their cards' `errors`); the case tools name theirs with
/// some of them too.
pub(crate) const NOT_CONFIRMED: &str = "not_confirmed";
const INVALID_DUE: &str = "invalid_due";
const TOO_SOON: &str = "too_soon";
const TOO_FAR: &str = "too_far";
pub(crate) const TOO_LONG: &str = "too_long";
const LIMIT: &str = "limit";
const NOT_FOUND: &str = "not_found";
const TIMER_UNAVAILABLE: &str = "timer_unavailable";

/// How many ids `task_add` draws before it gives up: each clash with a pending timer of the
/// conscious is drawn again, and one in 33 million clashes.
const TASK_ID_DRAWS: usize = 8;

/// How many lists of up to `TIMER_LIST_MAX_LIMIT` timers `task_list` reads at most: the conscious
/// holds at most `TASK_PENDING_MAX` pending ones.
const TASK_LIST_READS_MAX: usize = TASK_PENDING_MAX / TIMER_LIST_MAX_LIMIT as usize + 1;

/// When a message gets the tools: as the own-file tools.
const TASKS_PRESENT_WHEN: &str = "the agent's config names the person it speaks as \
    (`speaks_as`), a Digital Executive's conscious; it reaches its tasks only while identity \
    confirms that person";

const ADD_SUMMARY: &str =
    "Set yourself a task: something to do at a date and time, an alarm of one of your cases.";

/// What an alarm is not for (decided 2026-12-27, FINDINGS A-553): two EDs, each ordered to accept
/// no other day, stopped writing to each other and kept an alarm each to insist the next day, and
/// neither told its person. What to write in `what` and the date's format are said by their
/// inputs, which do not count in the description's 1024 characters.
const ADD_WHEN: &str = "When you promise or wait for something by a date: set it then, so it \
    comes back when due, even if no one writes. When nobody said when, the next day at the same \
    time. An alarm waits for what can change by then. To ask again what was already \
    refused, set none: tell whom the case is for what came of it (a result, not a question to \
    them) and close it (case_close). To change a pending task's time, move it (task_move): never \
    set a second task for it.";

const ADD_RUNS_LIMIT: &str = "When due, it runs as a turn in the conversation it was set in, with \
    its case, and your answer goes to that person.";

/// A task belongs to a case (docs/digital-executive-v1-cases.md §3.4, §9.1).
const ADD_CASE_LIMIT: &str =
    "`case` is the case it is for; a closed one opens again. Without it, a \
    case about `what` opens in this conversation, for its person: the answer says so.";

const ADD_RETURNS: &str =
    "`{status: \"ok\", id, task, case, opened?, reopened?, keeps?}`: the task in \
    its template, and its case.";

const ADD_FILES_INPUT: &str = "Files of your turn the alarm keeps for its turn, by name: one you \
    made in it, one of the message you answer, or one a capability returned (ask_capability). When \
    due, its turn lists them, and you send them then (case_write or case_tell). One you made or a \
    capability returned, kept so, leaves your reply.";

const ADD_FORWARD_INPUT: &str = "true: the alarm keeps the message you are answering, whole, \
    with its files, to forward when due (case_write or case_tell with `forward`).";

const LIST_SUMMARY: &str = "List your pending tasks, the soonest first, each in its template.";

/// When `task_list` is worth a call: every turn already shows the ED's cases, each with its next
/// alarm.
const LIST_WHEN: &str = "Your turn shows your cases and their next alarms: answer from it. Call \
    this when you need all your pending tasks, or the id of one the turn does not show.";

const LIST_PENDING_LIMIT: &str =
    "Only tasks still pending: one that was due or was closed is gone.";

const LIST_RETURNS: &str =
    "`{status: \"ok\", count, tasks}`: how many are pending, and the tasks as text.";

const CLOSE_SUMMARY: &str =
    "Close a pending task of yours: done, or no longer needed, with what came of it.";

const CLOSE_WHEN: &str =
    "When a task is done before it is due, or dropped. When its whole case is \
    done, close the case instead (case_close): its tasks go with it.";

const CLOSE_DUE_LIMIT: &str =
    "A task that was due ran once and left the list by itself: there is nothing to close then.";

const CLOSE_RETURNS: &str = "`{status: \"ok\", id, task, outcome}`: the task closed.";

const MOVE_SUMMARY: &str = "Move a pending task of yours to another date and time.";

const MOVE_WHEN: &str = "When what it waits for comes later, or someone asks for another day; in \
    the turn a task is due in, to do it later. Its id is in its case, in task_list or in the due \
    task's block: never set a second task instead.";

const MOVE_KEEPS_LIMIT: &str = "Only its time changes: what, its case and its conversation stay.";

const MOVE_DUE_LIMIT: &str = "In the turn a task is due in, its timer has fired: the task is set \
    again at the new time, as it was.";

const MOVE_RETURNS: &str = "`{status: \"ok\", id, task}`: the task at its new time.";

const DUE_INPUT: &str = "`YYYY-MM-DD HH:MM` on your clock, in the zone of your turn's `Now:` line.";

const WHAT_INPUT: &str = "What to do, with all you will need then (the facts, names and numbers): \
    the conversation's memory does not come back with it.";

const TASK_INPUT: &str = "Its id, as its template writes it: `t7k2qm`.";

const OUTCOME_INPUT: &str = "What came of it: `done: sent`, `dropped: Pedro got it elsewhere`.";

pub(crate) const NOT_CONFIRMED_MEANING: &str =
    "You speak as no executive that identity confirms now, so your \
    tasks and cases cannot be reached: answer without them.";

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

/// How many days `TASK_DUE_MAX` is, as the cards say it.
fn due_max_days() -> u64 {
    TASK_DUE_MAX.as_secs() / (24 * 60 * 60)
}

/// The bounds of `due`, as the cards say them.
fn due_limit() -> String {
    format!(
        "`due` from {} minute to {} days ahead.",
        TASK_DUE_MIN.as_secs() / 60,
        due_max_days()
    )
}

fn too_far_meaning() -> String {
    format!("`due` is more than {} days ahead.", due_max_days())
}

fn too_long_meaning() -> String {
    format!(
        "`what` is over {TASK_WHAT_MAX_CHARS} characters, or `outcome` over \
         {TASK_OUTCOME_MAX_CHARS}: the message names which. Shorten it."
    )
}

/// The instant `ms` names.
fn at(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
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
/// `get_current_time` reaches it. The node keeps one, and makes the tools with it per turn; the
/// case tools reach identity's directory and the ED's mailbox through it too.
pub struct TaskTimers {
    router: Arc<RouterDispatcher>,
    node_name: String,
    /// `SY.timer@<the node's hive>`.
    timer: String,
    /// Identity's directory (its ILKs, the channels nodes connect and each ILK's identifiers), read
    /// from the shared memory of the node's hive when a case tool finds a person
    /// (`crate::write_first`, `crate::cases_tools`); the tests' own in the tests.
    directory: IdentityRead,
}

/// Reads identity's directory, or why not.
type IdentityRead = Arc<dyn Fn() -> std::result::Result<IdentityDirectory, String> + Send + Sync>;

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
        let directory: IdentityRead = Arc::new(move || {
            read_identity_directory_from_hive_id(&shared).map_err(|err| err.to_string())
        });
        Some(Self {
            router,
            node_name,
            timer,
            directory,
        })
    }

    /// The node whose tasks they are.
    pub fn node_name(&self) -> &str {
        &self.node_name
    }

    /// Identity's directory, read now from the shared memory of the node's hive.
    pub(crate) fn directory(&self) -> std::result::Result<IdentityDirectory, String> {
        (self.directory)()
    }

    /// The node's dispatcher, which a conversation is opened over (`crate::write_first`).
    pub(crate) fn router(&self) -> &RouterDispatcher {
        self.router.as_ref()
    }

    /// Cancels the pending task `id` names, a case's alarm that leaves with its case: true when it
    /// was pending, false when it was not; or why SY.timer did not.
    pub(crate) async fn cancel(&self, id: &TaskId) -> std::result::Result<bool, String> {
        match self.close(id).await {
            Ok(closed) => Ok(closed.is_some()),
            Err(failure) => Err(format!("{failure:?}")),
        }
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

    /// The pending tasks `task_list` shows, the soonest first: the `TASK_LIST_SHOWN` soonest, and
    /// how many there are. It reads every pending timer of the conscious, a list of up to
    /// `TIMER_LIST_MAX_LIMIT` at a time, in SY.timer's order (by fire time), and looks only at those
    /// marked as tasks.
    async fn list(&self) -> std::result::Result<PendingTasks, TimerFailure> {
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
                pending.count += 1;
                if pending.soonest.len() < TASK_LIST_SHOWN {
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
pub(crate) fn tool_error(tool: &str, code: &str, message: &str, retryable: bool) -> Value {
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
pub(crate) fn within(
    tool: &str,
    field: &str,
    text: &str,
    bound: usize,
) -> std::result::Result<(), Value> {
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

/// The tasks of one turn: the node's `TaskTimers` and cases, the ED it speaks as when the turn
/// starts (None while identity does not confirm it), the ED's zone, and where a task set now comes
/// from.
#[derive(Clone)]
struct TaskAccess {
    timers: Arc<TaskTimers>,
    cases: Arc<Cases>,
    ed: Option<String>,
    zone: EdZone,
    origin: TurnOrigin,
    files: Arc<TurnFiles>,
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

    /// The task `task` left SY.timer (`task_close`): its case's alarm leaves too, with `line` in
    /// the case's log. The case, if it had one; a store that failed is a WARN, and the task stays
    /// closed.
    fn alarm_gone(&self, task: &TaskId, line: &str) -> Option<CaseId> {
        let gone = self
            .cases
            .store()
            .and_then(|store| store.alarm_gone(task, Some(line), Utc::now().timestamp_millis()));
        gone.unwrap_or_else(|err| {
            tracing::warn!(
                node_name = %self.node_name(),
                task = %task,
                error = %err,
                "a task left SY.timer, and its case's alarm could not be taken out: its case \
                 shows it until the case closes"
            );
            None
        })
    }

    /// The task `task` moved to `due_ms` (`task_move`): its case's alarm moves too, with `line` in
    /// the case's log. The case, if it has one; a store that failed is a WARN.
    fn alarm_moved(&self, task: &TaskId, due_ms: i64, line: &str) -> Option<CaseId> {
        let moved = self.cases.store().and_then(|store| {
            store.move_alarm(task, due_ms, Some(line), Utc::now().timestamp_millis())
        });
        moved.unwrap_or_else(|err| {
            tracing::warn!(
                node_name = %self.node_name(),
                task = %task,
                error = %err,
                "a task moved, and its case's alarm could not move with it"
            );
            None
        })
    }

    /// The task this turn is due for was set again at `due_ms` (`task_move`): it is again an alarm
    /// of the case it was one of (`TurnOrigin::due_case`), keeping what the turn holds from it
    /// (files, a message to forward), with `line` in the case's log; a case closed in this turn
    /// opens again (cases §2.3). The case, if it keeps it; a refusal or a store that failed is a
    /// WARN, and the task comes due with no case.
    fn alarm_again(&self, task: &TaskId, due_ms: i64, line: &str) -> Option<CaseId> {
        let case = self.origin.due_case.as_ref()?;
        let held = self.origin.held_by_alarm();
        let kept = self.cases.store().and_then(|store| {
            store.set_alarm(
                case,
                task,
                due_ms,
                &held,
                Some(line),
                Utc::now().timestamp_millis(),
            )
        });
        let why = match kept {
            Ok(Ok(_)) => return Some(case.clone()),
            Ok(Err(refusal)) => refusal.code().to_string(),
            Err(err) => err.to_string(),
        };
        tracing::warn!(
            node_name = %self.node_name(),
            task = %task,
            case = %case,
            reason = %why,
            "a due task was set again, and its case did not keep it: it comes due with no case"
        );
        None
    }

    /// Cancels `task`, set for a case that then did not keep it: a WARN when SY.timer does not.
    async fn unset(&self, task: &TaskId) {
        if let Err(why) = self.timers.cancel(task).await {
            tracing::warn!(
                node_name = %self.node_name(),
                task = %task,
                reason = %why,
                "a task its case did not keep could not be canceled: it comes due with no case"
            );
        }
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

/// The four tools over the node's tasks, for one turn: `cases` the node's (`Cases`), each task an
/// alarm of one; `ed` the ED the agent speaks as when the turn starts, None while identity does
/// not confirm it; `zone` the ED's (the store's, `OwnFiles::zone`); `origin` the turn's
/// (`TurnOrigin::of_turn`, or on a task's own turn `TurnOrigin::of_task` with its case); `files`
/// the turn's (`TurnFiles`).
#[derive(Clone)]
pub struct TaskToolsProvider {
    access: TaskAccess,
}

impl TaskToolsProvider {
    pub fn new(
        timers: Arc<TaskTimers>,
        cases: Arc<Cases>,
        ed: Option<String>,
        zone: EdZone,
        origin: TurnOrigin,
        files: Arc<TurnFiles>,
    ) -> Self {
        Self {
            access: TaskAccess {
                timers,
                cases,
                ed: ed
                    .map(|ed| ed.trim().to_string())
                    .filter(|ed| !ed.is_empty()),
                zone,
                origin,
                files,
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
    due: String,
    what: String,
    #[serde(default)]
    case: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    forward: bool,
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
pub(crate) fn arguments<T: serde::de::DeserializeOwned>(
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

pub(crate) fn not_confirmed_error() -> ToolErrorCode {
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
                    "{} `what` up to {TASK_WHAT_MAX_CHARS} characters.",
                    due_limit()
                ),
                ADD_RUNS_LIMIT.to_string(),
                ADD_CASE_LIMIT.to_string(),
            ],
            present_when: TASKS_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "due": due_input(),
                    "what": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": TASK_WHAT_MAX_CHARS,
                        "description": WHAT_INPUT
                    },
                    "case": {"type": "string", "description": CASE_INPUT},
                    "files": files_input(ADD_FILES_INPUT),
                    "forward": {"type": "boolean", "description": ADD_FORWARD_INPUT}
                },
                "required": ["due", "what"],
                "additionalProperties": false
            }),
            output: {
                let mut output = one_task_output(ADD_RETURNS, false);
                output["properties"]["case"] = json!({ "type": "string" });
                output["properties"]["opened"] = json!({
                    "type": "string",
                    "description": "The case it opened, and for whom; absent when `case` named it."
                });
                output["properties"]["reopened"] = json!({
                    "type": "string",
                    "description": "The closed case `case` named, open again."
                });
                output["properties"]["keeps"] = json!({
                    "type": "string",
                    "description": "What the alarm keeps for its turn: files, a message."
                });
                output["required"] = json!(["status", "id", "task", "case"]);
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
                no_such_case_error(),
                too_many_cases_error(),
                not_forwardable_error(),
            ]
            .into_iter()
            .chain(files_errors())
            .chain([cases_unavailable_error()])
            .collect(),
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let args: TaskAddArgs = arguments(
            TASK_ADD_TOOL,
            "{due, what, case?, files?, forward?}",
            arguments_value,
        )?;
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
        let now = Utc::now();
        let due = match within(TASK_ADD_TOOL, "what", &what, TASK_WHAT_MAX_CHARS)
            .and_then(|()| due_at(TASK_ADD_TOOL, access.zone, &args.due, now))
        {
            Ok(due) => due,
            Err(error) => return Ok(refused(access, TASK_ADD_TOOL, None, error, started)),
        };
        // Its case: the one named, with room among the open ones when it was closed, or room for the
        // one it opens (cases §2.3, §9.1). Asked before SY.timer, so a task its case cannot keep is
        // seldom set.
        let named = args
            .case
            .as_deref()
            .map(str::trim)
            .filter(|case| !case.is_empty());
        let checked = access
            .cases
            .store()
            .map_err(|err| store_error(TASK_ADD_TOOL, &err))
            .and_then(|store| {
                let case = match named {
                    Some(named) => case_named(TASK_ADD_TOOL, &store, named).map(Some),
                    None => room_for_a_case(TASK_ADD_TOOL, &store).map(|()| None),
                };
                case.map(|case| (store, case))
            });
        let (store, case) = match checked {
            Ok(checked) => checked,
            Err(error) => return Ok(refused(access, TASK_ADD_TOOL, None, error, started)),
        };
        // What the alarm keeps for its turn (files §3): files of the turn, written to the blob now,
        // and the turn's message to forward.
        let forward = match (args.forward, &access.origin.forwardable) {
            (false, _) => None,
            (true, Some(forwardable)) => serde_json::to_value(forwardable).ok(),
            (true, None) => {
                let error = not_forwardable(TASK_ADD_TOOL);
                return Ok(refused(access, TASK_ADD_TOOL, None, error, started));
            }
        };
        let files = match access
            .files
            .named_when_here(TASK_ADD_TOOL, &args.files)
            .await?
        {
            Ok(files) => files,
            Err(error) => return Ok(refused(access, TASK_ADD_TOOL, None, error, started)),
        };
        let forwarded = access
            .origin
            .forwardable
            .as_ref()
            .filter(|_| forward.is_some())
            .map(|forwardable| format!("the message of {} to forward", forwardable.writer));
        let keeps = match (files.blobs.is_empty(), forwarded) {
            (true, None) => None,
            (true, Some(forwarded)) => Some(forwarded),
            (false, None) => Some(files.listed()),
            (false, Some(forwarded)) => Some(format!("{} and {forwarded}", files.listed())),
        };
        let alarm_kept = AlarmKept {
            files: files.blobs.clone(),
            forward,
        };
        let payload = TaskPayload {
            what: what.clone(),
            set_at_utc_ms: now.timestamp_millis(),
            zone: access.zone.name().to_string(),
            conversation: access.origin.conversation.clone(),
        };
        let task = match access.timers.add(due, payload).await {
            Ok(task) => task,
            Err(failure) => {
                let error = failure_error(TASK_ADD_TOOL, &failure, None);
                return Ok(refused(access, TASK_ADD_TOOL, None, error, started));
            }
        };
        // Its case keeps it, in one write: the case named, or the one it opens with it.
        let keeping = keeps
            .as_ref()
            .map_or_else(String::new, |keeps| format!(", keeping {keeps}"));
        let line = format!(
            "The alarm {} was set, due {}{keeping}: {what}",
            task.id,
            access.zone.day_date_time(at(due))
        );
        let now_ms = Utc::now().timestamp_millis();
        let kept = match case {
            Some(case) => store
                .set_alarm(&case, &task.id, due, &alarm_kept, Some(&line), now_ms)
                .map(|kept| {
                    kept.map(|reopened| {
                        let reopened = reopened.then(|| reopened_sentence(&case));
                        (case, None, reopened)
                    })
                }),
            None => {
                let directory = read_directory(&access.timers);
                let (mut new, for_label) = turn_case(&directory, &access.origin, &what);
                new.alarm = Some(CaseAlarm {
                    task: task.id.clone(),
                    due_ms: due,
                });
                new.lines.push(line);
                store
                    .open_case_keeping(&new, &alarm_kept, now_ms)
                    .map(|kept| {
                        kept.map(|case| {
                            let opened = opened_sentence(&case, for_label.as_deref());
                            (case, Some(opened), None)
                        })
                    })
            }
        };
        // Its case, and what the answer says of it when the task opened it, or opened it again.
        let (case, opened, reopened) = match kept {
            Ok(Ok(kept)) => kept,
            Ok(Err(refusal)) => {
                access.unset(&task.id).await;
                let error = refusal_error(TASK_ADD_TOOL, &refusal);
                return Ok(refused(access, TASK_ADD_TOOL, None, error, started));
            }
            Err(err) => {
                access.unset(&task.id).await;
                let error = store_error(TASK_ADD_TOOL, &err);
                return Ok(refused(access, TASK_ADD_TOOL, None, error, started));
            }
        };
        tracing::info!(
            node_name = %access.node_name(),
            op = TASK_ADD_TOOL,
            task = %task.id,
            case = %case,
            opened = opened.is_some(),
            reopened = reopened.is_some(),
            due = %access.zone.stamp(at(due)),
            conversation = task.payload.conversation.is_some(),
            files = alarm_kept.files.len(),
            forward = alarm_kept.forward.is_some(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a task set, an alarm of its case"
        );
        let mut answer = json!({
            "status": "ok",
            "id": task.id.as_str(),
            "task": task.render(access.zone, Some(&case)),
            "case": case.as_str(),
        });
        if let Some(opened) = opened {
            answer["opened"] = json!(opened);
        }
        if let Some(reopened) = reopened {
            answer["reopened"] = json!(reopened);
        }
        if let Some(keeps) = keeps {
            answer["keeps"] = json!(format!("The alarm keeps {keeps}, for its turn."));
        }
        // The files it keeps leave the turn's answer.
        access.files.took(&files);
        Ok(answer)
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
                // Each with its case, as the case store has it; without, while the store fails.
                let store = access.cases.store().ok();
                let case_of = |task: &Task| {
                    store
                        .as_ref()
                        .and_then(|store| store.case_of_alarm(&task.id).ok().flatten())
                };
                Ok(json!({
                    "status": "ok",
                    "count": pending.count,
                    "tasks": tasks_text(&pending, access.zone, case_of),
                }))
            }
            Err(failure) => {
                let error = failure_error(TASK_LIST_TOOL, &failure, None);
                Ok(refused(access, TASK_LIST_TOOL, None, error, started))
            }
        }
    }
}

/// The tasks `task_list` shows, each in its template with its case (`case_of`), a blank line
/// between two, and a line that counts the pending ones not shown.
fn tasks_text(
    pending: &PendingTasks,
    zone: EdZone,
    case_of: impl Fn(&Task) -> Option<CaseId>,
) -> String {
    let tasks = &pending.soonest;
    if tasks.is_empty() {
        return "You have no pending tasks.".to_string();
    }
    let mut text = tasks
        .iter()
        .map(|task| task.render(zone, case_of(task).as_ref()))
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
                let case = access.alarm_gone(&id, &format!("The alarm {id} was closed: {outcome}"));
                tracing::info!(
                    node_name = %access.node_name(),
                    op = TASK_CLOSE_TOOL,
                    task = %id,
                    case = ?case.as_ref().map(CaseId::as_str),
                    outcome = %outcome,
                    latency_ms = started.elapsed().as_millis() as u64,
                    "a task closed: its timer canceled"
                );
                Ok(json!({
                    "status": "ok",
                    "id": id.as_str(),
                    "task": closed.render(access.zone, case.as_ref()),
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
        let line = format!(
            "The alarm {id} moved to {}.",
            access.zone.day_date_time(at(due))
        );
        let moved = |moved: Task, case: Option<CaseId>, set_again: bool| {
            tracing::info!(
                node_name = %access.node_name(),
                op = TASK_MOVE_TOOL,
                task = %id,
                case = ?case.as_ref().map(CaseId::as_str),
                due = %access.zone.stamp(at(due)),
                set_again,
                latency_ms = started.elapsed().as_millis() as u64,
                "a task moved"
            );
            json!({
                "status": "ok",
                "id": id.as_str(),
                "task": moved.render(access.zone, case.as_ref()),
            })
        };
        let failed = |failure: TimerFailure| {
            let error = failure_error(TASK_MOVE_TOOL, &failure, Some(task));
            refused(access, TASK_MOVE_TOOL, Some(task), error, started)
        };
        match access.timers.move_to(&id, due).await {
            Ok(Some(task)) => {
                let case = access.alarm_moved(&id, due, &line);
                Ok(moved(task, case, false))
            }
            // No pending timer has it. The task this turn is due for fired as it fell due: it is
            // set again, under its id, as it was (§3.3), an alarm of its case again. Any other is
            // not found.
            Ok(None) => match access
                .origin
                .due
                .as_ref()
                .filter(|due_task| due_task.id == id)
            {
                Some(due_task) => match access.timers.set_again(due_task, due).await {
                    Ok(task) => {
                        let case = access.alarm_again(&id, due, &line);
                        Ok(moved(task, case, true))
                    }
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
pub(crate) mod tests {
    use std::sync::Mutex;

    use fluxbee_sdk::identity::{IdentityChannel, IdentityIlkOption, PersonIdentifier};
    use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
    use fluxbee_sdk::{
        OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcherTestHarness, TimerId,
        TimerInfo, TimerKind, IDENTIFIER_SOURCE_IO, IDENTIFIER_SOURCE_REGISTRATION,
        INSTALLATION_SCOPE, MSG_TIMER_RESPONSE,
    };

    use super::*;
    use crate::capabilities::CapabilityConversation;
    use crate::cases::{
        CaseConversation, CaseJoin, CasePerson, CaseRole, CaseStore, NewCase, CASE_LOG_KEPT,
        OPEN_CASES_MAX,
    };
    use crate::function_calling::TOOL_DESCRIPTION_MAX_CHARS;
    use crate::write_first::{MSG_CONVERSATION_OPEN, MSG_CONVERSATION_OPEN_RESPONSE};

    pub(crate) const NODE: &str = "AI.ed4qm7k2xa@worker1";
    pub(crate) const ED: &str = "ilk:7a1f0c3e-1111-4c2b-9d3e-0123456789ab";
    pub(crate) const BUENOS_AIRES: &str = "America/Argentina/Buenos_Aires";
    /// The ED's tenant, and its mailbox: the IO node that connects its mail.
    pub(crate) const TENANT: &str = "tnt:7a1f0c3e-2222-4c2b-9d3e-0123456789ab";
    pub(crate) const MAILBOX: &str = "IO.imap.ed4qm7k2xa@worker1";
    /// Pedro Ruiz, of the ED's tenant: the person of the turn's conversation.
    pub(crate) const PEDRO: &str = "ilk:7a1f0c3e-4444-4c2b-9d3e-0123456789ab";
    /// Ana López, of the ED's tenant.
    pub(crate) const ANA: &str = "ilk:7a1f0c3e-5555-4c2b-9d3e-0123456789ab";
    /// The person the mailbox provisions for an address nobody registered.
    pub(crate) const PROVISIONED: &str = "ilk:7a1f0c3e-9999-4c2b-9d3e-0123456789ab";

    pub(crate) fn zone() -> EdZone {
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
    pub(crate) struct SyTimerState {
        /// The timers of the conscious.
        pub(crate) timers: Vec<TimerInfo>,
        /// Every request it got, in order.
        requests: Vec<Message>,
        /// A verb it refuses, and the code it refuses it with.
        pub(crate) refuse: Option<(String, String)>,
        /// It answers nothing itself: the router answers UNREACHABLE.
        pub(crate) unreachable: bool,
        /// How many `TIMER_GET`s it answers with a pending timer of another kind, whatever their
        /// `client_ref`: a drawn id that clashes.
        clashes: usize,
        /// How many timers a list page holds at most, as a frame cuts one.
        page: usize,
        /// Identity's directory, as the tools read it when they name or find a person.
        pub(crate) directory: IdentityDirectory,
        /// What the ED's mailbox answers a `CONVERSATION_OPEN` with, when scripted; else it opens a
        /// conversation with whom the request names (`opened`).
        pub(crate) open: Option<Value>,
        /// What one of the ED's connections answers a `CONVERSATION_OPEN` with, by its node's
        /// name: an ED with several media, each its own IO node. Before `open`.
        pub(crate) opens: Vec<(String, Value)>,
    }

    /// SY.timer as the tests script it (docs/nodes/sy-timer.md, "Messages"): the timers of the
    /// conscious, answered as SY.timer answers `TIMER_*` over the node's dispatcher. A pending
    /// `client_ref` is unique, a list goes by fire time a page at a time with a cursor, a cancel of
    /// no pending timer is `found: false`, a get or a move of none `TIMER_NOT_FOUND`. The ED's
    /// mailbox answers over the same dispatcher, and the ED's cases are a file of the test's own.
    #[derive(Clone)]
    pub(crate) struct SyTimer {
        state: Arc<Mutex<SyTimerState>>,
        cases: Arc<Cases>,
    }

    impl SyTimer {
        pub(crate) fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fluxbee-task-cases-{}",
                uuid::Uuid::new_v4().simple()
            ));
            Self {
                state: Arc::new(Mutex::new(SyTimerState {
                    page: 1_000,
                    directory: directory(),
                    ..SyTimerState::default()
                })),
                cases: Arc::new(Cases::new(dir)),
            }
        }

        pub(crate) fn state(&self) -> std::sync::MutexGuard<'_, SyTimerState> {
            self.state.lock().unwrap()
        }

        /// The ED's cases, the tools' and the test's.
        pub(crate) fn cases(&self) -> Arc<Cases> {
            self.cases.clone()
        }

        pub(crate) fn store(&self) -> Arc<CaseStore> {
            self.cases.store().expect("the cases")
        }

        /// The tools of a turn whose ED is `ed`, from `origin`, over a dispatcher this SY.timer
        /// answers.
        fn tools(&self, ed: Option<&str>, zone: EdZone, origin: TurnOrigin) -> TaskAccess {
            let files = Arc::new(TurnFiles::of_turn(&origin));
            self.tools_with(ed, zone, origin, files)
        }

        /// `tools`, with the turn's files `files`.
        fn tools_with(
            &self,
            ed: Option<&str>,
            zone: EdZone,
            origin: TurnOrigin,
            files: Arc<TurnFiles>,
        ) -> TaskAccess {
            TaskToolsProvider::new(
                self.timers(),
                self.cases(),
                ed.map(str::to_string),
                zone,
                origin,
                files,
            )
            .access
        }

        /// The conscious's `TaskTimers` over a dispatcher this SY.timer answers, reading identity's
        /// directory from its state.
        pub(crate) fn timers(&self) -> Arc<TaskTimers> {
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
            let identity = self.clone();
            timers.directory = Arc::new(move || Ok(identity.state().directory.clone()));
            Arc::new(timers)
        }

        pub(crate) fn requests(&self, verb: &str) -> Vec<Message> {
            self.state()
                .requests
                .iter()
                .filter(|request| request.meta.msg.as_deref() == Some(verb))
                .cloned()
                .collect()
        }

        /// SY.timer's answer to `request`, or the ED's mailbox's.
        fn answer(&self, request: &Message) -> Option<Message> {
            let mut state = self.state();
            state.requests.push(request.clone());
            let verb = request.meta.msg.clone().unwrap_or_default();
            if state.unreachable {
                return Some(unreachable(request));
            }
            // The ED's connections, over the same dispatcher: the one the request is for.
            if verb == MSG_CONVERSATION_OPEN {
                let scripted = match &request.routing.dst {
                    Destination::Unicast(node) => state
                        .opens
                        .iter()
                        .find(|(asked, _)| asked == node)
                        .map(|(_, answer)| answer.clone()),
                    _ => None,
                };
                let answer = scripted
                    .or_else(|| state.open.clone())
                    .unwrap_or_else(|| opened(&state.directory, &request.payload));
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

    /// The answer of the ED's connection `request`, a `CONVERSATION_OPEN`, is for: its mailbox's
    /// unless it names another node.
    fn open_response(request: &Message, payload: Value) -> Message {
        let node = match &request.routing.dst {
            Destination::Unicast(node) => node.clone(),
            _ => MAILBOX.to_string(),
        };
        Message {
            routing: Routing {
                src: "uuid-of-the-connection".to_string(),
                src_l2_name: Some(node),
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

    /// A new conversation the mailbox opens with whom `request` names, as an IO node does
    /// (docs/io/io-skeleton-v1-stage-2.md §4; docs/ich-and-identifiers-v1.md §7.1): the person, the
    /// holder of the address in `directory`, or the one it provisions for an address nobody
    /// registered when the request says `register`; else its `not_registered`.
    fn opened(directory: &IdentityDirectory, request: &Value) -> Value {
        let holder = request["address"].as_str().and_then(|address| {
            directory
                .who_writes("email", address, TENANT)
                .map(|ilk| ilk.ilk_id.as_str())
        });
        if request["address"].is_string() && holder.is_none() && request["register"] != true {
            return json!({"ok": false, "error": {
                "code": "not_registered", "message": "nobody registered the address"}});
        }
        json!({
            "ok": true,
            "thread_id": "thread:sha256:nueva",
            "person_ilk": request["person_ilk"].as_str().or(holder).unwrap_or(PROVISIONED),
            "ich": "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab",
            "channel": "email"
        })
    }

    /// A person of the ED's tenant, as identity holds their ILK.
    pub(crate) fn person(ilk: &str, name: Option<&str>, is_virtual: bool) -> IdentityIlkOption {
        serde_json::from_value(json!({
            "ilk_id": ilk, "tenant_id": TENANT, "display_name": name, "handler_node": null,
            "registration_status": "complete", "ilk_type": "human", "virtual": is_virtual,
        }))
        .expect("an ILK")
    }

    /// One more identifier of the ILK `ilk` in `directory`, written after the ones it holds.
    pub(crate) fn identify(
        directory: &mut IdentityDirectory,
        ilk: &str,
        id_type: &str,
        identifier: &str,
        scope: &str,
        source: &str,
    ) {
        let held = directory
            .identifiers
            .entry(ilk.to_ascii_lowercase())
            .or_default();
        let written_at_ms = held.len() as u64 + 1;
        held.push(PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: scope.to_string(),
            source: source.to_string(),
            written_at_ms,
        });
    }

    /// Identity's directory: the ED, with the channel its mailbox connects and its own address,
    /// the installation's; and Pedro Ruiz and Ana López, of the ED's tenant, each with the address
    /// an IO wrote of theirs there.
    pub(crate) fn directory() -> IdentityDirectory {
        let mut directory = IdentityDirectory {
            ilks: vec![
                person(ED, Some("Laura Gómez"), true),
                person(PEDRO, Some("Pedro Ruiz"), false),
                person(ANA, Some("Ana López"), false),
            ],
            channels: vec![IdentityChannel {
                ich_id: "ich:laura".to_string(),
                channel_type: "email".to_string(),
                ilk_id: ED.to_string(),
                node: MAILBOX.to_string(),
            }],
            ..IdentityDirectory::default()
        };
        for (ilk, address, scope, source) in [
            (
                ED,
                "laura@acme.example",
                INSTALLATION_SCOPE,
                IDENTIFIER_SOURCE_REGISTRATION,
            ),
            (PEDRO, "pedro@client.example", TENANT, IDENTIFIER_SOURCE_IO),
            (ANA, "ana@papelera.example", TENANT, IDENTIFIER_SOURCE_IO),
        ] {
            identify(&mut directory, ilk, "email", address, scope, source);
        }
        directory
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
    pub(crate) fn timer(client_ref: &str, due_utc_ms: i64, what: &str) -> TimerInfo {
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
                "what": what, "set_at_utc_ms": 1_796_052_300_000_i64,
                "zone": BUENOS_AIRES, "conversation": null
            }),
            metadata: task_mark(),
            ..TimerInfo::default()
        }
    }

    /// The turn's conversation: Pedro's, by mail.
    pub(crate) fn conversation() -> CapabilityConversation {
        CapabilityConversation {
            thread_id: "thread:sha256:cotizacion".to_string(),
            person_ilk: Some(PEDRO.to_string()),
            io_node: MAILBOX.to_string(),
            channel: Some("email".to_string()),
            ich: Some("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    pub(crate) fn mail_origin() -> TurnOrigin {
        TurnOrigin {
            conversation: Some(conversation()),
            ..TurnOrigin::default()
        }
    }

    /// The ED's wall clock in `zone`, `ahead` from now, as the model writes a due time.
    pub(crate) fn due_ahead(zone: EdZone, ahead: chrono::Duration) -> String {
        zone.date_time(Utc::now() + ahead)
    }

    pub(crate) async fn call<T: AgentTool>(tool: &T, arguments: Value) -> Value {
        AgentTool::call(tool, arguments).await.expect("a result")
    }

    /// A case of the ED's, opened now about `what`, with nothing else.
    pub(crate) fn a_case(store: &CaseStore, what: &str) -> CaseId {
        store
            .open_case(
                &NewCase {
                    what: what.to_string(),
                    ..NewCase::default()
                },
                Utc::now().timestamp_millis(),
            )
            .expect("the store")
            .expect("opened")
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
                "no_such_case",
                "too_many_cases",
                "not_forwardable",
                "no_such_file",
                "two_files_named",
                "file_gone",
                "file_not_here",
                "file_not_written",
                "cases_unavailable"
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

    /// §3.3, cases §3.4: the cards say when to set a task and what an alarm is not for (FINDINGS
    /// A-553), that a due task runs in the conversation it was set in with its case, that a task
    /// given no case opens one, their bounds from the code's, and that closing a whole case is
    /// case_close's. What `what` holds and the date's format are said by their inputs. A task
    /// names no one: `for` and `to` are gone.
    #[test]
    fn the_cards_say_when_to_set_a_task_and_where_it_runs() {
        let add = TaskAddTool::card().model_definition().description;
        for said in [
            "When you promise or wait for something by a date",
            "When nobody said when, the next day at the same time",
            "An alarm waits for what can change by then",
            "To ask again what was already refused, set none",
            "(a result, not a question to them) and close it (case_close)",
            "it runs as a turn in the conversation it was set in, with its case",
            "Without it, a case about `what` opens in this conversation, for its person",
            "`due` from 1 minute to 366 days ahead",
            "`what` up to 1000 characters.",
        ] {
            assert!(add.contains(said), "{said}: {add}");
        }
        let input = TaskAddTool::card().input;
        for gone in ["for", "to"] {
            assert_eq!(input["properties"].get(gone), None, "{gone}");
        }
        let what = input["properties"]["what"]["description"].as_str().unwrap();
        assert!(
            what.contains("all you will need then (the facts, names and numbers)"),
            "{what}"
        );
        assert!(what.contains("does not come back with it"), "{what}");
        let due = input["properties"]["due"]["description"].as_str().unwrap();
        assert!(due.contains("`YYYY-MM-DD HH:MM` on your clock"), "{due}");
        assert_eq!(input["required"], json!(["due", "what"]));
        let close = TaskCloseTool::card().model_definition().description;
        assert!(
            close.contains("close the case instead (case_close)"),
            "{close}"
        );
        assert!(!close.contains("EVENTS.md"), "{close}");
        assert!(close.contains("`outcome` up to 200 characters"), "{close}");
        let list = TaskListTool::card().model_definition().description;
        assert!(list.contains("The 50 soonest"), "{list}");
        let moved = TaskMoveTool::card().model_definition().description;
        assert!(
            moved.contains("what, its case and its conversation stay"),
            "{moved}"
        );
    }

    /// §3.3: until identity confirms the ED, nothing reaches SY.timer or the cases.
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
        assert_eq!(sy_timer.store().open_count().unwrap(), 0);
    }

    /// §3.1, cases §3.4 and §9.1: a task is a one-shot of the conscious, its `client_ref`
    /// `task:t<5>`, the mark as its metadata, missed policy `fire`, due at `due` on the ED's clock,
    /// holding what the ED wrote and the turn's conversation, and nothing of whom it concerns.
    /// Given no case, it opens one in this conversation, for its person, which keeps it as its
    /// alarm; the answer is the task in its template with its case, and says the case opened.
    #[tokio::test]
    async fn a_task_given_no_case_opens_one_in_the_turns_conversation() {
        let sy_timer = SyTimer::new();
        let access = sy_timer.tools(Some(ED), zone(), mail_origin());
        let due = due_ahead(zone(), chrono::Duration::days(4));
        let before = Utc::now().timestamp_millis();
        let answer = call(
            &TaskAddTool { access },
            json!({
                "due": due,
                "what": "send Pedro the updated quote\nfor 40 licenses, after Juan's OK"
            }),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let id = answer["id"].as_str().expect("an id").to_string();
        let task_id = TaskId::parse(&id).expect("a task's id");
        assert_eq!(task_id.as_str(), id);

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
        let what = "send Pedro the updated quote for 40 licenses, after Juan's OK";
        assert_eq!(payload["what"], json!(what));
        assert_eq!(payload["zone"], json!(BUENOS_AIRES));
        for gone in ["for", "to", "from", "case"] {
            assert_eq!(
                payload.get(gone),
                None,
                "{gone}: its case says whom it concerns"
            );
        }
        // The turn's conversation: its thread, its person, its node, the ICH it came by and its
        // medium's type, with no address and no way back (docs/ich-and-identifiers-v1.md §6.2).
        assert_eq!(
            payload["conversation"],
            serde_json::to_value(conversation()).unwrap()
        );
        assert_eq!(payload["conversation"]["channel"], json!("email"));
        assert_eq!(
            payload["conversation"]["ich"],
            json!("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab")
        );
        for gone in ["entrypoint", "reply_target"] {
            assert!(payload["conversation"].get(gone).is_none(), "{gone}");
        }
        let set_at = payload["set_at_utc_ms"].as_i64().expect("set_at");
        assert!(set_at >= before && set_at <= Utc::now().timestamp_millis());

        // Its case: opened in this conversation, for its person, with the task as its alarm.
        let case_id = CaseId::parse(answer["case"].as_str().expect("its case")).expect("an id");
        assert_eq!(
            answer["opened"],
            json!(format!(
                "Case {case_id} opened, for Pedro Ruiz, in this \
                 conversation."
            ))
        );
        let store = sy_timer.store();
        let case = store
            .case(&case_id, CASE_LOG_KEPT)
            .unwrap()
            .expect("the case");
        assert_eq!(case.what, what);
        assert_eq!(
            case.people,
            [CasePerson {
                ilk: PEDRO.to_string(),
                role: CaseRole::For,
                label: "Pedro Ruiz".to_string(),
            }]
        );
        assert_eq!(
            case.conversations,
            [CaseConversation {
                conversation: conversation(),
                joined: CaseJoin::AskedIn,
            }]
        );
        assert_eq!(case.alarms.len(), 1);
        assert_eq!(case.alarms[0].task, task_id);
        assert_eq!(case.alarms[0].due_ms, due_ms);
        assert_eq!(case.log.len(), 1);
        assert_eq!(
            case.log[0].text,
            format!(
                "The alarm {id} was set, due {}: {what}",
                zone().day_date_time(at(due_ms))
            )
        );
        assert_eq!(
            store.case_of_alarm(&task_id).unwrap(),
            Some(case_id.clone())
        );

        let task = Task::of_timer(&sy_timer.state().timers[0]).expect("a task");
        assert_eq!(answer["task"], json!(task.render(zone(), Some(&case_id))));
        let template = answer["task"].as_str().unwrap();
        assert!(
            template.starts_with(&format!("Task {id} · due ")),
            "{template}"
        );
        assert!(
            template.contains(&format!("{due} (America/Argentina/Buenos_Aires) · set ")),
            "{template}"
        );
        assert!(
            template.ends_with(&format!("\nWhat: {what}\nCase: {case_id}")),
            "{template}"
        );
    }

    /// Cases §9.1: on a turn with no conversation, a task given no case opens one of the ED's own,
    /// with no one in it.
    #[tokio::test]
    async fn a_task_on_a_turn_with_no_conversation_opens_a_case_of_the_eds_own() {
        let sy_timer = SyTimer::new();
        let access = sy_timer.tools(Some(ED), EdZone::UTC, TurnOrigin::default());
        let answer = call(
            &TaskAddTool { access },
            json!({"due": due_ahead(EdZone::UTC, chrono::Duration::hours(3)), "what": "check the stock"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let payload = &sy_timer.requests("TIMER_SCHEDULE")[0].payload["payload"];
        assert_eq!(payload["conversation"], Value::Null);
        assert_eq!(payload["zone"], json!("UTC"));
        let case_id = CaseId::parse(answer["case"].as_str().unwrap()).expect("its case");
        assert_eq!(
            answer["opened"],
            json!(format!("Case {case_id} opened, of your own."))
        );
        let case = sy_timer
            .store()
            .case(&case_id, 0)
            .unwrap()
            .expect("the case");
        assert!(case.people.is_empty() && case.conversations.is_empty());
        assert!(answer["task"]
            .as_str()
            .unwrap()
            .ends_with(&format!("\nWhat: check the stock\nCase: {case_id}")));
    }

    /// Cases §3.4, §2.3: `task_add` with a case sets its alarm there, with a line in its log, and
    /// opens none; a closed one opens again with it, and the answer says so. A case that is not the
    /// ED's, and no room for one more open, refuse it before SY.timer is asked; cases that cannot be
    /// read refuse it too, as worth trying again.
    #[tokio::test]
    async fn task_add_with_a_case_sets_its_alarm_there() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let open = a_case(&store, "the quote");
        let closed = a_case(&store, "the old quote");
        store
            .close(&closed, "done", Utc::now().timestamp_millis())
            .unwrap()
            .unwrap();
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let due = due_ahead(zone(), chrono::Duration::days(1));
        let named = format!(" {} ", open.as_str().to_uppercase());
        let answer = call(
            &add,
            json!({"due": due, "what": "ask Juan for his OK", "case": named}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["case"], json!(open.as_str()));
        assert_eq!(answer.get("opened"), None, "it opens none: {answer}");
        let id = TaskId::parse(answer["id"].as_str().unwrap()).expect("a task's id");
        let case = store.case(&open, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(
            case.alarms
                .iter()
                .map(|alarm| alarm.task.clone())
                .collect::<Vec<_>>(),
            [id]
        );
        assert!(
            case.log
                .last()
                .is_some_and(|line| line.text.ends_with(": ask Juan for his OK")),
            "{:?}",
            case.log
        );
        assert_eq!(answer.get("reopened"), None, "it was open: {answer}");
        assert_eq!(store.open_count().unwrap(), 1, "no case opened");

        let in_closed = json!({"due": due, "what": "ask again", "case": closed.as_str()});
        let answer = call(&add, in_closed.clone()).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["case"], json!(closed.as_str()));
        assert_eq!(answer.get("opened"), None, "{answer}");
        assert_eq!(
            answer["reopened"],
            json!(format!(
                "Case {closed} was closed: it is open again. Close it once this is done."
            ))
        );
        let case = store.case(&closed, 0).unwrap().expect("the case");
        assert_eq!((case.closed, case.alarms.len()), (None, 1));

        for case in ["c22222", "not a case"] {
            let answer = call(&add, json!({"due": due, "what": "x", "case": case})).await;
            assert_eq!(
                answer["error_code"],
                json!("no_such_case"),
                "{case}: {answer}"
            );
            assert_eq!(answer["case"], json!(case));
        }
        // Past the open cases an ED keeps, a task given no case, or a closed one, is refused.
        store
            .close(&closed, "done", Utc::now().timestamp_millis())
            .unwrap()
            .unwrap();
        for index in 1..OPEN_CASES_MAX {
            a_case(&store, &format!("case {index}"));
        }
        for arguments in [json!({"due": due, "what": "x"}), in_closed] {
            let answer = call(&add, arguments).await;
            assert_eq!(answer["error_code"], json!("too_many_cases"), "{answer}");
        }
        assert_eq!(
            sy_timer.requests("TIMER_SCHEDULE").len(),
            2,
            "only the two that were set reached SY.timer"
        );

        // Cases that cannot be read: their directory is a file.
        let blocked = std::env::temp_dir().join(format!(
            "fluxbee-task-blocked-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&blocked, b"").expect("a file");
        let unreadable = TaskAddTool {
            access: TaskToolsProvider::new(
                sy_timer.timers(),
                Arc::new(Cases::new(blocked)),
                Some(ED.to_string()),
                zone(),
                mail_origin(),
                Arc::default(),
            )
            .access,
        };
        let answer = call(&unreadable, json!({"due": due, "what": "x"})).await;
        assert_eq!(answer["error_code"], json!("cases_unavailable"), "{answer}");
        assert_eq!(answer["retryable"], json!(true));
        assert_eq!(sy_timer.requests("TIMER_SCHEDULE").len(), 2);
    }

    /// §3.3, §4: a due time that is no date and time on the ED's clock, one the clock skips, one
    /// less than a minute ahead or more than 366 days, and a `what` past its bound are refused
    /// before SY.timer is asked; an empty `what`, a missing `due` and a field the input does not
    /// have, `for` and `to` among them, are argument errors.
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
            (json!({"due": " ", "what": "x"}), INVALID_DUE),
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
            json!({"what": "x"}),
            json!({"due": good_due, "what": "x", "when": "now"}),
            json!({"due": good_due, "what": "x", "for": "Pedro"}),
            json!({"due": good_due, "what": "x", "to": "Ana"}),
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
    /// retryable, and one that fails for another reason too, not retryable. No case opens for a
    /// task that was not set.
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
            assert_eq!(sy_timer.store().open_count().unwrap(), 0, "{refuse:?}");
        }
    }

    /// §3.3, §4: the pending tasks, the soonest first, at most 50 and a line that counts the rest;
    /// a timer that is no task is neither shown nor counted, nor is a task no longer pending. A
    /// task that is a case's alarm names its case.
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
        let store = sy_timer.store();
        let case = store
            .open_case(
                &NewCase {
                    what: "the first".to_string(),
                    alarm: Some(CaseAlarm {
                        task: TaskId::parse("taaaaa").unwrap(),
                        due_ms: base,
                    }),
                    ..NewCase::default()
                },
                Utc::now().timestamp_millis(),
            )
            .unwrap()
            .unwrap();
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
            text.contains(&format!("\nWhat: task number 0\nCase: {case}\n")),
            "the soonest first, with its case: {text}"
        );
        assert!(text.contains("\nWhat: task number 49\n"));
        assert_eq!(text.matches("\nCase: ").count(), 1, "the others have none");
        assert!(!text.contains("task number 50"));
        assert!(text.ends_with("\n\n3 more pending tasks, due later, are not shown."));
        assert!(!text.contains("closed") && !text.contains("wf:"));
        let first = text.find("task number 0\n").unwrap();
        let second = text.find("task number 1\n").unwrap();
        assert!(first < second);
    }

    /// §3.3: `task_close` cancels a pending task's timer and answers the task with its outcome;
    /// its case's alarm leaves with a line in its log. Any other id, a timer of the conscious that
    /// is no task among them, is `not_found`.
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
        let store = sy_timer.store();
        let case = a_case(&store, "Pedro's quote");
        let task = TaskId::parse("t7k2qm").unwrap();
        store
            .set_alarm(
                &case,
                &task,
                due,
                &AlarmKept::default(),
                None,
                Utc::now().timestamp_millis(),
            )
            .unwrap()
            .unwrap();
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
            .ends_with(&format!("\nWhat: send Pedro the quote\nCase: {case}")));
        assert_eq!(sy_timer.state().timers[0].status, TimerStatus::Canceled);
        assert_eq!(sy_timer.requests("TIMER_CANCEL").len(), 1);
        let held = store.case(&case, CASE_LOG_KEPT).unwrap().expect("the case");
        assert!(held.alarms.is_empty(), "its alarm left");
        assert_eq!(
            held.log.last().map(|line| line.text.as_str()),
            Some("The alarm t7k2qm was closed: done: sent")
        );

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

    /// §3.3: `task_move` moves the timer alone, on the same checks as `task_add`, and its case's
    /// alarm with it, with a line in its log; a task no longer pending is `not_found`.
    #[tokio::test]
    async fn task_move_moves_only_the_timer() {
        let sy_timer = SyTimer::new();
        sy_timer.state().timers.push(timer(
            "task:t7k2qm",
            Utc::now().timestamp_millis() + 86_400_000,
            "send Pedro the quote",
        ));
        let store = sy_timer.store();
        let case = a_case(&store, "Pedro's quote");
        store
            .set_alarm(
                &case,
                &TaskId::parse("t7k2qm").unwrap(),
                Utc::now().timestamp_millis() + 86_400_000,
                &AlarmKept::default(),
                None,
                Utc::now().timestamp_millis(),
            )
            .unwrap()
            .unwrap();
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
        let template = answer["task"].as_str().unwrap();
        assert!(
            template.contains(&format!("{due} (America/Argentina/Buenos_Aires)")),
            "{template}"
        );
        assert!(template.ends_with(&format!("\nCase: {case}")), "{template}");
        let held = store.case(&case, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(held.alarms[0].due_ms, due_ms);
        assert_eq!(
            held.log.last().map(|line| line.text.clone()),
            Some(format!(
                "The alarm t7k2qm moved to {}.",
                zone().day_date_time(at(due_ms))
            ))
        );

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

    /// docs/digital-executive-v1-files.md §3: `task_add` keeps files of the turn and its message to
    /// forward beside the alarm, never in SY.timer's payload; its due turn holds them and lists
    /// them; moved in that turn, the alarm keeps them again. `forward` on a turn with no message to
    /// forward sets nothing.
    #[tokio::test]
    async fn an_alarm_keeps_the_turns_files_and_message() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let blob = fluxbee_sdk::blob::BlobConfig {
            blob_root: std::env::temp_dir().join(format!(
                "fluxbee-alarm-files-{}",
                uuid::Uuid::new_v4().simple()
            )),
            ..fluxbee_sdk::blob::BlobConfig::default()
        };
        let toolkit = fluxbee_sdk::blob::BlobToolkit::new(blob.clone()).expect("a blob store");
        let pedido = toolkit
            .put_bytes(b"%PDF-1.7 pedido", "pedido.pdf", "application/pdf")
            .expect("put");
        toolkit.promote(&pedido).expect("promote");
        let forwardable = crate::turn_origin::Forwardable {
            io: json!({"channel": "email", "message": {"id": "j1@acme.example"}})
                .as_object()
                .cloned()
                .expect("an object"),
            payload: json!({"type": "text", "content": "Mandale esto a Ana el lunes.",
                "attachments": [pedido]}),
            writer: "Juan Perez".to_string(),
        };
        let origin = TurnOrigin {
            forwardable: Some(forwardable.clone()),
            received: vec![pedido.clone()],
            ..mail_origin()
        };
        let files = Arc::new(TurnFiles::of_turn(&origin).in_blob(blob.clone()));
        let add = TaskAddTool {
            access: sy_timer.tools_with(Some(ED), zone(), origin, files),
        };
        let due = due_ahead(zone(), chrono::Duration::days(3));
        let answer = call(
            &add,
            json!({"due": due, "what": "send Ana the order", "files": ["pedido.pdf"],
                   "forward": true}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            answer["keeps"],
            json!(
                "The alarm keeps pedido.pdf and the message of Juan Perez to \
                 forward, for its turn."
            )
        );
        let case = CaseId::parse(answer["case"].as_str().unwrap()).expect("a case");
        assert!(
            sy_timer.state().timers[0].payload.get("files").is_none(),
            "SY.timer keeps the task alone"
        );
        let logged = store.case(&case, CASE_LOG_KEPT).unwrap().expect("the case");
        assert!(
            logged.log.last().is_some_and(|line| line
                .text
                .contains(", keeping pedido.pdf and the message of Juan Perez")),
            "{:?}",
            logged.log
        );

        // Due: its turn holds what the alarm kept, and reads it.
        let mut fired = sy_timer.state().timers[0].clone();
        fired.status = TimerStatus::Fired;
        fired.fire_at_utc_ms = Utc::now().timestamp_millis() - 60_000;
        sy_timer.state().timers[0] = fired.clone();
        let due_task = Task::of_timer(&fired).expect("a task");
        let now = Utc::now().timestamp_millis();
        let (gone_from, kept) = store
            .alarm_due(&due_task.id, None, now)
            .unwrap()
            .expect("an alarm of its case");
        assert_eq!(gone_from, case);
        assert_eq!(
            kept,
            AlarmKept {
                files: vec![pedido.clone()],
                forward: Some(serde_json::to_value(&forwardable).unwrap()),
            }
        );
        let mut origin = TurnOrigin {
            due_case: Some(case.clone()),
            ..TurnOrigin::of_task(&due_task)
        };
        origin.hold(kept.clone());
        assert_eq!(origin.held, vec![pedido.clone()]);
        assert_eq!(origin.forwardable.as_ref(), Some(&forwardable));
        let block = crate::turn_files::alarm_kept_prompt_block(&origin).expect("a block");
        assert!(
            block.contains("keeps files for this turn: pedido.pdf"),
            "{block}"
        );
        assert!(
            block.contains("the message of Juan Perez to forward"),
            "{block}"
        );
        // Moved in its turn, the alarm keeps them again.
        let own_turn = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), origin),
        };
        let later = due_ahead(zone(), chrono::Duration::days(4));
        let answer = call(
            &own_turn,
            json!({"task": due_task.id.as_str(), "due": later}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            store.alarm_due(&due_task.id, None, now).unwrap(),
            Some((case, kept))
        );

        // No message to forward: nothing is set.
        let add = TaskAddTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let scheduled = sy_timer.requests("TIMER_SCHEDULE").len();
        let answer = call(
            &add,
            json!({"due": due, "what": "forward it", "forward": true}),
        )
        .await;
        assert_eq!(answer["error_code"], json!("not_forwardable"), "{answer}");
        assert_eq!(sy_timer.requests("TIMER_SCHEDULE").len(), scheduled);
        let _ = std::fs::remove_dir_all(&blob.blob_root);
    }

    /// The coordinator's call (b), §3.3: in the turn a task is due in, its timer fired, `task_move`
    /// sets that task again under its id, as it was (its payload, when it was set included, with
    /// the mark), at the new time, on `task_add`'s checks, and the case it was an alarm of keeps it
    /// again; a second move in the same turn moves the new timer. A task that fired, outside its
    /// own turn, is `not_found`.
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
        // Its case, whose alarm left as the task fell due.
        let store = sy_timer.store();
        let case = a_case(&store, "Pedro's quote");
        let now = Utc::now().timestamp_millis();
        store
            .set_alarm(
                &case,
                &due_task.id,
                fired.fire_at_utc_ms,
                &AlarmKept::default(),
                None,
                now,
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            store.alarm_gone(&due_task.id, None, now).unwrap(),
            Some(case.clone())
        );
        let due = due_ahead(zone(), chrono::Duration::days(1));
        let due_ms = zone().instant_of(&due).unwrap().timestamp_millis();

        let elsewhere = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), mail_origin()),
        };
        let answer = call(&elsewhere, json!({"task": "t7k2qm", "due": due})).await;
        assert_eq!(answer["error_code"], json!(NOT_FOUND), "{answer}");
        assert!(sy_timer.requests("TIMER_SCHEDULE").is_empty());

        let origin = TurnOrigin {
            due_case: Some(case.clone()),
            ..TurnOrigin::of_task(&due_task)
        };
        let own_turn = TaskMoveTool {
            access: sy_timer.tools(Some(ED), zone(), origin.clone()),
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
        let template = answer["task"].as_str().unwrap();
        assert!(
            template.contains(&format!("{due} (America/Argentina/Buenos_Aires)")),
            "{template}"
        );
        assert!(template.ends_with(&format!("\nCase: {case}")), "{template}");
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
        let held = store.case(&case, 0).unwrap().expect("the case");
        assert_eq!(held.alarms.len(), 1, "its case keeps it again");
        assert_eq!(held.alarms[0].task, due_task.id);
        assert_eq!(held.alarms[0].due_ms, due_ms);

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
        let later_ms = zone().instant_of(&later).unwrap().timestamp_millis();
        assert_eq!(pending, [later_ms]);
        assert_eq!(
            store.case(&case, 0).unwrap().expect("the case").alarms[0].due_ms,
            later_ms
        );

        // SY.timer's limit is `limit`, as for task_add.
        let full = SyTimer::new();
        full.state().timers.push(fired);
        full.state().refuse = Some((
            "TIMER_SCHEDULE".to_string(),
            "TIMER_LIMIT_EXCEEDED".to_string(),
        ));
        let own_turn = TaskMoveTool {
            access: full.tools(Some(ED), zone(), origin),
        };
        let answer = call(&own_turn, json!({"task": "t7k2qm", "due": due})).await;
        assert_eq!(answer["error_code"], json!(LIMIT), "{answer}");
    }
}
