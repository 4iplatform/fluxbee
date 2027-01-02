//! The ED's six functions over its cases (docs/digital-executive-v1-cases.md §3.2): `case_open`,
//! `case_write`, `case_tell`, `case_note`, `case_read` and `case_close`, over the conscious's own
//! registry (`crate::cases`); and what a turn reads of its cases (§3.1, `cases_turn_block`).
//!
//! - **Offered like the tasks:** to a node whose config names the person it speaks as, a Digital
//!   Executive's conscious, made per turn with the ED its runtime confirms then, the ED's zone and
//!   the turn's origin (`TurnOrigin`, never the model's). While identity does not confirm the ED
//!   they answer `not_confirmed`.
//! - **A case is named by its id,** `c4m2xa`, as the turn's blocks write it.
//! - **Writing now** (§3.3): `case_write` and `case_tell` send in the turn, through the runtime's
//!   `Outbox`, as a turn's answer goes. The text is the message as it goes: a first message follows
//!   its channel's rule, which its IO keeps (on mail, its first line is `Subject: …`).
//! - **Whom `case_write` writes to** is found as `crate::write_first` finds them: a name registered
//!   with one, or an address; one nobody registered goes only if it is written in the message the
//!   ED answers. The conversation is opened through one of the ED's own connections: the medium
//!   the model names in `channel`, else the turn's conversation's, then the ED's others while one
//!   has no address of the person (docs/digital-executive-v1-writes-first.md §2.6).
//! - **A tool given no case opens one** (§9.1): in this conversation, for its person, and says so.
//! - **A closed case opens again** (§2.3) with a message to someone for it or a task in it, and the
//!   tool says so. A turn shows the closed cases its message may go on with.
//! - **Each call writes once,** after what it sends: a message that went and was not recorded says
//!   so (`not_recorded`), with an ERROR, and is never sent again by itself.
//! - **A message carries files of the turn** (docs/digital-executive-v1-files.md §2), named in
//!   `files` (`TurnFiles`): one the ED made or a capability returned, which then leaves the turn's
//!   answer; one of the message it answers; one its alarm kept.
//! - **Between the EDs of one legal entity** (docs/digital-executive-v1-layer-3.md, step 3):
//!   `case_write` and `case_tell` to an ED of it go by the internal path, a message between EDs
//!   (`crate::between_eds`), counted in its matter; `case_pass` passes a case's problem to its
//!   owner in the structure, an ED or a person, with its history.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fluxbee_sdk::identity::{IdentityDirectory, IlkAliases};
use fluxbee_sdk::payload::TextV1Payload;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::between_eds::{
    case_thread, conscious_of, internal_conversation, is_internal, matter_count_fact, pass_history,
    BetweenEds, BetweenEdsKind, Pass, PassContact, TurnCopies, PASS_LOG_LINES,
};
use crate::capabilities::CapabilityConversation;
use crate::cases::{
    Case, CaseAuthor, CaseCloser, CaseConversation, CaseId, CaseJoin, CaseJoining, CaseParty,
    CasePerson, CaseRef, CaseReference, CaseRefusal, CaseRole, CaseStore, CaseStoreError,
    CaseSummary, Cases, ExpiredCase, NewCase, CASE_CLOSED_KEPT_DAYS, CASE_CONVERSATIONS_MAX,
    CASE_IDLE_DAYS, CASE_LINE_MAX_CHARS, CASE_LOG_SHOWN, CASE_PEOPLE_MAX, CASE_WHAT_MAX_CHARS,
    OPEN_CASES_MAX,
};
use crate::ed_time::EdZone;
use crate::function_calling::{
    AgentTool, FunctionToolProvider, FunctionToolRegistry, ToolCard, ToolErrorCode,
};
use crate::no_answer::TurnAnswer;
use crate::org_chart::{OrgChart, OrgChartRead, OrgChartSource, Person};
use crate::runtime::Outbox;
use crate::tasks::{one_line, TaskId};
use crate::tasks_tools::{
    arguments, not_confirmed_error, tool_error, within, TaskTimers, NOT_CONFIRMED, TOO_LONG,
};
use crate::text_payload::{build_text_response_with_options, TextResponseOptions};
use crate::turn_files::{files_errors, files_input, NamedFiles, TurnFiles};
use crate::turn_origin::TurnOrigin;
use crate::write_first::{
    connections_of, mailbox_of, name_matches, no_address_of, no_connection, open_conversation,
    resolve_to, words_of, write_order, Connection, Recipient, ToRefused, MAIL_CHANNEL, NOT_OPENED,
    NOT_REGISTERED, NO_CHANNEL, NO_SUCH_PERSON, SEVERAL_PEOPLE, TO_PEOPLE_NAMED,
};
use crate::{AiSdkError, Result};

/// The tools' names.
pub const CASE_OPEN_TOOL: &str = "case_open";
pub const CASE_WRITE_TOOL: &str = "case_write";
pub const CASE_TELL_TOOL: &str = "case_tell";
pub const CASE_NOTE_TOOL: &str = "case_note";
pub const CASE_READ_TOOL: &str = "case_read";
pub const CASE_CLOSE_TOOL: &str = "case_close";
pub const CASE_PASS_TOOL: &str = "case_pass";

/// The cases a turn shows whole (§3.1): those of its conversation first, then the person's in
/// other conversations; a due task's case besides.
pub const CASES_TURN_WHOLE: usize = 3;

/// The other open cases a turn's map shows, one line each, the soonest alarm first (§3.1).
pub const CASES_MAP_SHOWN: usize = 10;

/// The closed cases a turn shows, one line each: those its message may go on with (§3.1).
pub const CASES_CLOSED_SHOWN: usize = 10;

/// What a turn's case blocks take together (§2.5), as the capabilities' block (A-479): what does not
/// fit is named by id, for `case_read`.
pub const CASES_BLOCK_MAX_BYTES: usize = 8 * 1024;

/// The lines of a case's log `case_read` gives, its last.
pub const CASE_READ_LINES: usize = 50;

/// `case_write`'s `to` and `case_tell`'s `whom`, in characters: a name or an address.
pub const CASE_TO_MAX_CHARS: usize = 200;

/// `case_write`'s `channel`, in characters: a medium's name, as identity names it.
pub const CASE_CHANNEL_MAX_CHARS: usize = 40;

/// A message `case_write` or `case_tell` sends, in characters: it goes in one message, never past
/// the frame's 64 KiB.
pub const CASE_TEXT_MAX_CHARS: usize = 10_000;

/// The same person's other open cases `case_open` answers.
pub const CASE_SAME_PERSON_SHOWN: usize = 5;

/// What a line of the map shows of what a case is about, in characters; and a closed case's, of
/// what came of it.
const MAP_WHAT_CHARS: usize = 120;

/// The people asked for a closed case its line names; the rest are counted.
const CLOSED_ASKED_SHOWN: usize = 3;

/// What heads the map, under its first line (A-486, the cases' §0): a case is told only to its own
/// people.
const TOLD_TO_ITS_PEOPLE: &str =
    "Each is told only to its own people: whom it is for and whom you \
    asked. Never name one, nor what it is about, to anyone else, not even someone of the same \
    company. When you are not sure the person writing is one of them, do not bring it up: ask what \
    they write about.";

/// What the map adds when the turn's person is in none of its cases (A-486).
const IN_NONE_OF_THEM: &str = "The person writing is in none of them.";

/// What a map's line ends with when the turn's person is in its case, or when the case holds the
/// turn's conversation (A-486).
const WITH_THE_PERSON_WRITING: &str = " · with the person writing";
const THIS_CONVERSATIONS: &str = " · this conversation's";

/// What heads a turn's closed cases (§3.1).
const CLOSED_HEADING: &str = "Closed cases, this conversation's first, then its person's. If this \
    message goes on with one, use its id: writing to someone of it (case_tell), or a task in it \
    (task_add), opens it again.";

/// What the tools name their refusals with (their cards' `errors`), beside the store's
/// (`CaseRefusal::code`) and those of the person `case_write` finds (`crate::write_first`).
const CASES_UNAVAILABLE: &str = "cases_unavailable";
const WHAT_MISSING: &str = "what_missing";
const NOT_IN_CASE: &str = "not_in_case";
const THIS_CONVERSATION: &str = "this_conversation";
const IN_CONVERSATION: &str = "in_conversation";
const NOT_SENT: &str = "not_sent";
const NOT_RECORDED: &str = "not_recorded";
const NOT_FORWARDABLE: &str = "not_forwardable";
const TOO_MANY_CASES: &str = "too_many_cases";
const CASE_FULL: &str = "case_full";
const NO_SUCH_CASE: &str = "no_such_case";
const CASE_CLOSED: &str = "case_closed";
const NO_LEGAL_ENTITY: &str = "no_legal_entity";
const NOT_A_MEMBER: &str = "not_a_member";
const TO_ITSELF: &str = "to_itself";
const PASSED_BY: &str = "passed_by";
const NO_CONTACT: &str = "no_contact";

const PASS_SUMMARY: &str = "Pass a case's problem to its owner in your legal entity, who takes \
    over its contact.";
const PASS_WHEN: &str = "When a case is not yours by the structure (org_chart says whose): its \
    owner takes it and its contact. To ask and keep the case, case_write. A new message of a case \
    you passed goes on with it again.";
const PASS_TO_LIMIT: &str = "`to`: a member of your legal entity, by name: an ED by the internal \
    path, a person by mail, with the case's log and conversation. Never yourself, nor whoever \
    passed it to you.";
const PASS_SEVERAL_MEANING: &str = "Several members are `to`: write the full name.";
const PASS_CLOSES_LIMIT: &str = "The case closes as passed. Then introduce them as the answer \
    says: on mail, what you send the contact in that conversation goes with the owner in copy.";
const WHY_INPUT: &str = "What the new owner needs to know, in a few lines.";
const PASS_RETURNS: &str =
    "`{status: \"ok\", case, to, sent, introduce}`: whom it went to, and how \
    to introduce them to the contact now.";
const NO_LEGAL_ENTITY_MEANING: &str = "Your tenant has no legal entity, its structure has not \
    reached you, or you hold no position in it: there is nobody to pass it to.";
const NOT_A_MEMBER_MEANING: &str = "Nobody of your legal entity's structure is `to`: org_chart \
    says who handles what.";
const TO_ITSELF_MEANING: &str = "`to` is you: the case is yours already.";
const PASSED_BY_MEANING: &str = "`to` passed this case to you: never send it back. Solve it, pass \
    it to its owner, or escalate to your boss.";
const NO_CONTACT_MEANING: &str = "The case is for no one but you: there is no contact to pass.";

/// When a message gets the tools: as the tasks.
const CASES_PRESENT_WHEN: &str = "the agent's config names the person it speaks as \
    (`speaks_as`), a Digital Executive's conscious; it reaches its cases only while identity \
    confirms that person";

/// What an input naming a case says (`task_add`'s too).
pub(crate) const CASE_INPUT: &str = "The case's id, as your turn writes it: `c4m2xa`.";

const OPEN_SUMMARY: &str =
    "Open a case: work you carry for someone, with its people, conversations, log and alarms.";

const OPEN_WHEN: &str = "When someone asks for something that outlasts this answer: asking \
    someone else, a wait, a reminder. One case per thing: if one of your cases is it already, open \
    or closed, use that one. case_write and task_add open one by themselves when given no case.";

const OPEN_FOR_LIMIT: &str = "It opens in this conversation, for its person; on a turn with no \
    person, it is your own.";

const OPEN_RETURNS: &str = "`{status: \"ok\", case, opened, same_person?}`: its id, and this \
    person's other open cases: if one is the same thing, close this one.";

const WRITE_SUMMARY: &str = "Write to someone new for a case: open a conversation with them and \
    send your message now.";

const WRITE_WHEN: &str = "When someone asks you to write to a person, or you must write first. \
    It goes now; their answer comes in its own conversation, which the case shows you. To write \
    again to someone the case has, open or closed, use case_tell.";

const WRITE_TEXT_LIMIT: &str = "`text` is the message as it goes: on mail, its first line is \
    `Subject: …`, then a blank line and the body.";

const WRITE_TO_LIMIT: &str = "`to` is a name or an address: a name finds the case's people, \
    else people known by one. An unregistered address goes only if written in the message you \
    answer.";

const WRITE_CASE_LIMIT: &str = "`case` is the case it is for. Without it, a case about `what` \
    opens in this conversation, for its person: the answer says so.";

const WRITE_IO_LIMIT: &str = "It goes by one of your own channels: `channel`, else this \
    conversation's first.";

const WRITE_RETURNS: &str =
    "`{status: \"ok\", case, to, sent, opened?, reopened?}`: its case, whom it went to, and the \
    case it opened, or opened again.";

const TELL_SUMMARY: &str =
    "Write now to someone of a case, in the conversation the case has with them.";

const TELL_WHEN: &str = "To tell someone of a case what came of it, or ask them again, from \
    another conversation. Never for this conversation's person: your answer goes to them, except on \
    a notice.";

const TELL_WHOM_LIMIT: &str = "`whom` is one of its people, by name, as the case's block names \
    them.";

const TELL_TEXT_LIMIT: &str = "`text` is the message as it goes. Where they have not written yet, \
    it is a first message again: on mail, its first line is `Subject: …`.";

const TELL_CLOSED_LIMIT: &str = "A closed case opens again with it: close it once that is done.";

const WRITE_FORWARD_LIMIT: &str =
    "`forward` only when the writer of the message you answer asks for it.";

const TELL_FORWARD_LIMIT: &str = "`forward` sends them the message you are answering, with its \
    files: when what it says or carries is theirs to have.";

const WRITE_FORWARD_INPUT: &str = "true: the message you are answering goes too, whole, with its \
    files, below your text. On mail, leave out the `Subject:` line: it goes as `Fwd: ` and that \
    message's subject.";

const TELL_FORWARD_INPUT: &str = "true: the message you are answering goes too, whole, with its \
    files, below your text, in their conversation.";

const NOT_FORWARDABLE_MEANING: &str = "Your turn has no person's message to forward: a \
    capability's result, a notice, a bounce, a machine's mail, or a task's turn whose alarm keeps \
    none. Nothing was done: leave out `forward`, and say in your text what they need.";

const FILES_INPUT: &str = "Files of your turn that go with it, by name: one you made in it \
    (generate_*_artifact), one of the message you answer, one your alarm keeps, or one a \
    capability returned (ask_capability). One you made or a capability returned, sent so, leaves \
    your reply.";

/// The most bytes of a forwarded message's text that go inline beside the ED's message; past them,
/// by its blob, as a turn's long text goes (docs/digital-executive-v1-forwards.md §2).
const FORWARD_INLINE_MAX_BYTES: usize = 16 * 1024;

const TELL_RETURNS: &str = "`{status: \"ok\", case, to, sent, reopened?}`: whom it went to, and \
    where; `reopened` when the case was closed.";

const NOTE_SUMMARY: &str = "Add a line of your own to a case's log.";

const NOTE_WHEN: &str = "When something about the case will matter later: what someone said or \
    promised, a fact. The software logs what it does: who wrote, its alarms, when it closed.";

const NOTE_RETURNS: &str = "`{status: \"ok\", case}`: the line is in its log.";

const READ_SUMMARY: &str = "Read a case whole: its people, conversations, alarms and log.";

const READ_WHEN: &str = "When your turn names a case without showing it whole, or you need more \
    of its log. What you read of a case is for its own people alone.";

const READ_RETURNS: &str = "`{status: \"ok\", case, text}`: the case, whole.";

const CLOSE_SUMMARY: &str = "Close a case with what came of it; its pending tasks are canceled.";

/// A case that cannot be done as it was asked ends as any other: its result goes back to whom it
/// is for, and the case closes, with its alarms (decided 2026-12-27, FINDINGS A-553). Their next
/// message does not open it: its turn shows it closed (`CLOSED_HEADING`), and the ED's next write
/// in it opens it again (docs/digital-executive-v1-cases.md §2.3).
const CLOSE_WHEN: &str = "When the case is done, dropped, or cannot be done as it was asked: \
    after you told whom it is for what came of it. If they write back, that turn shows you the \
    closed case, to go on with it.";

const CLOSE_RETURNS: &str = "`{status: \"ok\", case, outcome, canceled, not_canceled?}`: its \
    tasks canceled, and those SY.timer did not cancel.";

const WHAT_INPUT: &str = "What it is about, with what you will need: `whether Carlos can deliver \
    on the 15th`.";

const WRITE_WHAT_INPUT: &str = "With no `case`: what the case it opens is about.";

const TO_INPUT: &str = "Whom to write to, as you know them: a name or an address.";

const WRITE_TO_INPUT: &str =
    "Whom to write to, as you know them: a name, or a mail address, which goes by mail.";

const CHANNEL_INPUT: &str = "One of your channels, by its name as your turn lists them: it goes \
    by that one alone. Without it, by this conversation's channel, then by another of yours where \
    that one has no address of the person; the answer says which. Off mail a first `Subject:` \
    line is left out. An ED of your legal entity is reached by the internal path, whatever it \
    says.";

const TEXT_INPUT: &str = "The message, as it goes.";

const WHOM_INPUT: &str = "Whom of the case: a name or an address, as its block names them.";

const LINE_INPUT: &str = "One line: `Carlos asked for the drawings first`.";

const OUTCOME_INPUT: &str = "What came of it: `Carlos delivers on the 15th; Juan told`.";

const CASES_UNAVAILABLE_MEANING: &str = "Your cases could not be read or written: nothing was \
    done. `retryable` says whether trying again may help.";

const NO_SUCH_CASE_MEANING: &str = "No case of yours has that id: your turn shows your open cases.";

const CASE_CLOSED_MEANING: &str = "That case is closed already: writing to someone of it \
    (case_tell), or a task in it (task_add), opens it again.";

const WHAT_MISSING_MEANING: &str =
    "With no `case` a new case opens: write in `what` what it is about.";

const NOT_IN_CASE_MEANING: &str = "No one of the case is `whom`, or the case has no conversation \
    with them that takes an answer: case_write writes to them in a new one.";

const TELL_SEVERAL_MEANING: &str = "Several people of the case are `whom`: write the whole name \
    of the one you mean, as the case's block names them.";

const THIS_CONVERSATION_MEANING: &str = "`whom` is this conversation's person, whom your answer \
    goes to: write it there.";

const IN_CONVERSATION_MEANING: &str = "The case named already has a conversation with `to` by \
    a channel it would go by: nothing was sent. case_tell writes to them there.";

const WRITE_THIS_CONVERSATION_MEANING: &str = "It would go to this conversation's person in \
    this conversation: nothing was sent. Your answer goes to them: write it there.";

const NOT_SENT_MEANING: &str = "It did not go, and nothing was recorded. `retryable` says whether \
    trying again may help.";

const NOT_RECORDED_MEANING: &str = "It went, but the case did not record it: never send it again.";

const CASES_TOO_LONG_MEANING: &str = "A text is past its bound: the message names which. Shorten \
    it.";

const NO_CHANNEL_MEANING: &str = "You have no connection of your own for it: none that writes \
    first, or none of the channel in `channel`. The message names those you have.";

const NOT_REGISTERED_MEANING: &str = "Nobody registered the address in `to`, and it is not \
    written in the message you answer: ask for it to be written there. Or no channel tried has \
    an address of the person in `to`: the message names them.";

const NO_SUCH_PERSON_MEANING: &str = "Nobody you can write to has the name in `to` (a name finds \
    only people known by one), or `to` is no address one writes to, yours among them.";

const NOT_OPENED_MEANING: &str = "Your mailbox did not open the conversation, or did not answer: \
    nothing was sent. `retryable` says whether trying again may help.";

const WRITE_NOT_OPENED_MEANING: &str = "Your connection did not open the conversation, or did not \
    answer: nothing was sent. `retryable` says whether trying again may help.";

fn write_several_meaning() -> String {
    format!(
        "Several people have the name in `to`: the message names up to {TO_PEOPLE_NAMED}, each \
         with their place in the legal entity when they hold one. Write `to` with the whole name \
         of the one you mean, or with their address as you read it in a message, or ask which one."
    )
}

fn too_many_cases_meaning() -> String {
    format!("You keep {OPEN_CASES_MAX} open cases: close the ones that are done first.")
}

fn case_full_meaning() -> String {
    format!(
        "The case holds {CASE_PEOPLE_MAX} people or {CASE_CONVERSATIONS_MAX} conversations \
         already."
    )
}

pub(crate) fn cases_unavailable_error() -> ToolErrorCode {
    ToolErrorCode::new(CASES_UNAVAILABLE, CASES_UNAVAILABLE_MEANING)
}

pub(crate) fn no_such_case_error() -> ToolErrorCode {
    ToolErrorCode::new(NO_SUCH_CASE, NO_SUCH_CASE_MEANING)
}

fn case_closed_error() -> ToolErrorCode {
    ToolErrorCode::new(CASE_CLOSED, CASE_CLOSED_MEANING)
}

pub(crate) fn too_many_cases_error() -> ToolErrorCode {
    ToolErrorCode::new(TOO_MANY_CASES, too_many_cases_meaning())
}

fn cases_too_long_error() -> ToolErrorCode {
    ToolErrorCode::new(TOO_LONG, CASES_TOO_LONG_MEANING)
}

/// The instant `ms` names.
fn at(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default()
}

/// A store's refusal, as `tool` answers it: its code and its words, with the field, its length and
/// its bound for a text too long.
pub(crate) fn refusal_error(tool: &str, refusal: &CaseRefusal) -> Value {
    let mut error = tool_error(tool, refusal.code(), &refusal.message(), false);
    if let CaseRefusal::TooLong { field, chars, max } = refusal {
        error["field"] = json!(field);
        error["chars"] = json!(chars);
        error["bound"] = json!(max);
    }
    error
}

/// A store that failed, as `tool` answers it: `cases_unavailable`, which trying again may help
/// unless the file holds what this node cannot read.
pub(crate) fn store_error(tool: &str, err: &CaseStoreError) -> Value {
    tool_error(
        tool,
        CASES_UNAVAILABLE,
        &format!("your cases could not be read or written: {err}. Nothing was done."),
        matches!(err, CaseStoreError::Sqlite(_) | CaseStoreError::Io(_)),
    )
}

/// The case `named` names, as the model wrote its id, for new work in it, whole with no log. A closed
/// one opens again with that work (§2.3), so it needs room among the open ones. Or the refusal:
/// `no_such_case`, `too_many_cases`, or `cases_unavailable`.
fn case_to_work_in(tool: &str, store: &CaseStore, named: &str) -> std::result::Result<Case, Value> {
    let refused = |refusal: CaseRefusal| {
        let mut error = refusal_error(tool, &refusal);
        error["case"] = json!(named.trim());
        error
    };
    let Some(id) = CaseId::parse(named) else {
        return Err(refused(CaseRefusal::NoSuchCase));
    };
    match store.case(&id, 0) {
        Ok(Some(case)) if case.closed.is_none() => Ok(case),
        Ok(Some(case)) => room_for_a_case(tool, store).map(|()| case),
        Ok(None) => Err(refused(CaseRefusal::NoSuchCase)),
        Err(err) => Err(store_error(tool, &err)),
    }
}

/// The id of the case `named` names, for a task in it (`case_to_work_in`).
pub(crate) fn case_named(
    tool: &str,
    store: &CaseStore,
    named: &str,
) -> std::result::Result<CaseId, Value> {
    case_to_work_in(tool, store, named).map(|case| case.id)
}

/// Whether one more case opens, or opens again (§2.5): `too_many_cases` past `OPEN_CASES_MAX`.
pub(crate) fn room_for_a_case(tool: &str, store: &CaseStore) -> std::result::Result<(), Value> {
    match store.open_count() {
        Ok(open) if open < OPEN_CASES_MAX => Ok(()),
        Ok(_) => Err(refusal_error(tool, &CaseRefusal::TooManyCases)),
        Err(err) => Err(store_error(tool, &err)),
    }
}

/// Identity's directory, read now; an empty one, with a WARN, when it cannot be read: a case then
/// names its person by ILK.
pub(crate) fn read_directory(timers: &TaskTimers) -> IdentityDirectory {
    timers.directory().unwrap_or_else(|err| {
        tracing::warn!(
            node_name = %timers.node_name(),
            error = %err,
            "identity's entries could not be read: a case names its person by ILK"
        );
        IdentityDirectory::default()
    })
}

/// The person `ilk`'s name, as identity holds it, when it holds one.
fn person_name(directory: &IdentityDirectory, ilk: &str) -> Option<String> {
    directory
        .ilk(ilk)?
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

/// How a case names the person `ilk` (§2.1; docs/ich-and-identifiers-v1.md §6.3): by name alone,
/// `Juan Perez`, never with an address. Identity's name; else `shown`, the name their medium showed
/// in their message, which an IO node makes of the address for a writer whose medium shows none;
/// their ILK only when there is neither. No identifier of theirs is read (§3.4).
pub(crate) fn person_label(
    directory: &IdentityDirectory,
    ilk: &str,
    shown: Option<&str>,
) -> String {
    person_name(directory, ilk)
        .or_else(|| {
            shown
                .map(str::trim)
                .filter(|shown| !shown.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| ilk.to_string())
}

/// The name an address gives when nothing else does: its part before the `@`, as an IO node names
/// a writer whose medium shows no name (docs/ich-and-identifiers-v1.md §6.3). None for an address
/// with no `@`.
pub(crate) fn name_part(address: &str) -> Option<String> {
    address
        .trim()
        .split_once('@')
        .map(|(local, _)| local.trim())
        .filter(|local| !local.is_empty())
        .map(str::to_string)
}

/// Whether `node` is an IO's (`IO.<name>@<hive>`): only an IO's conversation joins a case, as only
/// one carries a capability's result.
fn is_io_node(node: &str) -> bool {
    let node = node.trim();
    node.starts_with("IO.") && node.contains('@')
}

/// The case a tool given none opens (§9.1): about `what`, in the turn's conversation, for its
/// person, named from identity's `directory`; of the ED's own on a turn with no conversation of an
/// IO. With the label of whom it is for.
pub(crate) fn turn_case(
    directory: &IdentityDirectory,
    origin: &TurnOrigin,
    what: &str,
) -> (NewCase, Option<String>) {
    let mut new = NewCase {
        what: what.to_string(),
        ..NewCase::default()
    };
    // A message between EDs brings its case, the parent of any case its turn opens (§4.3); a pass's
    // case is for its contact, passed by the ED that sent it (docs/digital-executive-v1-layer-3.md,
    // step 3).
    if let Some(between) = &origin.between {
        new.asked_within = Some(between.case.clone());
        if let Some(pass) = &between.between.pass {
            let contact = &pass.contact;
            // By name alone: the name the pass brings, when identity has none here.
            let label = person_label(directory, &contact.ilk, contact.name.as_deref());
            new.people.push(CasePerson {
                ilk: contact.ilk.clone(),
                role: CaseRole::For,
                label: label.clone(),
            });
            new.passed_by = Some(CaseParty {
                ilk: between.from_ed.clone(),
                label: person_label(directory, &between.from_ed, None),
            });
            return (new, Some(label));
        }
    }
    let Some(conversation) = origin
        .conversation
        .as_ref()
        .filter(|conversation| is_io_node(&conversation.io_node) || is_internal(conversation))
    else {
        return (new, None);
    };
    new.conversations.push(CaseConversation {
        conversation: conversation.clone(),
        joined: CaseJoin::AskedIn,
    });
    let Some(ilk) = conversation
        .person_ilk
        .as_deref()
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty())
    else {
        return (new, None);
    };
    // The name their medium showed is the turn's writer's: on a turn of the conversation's person.
    let label = person_label(directory, ilk, origin.shown_name.as_deref());
    new.people.push(CasePerson {
        ilk: ilk.to_string(),
        role: CaseRole::For,
        label: label.clone(),
    });
    (new, Some(label))
}

/// Whether `conversation` is with the person `ilk` on a channel: an IO's, not the internal path
/// between EDs. The same person by `people`: a case keeps the ILK it was opened under
/// (docs/ich-and-identifiers-v1.md §8.4).
fn is_with(conversation: &CapabilityConversation, ilk: &str, people: &IlkAliases) -> bool {
    !is_internal(conversation)
        && conversation
            .person_ilk
            .as_deref()
            .is_some_and(|person| people.same_person(person, ilk))
}

/// How a tool's answer says it opened a case.
pub(crate) fn opened_sentence(id: &CaseId, for_label: Option<&str>) -> String {
    match for_label {
        Some(label) => format!("Case {id} opened, for {label}, in this conversation."),
        None => format!("Case {id} opened, of your own."),
    }
}

/// How a tool's answer says the closed case it worked in is open again (§2.3).
pub(crate) fn reopened_sentence(id: &CaseId) -> String {
    format!("Case {id} was closed: it is open again. Close it once this is done.")
}

/// Where a case already talks with someone `case_write` is asked to write to, by the medium the
/// message would go by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Talking {
    /// In a conversation that takes an answer, where `case_tell` writes.
    InTheCase,
    /// In the conversation the turn's answer goes to.
    Here,
}

/// Whether `case` already talks by the medium `channel` with the person `same` tells, and where:
/// in a conversation that takes an answer, which `case_tell` writes in, else in the one the turn's
/// answer goes to (`answered`, its thread). `case_write` then opens no other by that medium
/// (decided 2026-12-22, FINDINGS A-530; by medium since 2026-12-29): one more would part one
/// matter with one person in two threads, as a passed case's new owner did. None when the case has
/// no such conversation: one that takes no answer (a machine's mail) leaves `case_write` the only
/// way, as `case_tell`'s `not_in_case` says, and one by another medium does not count: `case_write`
/// asks it of every medium its message may go by, the one the model names, which it asks for
/// apart, or with none named all of the ED's.
fn talking_by(
    case: &Case,
    channel: &str,
    answered: Option<&str>,
    same: impl Fn(&str) -> bool,
) -> Option<Talking> {
    let mut here = false;
    for entry in &case.conversations {
        let theirs = &entry.conversation;
        let by_it = theirs
            .channel
            .as_deref()
            .is_some_and(|held| held.trim().eq_ignore_ascii_case(channel.trim()));
        if !by_it || !theirs.person_ilk.as_deref().is_some_and(&same) {
            continue;
        }
        if Some(theirs.thread_id.as_str()) == answered {
            here = true;
        } else if theirs.takes_answer {
            return Some(Talking::InTheCase);
        }
    }
    here.then_some(Talking::Here)
}

/// A conversation's channel, as a case's lines name it.
fn channel_of(conversation: &CapabilityConversation) -> &str {
    conversation
        .channel
        .as_deref()
        .map(str::trim)
        .filter(|channel| !channel.is_empty())
        .unwrap_or("its channel")
}

/// `text`, a first message, as it goes by `channel` (docs/digital-executive-v1-writes-first.md
/// §2.6): by mail as it is, its first line the subject, which its IO keeps; by any other medium
/// without a first `Subject: …` line, mail's alone, nor the blank lines after it. A text that is a
/// subject line and nothing else goes as its words.
fn text_by(text: &str, channel: &str) -> String {
    const SUBJECT: &str = "subject:";
    if channel.trim().eq_ignore_ascii_case(MAIL_CHANNEL) {
        return text.to_string();
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    let first = first.trim();
    let Some(subject) = first
        .get(..SUBJECT.len())
        .filter(|head| head.eq_ignore_ascii_case(SUBJECT))
        .map(|_| first[SUBJECT.len()..].trim())
    else {
        return text.to_string();
    };
    match (rest.trim(), subject) {
        ("", "") => text.to_string(),
        ("", subject) => subject.to_string(),
        (body, _) => body.to_string(),
    }
}

/// How a `case_write`'s answer says the medium its message went by, and those tried before it that
/// have no address of the person: ` by slack`, ` by email (your slack connection has no address
/// of theirs)`.
fn went_by(channel: &str, without: &[String]) -> String {
    match without {
        [] => format!(" by {channel}"),
        [one] => format!(" by {channel} (your {one} connection has no address of theirs)"),
        several => format!(
            " by {channel} (your {} connections have no address of theirs)",
            several.join(", ")
        ),
    }
}

/// Where a case's person is talked with, as its block says it: in the turn's conversation `here`,
/// in theirs, in several, or in none.
fn where_person(
    case: &Case,
    person: &CasePerson,
    here: Option<&str>,
    people: &IlkAliases,
) -> String {
    let theirs = case
        .conversations
        .iter()
        .filter(|entry| {
            entry
                .conversation
                .person_ilk
                .as_deref()
                .is_some_and(|ilk| people.same_person(ilk, &person.ilk))
        })
        .collect::<Vec<_>>();
    if theirs
        .iter()
        .any(|entry| Some(entry.conversation.thread_id.as_str()) == here)
    {
        return ", in this conversation".to_string();
    }
    match theirs.as_slice() {
        [] => ", with no conversation".to_string(),
        [one] => format!(
            ", in their conversation ({})",
            channel_of(&one.conversation)
        ),
        [first, ..] => format!(
            ", in {} conversations ({})",
            theirs.len(),
            channel_of(&first.conversation)
        ),
    }
}

/// A case, whole, as a turn and `case_read` show it, its times in `zone`, `here` the turn's
/// thread:
///
/// ```text
/// Case c4m2xa · open since Thu 2026-12-10 10:30 (America/Argentina/Buenos_Aires)
/// What: whether Carlos can deliver on the 15th
/// For: Juan Perez, in this conversation
/// Asked: Carlos Medina, in their conversation (email)
/// Alarms: t7k2qm due Fri 2026-12-11 10:30
/// Log, its last 2 lines:
/// - Thu 2026-12-10 10:31 · You wrote to Carlos Medina, in a new conversation (email).
/// - Thu 2026-12-10 10:31 · The alarm t7k2qm was set, due Fri 2026-12-11 10:30: tell Juan.
/// ```
pub fn render_case(case: &Case, zone: EdZone, here: Option<&str>, people: &IlkAliases) -> String {
    let mut lines = Vec::new();
    lines.push(match &case.closed {
        None => format!(
            "Case {} · open since {} ({})",
            case.id,
            zone.day_date_time(at(case.opened_at_ms)),
            zone.name()
        ),
        Some(closed) => format!(
            "Case {} · opened {} · closed {} ({}), by {}: {}",
            case.id,
            zone.day_date_time(at(case.opened_at_ms)),
            zone.day_date_time(at(closed.at_ms)),
            zone.name(),
            match closed.by {
                CaseCloser::Ed => "you",
                CaseCloser::Cap => "the software",
            },
            closed.outcome
        ),
    });
    lines.push(format!("What: {}", case.what));
    if let Some(by) = &case.passed_by {
        lines.push(format!(
            "Passed to you by: {}. Never send it back to them.",
            by.label
        ));
    }
    if let Some(to) = &case.passed_to {
        lines.push(format!(
            "Passed by you to: {}. A new message of its contact goes on to them (case_pass).",
            to.label
        ));
    }
    let mut for_anyone = false;
    for person in &case.people {
        let role = match person.role {
            CaseRole::For => {
                for_anyone = true;
                "For"
            }
            CaseRole::Asked => "Asked",
        };
        lines.push(format!(
            "{role}: {}{}",
            person.label,
            where_person(case, person, here, people)
        ));
    }
    if !for_anyone {
        lines.insert(2, "For: you, a case of your own".to_string());
    }
    lines.push(if case.alarms.is_empty() {
        "Alarms: none".to_string()
    } else {
        format!(
            "Alarms: {}",
            case.alarms
                .iter()
                .map(|alarm| format!(
                    "{} due {}",
                    alarm.task,
                    zone.day_date_time(at(alarm.due_ms))
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    if case.log.is_empty() {
        lines.push("Log: empty".to_string());
    } else {
        lines.push(if case.log_kept > case.log.len() {
            format!(
                "Log, its last {} lines of {}:",
                case.log.len(),
                case.log_kept
            )
        } else {
            format!("Log, its last {} lines:", case.log.len())
        });
        for line in &case.log {
            let text = match line.author {
                CaseAuthor::Ed => format!("Your note: {}", line.text),
                CaseAuthor::Software => line.text.clone(),
            };
            lines.push(format!("- {} · {text}", zone.day_date_time(at(line.at_ms))));
        }
    }
    lines.join("\n")
}

/// `text` cut at `max` characters, with `…` where it was cut.
fn shortened(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut = text.chars().take(max).collect::<String>();
    cut.push('…');
    cut
}

/// A case in one line, as the map and `case_open`'s `same_person` write it:
/// `- c4m2xa · whether Carlos can deliver… · for Juan Perez · alarm Fri
/// 2026-12-11 10:30`.
fn case_line(
    id: &CaseId,
    what: &str,
    for_label: Option<&str>,
    next_alarm: Option<i64>,
    zone: EdZone,
) -> String {
    format!(
        "- {id} · {} · {} · {}",
        shortened(what, MAP_WHAT_CHARS),
        match for_label {
            Some(label) => format!("for {label}"),
            None => "your own".to_string(),
        },
        match next_alarm {
            Some(due_ms) => format!("alarm {}", zone.day_date_time(at(due_ms))),
            None => "no alarm".to_string(),
        }
    )
}

fn summary_line(summary: &CaseSummary, zone: EdZone) -> String {
    case_line(
        &summary.id,
        &summary.what,
        summary.for_label.as_deref(),
        summary.next_alarm.as_ref().map(|alarm| alarm.due_ms),
        zone,
    )
}

fn whole_case_line(case: &Case, zone: EdZone) -> String {
    let for_label = case
        .people
        .iter()
        .find(|person| person.role == CaseRole::For)
        .map(|person| person.label.as_str());
    case_line(
        &case.id,
        &case.what,
        for_label,
        case.alarms.first().map(|alarm| alarm.due_ms),
        zone,
    )
}

/// A closed case in one line, as a turn shows it (§3.1): `- c4m2xa · whether Carlos can deliver… ·
/// for Juan Perez · asked Carlos Medina · closed Thu
/// 2026-12-10 10:45: Carlos delivers on the 15th; Juan told`.
fn closed_line(case: &Case, zone: EdZone) -> String {
    let of = |role: CaseRole| {
        case.people
            .iter()
            .filter(|person| person.role == role)
            .map(|person| person.label.as_str())
            .collect::<Vec<_>>()
    };
    let mut line = format!(
        "- {} · {} · {}",
        case.id,
        shortened(&case.what, MAP_WHAT_CHARS),
        match of(CaseRole::For).first() {
            Some(label) => format!("for {label}"),
            None => "your own".to_string(),
        }
    );
    let asked = of(CaseRole::Asked);
    if !asked.is_empty() {
        line.push_str(" · asked ");
        line.push_str(&asked[..asked.len().min(CLOSED_ASKED_SHOWN)].join(", "));
        if asked.len() > CLOSED_ASKED_SHOWN {
            line.push_str(&format!(" and {} more", asked.len() - CLOSED_ASKED_SHOWN));
        }
    }
    if let Some(closed) = &case.closed {
        let when = zone.day_date_time(at(closed.at_ms));
        line.push_str(&match closed.by {
            CaseCloser::Ed => format!(
                " · closed {when}: {}",
                shortened(&closed.outcome, MAP_WHAT_CHARS)
            ),
            CaseCloser::Cap => format!(" · closed by the software {when}"),
        });
    }
    if case.passed_to.is_some() {
        line.push_str(" (a new message of its contact goes on with case_pass)");
    }
    line
}

/// What a turn reads of its cases (§3.1), and what the read did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TurnCases {
    /// The block, after the `Now:` line of MEMORY.md's.
    pub block: String,
    /// The cases the cap closed in this read, with their alarms to cancel on SY.timer.
    pub expired: Vec<ExpiredCase>,
    /// The cases the block shows whole.
    pub whole: Vec<CaseId>,
    /// The closed cases the block shows, one line each.
    pub closed: Vec<CaseId>,
}

/// Where a case shown whole belongs in a turn's block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// The case of the task due in the turn.
    Due,
    /// A case of the turn's conversation.
    Here,
    /// A case of the turn's person, in another conversation.
    Person,
}

/// The heading of the cases of the turn's person in other conversations, from how each holds them:
/// its label, and whether it is kept under an ILK identity merged into the person's. With none
/// merged it names the person by the first label, theirs. With one merged the label is the name a
/// contact had before the join, which reads as somebody else's: the heading says that it is this
/// same person, by identity's word, so the ED tells them their cases (FINDINGS A-527).
fn persons_cases_heading(held_as: &[(&str, bool)]) -> String {
    let mut joined: Vec<&str> = Vec::new();
    for (label, merged) in held_as {
        if *merged && !joined.contains(label) {
            joined.push(label);
        }
    }
    if !joined.is_empty() {
        return format!(
            "Your other cases with this conversation's person, the same person as {} (identity \
             joined them; a case keeps the name it was opened with):",
            joined.join(", ")
        );
    }
    match held_as.first() {
        Some((label, _)) => format!("Your other cases with {label}:"),
        None => "Your other cases with this conversation's person:".to_string(),
    }
}

/// What a turn reads of its cases (§3.1), at `now`, in `zone`, from `origin`. First the cap runs
/// (`CaseStore::sweep`). Then, whole and in this order:
/// - on a task's due turn, its case;
/// - the open cases of the turn's conversation;
/// - the open cases of its person in other conversations, unless others read the turn's
///   conversation (`CapabilityConversation::others_read`; docs/io/io-slack-v1.md §12.4, §12.17
///   detail 11): in a group conversation those stay in the map, a line each, with the map's mark
///   and its rule, and `case_tell` writes to their own conversation;
///
/// up to `CASES_TURN_WHOLE` of the last two. Then, but on a task's due turn, the closed cases its
/// message may go on with (`CaseStore::closed_of`), one line each, up to `CASES_CLOSED_SHOWN`. Then
/// the map of the other open cases, the soonest alarm first, up to `CASES_MAP_SHOWN`; and the cases
/// the cap closed, named once. Together within `CASES_BLOCK_MAX_BYTES`: the map first, then each case
/// that fits, one that does not being named by id; then the closed ones, as many as fit.
pub fn cases_turn_block(
    store: &CaseStore,
    zone: EdZone,
    now: DateTime<Utc>,
    origin: &TurnOrigin,
) -> std::result::Result<TurnCases, CaseStoreError> {
    let swept = store.sweep(now.timestamp_millis())?;
    // Who is who among the ILKs the cases keep, read once for the block.
    let who = store.people();
    let here = origin
        .conversation
        .as_ref()
        .map(|conversation| conversation.thread_id.as_str());
    let person = origin
        .conversation
        .as_ref()
        .and_then(|conversation| conversation.person_ilk.as_deref())
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty());
    // A conversation others read shows whole its own cases alone.
    let others_read = origin
        .conversation
        .as_ref()
        .is_some_and(|conversation| conversation.others_read);
    let mut whole: Vec<(Shown, Case)> = Vec::new();
    let mut seen: Vec<CaseId> = Vec::new();
    if let Some(id) = &origin.due_case {
        if let Some(case) = store.case(id, CASE_LOG_SHOWN)? {
            seen.push(case.id.clone());
            whole.push((Shown::Due, case));
        }
    }
    // The open cases of the turn's conversation and of its person: shown whole up to the three,
    // and marked in the map past them (A-486).
    let of_here = match here {
        Some(thread) => store.of_conversation(thread)?,
        None => Vec::new(),
    };
    let of_person = match person {
        Some(ilk) => store.of_person(ilk)?,
        None => Vec::new(),
    };
    let mut candidates = Vec::new();
    for id in &of_here {
        if !seen.contains(id) {
            seen.push(id.clone());
            candidates.push((Shown::Here, id.clone()));
        }
    }
    for id in &of_person {
        if !others_read && !seen.contains(id) {
            seen.push(id.clone());
            candidates.push((Shown::Person, id.clone()));
        }
    }
    let mut shown: Vec<CaseId> = whole.iter().map(|(_, case)| case.id.clone()).collect();
    for (place, id) in candidates.into_iter().take(CASES_TURN_WHOLE) {
        if let Some(case) = store.case(&id, CASE_LOG_SHOWN)? {
            shown.push(case.id.clone());
            whole.push((place, case));
        }
    }
    let map = store.map(CASES_MAP_SHOWN, &shown)?;

    // The map first, then each case that fits.
    let mut map_text = Vec::new();
    let others = map.open.len() + map.more;
    if others > 0 {
        // Whether the turn's person is in any case of the map, those past its lines included: the
        // ones of the conversation or the person the block does not show whole.
        let theirs_in_map = of_here
            .iter()
            .chain(&of_person)
            .any(|id| !shown.contains(id));
        let mut rule = TOLD_TO_ITS_PEOPLE.to_string();
        if person.is_some() && !theirs_in_map {
            rule.push(' ');
            rule.push_str(IN_NONE_OF_THEM);
        }
        let mut lines = vec![
            if whole.is_empty() {
                format!("Your open cases ({others}, the soonest alarm first):")
            } else {
                format!("Your other open cases ({others}, the soonest alarm first):")
            },
            rule,
        ];
        lines.extend(map.open.iter().map(|summary| {
            let mark = if of_person.contains(&summary.id) {
                WITH_THE_PERSON_WRITING
            } else if of_here.contains(&summary.id) {
                THIS_CONVERSATIONS
            } else {
                ""
            };
            format!("{}{mark}", summary_line(summary, zone))
        }));
        if map.more > 0 {
            lines.push(format!("and {} more, with later alarms or none.", map.more));
        }
        map_text.push(lines.join("\n"));
    }
    if !map.expired.is_empty() {
        map_text.push(format!(
            "Closed by the software, as nothing moved in them for {CASE_IDLE_DAYS} days: {}. \
             Tell whom you owed, if anyone.",
            map.expired
                .iter()
                .map(|summary| format!("{} ({})", summary.id, shortened(&summary.what, 60)))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    // Within the bound: the map, then the line naming the cases cut as long as it may be, then each
    // case that fits with its section's heading. Each part takes its text and the blank line after.
    // How each of those cases holds the turn's person: the label it keeps, and whether it keeps it
    // under another ILK than the turn's, one identity merged into the person's (§11.2: a case keeps
    // the ILK and the name it was opened with).
    let held_as: Vec<(&str, bool)> = whole
        .iter()
        .filter(|(place, _)| *place == Shown::Person)
        .filter_map(|(_, case)| {
            let ilk = person?;
            case.people
                .iter()
                .find(|held| who.same_person(&held.ilk, ilk))
                .map(|held| (held.label.as_str(), held.ilk.trim() != ilk))
        })
        .collect();
    let headings = [
        "The case of your task due now:".to_string(),
        "Your cases in this conversation:".to_string(),
        persons_cases_heading(&held_as),
    ];
    let all_ids = whole
        .iter()
        .map(|(_, case)| case.id.to_string())
        .collect::<Vec<_>>();
    let mut room = CASES_BLOCK_MAX_BYTES
        .saturating_sub(map_text.iter().map(|text| text.len() + 2).sum::<usize>())
        .saturating_sub(cut_line(&all_ids).len() + 2);
    let mut sections: [Vec<String>; 3] = Default::default();
    let mut cut = Vec::new();
    let mut whole_ids = Vec::new();
    for (place, case) in &whole {
        let section = match place {
            Shown::Due => 0,
            Shown::Here => 1,
            Shown::Person => 2,
        };
        let text = render_case(case, zone, here, &who);
        let heading = if sections[section].is_empty() {
            headings[section].len() + 1
        } else {
            0
        };
        let takes = heading + text.len() + 2;
        if takes > room {
            cut.push(case.id.to_string());
            continue;
        }
        room -= takes;
        whole_ids.push(case.id.clone());
        sections[section].push(text);
    }
    // The closed ones take what is left, the first that does not fit and the rest left out.
    let candidates = match origin.due {
        None => store.closed_of(here, person, CASES_CLOSED_SHOWN)?,
        Some(_) => Vec::new(),
    };
    let mut closed_text = CLOSED_HEADING.to_string();
    let mut closed = Vec::new();
    for id in candidates {
        let Some(case) = store.case(&id, 0)? else {
            continue;
        };
        let line = closed_line(&case, zone);
        if closed_text.len() + 1 + line.len() + 2 > room {
            break;
        }
        closed_text.push('\n');
        closed_text.push_str(&line);
        closed.push(id);
    }
    let mut parts = Vec::new();
    for (heading, texts) in headings.iter().zip(&sections) {
        if !texts.is_empty() {
            parts.push(format!("{heading}\n{}", texts.join("\n\n")));
        }
    }
    if !cut.is_empty() {
        parts.push(cut_line(&cut));
    }
    if !closed.is_empty() {
        parts.push(closed_text);
    }
    parts.extend(map_text);
    if whole.is_empty() && others == 0 {
        parts.insert(0, "You have no open cases.".to_string());
    }
    Ok(TurnCases {
        block: parts.join("\n\n"),
        expired: swept.expired,
        whole: whole_ids,
        closed,
    })
}

/// The line naming the cases a turn's block does not show whole, for room.
fn cut_line(cut: &[String]) -> String {
    format!(
        "Not shown whole, for room: {}. case_read gives any whole.",
        cut.join(", ")
    )
}

/// A person's message arrived in `conversation` (§2.1): each case that holds it with them takes its
/// route as it came now (`CaseStore::arrived`), and each open one where they were asked logs that
/// they wrote. A closed one logs nothing: a message does not open it (§2.3). The cases renewed.
pub fn case_arrival(
    store: &CaseStore,
    conversation: &CapabilityConversation,
    now_ms: i64,
) -> std::result::Result<Vec<CaseId>, CaseStoreError> {
    let renewed = store.arrived(conversation)?;
    let Some(person) = conversation
        .person_ilk
        .as_deref()
        .map(str::trim)
        .filter(|ilk| !ilk.is_empty())
    else {
        return Ok(renewed);
    };
    if renewed.is_empty() {
        return Ok(renewed);
    }
    let who = store.people();
    for id in &renewed {
        let Some(case) = store.case(id, 0)?.filter(|case| case.closed.is_none()) else {
            continue;
        };
        let Some(asked) = case
            .people
            .iter()
            .find(|held| held.role == CaseRole::Asked && who.same_person(&held.ilk, person))
        else {
            continue;
        };
        let line = format!(
            "{} wrote, in their conversation ({}).",
            asked.label,
            channel_of(conversation)
        );
        // A case closed meanwhile takes no line.
        let _ = store.log(id, &line, now_ms)?;
    }
    Ok(renewed)
}

/// The cases of one turn: the node's cases and tasks, where its tools send, the ED it speaks as
/// when the turn starts (None while identity does not confirm it), the ED's zone, and the turn's
/// origin.
#[derive(Clone)]
struct CaseAccess {
    cases: Arc<Cases>,
    timers: Arc<TaskTimers>,
    outbox: Outbox,
    ed: Option<String>,
    zone: EdZone,
    origin: TurnOrigin,
    files: Arc<TurnFiles>,
    /// The legal entity's structure, where the node reads one (docs/digital-executive-v1-layer-3.md).
    chart: Option<Arc<OrgChartSource>>,
    /// What the turn's messages to a contact are copied to after a pass.
    copies: Arc<TurnCopies>,
    /// The IO node of the ED's system mailbox, which writes first only when the ED has no mailbox
    /// of a customer's (docs/ed-system-mailbox-v1.md §1.8).
    system_mailbox: Option<String>,
    /// Where the turn's answer goes, as the node keeps it for the turn (`with_answer`): what a
    /// tool that wrote to someone else says of it (`with_turns_answer`). None says nothing.
    answer: Option<Arc<TurnAnswer>>,
}

impl CaseAccess {
    /// The person this turn's answer goes to, on a turn that answers whoever wrote: a person's
    /// message an IO brought, in a conversation that takes an answer, while the model has not left
    /// it unanswered and no registration holds it (`TurnAnswer::goes_to_who_wrote`). None on any
    /// other turn: a due task's, a notice's, another ED's, a result's.
    fn answer_goes_to(&self) -> Option<String> {
        let answer = self.answer.as_ref()?;
        if !answer.goes_to_who_wrote() || self.origin.between.is_some() {
            return None;
        }
        let ilk = self
            .origin
            .answered()?
            .person_ilk
            .as_deref()
            .map(str::trim)
            .filter(|ilk| !ilk.is_empty())?;
        let directory = read_directory(&self.timers);
        Some(person_label(
            &directory,
            ilk,
            self.origin.shown_name.as_deref(),
        ))
    }

    /// A tool's `sent`, once its message to someone else went, with whom this turn's answer goes
    /// to after it (decided 2026-12-27, FINDINGS A-552): the fact, where the model stands when it
    /// ends its turn. An ED that wrote to someone else and was told *"no need to answer me"* sent
    /// its turn's summary to that person all the same. `sent` alone on a turn that answers no
    /// person who wrote (`answer_goes_to`). How to send nothing is `no_answer`'s card to say.
    fn with_turns_answer(&self, sent: String) -> String {
        match self.answer_goes_to() {
            Some(person) => {
                format!("{sent} What you write as this turn's answer goes to {person}.")
            }
            None => sent,
        }
    }

    /// The ED the tools reach the cases for, or the tool's `not_confirmed`.
    fn confirmed(&self, tool: &str) -> std::result::Result<&str, Value> {
        self.ed.as_deref().ok_or_else(|| {
            tool_error(
                tool,
                NOT_CONFIRMED,
                "you speak as no executive that identity confirms now, so your cases cannot be \
                 reached",
                false,
            )
        })
    }

    /// The store, or the tool's `cases_unavailable`.
    fn store(&self, tool: &str) -> std::result::Result<Arc<CaseStore>, Value> {
        self.cases.store().map_err(|err| store_error(tool, &err))
    }

    fn node_name(&self) -> &str {
        self.timers.node_name()
    }

    /// The turn's thread.
    fn here(&self) -> Option<&str> {
        self.origin
            .conversation
            .as_ref()
            .map(|conversation| conversation.thread_id.as_str())
    }

    /// A refusal's line in the log, and the refusal.
    fn refused(&self, tool: &str, case: Option<&str>, error: Value, started: Instant) -> Value {
        tracing::info!(
            node_name = %self.node_name(),
            op = tool,
            case = ?case,
            refused = %error["error_code"].as_str().unwrap_or_default(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case function was refused"
        );
        error
    }

    /// The turn's message as its forward goes (docs/digital-executive-v1-forwards.md §2): what its
    /// IO wrote of it, and its payload, a long text by its blob; with its writer, for the case's
    /// line. The tool's `not_forwardable` on a turn with none, and `not_sent` when its text was not
    /// stored.
    fn forward(&self, tool: &str) -> std::result::Result<Forwarding, Value> {
        let Some(forwardable) = &self.origin.forwardable else {
            return Err(not_forwardable(tool));
        };
        let payload = forward_payload(&forwardable.payload).map_err(|err| {
            tool_error(
                tool,
                NOT_SENT,
                &format!("the message to forward was not stored: {err}. Nothing was sent."),
                true,
            )
        })?;
        let mut forward = forwardable.io.clone();
        forward.insert("payload".to_string(), payload);
        Ok(Forwarding {
            forward: Value::Object(forward),
            writer: forwardable.writer.clone(),
            payload: forwardable.payload.clone(),
        })
    }

    /// The files `names` names, of the turn, once those that may still come are here, until the
    /// turn's deadline (`TurnFiles::named_when_here`), or the tool's refusal.
    async fn files(
        &self,
        tool: &str,
        names: &[String],
    ) -> Result<std::result::Result<NamedFiles, Value>> {
        self.files.named_when_here(tool, names).await
    }

    /// Sends `text` now into `conversation`, as a turn's answer goes (§3.3), with the message it
    /// forwards and its files, or the tool's `not_sent`. The files the turn made leave its answer
    /// once it went.
    async fn send(
        &self,
        tool: &str,
        conversation: &CapabilityConversation,
        text: &str,
        forwarding: Option<&Forwarding>,
        files: &NamedFiles,
    ) -> std::result::Result<String, Value> {
        let cc = self.copies.of_thread(&conversation.thread_id);
        let not_sent = |err: &AiSdkError, retryable: bool| {
            tool_error(
                tool,
                NOT_SENT,
                &format!("the message did not go: {err}. Nothing was sent or recorded."),
                retryable,
            )
        };
        let payload = build_text_response_with_options(
            text,
            files.blobs.clone(),
            &TextResponseOptions::default(),
        )
        .map_err(|err| not_sent(&err, false))?;
        let forward = forwarding.map(|forwarding| forwarding.forward.clone());
        let sent = self
            .outbox
            .send_forwarding(conversation, payload, forward, &cc)
            .await
            .map_err(|err| not_sent(&err, true))?;
        self.files.took(files);
        Ok(sent)
    }

    /// The legal entity's structure now, when the node reads one.
    fn chart(&self) -> Option<Box<OrgChart>> {
        match self.chart.as_ref()?.read() {
            Ok(OrgChartRead::Read(chart)) => Some(chart),
            Ok(_) => None,
            Err(reason) => {
                tracing::warn!(
                    node_name = %self.node_name(),
                    reason = %reason,
                    "the legal entity's structure could not be read for a case tool"
                );
                None
            }
        }
    }

    /// The ED of the legal entity `to` names, other than `ed`, with how the tools name them: one
    /// member, an ED. None for anyone else, and for an `ed` that holds no position in it: the other
    /// ED takes a message between EDs only from a member (docs/digital-executive-v1-layer-3.md,
    /// step 3), so it writes as anyone would.
    fn member_ed(&self, to: &str, ed: &str) -> Option<(Person, String)> {
        let chart = self.chart()?;
        if !chart.member(ed).is_some_and(|me| me.is_ed) {
            return None;
        }
        match chart.members_named(to).as_slice() {
            [member] if member.is_ed && !member.ilk.eq_ignore_ascii_case(ed) => {
                Some(((*member).clone(), chart.member_line(member)))
            }
            _ => None,
        }
    }

    /// The conversation with the ED `member` about the case `reference`, by the internal path: its
    /// conscious's node as identity's SHM has it; or `tool`'s `not_opened`.
    fn ed_conversation(
        &self,
        tool: &str,
        member: &str,
        reference: &CaseRef,
    ) -> std::result::Result<CapabilityConversation, Value> {
        let not_opened = |why: String| {
            tool_error(
                tool,
                NOT_OPENED,
                &format!("{why}. Nothing was sent; try again later."),
                true,
            )
        };
        let source = self
            .chart
            .as_ref()
            .ok_or_else(|| not_opened("this node reads no legal entity".to_string()))?;
        let ilks = source
            .ilks()
            .map_err(|err| not_opened(format!("identity's shared memory was not read: {err}")))?;
        let node = conscious_of(&ilks, member).ok_or_else(|| {
            not_opened("that ED has no conscious running that identity knows of".to_string())
        })?;
        Ok(internal_conversation(
            &case_thread(reference),
            member,
            &node,
        ))
    }

    /// Sends `text` now to another ED of the legal entity, in `conversation` (an internal one), as
    /// a message between EDs: what it is (`between`), the case it is for (`case`), with the message
    /// it forwards folded into its text and files, and its files; then counts it in its matter,
    /// which bounds nothing (FINDINGS A-550). It gives the matter's count as the model reads it
    /// (`matter_count_fact`) for the tool's result, when the turn was not born of another ED's
    /// message: that turn reads it before its message, once. Or the tool's `not_sent`.
    #[allow(clippy::too_many_arguments)]
    async fn send_to_ed(
        &self,
        tool: &str,
        store: &CaseStore,
        conversation: &CapabilityConversation,
        text: &str,
        forwarding: Option<&Forwarding>,
        files: &NamedFiles,
        between: &BetweenEds,
        case: &CaseReference,
    ) -> std::result::Result<Option<String>, Value> {
        let not_sent = |err: &AiSdkError, retryable: bool| {
            tool_error(
                tool,
                NOT_SENT,
                &format!("the message did not go: {err}. Nothing was sent or recorded."),
                retryable,
            )
        };
        let mut text = text.to_string();
        let mut blobs = files.blobs.clone();
        if let Some(forwarding) = forwarding {
            if let Ok(forwarded) = TextV1Payload::from_value(&forwarding.payload) {
                text.push_str(&format!(
                    "\n\n---------- Forwarded message ----------\nFrom: {}\n{}",
                    forwarding.writer,
                    forwarded.content.unwrap_or_default()
                ));
                blobs.extend(forwarded.attachments);
            }
        }
        let payload =
            build_text_response_with_options(&text, blobs, &TextResponseOptions::default())
                .map_err(|err| not_sent(&err, false))?;
        self.outbox
            .send_between_eds(conversation, payload, between, case)
            .await
            .map_err(|err| not_sent(&err, true))?;
        self.files.took(files);
        let counted = match store.count_between_eds(&case.root, Utc::now().timestamp_millis()) {
            Ok(counted) => Some(counted),
            Err(err) => {
                tracing::warn!(
                    node_name = %self.node_name(),
                    op = tool,
                    case_root = %case.root,
                    error = %err,
                    "a message between EDs went, and its matter did not count it"
                );
                None
            }
        };
        tracing::info!(
            node_name = %self.node_name(),
            op = tool,
            kind = between.kind.as_str(),
            to_node = %conversation.io_node,
            thread_id = %conversation.thread_id,
            case_root = %case.root,
            count = ?counted.map(|counted| counted.count),
            "a message between EDs went, by the internal path"
        );
        Ok(counted
            .filter(|_| self.origin.between.is_none())
            .and_then(|counted| matter_count_fact(counted.count, counted.since_ms)))
    }

    /// The message went, `sent` says where, and the case did not record it, for `why`: an ERROR, and
    /// the tool's `not_recorded`.
    fn not_recorded(&self, tool: &str, case: Option<&CaseId>, sent: &str, why: &str) -> Value {
        tracing::error!(
            node_name = %self.node_name(),
            op = tool,
            case = ?case.map(CaseId::as_str),
            reason = %why,
            "a message went, and its case did not record it"
        );
        tool_error(
            tool,
            NOT_RECORDED,
            &format!("{sent} But the case did not record it: {why}. Never send it again."),
            false,
        )
    }
}

/// `tool`'s refusal of `forward` on a turn with no message to forward.
pub(crate) fn not_forwardable(tool: &str) -> Value {
    tool_error(
        tool,
        NOT_FORWARDABLE,
        "your turn has no person's message to forward: a capability's result, a notice, a bounce, \
         a machine's mail, or a task's turn whose alarm keeps none. Nothing was done.",
        false,
    )
}

pub(crate) fn not_forwardable_error() -> ToolErrorCode {
    ToolErrorCode::new(NOT_FORWARDABLE, NOT_FORWARDABLE_MEANING)
}

/// The message a `case_write` or a `case_tell` forwards: as its IO takes it, and its writer.
struct Forwarding {
    forward: Value,
    writer: String,
    /// The forwarded message's own payload, `text/v1`, as the turn got it.
    payload: Value,
}

/// A forwarded message's `text/v1` payload as it goes: a text past `FORWARD_INLINE_MAX_BYTES` by its
/// blob, so the ED's message stays within a frame; its files are blobs already.
fn forward_payload(payload: &Value) -> Result<Value> {
    let parsed =
        TextV1Payload::from_value(payload).map_err(|err| AiSdkError::Protocol(err.to_string()))?;
    match parsed.content {
        Some(content) if content.len() > FORWARD_INLINE_MAX_BYTES => {
            build_text_response_with_options(
                content,
                parsed.attachments,
                &TextResponseOptions {
                    max_message_bytes: FORWARD_INLINE_MAX_BYTES,
                    ..TextResponseOptions::default()
                },
            )
        }
        _ => Ok(payload.clone()),
    }
}

/// A tool's `sent` with its matter's count after it (`matter_count_fact`), for a turn that reads
/// it nowhere else: the fact alone (FINDINGS A-550).
fn with_matter(sent: String, matter: Option<&str>) -> String {
    match matter {
        Some(fact) => format!("{sent} So far: {fact}."),
        None => sent,
    }
}

/// A refusal of the person `case_write` writes to, as it answers it.
fn to_error(refusal: ToRefused) -> Value {
    refused_by(CASE_WRITE_TOOL, refusal)
}

/// `case_write`'s refusal of a message that would go to `label`, the person the turn's answer goes
/// to, in that very conversation: nothing is sent. `others` are the ED's other media: a message by
/// one of them is asked for apart, by naming it.
fn this_conversation(label: &str, others: &[String]) -> Value {
    let mut message = format!(
        "{label} is this conversation's person: your answer goes to them. Write it there; nothing \
         was sent."
    );
    if !others.is_empty() {
        message.push_str(&format!(
            " To write to them by another of your channels ({}), name it in `channel`.",
            others.join(", ")
        ));
    }
    tool_error(CASE_WRITE_TOOL, THIS_CONVERSATION, &message, false)
}

/// A refusal of the person `tool` writes to, as it answers it.
fn refused_by(tool: &str, refusal: ToRefused) -> Value {
    tool_error(tool, refusal.code, &refusal.message, refusal.retryable)
}

/// `case_open`: opens a case.
#[derive(Clone)]
pub struct CaseOpenTool {
    access: CaseAccess,
}

/// `case_write`: writes to someone new for a case.
#[derive(Clone)]
pub struct CaseWriteTool {
    access: CaseAccess,
}

/// `case_tell`: writes to someone of a case, in their conversation.
#[derive(Clone)]
pub struct CaseTellTool {
    access: CaseAccess,
}

/// `case_note`: the ED's line in a case's log.
#[derive(Clone)]
pub struct CaseNoteTool {
    access: CaseAccess,
}

/// `case_read`: a case, whole.
#[derive(Clone)]
pub struct CaseReadTool {
    access: CaseAccess,
}

/// `case_close`: closes a case.
#[derive(Clone)]
pub struct CaseCloseTool {
    access: CaseAccess,
}

/// `case_pass`: passes a case's problem to its owner in the legal entity.
#[derive(Clone)]
pub struct CasePassTool {
    access: CaseAccess,
}

/// The seven tools over the node's cases, for one turn: `cases` the node's, `timers` its tasks (a
/// case's alarms, identity's directory and its mailbox), `outbox` where its messages go, `ed` the
/// ED the agent speaks as when the turn starts (None while identity does not confirm it), `zone`
/// the ED's, `origin` the turn's and `files` its files.
#[derive(Clone)]
pub struct CaseToolsProvider {
    access: CaseAccess,
}

impl CaseToolsProvider {
    pub fn new(
        cases: Arc<Cases>,
        timers: Arc<TaskTimers>,
        outbox: Outbox,
        ed: Option<String>,
        zone: EdZone,
        origin: TurnOrigin,
        files: Arc<TurnFiles>,
    ) -> Self {
        Self {
            access: CaseAccess {
                cases,
                timers,
                outbox,
                ed: ed
                    .map(|ed| ed.trim().to_string())
                    .filter(|ed| !ed.is_empty()),
                zone,
                origin,
                files,
                chart: None,
                copies: Arc::default(),
                system_mailbox: None,
                answer: None,
            },
        }
    }

    /// The tools read the legal entity's structure from `chart`: `case_write` and `case_tell` reach
    /// its EDs by the internal path, and `case_pass` passes to its members.
    pub fn with_org_chart(mut self, chart: Arc<OrgChartSource>) -> Self {
        self.access.chart = Some(chart);
        self
    }

    /// The turn's copies, which the node reads as it sends the turn's answer.
    pub fn with_copies(mut self, copies: Arc<TurnCopies>) -> Self {
        self.access.copies = copies;
        self
    }

    /// Where the turn's answer goes: `case_write` and `case_tell` say it after what they sent, on
    /// a turn that answers the person who wrote (FINDINGS A-552).
    pub fn with_answer(mut self, answer: Arc<TurnAnswer>) -> Self {
        self.access.answer = Some(answer);
        self
    }

    /// The IO node of the ED's system mailbox, its config's `system_mailbox`
    /// (docs/ed-system-mailbox-v1.md §1.8): writing first goes through a customer's mailbox, a
    /// connection's, and through this one only when the ED has none.
    pub fn with_system_mailbox(mut self, node: Option<String>) -> Self {
        self.access.system_mailbox = node
            .map(|node| node.trim().to_string())
            .filter(|node| !node.is_empty());
        self
    }
}

impl FunctionToolProvider for CaseToolsProvider {
    fn register_tools(&self, registry: &mut FunctionToolRegistry) -> Result<()> {
        let access = || self.access.clone();
        registry.register(Arc::new(CaseOpenTool { access: access() }))?;
        registry.register(Arc::new(CaseWriteTool { access: access() }))?;
        registry.register(Arc::new(CaseTellTool { access: access() }))?;
        registry.register(Arc::new(CaseNoteTool { access: access() }))?;
        registry.register(Arc::new(CaseReadTool { access: access() }))?;
        registry.register(Arc::new(CaseCloseTool { access: access() }))?;
        registry.register(Arc::new(CasePassTool { access: access() }))?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseOpenArgs {
    what: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseWriteArgs {
    to: String,
    text: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    case: Option<String>,
    #[serde(default)]
    what: Option<String>,
    #[serde(default)]
    forward: bool,
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseTellArgs {
    case: String,
    whom: String,
    text: String,
    #[serde(default)]
    forward: bool,
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseNoteArgs {
    case: String,
    line: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseReadArgs {
    case: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseCloseArgs {
    case: String,
    outcome: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CasePassArgs {
    case: String,
    to: String,
    why: String,
}

/// An argument error: `field` is empty.
fn empty(tool: &str, field: &str) -> AiSdkError {
    AiSdkError::Protocol(format!("{tool}: `{field}` is empty"))
}

fn case_input() -> Value {
    json!({"type": "string", "minLength": 1, "description": CASE_INPUT})
}

fn text_input() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": CASE_TEXT_MAX_CHARS,
        "description": TEXT_INPUT
    })
}

/// An output of `status` and `fields`, all of them strings, the `required` ones always there.
fn output(returns: &str, fields: &[&str], required: &[&str]) -> Value {
    let mut properties = json!({"status": {"const": "ok"}});
    for field in fields {
        properties[*field] = json!({"type": "string"});
    }
    let mut all = vec!["status"];
    all.extend_from_slice(required);
    json!({
        "description": returns,
        "type": "object",
        "properties": properties,
        "required": all
    })
}

#[async_trait]
impl AgentTool for CaseOpenTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_OPEN_TOOL.to_string(),
            summary: OPEN_SUMMARY.to_string(),
            when_to_use: OPEN_WHEN.to_string(),
            limits: vec![
                OPEN_FOR_LIMIT.to_string(),
                format!(
                    "`what` up to {CASE_WHAT_MAX_CHARS} characters. You keep up to \
                     {OPEN_CASES_MAX} open cases."
                ),
            ],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "what": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_WHAT_MAX_CHARS,
                        "description": WHAT_INPUT
                    }
                },
                "required": ["what"],
                "additionalProperties": false
            }),
            output: {
                let mut output = output(OPEN_RETURNS, &["case", "opened"], &["case", "opened"]);
                output["properties"]["same_person"] = json!({
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "This person's other open cases, one line each, at most 5."
                });
                output
            },
            errors: vec![
                not_confirmed_error(),
                cases_too_long_error(),
                too_many_cases_error(),
                cases_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let args: CaseOpenArgs = arguments(CASE_OPEN_TOOL, "{what}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(CASE_OPEN_TOOL) {
            return Ok(error);
        }
        let what = one_line(&args.what);
        if what.is_empty() {
            return Err(empty(CASE_OPEN_TOOL, "what"));
        }
        let store = match within(CASE_OPEN_TOOL, "what", &what, CASE_WHAT_MAX_CHARS)
            .and_then(|()| access.store(CASE_OPEN_TOOL))
        {
            Ok(store) => store,
            Err(error) => return Ok(access.refused(CASE_OPEN_TOOL, None, error, started)),
        };
        let directory = read_directory(&access.timers);
        let (new, for_label) = turn_case(&directory, &access.origin, &what);
        let id = match store.open_case(&new, Utc::now().timestamp_millis()) {
            Ok(Ok(id)) => id,
            Ok(Err(refusal)) => {
                let error = refusal_error(CASE_OPEN_TOOL, &refusal);
                return Ok(access.refused(CASE_OPEN_TOOL, None, error, started));
            }
            Err(err) => {
                let error = store_error(CASE_OPEN_TOOL, &err);
                return Ok(access.refused(CASE_OPEN_TOOL, None, error, started));
            }
        };
        // The same person's other open cases, so the ED sees one that is the same thing.
        let same_person = new.people.first().map(|person| {
            store
                .of_person(&person.ilk)
                .unwrap_or_default()
                .into_iter()
                .filter(|other| *other != id)
                .take(CASE_SAME_PERSON_SHOWN)
                .filter_map(|other| store.case(&other, 0).ok().flatten())
                .map(|case| whole_case_line(&case, access.zone))
                .collect::<Vec<_>>()
        });
        tracing::info!(
            node_name = %access.node_name(),
            op = CASE_OPEN_TOOL,
            case = %id,
            for_someone = for_label.is_some(),
            same_person = ?same_person.as_ref().map(Vec::len),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case opened"
        );
        let mut answer = json!({
            "status": "ok",
            "case": id.as_str(),
            "opened": opened_sentence(&id, for_label.as_deref()),
        });
        if let Some(same_person) = same_person {
            answer["same_person"] = json!(same_person);
        }
        Ok(answer)
    }
}

#[async_trait]
impl AgentTool for CaseWriteTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_WRITE_TOOL.to_string(),
            summary: WRITE_SUMMARY.to_string(),
            when_to_use: WRITE_WHEN.to_string(),
            limits: vec![
                WRITE_TEXT_LIMIT.to_string(),
                WRITE_TO_LIMIT.to_string(),
                WRITE_CASE_LIMIT.to_string(),
                WRITE_IO_LIMIT.to_string(),
                WRITE_FORWARD_LIMIT.to_string(),
            ],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "to": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_TO_MAX_CHARS,
                        "description": WRITE_TO_INPUT
                    },
                    "text": text_input(),
                    "channel": {
                        "type": "string",
                        "maxLength": CASE_CHANNEL_MAX_CHARS,
                        "description": CHANNEL_INPUT
                    },
                    "case": {"type": "string", "description": CASE_INPUT},
                    "what": {
                        "type": "string",
                        "maxLength": CASE_WHAT_MAX_CHARS,
                        "description": WRITE_WHAT_INPUT
                    },
                    "forward": {"type": "boolean", "description": WRITE_FORWARD_INPUT},
                    "files": files_input(FILES_INPUT)
                },
                "required": ["to", "text"],
                "additionalProperties": false
            }),
            output: output(
                WRITE_RETURNS,
                &["case", "to", "sent", "opened", "reopened"],
                &["case", "to", "sent"],
            ),
            errors: vec![
                not_confirmed_error(),
                ToolErrorCode::new(WHAT_MISSING, WHAT_MISSING_MEANING),
                cases_too_long_error(),
                no_such_case_error(),
                ToolErrorCode::new(CASE_FULL, case_full_meaning()),
                too_many_cases_error(),
                ToolErrorCode::new(NO_CHANNEL, NO_CHANNEL_MEANING),
                ToolErrorCode::new(NOT_REGISTERED, NOT_REGISTERED_MEANING),
                ToolErrorCode::new(SEVERAL_PEOPLE, write_several_meaning()),
                ToolErrorCode::new(NO_SUCH_PERSON, NO_SUCH_PERSON_MEANING),
                ToolErrorCode::new(NOT_OPENED, WRITE_NOT_OPENED_MEANING),
                ToolErrorCode::new(IN_CONVERSATION, IN_CONVERSATION_MEANING),
                ToolErrorCode::new(THIS_CONVERSATION, WRITE_THIS_CONVERSATION_MEANING),
                not_forwardable_error(),
            ]
            .into_iter()
            .chain(files_errors())
            .chain([
                ToolErrorCode::new(NOT_SENT, NOT_SENT_MEANING),
                ToolErrorCode::new(NOT_RECORDED, NOT_RECORDED_MEANING),
                cases_unavailable_error(),
            ])
            .collect(),
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_WRITE_TOOL;
        let args: CaseWriteArgs = arguments(
            tool,
            "{to, text, channel?, case?, what?, forward?, files?}",
            arguments_value,
        )?;
        let access = &self.access;
        let ed = match access.confirmed(tool) {
            Ok(ed) => ed.to_string(),
            Err(error) => return Ok(error),
        };
        let to = one_line(&args.to);
        let text = args.text.trim().to_string();
        if to.is_empty() {
            return Err(empty(tool, "to"));
        }
        if text.is_empty() {
            return Err(empty(tool, "text"));
        }
        let what = args
            .what
            .as_deref()
            .map(one_line)
            .filter(|what| !what.is_empty());
        // The medium the model names, by the name identity gives it; none leaves it to the
        // software (docs/digital-executive-v1-writes-first.md §2.6).
        let named_channel = args
            .channel
            .as_deref()
            .map(one_line)
            .filter(|channel| !channel.is_empty());
        let named = args
            .case
            .as_deref()
            .map(str::trim)
            .filter(|case| !case.is_empty());
        let refused = |error: Value| access.refused(tool, named, error, started);
        // Everything that may refuse it is asked before its conversation opens.
        let checked = within(tool, "to", &to, CASE_TO_MAX_CHARS)
            .and_then(|()| within(tool, "text", &text, CASE_TEXT_MAX_CHARS))
            .and_then(|()| {
                within(
                    tool,
                    "what",
                    what.as_deref().unwrap_or_default(),
                    CASE_WHAT_MAX_CHARS,
                )
            })
            .and_then(|()| {
                within(
                    tool,
                    "channel",
                    named_channel.as_deref().unwrap_or_default(),
                    CASE_CHANNEL_MAX_CHARS,
                )
            })
            .and_then(|()| access.store(tool));
        let store = match checked {
            Ok(store) => store,
            Err(error) => return Ok(refused(error)),
        };
        // The message it forwards: the turn's, when it has one to forward.
        let forwarding = match args.forward.then(|| access.forward(tool)).transpose() {
            Ok(forwarding) => forwarding,
            Err(error) => return Ok(refused(error)),
        };
        // Its files: files of the turn, by name.
        let files = match access.files(tool, &args.files).await? {
            Ok(files) => files,
            Err(error) => return Ok(refused(error)),
        };
        // Its case: the one named, with room for one more conversation, and among the open ones when
        // it was closed; or room for the one it opens, about `what`.
        let case = match named {
            Some(named) => match case_to_work_in(tool, &store, named) {
                Ok(case) if case.conversations.len() >= CASE_CONVERSATIONS_MAX => {
                    let refusal = CaseRefusal::CaseFull {
                        holds: "conversations",
                        max: CASE_CONVERSATIONS_MAX,
                    };
                    return Ok(refused(refusal_error(tool, &refusal)));
                }
                Ok(case) => Some(case),
                Err(error) => return Ok(refused(error)),
            },
            None => {
                if what.is_none() {
                    return Ok(refused(tool_error(
                        tool,
                        WHAT_MISSING,
                        "with no `case`, a new case opens: write in `what` what it is about, or \
                         name the case in `case`. Nothing was sent.",
                        false,
                    )));
                }
                if let Err(error) = room_for_a_case(tool, &store) {
                    return Ok(refused(error));
                }
                None
            }
        };
        // Whom `to` names, found by the software, and their conversation, opened through one of
        // the ED's own connections.
        let directory = match access.timers.directory() {
            Ok(directory) => directory,
            Err(err) => {
                return Ok(refused(tool_error(
                    tool,
                    NOT_OPENED,
                    &format!(
                        "identity's shared memory was not read: {err}. Nothing was sent; try \
                         again."
                    ),
                    true,
                )))
            }
        };
        // An ED of the legal entity goes by the internal path, in the case's thread, whatever
        // `channel` says; anyone else by one of the ED's own connections
        // (docs/digital-executive-v1-layer-3.md, step 3).
        let target = match access.member_ed(&to, &ed) {
            Some((member, label)) => WriteTarget::Ed { member, label },
            None => {
                // A person of the case named is written to by the ILK the case holds
                // (docs/ich-and-identifiers-v1.md §7.2): a passed case's contact, whom its new
                // owner has no conversation with yet.
                let of_the_case = case.as_ref().and_then(|case| {
                    match named_people(&case.people, &to, &store.people()).as_slice() {
                        [one] if !directory.same_person(&one.ilk, &ed) => {
                            Some(Recipient::person(&one.ilk, &one.label))
                        }
                        _ => None,
                    }
                });
                // What tells two people of one name apart: their place in the legal entity.
                let chart = access.chart();
                let known = |ilk: &str| {
                    chart
                        .as_ref()
                        .map(|chart| chart.positions_of(ilk).join(", "))
                        .filter(|place| !place.is_empty())
                };
                // The ED's own connections, one per medium, and the ones this message is tried
                // by, in order: the medium named, else the turn's conversation's, an IO's, first,
                // then the others (`write_order`).
                let connections = connections_of(&directory, &ed, access.system_mailbox.as_deref());
                let Some(tenant) = connections
                    .first()
                    .map(|connection| connection.tenant.clone())
                else {
                    return Ok(refused(to_error(no_connection())));
                };
                let turn_medium = access
                    .origin
                    .conversation
                    .as_ref()
                    .filter(|conversation| is_io_node(&conversation.io_node))
                    .and_then(|conversation| conversation.channel.as_deref());
                let found = match of_the_case {
                    Some(recipient) => Ok(recipient),
                    None => resolve_to(
                        &directory,
                        &ed,
                        &tenant,
                        &to,
                        access.origin.written.as_deref(),
                        known,
                    ),
                }
                .and_then(|recipient| {
                    write_order(
                        &connections,
                        named_channel.as_deref(),
                        turn_medium,
                        recipient.by_address(),
                    )
                    .map(|order| (order, recipient))
                });
                match found {
                    Ok((order, recipient)) => WriteTarget::Io {
                        order,
                        recipient,
                        connections,
                    },
                    Err(refusal) => return Ok(refused(to_error(refusal))),
                }
            }
        };
        let (person, label, by_address) = match &target {
            WriteTarget::Ed { member, label } => (Some(member.ilk.clone()), label.clone(), false),
            WriteTarget::Io { recipient, .. } => (
                recipient.person.clone(),
                recipient.line(),
                recipient.by_address(),
            ),
        };
        // The ED's media, by name, and those other than one: what a refusal offers.
        let media: Vec<String> = match &target {
            WriteTarget::Ed { .. } => Vec::new(),
            WriteTarget::Io { connections, .. } => connections
                .iter()
                .map(|connection| connection.channel.clone())
                .collect(),
        };
        let others_than = |channel: &str| {
            media
                .iter()
                .filter(|medium| !medium.eq_ignore_ascii_case(channel.trim()))
                .cloned()
                .collect::<Vec<_>>()
        };
        // Whether the case named has no room for `person`, someone it does not hold yet.
        let no_room = |person: Option<&str>| {
            case.as_ref().is_some_and(|case| {
                let held = person.is_some_and(|person| {
                    case.people
                        .iter()
                        .any(|held| directory.same_person(&held.ilk, person))
                });
                !held && case.people.len() >= CASE_PEOPLE_MAX
            })
        };
        let case_full = || {
            refusal_error(
                tool,
                &CaseRefusal::CaseFull {
                    holds: "people",
                    max: CASE_PEOPLE_MAX,
                },
            )
        };
        // Someone the case named already talks with by a medium the message may go by is
        // written to there, never in one more conversation (`talking_by`): asked of every
        // connection in its order before any opens. An ED of the legal entity has one thread per
        // case.
        let answered = access
            .origin
            .answered()
            .map(|conversation| conversation.thread_id.as_str());
        let talking = |person: Option<&str>, label: &str, channel: &str| {
            let (case, person) = (case.as_ref()?, person?);
            let same = |ilk: &str| directory.same_person(ilk, person);
            Some(match talking_by(case, channel, answered, same)? {
                Talking::InTheCase => tool_error(
                    tool,
                    IN_CONVERSATION,
                    &format!(
                        "case {} already has a conversation with {label}, by {channel}: \
                         case_tell writes to them there. Nothing was sent.",
                        case.id
                    ),
                    false,
                ),
                Talking::Here => this_conversation(label, &others_than(channel)),
            })
        };
        // Who holds an address is its mailbox's to say: asked once its conversation is open.
        if !by_address && no_room(person.as_deref()) {
            return Ok(refused(case_full()));
        }
        // The case's reference, the named case's or the one it opens with, for a message between
        // EDs; its root is the parent's when the turn brought one.
        let drawn = matches!(target, WriteTarget::Ed { .. }).then(|| match &case {
            Some(case) => CaseReference {
                reference: case.reference.clone(),
                root: case.root.clone(),
            },
            None => {
                let reference = CaseRef::draw();
                let root = access
                    .origin
                    .between
                    .as_ref()
                    .map_or_else(|| reference.clone(), |between| between.case.root.clone());
                CaseReference { reference, root }
            }
        });
        // The media tried before the one it goes by: their connections have no address of the
        // person (docs/digital-executive-v1-writes-first.md §2.6).
        let mut without: Vec<String> = Vec::new();
        let conversation = match (&target, &drawn) {
            (WriteTarget::Ed { member, .. }, Some(drawn)) => {
                match access.ed_conversation(tool, &member.ilk, &drawn.reference) {
                    Ok(conversation) => conversation,
                    Err(error) => return Ok(refused(error)),
                }
            }
            (
                WriteTarget::Io {
                    order, recipient, ..
                },
                _,
            ) => {
                // Asked of every connection it may go by, before any opens: the one named, or
                // with none named all of them, so that a conversation the case has with them by
                // any of the ED's media is where to write.
                if !by_address {
                    for connection in order {
                        if let Some(error) = talking(person.as_deref(), &label, &connection.channel)
                        {
                            return Ok(refused(error));
                        }
                    }
                }
                let mut opened = None;
                for connection in order {
                    match open_conversation(access.timers.router(), connection, recipient).await {
                        Ok(conversation) => {
                            opened = Some(conversation);
                            break;
                        }
                        // This connection has no address of them: the next one is tried.
                        Err(refusal) if refusal.no_address => {
                            without.push(connection.channel.clone());
                        }
                        Err(refusal) => return Ok(refused(to_error(refusal))),
                    }
                }
                match opened {
                    Some(conversation) => conversation,
                    None => {
                        let others = media
                            .iter()
                            .filter(|medium| !without.contains(*medium))
                            .cloned()
                            .collect::<Vec<_>>();
                        let nowhere = no_address_of(&label, &without, &others);
                        return Ok(refused(to_error(nowhere)));
                    }
                }
            }
            (WriteTarget::Ed { .. }, None) => {
                return Ok(refused(tool_error(
                    tool,
                    NOT_OPENED,
                    "the case's reference was not made: nothing was sent.",
                    false,
                )))
            }
        };
        // An address: its holder is the one the mailbox found or registered, named as identity
        // names them, else by the name the address gives. Nothing went yet.
        let label = match conversation.person_ilk.as_deref().filter(|_| by_address) {
            Some(holder) => {
                if no_room(Some(holder)) {
                    return Ok(refused(case_full()));
                }
                let label = person_label(&directory, holder, Some(&label));
                if let Some(error) = talking(Some(holder), &label, channel_of(&conversation)) {
                    return Ok(refused(error));
                }
                label
            }
            None => label,
        };
        // A medium with one conversation per person gave back the one this turn answers: the
        // turn's answer goes there, and nothing was sent at the open.
        if drawn.is_none() && answered == Some(conversation.thread_id.as_str()) {
            let others = others_than(channel_of(&conversation));
            return Ok(refused(this_conversation(&label, &others)));
        }
        // Off mail a first message has no subject line: one written for mail is left out.
        let text = match &drawn {
            Some(_) => text,
            None => text_by(&text, channel_of(&conversation)),
        };
        // It goes now.
        let went = match &drawn {
            Some(drawn) => {
                access
                    .send_to_ed(
                        tool,
                        &store,
                        &conversation,
                        &text,
                        forwarding.as_ref(),
                        &files,
                        &BetweenEds::of(BetweenEdsKind::Consult),
                        drawn,
                    )
                    .await
            }
            None => access
                .send(tool, &conversation, &text, forwarding.as_ref(), &files)
                .await
                .map(|_| None),
        };
        let matter = match went {
            Ok(matter) => matter,
            Err(error) => {
                // The medium it was tried by, which its refusal's line does not say (A-564).
                tracing::info!(
                    node_name = %access.node_name(),
                    op = tool,
                    channel = %channel_of(&conversation),
                    "a case's message did not go by the medium it was tried by"
                );
                return Ok(refused(error));
            }
        };
        // The case records it, in one write: the case named, or the one it opens with it.
        let channel = channel_of(&conversation).to_string();
        let with = sent_part(forwarding.as_ref(), &files);
        let line = if drawn.is_some() {
            format!("You wrote to {label}, an ED of your legal entity, by the internal path{with}.")
        } else {
            format!("You wrote to {label}, in a new conversation ({channel}){with}.")
        };
        let asked = conversation.person_ilk.clone().map(|ilk| CasePerson {
            ilk,
            role: CaseRole::Asked,
            label: label.clone(),
        });
        let joined = CaseConversation {
            conversation: conversation.clone(),
            joined: CaseJoin::Opened,
        };
        let now_ms = Utc::now().timestamp_millis();
        let recorded = match &case {
            Some(case) => store
                .join(
                    &case.id,
                    &CaseJoining {
                        person: asked,
                        conversation: Some(joined),
                        line: Some(line),
                    },
                    now_ms,
                )
                .map(|joined| {
                    joined.map(|joined| WrittenCase {
                        id: case.id.clone(),
                        opened: None,
                        reopened: joined.reopened,
                    })
                }),
            None => {
                let what = what.as_deref().unwrap_or_default();
                let (mut new, for_label) = turn_case(&directory, &access.origin, what);
                new.people.extend(asked);
                new.conversations.push(joined);
                new.lines.push(line);
                new.reference = drawn.as_ref().map(|drawn| drawn.reference.clone());
                store.open_case(&new, now_ms).map(|opened| {
                    opened.map(|id| WrittenCase {
                        opened: Some(opened_sentence(&id, for_label.as_deref())),
                        id,
                        reopened: false,
                    })
                })
            }
        };
        let by = match &drawn {
            Some(_) => String::new(),
            None => went_by(&channel, &without),
        };
        let sent = with_matter(
            format!("Your message to {label} went{by}, in a new conversation of the case{with}."),
            matter.as_deref(),
        );
        let written = match recorded {
            Ok(Ok(written)) => written,
            Ok(Err(refusal)) => {
                let case = case.as_ref().map(|case| &case.id);
                return Ok(access.not_recorded(tool, case, &sent, &refusal.message()));
            }
            Err(err) => {
                let case = case.as_ref().map(|case| &case.id);
                return Ok(access.not_recorded(tool, case, &sent, &err.to_string()));
            }
        };
        tracing::info!(
            node_name = %access.node_name(),
            op = tool,
            case = %written.id,
            opened = written.opened.is_some(),
            reopened = written.reopened,
            io_node = %conversation.io_node,
            channel = %channel,
            fell = without.len(),
            by_address,
            between_eds = drawn.is_some(),
            forwarded = forwarding.is_some(),
            files = files.blobs.len(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case's message went, in a new conversation"
        );
        let mut answer = json!({
            "status": "ok",
            "case": written.id.as_str(),
            "to": label,
            "sent": access.with_turns_answer(sent),
        });
        if let Some(opened) = written.opened {
            answer["opened"] = json!(opened);
        }
        if written.reopened {
            answer["reopened"] = json!(reopened_sentence(&written.id));
        }
        Ok(answer)
    }
}

/// What a message's answer and line add when it forwarded the turn's and carried files: `,
/// forwarding the message of Juan Perez, with pedido.pdf`.
fn sent_part(forwarding: Option<&Forwarding>, files: &NamedFiles) -> String {
    let forwarded = forwarding.map_or_else(String::new, |forwarding| {
        format!(", forwarding the message of {}", forwarding.writer)
    });
    format!("{forwarded}{}", files.with_part())
}

/// Whom a `case_write` writes to: an ED of the legal entity, by the internal path, or anyone else
/// by one of the ED's own connections: those it is tried by, in order (`write_order`), and all
/// the ED has.
enum WriteTarget {
    Ed {
        member: Person,
        label: String,
    },
    Io {
        order: Vec<Connection>,
        recipient: Recipient,
        connections: Vec<Connection>,
    },
}

/// The case a `case_write` recorded its message in.
struct WrittenCase {
    id: CaseId,
    /// What its answer says of the case it opened.
    opened: Option<String>,
    /// Whether the case was closed, and is open again with it.
    reopened: bool,
}

/// Whether `text` is written as an address: a mail address, or one with its medium before it,
/// `<channel>://<address>` (FINDINGS A-497).
fn is_address(text: &str) -> bool {
    text.contains('@') || text.contains("://")
}

/// The part of a person's label that is their name: the label, which names by name alone
/// (`person_label`), or what stands before a bracket in one written before that; none for a label
/// that is an address or an ILK.
fn label_name(label: &str) -> Option<&str> {
    let name = match label.trim().rsplit_once(" (") {
        Some((name, _)) => name,
        None => label.trim(),
    };
    (!is_address(name) && !name.starts_with("ilk:")).then_some(name)
}

/// The people of `people` that `fits` takes.
fn people_where(people: &[CasePerson], fits: impl Fn(&CasePerson) -> bool) -> Vec<&CasePerson> {
    people.iter().filter(|person| fits(person)).collect()
}

/// The people of `people` that `whom` names (§3.2): by their ILK or the ILK of anyone merged with
/// them (`who`), by their label whole, or by name, each of whose words starts a word of their name.
/// An address names nobody: a case's label is a name alone, and the ED's software looks no address
/// up (docs/ich-and-identifiers-v1.md §3.4, §6.3).
fn named_people<'a>(people: &'a [CasePerson], whom: &str, who: &IlkAliases) -> Vec<&'a CasePerson> {
    let whom = whom.trim();
    let by_ilk = people_where(people, |person| who.same_person(&person.ilk, whom));
    if !by_ilk.is_empty() {
        return by_ilk;
    }
    let by_label = people_where(people, |person| {
        person.label.trim().eq_ignore_ascii_case(whom)
    });
    if !by_label.is_empty() {
        return by_label;
    }
    if is_address(whom) {
        return Vec::new();
    }
    let words = words_of(whom);
    if words.is_empty() {
        return Vec::new();
    }
    people_where(people, |person| {
        label_name(&person.label).is_some_and(|name| name_matches(&words, name))
    })
}

#[async_trait]
impl AgentTool for CaseTellTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_TELL_TOOL.to_string(),
            summary: TELL_SUMMARY.to_string(),
            when_to_use: TELL_WHEN.to_string(),
            limits: vec![
                TELL_WHOM_LIMIT.to_string(),
                TELL_TEXT_LIMIT.to_string(),
                TELL_CLOSED_LIMIT.to_string(),
                TELL_FORWARD_LIMIT.to_string(),
            ],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "case": case_input(),
                    "whom": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_TO_MAX_CHARS,
                        "description": WHOM_INPUT
                    },
                    "text": text_input(),
                    "forward": {"type": "boolean", "description": TELL_FORWARD_INPUT},
                    "files": files_input(FILES_INPUT)
                },
                "required": ["case", "whom", "text"],
                "additionalProperties": false
            }),
            output: output(
                TELL_RETURNS,
                &["case", "to", "sent", "reopened"],
                &["case", "to", "sent"],
            ),
            errors: vec![
                not_confirmed_error(),
                cases_too_long_error(),
                no_such_case_error(),
                too_many_cases_error(),
                ToolErrorCode::new(NOT_IN_CASE, NOT_IN_CASE_MEANING),
                ToolErrorCode::new(SEVERAL_PEOPLE, TELL_SEVERAL_MEANING),
                ToolErrorCode::new(THIS_CONVERSATION, THIS_CONVERSATION_MEANING),
                not_forwardable_error(),
            ]
            .into_iter()
            .chain(files_errors())
            .chain([
                ToolErrorCode::new(NOT_SENT, NOT_SENT_MEANING),
                ToolErrorCode::new(NOT_RECORDED, NOT_RECORDED_MEANING),
                cases_unavailable_error(),
            ])
            .collect(),
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_TELL_TOOL;
        let args: CaseTellArgs = arguments(
            tool,
            "{case, whom, text, forward?, files?}",
            arguments_value,
        )?;
        let access = &self.access;
        if let Err(error) = access.confirmed(tool) {
            return Ok(error);
        }
        let whom = one_line(&args.whom);
        let text = args.text.trim().to_string();
        if whom.is_empty() {
            return Err(empty(tool, "whom"));
        }
        if text.is_empty() {
            return Err(empty(tool, "text"));
        }
        let named = args.case.trim();
        let refused = |error: Value| access.refused(tool, Some(named), error, started);
        let case = match within(tool, "whom", &whom, CASE_TO_MAX_CHARS)
            .and_then(|()| within(tool, "text", &text, CASE_TEXT_MAX_CHARS))
            .and_then(|()| access.store(tool))
            .and_then(|store| case_to_work_in(tool, &store, named).map(|case| (store, case)))
        {
            Ok(found) => found,
            Err(error) => return Ok(refused(error)),
        };
        let (store, case) = case;
        // The message it forwards: the turn's, when it has one to forward.
        let forwarding = match args.forward.then(|| access.forward(tool)).transpose() {
            Ok(forwarding) => forwarding,
            Err(error) => return Ok(refused(error)),
        };
        // Its files: files of the turn, by name.
        let files = match access.files(tool, &args.files).await? {
            Ok(files) => files,
            Err(error) => return Ok(refused(error)),
        };
        let who = store.people();
        let people = named_people(&case.people, &whom, &who);
        let person = match people.as_slice() {
            [] => {
                return Ok(refused(tool_error(
                    tool,
                    NOT_IN_CASE,
                    &format!(
                        "no one of case {} is {whom:?}: its people are {}. case_write writes to \
                         someone new.",
                        case.id,
                        case.people
                            .iter()
                            .map(|person| person.label.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    false,
                )))
            }
            [person] => *person,
            several => {
                return Ok(refused(tool_error(
                    tool,
                    SEVERAL_PEOPLE,
                    &format!(
                        "several people of case {} are {whom:?}: {}. Write the whole name of the \
                         one you mean.",
                        case.id,
                        several
                            .iter()
                            .map(|person| person.label.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    false,
                )))
            }
        };
        // Their conversation in the case that takes an answer, the last that joined, never the one
        // the turn's answer goes to.
        let theirs = case
            .conversations
            .iter()
            .filter(|entry| {
                entry
                    .conversation
                    .person_ilk
                    .as_deref()
                    .is_some_and(|ilk| who.same_person(ilk, &person.ilk))
            })
            .collect::<Vec<_>>();
        // The turn's answer goes to its conversation's person, an IO's or another ED's.
        let answered = access
            .origin
            .answered()
            .or_else(|| {
                access
                    .origin
                    .between
                    .as_ref()
                    .and(access.origin.conversation.as_ref())
            })
            .map(|conversation| conversation.thread_id.as_str());
        let is_answered =
            |entry: &CaseConversation| Some(entry.conversation.thread_id.as_str()) == answered;
        let Some(target) = theirs.iter().rev().find(|entry| {
            !is_answered(entry)
                && (entry.conversation.takes_answer || is_internal(&entry.conversation))
        }) else {
            let error = if theirs.iter().any(|entry| is_answered(entry)) {
                tool_error(
                    tool,
                    THIS_CONVERSATION,
                    &format!(
                        "{} is this conversation's person: your answer goes to them. Write it \
                         there; nothing was sent.",
                        person.label
                    ),
                    false,
                )
            } else {
                let why = if theirs.is_empty() {
                    ""
                } else {
                    " that takes an answer"
                };
                tool_error(
                    tool,
                    NOT_IN_CASE,
                    &format!(
                        "case {} has no conversation with {}{why}: case_write writes to them in a \
                         new one. Nothing was sent.",
                        case.id, person.label
                    ),
                    false,
                )
            };
            return Ok(refused(error));
        };
        let conversation = &target.conversation;
        // Another ED of the case goes by the internal path: an answer to whom the case is for, else
        // a consult (docs/digital-executive-v1-layer-3.md, step 3).
        let went = if is_internal(conversation) {
            let reference = CaseReference {
                reference: case.reference.clone(),
                root: case.root.clone(),
            };
            let kind = match person.role {
                CaseRole::For => BetweenEdsKind::Answer,
                CaseRole::Asked => BetweenEdsKind::Consult,
            };
            access
                .send_to_ed(
                    tool,
                    &store,
                    conversation,
                    &text,
                    forwarding.as_ref(),
                    &files,
                    &BetweenEds::of(kind),
                    &reference,
                )
                .await
        } else {
            access
                .send(tool, conversation, &text, forwarding.as_ref(), &files)
                .await
                .map(|_| None)
        };
        let matter = match went {
            Ok(matter) => matter,
            Err(error) => return Ok(refused(error)),
        };
        let channel = channel_of(conversation);
        let forwarded = sent_part(forwarding.as_ref(), &files);
        let sent = with_matter(
            format!(
                "Your message to {} went, in their conversation ({channel}){forwarded}.",
                person.label
            ),
            matter.as_deref(),
        );
        let line = format!(
            "You wrote to {}, in their conversation ({channel}){forwarded}.",
            person.label
        );
        let reopened = match store.told(&case.id, &line, Utc::now().timestamp_millis()) {
            Ok(Ok(reopened)) => reopened,
            Ok(Err(refusal)) => {
                return Ok(access.not_recorded(tool, Some(&case.id), &sent, &refusal.message()))
            }
            Err(err) => {
                return Ok(access.not_recorded(tool, Some(&case.id), &sent, &err.to_string()))
            }
        };
        tracing::info!(
            node_name = %access.node_name(),
            op = tool,
            case = %case.id,
            reopened,
            io_node = %conversation.io_node,
            channel = %channel,
            forwarded = forwarding.is_some(),
            files = files.blobs.len(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case's message went, in its person's conversation"
        );
        let mut answer = json!({
            "status": "ok",
            "case": case.id.as_str(),
            "to": person.label,
            "sent": access.with_turns_answer(sent),
        });
        if reopened {
            answer["reopened"] = json!(reopened_sentence(&case.id));
        }
        Ok(answer)
    }
}

#[async_trait]
impl AgentTool for CaseNoteTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_NOTE_TOOL.to_string(),
            summary: NOTE_SUMMARY.to_string(),
            when_to_use: NOTE_WHEN.to_string(),
            limits: vec![format!(
                "`line` up to {CASE_LINE_MAX_CHARS} characters, one line: the tool dates it."
            )],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "case": case_input(),
                    "line": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_LINE_MAX_CHARS,
                        "description": LINE_INPUT
                    }
                },
                "required": ["case", "line"],
                "additionalProperties": false
            }),
            output: output(NOTE_RETURNS, &["case"], &["case"]),
            errors: vec![
                not_confirmed_error(),
                cases_too_long_error(),
                no_such_case_error(),
                case_closed_error(),
                cases_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_NOTE_TOOL;
        let args: CaseNoteArgs = arguments(tool, "{case, line}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(tool) {
            return Ok(error);
        }
        let line = one_line(&args.line);
        if line.is_empty() {
            return Err(empty(tool, "line"));
        }
        let named = args.case.trim();
        let refused = |error: Value| access.refused(tool, Some(named), error, started);
        let store = match within(tool, "line", &line, CASE_LINE_MAX_CHARS)
            .and_then(|()| access.store(tool))
        {
            Ok(store) => store,
            Err(error) => return Ok(refused(error)),
        };
        let Some(id) = CaseId::parse(named) else {
            return Ok(refused(refusal_error(tool, &CaseRefusal::NoSuchCase)));
        };
        match store.note(&id, &line, Utc::now().timestamp_millis()) {
            Ok(Ok(())) => {
                tracing::info!(
                    node_name = %access.node_name(),
                    op = tool,
                    case = %id,
                    latency_ms = started.elapsed().as_millis() as u64,
                    "a case's note written"
                );
                Ok(json!({"status": "ok", "case": id.as_str()}))
            }
            Ok(Err(refusal)) => Ok(refused(refusal_error(tool, &refusal))),
            Err(err) => Ok(refused(store_error(tool, &err))),
        }
    }
}

#[async_trait]
impl AgentTool for CaseReadTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_READ_TOOL.to_string(),
            summary: READ_SUMMARY.to_string(),
            when_to_use: READ_WHEN.to_string(),
            limits: vec![format!(
                "The last {CASE_READ_LINES} lines of its log. A closed case is read until it is \
                 deleted, {CASE_CLOSED_KEPT_DAYS} days after it closed."
            )],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {"case": case_input()},
                "required": ["case"],
                "additionalProperties": false
            }),
            output: output(READ_RETURNS, &["case", "text"], &["case", "text"]),
            errors: vec![
                not_confirmed_error(),
                no_such_case_error(),
                cases_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_READ_TOOL;
        let args: CaseReadArgs = arguments(tool, "{case}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(tool) {
            return Ok(error);
        }
        let named = args.case.trim();
        let refused = |error: Value| access.refused(tool, Some(named), error, started);
        let store = match access.store(tool) {
            Ok(store) => store,
            Err(error) => return Ok(refused(error)),
        };
        let found = match CaseId::parse(named) {
            Some(id) => store.case(&id, CASE_READ_LINES),
            None => Ok(None),
        };
        match found {
            Ok(Some(case)) => {
                tracing::info!(
                    node_name = %access.node_name(),
                    op = tool,
                    case = %case.id,
                    latency_ms = started.elapsed().as_millis() as u64,
                    "a case read"
                );
                Ok(json!({
                    "status": "ok",
                    "case": case.id.as_str(),
                    "text": render_case(&case, access.zone, access.here(), &store.people()),
                }))
            }
            Ok(None) => Ok(refused(refusal_error(tool, &CaseRefusal::NoSuchCase))),
            Err(err) => Ok(refused(store_error(tool, &err))),
        }
    }
}

#[async_trait]
impl AgentTool for CaseCloseTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_CLOSE_TOOL.to_string(),
            summary: CLOSE_SUMMARY.to_string(),
            when_to_use: CLOSE_WHEN.to_string(),
            limits: vec![
                format!("`outcome` up to {CASE_LINE_MAX_CHARS} characters."),
                format!(
                    "A case nothing moves in for {CASE_IDLE_DAYS} days closes by itself; a closed \
                     case is deleted {CASE_CLOSED_KEPT_DAYS} days later. Until then it opens again \
                     with a message to someone of it, or a task in it."
                ),
            ],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "case": case_input(),
                    "outcome": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_LINE_MAX_CHARS,
                        "description": OUTCOME_INPUT
                    }
                },
                "required": ["case", "outcome"],
                "additionalProperties": false
            }),
            output: {
                let mut output = output(CLOSE_RETURNS, &["case", "outcome"], &["case", "outcome"]);
                for field in ["canceled", "not_canceled"] {
                    output["properties"][field] =
                        json!({"type": "array", "items": {"type": "string"}});
                }
                output["required"] = json!(["status", "case", "outcome", "canceled"]);
                output
            },
            errors: vec![
                not_confirmed_error(),
                cases_too_long_error(),
                no_such_case_error(),
                case_closed_error(),
                cases_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_CLOSE_TOOL;
        let args: CaseCloseArgs = arguments(tool, "{case, outcome}", arguments_value)?;
        let access = &self.access;
        if let Err(error) = access.confirmed(tool) {
            return Ok(error);
        }
        let outcome = one_line(&args.outcome);
        if outcome.is_empty() {
            return Err(empty(tool, "outcome"));
        }
        let named = args.case.trim();
        let refused = |error: Value| access.refused(tool, Some(named), error, started);
        let store = match within(tool, "outcome", &outcome, CASE_LINE_MAX_CHARS)
            .and_then(|()| access.store(tool))
        {
            Ok(store) => store,
            Err(error) => return Ok(refused(error)),
        };
        let Some(id) = CaseId::parse(named) else {
            return Ok(refused(refusal_error(tool, &CaseRefusal::NoSuchCase)));
        };
        let alarms = match store.close(&id, &outcome, Utc::now().timestamp_millis()) {
            Ok(Ok(alarms)) => alarms,
            Ok(Err(refusal)) => return Ok(refused(refusal_error(tool, &refusal))),
            Err(err) => return Ok(refused(store_error(tool, &err))),
        };
        // Its pending tasks leave with it (§3.4).
        let (canceled, not_canceled) = cancel_alarms(&access.timers, &alarms).await;
        tracing::info!(
            node_name = %access.node_name(),
            op = tool,
            case = %id,
            outcome = %outcome,
            canceled = canceled.len(),
            not_canceled = not_canceled.len(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case closed"
        );
        let mut answer = json!({
            "status": "ok",
            "case": id.as_str(),
            "outcome": outcome,
            "canceled": canceled,
        });
        if !not_canceled.is_empty() {
            answer["not_canceled"] = json!(not_canceled);
            answer["note"] = json!(
                "SY.timer did not cancel these tasks now: close each with task_close, or let it \
                 come due and answer nothing."
            );
        }
        Ok(answer)
    }
}

#[async_trait]
impl AgentTool for CasePassTool {
    fn card() -> ToolCard {
        ToolCard {
            name: CASE_PASS_TOOL.to_string(),
            summary: PASS_SUMMARY.to_string(),
            when_to_use: PASS_WHEN.to_string(),
            limits: vec![PASS_TO_LIMIT.to_string(), PASS_CLOSES_LIMIT.to_string()],
            present_when: CASES_PRESENT_WHEN.to_string(),
            input: json!({
                "type": "object",
                "properties": {
                    "case": case_input(),
                    "to": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_TO_MAX_CHARS,
                        "description": TO_INPUT
                    },
                    "why": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": CASE_TEXT_MAX_CHARS,
                        "description": WHY_INPUT
                    }
                },
                "required": ["case", "to", "why"],
                "additionalProperties": false
            }),
            output: output(
                PASS_RETURNS,
                &["case", "to", "sent", "introduce"],
                &["case", "to", "sent", "introduce"],
            ),
            errors: vec![
                not_confirmed_error(),
                ToolErrorCode::new(NO_LEGAL_ENTITY, NO_LEGAL_ENTITY_MEANING),
                no_such_case_error(),
                case_closed_error(),
                ToolErrorCode::new(NO_CONTACT, NO_CONTACT_MEANING),
                ToolErrorCode::new(NOT_A_MEMBER, NOT_A_MEMBER_MEANING),
                ToolErrorCode::new(SEVERAL_PEOPLE, PASS_SEVERAL_MEANING),
                ToolErrorCode::new(TO_ITSELF, TO_ITSELF_MEANING),
                ToolErrorCode::new(PASSED_BY, PASSED_BY_MEANING),
                ToolErrorCode::new(NOT_OPENED, NOT_OPENED_MEANING),
                ToolErrorCode::new(NOT_SENT, NOT_SENT_MEANING),
                ToolErrorCode::new(NOT_RECORDED, NOT_RECORDED_MEANING),
                cases_unavailable_error(),
            ],
        }
    }

    async fn call(&self, arguments_value: Value) -> Result<Value> {
        let started = Instant::now();
        let tool = CASE_PASS_TOOL;
        let args: CasePassArgs = arguments(tool, "{case, to, why}", arguments_value)?;
        let access = &self.access;
        let ed = match access.confirmed(tool) {
            Ok(ed) => ed.to_string(),
            Err(error) => return Ok(error),
        };
        let to = one_line(&args.to);
        let why = args.why.trim().to_string();
        if to.is_empty() {
            return Err(empty(tool, "to"));
        }
        if why.is_empty() {
            return Err(empty(tool, "why"));
        }
        let named = args.case.trim();
        let refused = |error: Value| access.refused(tool, Some(named), error, started);
        let store = match within(tool, "to", &to, CASE_TO_MAX_CHARS)
            .and_then(|()| within(tool, "why", &why, CASE_TEXT_MAX_CHARS))
            .and_then(|()| access.store(tool))
        {
            Ok(store) => store,
            Err(error) => return Ok(refused(error)),
        };
        // The case: open, or passed already, whose contact's new message goes on.
        let case = match CaseId::parse(named).map(|id| store.case(&id, PASS_LOG_LINES)) {
            Some(Ok(Some(case))) => case,
            Some(Err(err)) => return Ok(refused(store_error(tool, &err))),
            _ => {
                let mut error = refusal_error(tool, &CaseRefusal::NoSuchCase);
                error["case"] = json!(named);
                return Ok(refused(error));
            }
        };
        let passed_already = case.passed_to.is_some();
        if case.closed.is_some() && !passed_already {
            return Ok(refused(refusal_error(tool, &CaseRefusal::CaseClosed)));
        }
        // Its contact: whom it is for, and their conversation of a channel when it has one.
        let Some(contact) = case
            .people
            .iter()
            .find(|person| person.role == CaseRole::For)
            .cloned()
        else {
            return Ok(refused(tool_error(
                tool,
                NO_CONTACT,
                &format!(
                    "case {} is for no one but you: there is no contact to pass. Nothing was done.",
                    case.id
                ),
                false,
            )));
        };
        // The turn's conversation is theirs whenever its person is the contact, one the case holds
        // or a new one, which joins the case with the pass (FINDINGS A-498); else the last the case
        // holds with them.
        let who = store.people();
        let turns = access
            .origin
            .conversation
            .as_ref()
            .filter(|conversation| is_with(conversation, &contact.ilk, &who))
            .cloned();
        let joins = turns
            .as_ref()
            .filter(|turn| {
                !case
                    .conversations
                    .iter()
                    .any(|entry| entry.conversation.thread_id == turn.thread_id)
            })
            .map(|turn| CaseConversation {
                conversation: turn.clone(),
                joined: CaseJoin::AskedIn,
            });
        let contact_conversation = turns.or_else(|| {
            case.conversations
                .iter()
                .rev()
                .map(|entry| &entry.conversation)
                .find(|conversation| is_with(conversation, &contact.ilk, &who))
                .cloned()
        });
        let in_its_conversation = contact_conversation
            .as_ref()
            .is_some_and(|conversation| access.here() == Some(conversation.thread_id.as_str()));
        // Whom it goes to: one member of the legal entity, neither this ED nor whoever passed it.
        let Some(chart) = access.chart() else {
            return Ok(refused(tool_error(
                tool,
                NO_LEGAL_ENTITY,
                "your tenant has no legal entity, or its structure has not reached you yet: there \
                 is nobody to pass it to. Nothing was done.",
                false,
            )));
        };
        // How the history names this ED's own turns: a case passes only between members.
        let Some(ed_label) = chart.member(&ed).map(|me| chart.member_line(me)) else {
            return Ok(refused(tool_error(
                tool,
                NO_LEGAL_ENTITY,
                &format!(
                    "you hold no position in {}'s structure: a case passes only between its \
                     members. Nothing was done.",
                    chart.name
                ),
                false,
            )));
        };
        let member = match chart.members_named(&to).as_slice() {
            [] => {
                return Ok(refused(tool_error(
                    tool,
                    NOT_A_MEMBER,
                    &format!(
                        "nobody of {}'s structure is {to:?}: org_chart says who handles what. \
                         Nothing was done.",
                        chart.name
                    ),
                    false,
                )))
            }
            [member] => (*member).clone(),
            several => {
                let named = several
                    .iter()
                    .map(|member| chart.member_line(member))
                    .collect::<Vec<_>>()
                    .join("; ");
                return Ok(refused(tool_error(
                    tool,
                    SEVERAL_PEOPLE,
                    &format!("several members are {to:?}: {named}. Write the full name."),
                    false,
                )));
            }
        };
        let label = chart.member_line(&member);
        drop(chart);
        if member.ilk.eq_ignore_ascii_case(&ed) {
            return Ok(refused(tool_error(
                tool,
                TO_ITSELF,
                "that is you: the case is yours already. Nothing was done.",
                false,
            )));
        }
        if case
            .passed_by
            .as_ref()
            .is_some_and(|by| by.ilk.eq_ignore_ascii_case(&member.ilk))
        {
            return Ok(refused(tool_error(
                tool,
                PASSED_BY,
                &format!(
                    "{label} passed this case to you: never send a problem back to whoever passed \
                     it. Solve it, pass it to its owner, or escalate to your boss. Nothing was done."
                ),
                false,
            )));
        }
        // A new message of its contact that copies the new owner reached them already: nothing goes
        // on, and they answer it (docs/digital-executive-v1-layer-3.md, step 3's decided (1)).
        let copied = in_its_conversation
            && access
                .origin
                .written
                .as_deref()
                .is_some_and(|written| names_in_head(written, &member.emails));
        if passed_already && copied {
            tracing::info!(
                node_name = %access.node_name(),
                op = tool,
                case = %case.id,
                latency_ms = started.elapsed().as_millis() as u64,
                "a passed case's new message copies its owner: nothing went on"
            );
            return Ok(json!({
                "status": "ok",
                "case": case.id.as_str(),
                "to": label,
                "sent": format!("Nothing went: {label} is in copy of this message, and answers it."),
                "introduce": "Nothing to introduce: leave this message unanswered (no_answer).",
            }));
        }
        // What goes with it: the case, its contact, and, when this turn is in its conversation, the
        // conversation and the message answered, forwarded with its files.
        let files = match access.files(tool, &[]).await? {
            Ok(files) => files,
            Err(error) => return Ok(refused(error)),
        };
        let directory = read_directory(&access.timers);
        let forwarding = in_its_conversation
            .then(|| access.forward(tool).ok())
            .flatten();
        // People are named as a case names them, never by ILK (FINDINGS A-497).
        let channel = contact_conversation
            .as_ref()
            .and_then(|conversation| conversation.channel.clone());
        let label_of = |ilk: &str| person_label(&directory, ilk, None);
        let writer = access
            .origin
            .conversation
            .as_ref()
            .and_then(|conversation| conversation.person_ilk.as_deref())
            .filter(|_| in_its_conversation);
        // The message answered goes once: forwarded when it can be, else as the history's last turn.
        let current = access
            .origin
            .written
            .clone()
            .filter(|_| in_its_conversation && forwarding.is_none())
            .map(|text| {
                (
                    // The turn's writer, by the name their medium showed when identity has none.
                    writer
                        .map(|ilk| {
                            person_label(&directory, ilk, access.origin.shown_name.as_deref())
                        })
                        .unwrap_or_else(|| contact.label.clone()),
                    text,
                )
            });
        let pass = Pass {
            what: case.what.clone(),
            log: case.log.iter().map(|line| line.text.clone()).collect(),
            contact: PassContact {
                ilk: contact.ilk.clone(),
                name: person_name(&directory, &contact.ilk)
                    .or_else(|| label_name(&contact.label).map(str::to_string)),
                // The medium they talked by; where to write to them is the new owner's node's to
                // find, by their ILK (docs/ich-and-identifiers-v1.md §7.2).
                channel: channel.clone(),
            },
            history: if in_its_conversation {
                pass_history(&access.origin.recent, current, &ed_label, label_of)
            } else {
                Vec::new()
            },
        };
        let reference = CaseReference {
            reference: case.reference.clone(),
            root: case.root.clone(),
        };
        let with = sent_part(forwarding.as_ref(), &files);
        // It goes now: to an ED by the internal path, to a person by mail.
        let (conversation, sent) = if member.is_ed {
            let conversation = match access.ed_conversation(tool, &member.ilk, &case.reference) {
                Ok(conversation) => conversation,
                Err(error) => return Ok(refused(error)),
            };
            let between = BetweenEds {
                kind: BetweenEdsKind::Pass,
                pass: Some(pass),
            };
            let matter = match access
                .send_to_ed(
                    tool,
                    &store,
                    &conversation,
                    &why,
                    forwarding.as_ref(),
                    &files,
                    &between,
                    &reference,
                )
                .await
            {
                Ok(matter) => matter,
                Err(error) => return Ok(refused(error)),
            };
            let sent = with_matter(
                format!(
                    "The case went to {label}, by the internal path, with its log and its \
                     conversation{with}."
                ),
                matter.as_deref(),
            );
            (conversation, sent)
        } else {
            // A person is named by ILK: the mailbox's node finds their declared mail
            // (docs/ich-and-identifiers-v1.md §7.2), or says it has none.
            let recipient = Recipient::person(&member.ilk, &label);
            let mailbox = match mailbox_of(&directory, &ed, access.system_mailbox.as_deref()) {
                Ok(mailbox) => mailbox,
                Err(refusal) => return Ok(refused(refused_by(tool, refusal))),
            };
            let conversation =
                match open_conversation(access.timers.router(), &mailbox, &recipient).await {
                    Ok(conversation) => conversation,
                    Err(refusal) => return Ok(refused(refused_by(tool, refusal))),
                };
            let text = pass_mail_text(&why, &pass);
            if let Err(error) = access
                .send(tool, &conversation, &text, forwarding.as_ref(), &files)
                .await
            {
                return Ok(refused(error));
            }
            let sent = format!(
                "The case went to {label} by mail, with its log and its conversation{with}."
            );
            (conversation, sent)
        };
        // The case records it: the conversation with the new owner joins it, and it closes as
        // passed; a case passed already takes only its line.
        let now_ms = Utc::now().timestamp_millis();
        if !passed_already {
            let joining = CaseJoining {
                person: Some(CasePerson {
                    ilk: member.ilk.clone(),
                    role: CaseRole::Asked,
                    label: label.clone(),
                }),
                conversation: Some(CaseConversation {
                    conversation: conversation.clone(),
                    joined: CaseJoin::Opened,
                }),
                line: None,
            };
            if let Err(why) = store
                .join(&case.id, &joining, now_ms)
                .map_err(|err| err.to_string())
                .and_then(|joined| joined.map_err(|refusal| refusal.message()))
            {
                tracing::warn!(
                    node_name = %access.node_name(),
                    op = tool,
                    case = %case.id,
                    reason = %why,
                    "a passed case did not take the conversation with its new owner"
                );
            }
        }
        let line = if passed_already {
            format!(
                "You sent {}'s new message on to {label}{with}.",
                contact.label
            )
        } else if member.is_ed {
            format!("You passed it to {label}, by the internal path{with}.")
        } else {
            format!("You passed it to {label}, by mail{with}.")
        };
        let party = CaseParty {
            ilk: member.ilk.clone(),
            label: label.clone(),
        };
        let alarms = match store.pass(&case.id, &party, &line, joins.as_ref(), now_ms) {
            Ok(Ok(alarms)) => alarms,
            Ok(Err(refusal)) => {
                return Ok(access.not_recorded(tool, Some(&case.id), &sent, &refusal.message()))
            }
            Err(err) => {
                return Ok(access.not_recorded(tool, Some(&case.id), &sent, &err.to_string()))
            }
        };
        let (canceled, not_canceled) = cancel_alarms(&access.timers, &alarms).await;
        // The introduction: on mail, what goes to the contact in their conversation in this turn
        // goes with the new owner in copy, named by ILK: the node finds their address
        // (docs/ich-and-identifiers-v1.md §7.2). Only an owner with a declared mail is copied, so
        // no introduction is refused for one without.
        let on_mail = contact_conversation
            .as_ref()
            .filter(|conversation| conversation.channel.as_deref() == Some("email"));
        let introduce = match (on_mail, member.emails.first()) {
            (Some(conversation), Some(_)) => {
                access.copies.add(&conversation.thread_id, &member.ilk);
                if in_its_conversation && access.origin.answered().is_some() {
                    format!(
                        "Your answer to {} in this conversation introduces them: say that {label} \
                         handles it and will answer. It goes with {label} in copy.",
                        contact.label
                    )
                } else {
                    format!(
                        "Introduce them now with case_tell to {}: say that {label} handles it and \
                         will answer. It goes with {label} in copy.",
                        contact.label
                    )
                }
            }
            _ => format!(
                "Introduce them now, in your answer or with case_tell: tell {} that {label} \
                 handles it and will write to them. {label} can write to them by name.",
                contact.label
            ),
        };
        tracing::info!(
            node_name = %access.node_name(),
            op = tool,
            case = %case.id,
            case_root = %case.root,
            to_ed = member.is_ed,
            passed_already,
            history_turns = in_its_conversation,
            forwarded = forwarding.is_some(),
            canceled = canceled.len(),
            not_canceled = not_canceled.len(),
            latency_ms = started.elapsed().as_millis() as u64,
            "a case was passed"
        );
        Ok(json!({
            "status": "ok",
            "case": case.id.as_str(),
            "to": label,
            "sent": sent,
            "introduce": introduce,
        }))
    }
}

/// Whether the turn's message as its IO wrote it (`written`) names one of `addresses` in its `To`
/// or `Cc` lines, the head before its first blank line (`io.email`'s arrival text).
fn names_in_head(written: &str, addresses: &[String]) -> bool {
    written
        .lines()
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| {
            line.strip_prefix("To:")
                .or_else(|| line.strip_prefix("Cc:"))
        })
        .flat_map(|people| {
            people.split(|c: char| c == ',' || c == '<' || c == '>' || c.is_whitespace())
        })
        .any(|word| {
            addresses
                .iter()
                .any(|address| word.eq_ignore_ascii_case(address.trim()))
        })
}

/// A pass's mail to a person: a subject of the case, the ED's text, then the case, its contact, its
/// log and the conversation so far.
fn pass_mail_text(why: &str, pass: &Pass) -> String {
    let mut lines = vec![
        format!(
            "Subject: {}",
            shortened(&one_line(&pass.what), MAP_WHAT_CHARS)
        ),
        String::new(),
        why.to_string(),
        String::new(),
        format!("The case: {}", pass.what),
        format!("Its contact: {}", pass.contact.line()),
    ];
    if !pass.log.is_empty() {
        lines.push("Its log:".to_string());
        lines.extend(pass.log.iter().map(|line| format!("- {line}")));
    }
    if !pass.history.is_empty() {
        lines.push("The conversation so far, oldest first:".to_string());
        lines.extend(
            pass.history
                .iter()
                .map(|turn| format!("- {}: {}", turn.from, turn.text)),
        );
    }
    lines.join("\n")
}

/// Cancels `alarms` on SY.timer, the tasks of a case that closed: the ids it canceled or that were
/// no longer pending, and those it could not cancel now, each with a WARN.
pub async fn cancel_alarms(timers: &TaskTimers, alarms: &[TaskId]) -> (Vec<String>, Vec<String>) {
    let (mut canceled, mut not_canceled) = (Vec::new(), Vec::new());
    for task in alarms {
        match timers.cancel(task).await {
            Ok(_) => canceled.push(task.to_string()),
            Err(why) => {
                tracing::warn!(
                    node_name = %timers.node_name(),
                    task = %task,
                    reason = %why,
                    "a closed case's task could not be canceled: it comes due with no case"
                );
                not_canceled.push(task.to_string());
            }
        }
    }
    (canceled, not_canceled)
}

#[cfg(test)]
mod tests {
    use fluxbee_sdk::identity::IdentityChannel;
    use fluxbee_sdk::protocol::{Destination, Message};
    use fluxbee_sdk::{TimerStatus, IDENTIFIER_SOURCE_IO};
    use tokio::sync::mpsc;

    use super::*;
    use crate::cases::{CaseAlarm, CASE_LOG_KEPT};
    use crate::function_calling::TOOL_DESCRIPTION_MAX_CHARS;
    use crate::no_answer::NoAnswerTool;
    use crate::tasks::Task;
    use crate::tasks_tools::tests::{
        a_case, call, conversation, directory, identify, mail_origin, person, timer, zone, SyTimer,
        ANA, ED, MAILBOX, PEDRO, PROVISIONED, TENANT,
    };
    use crate::write_first::MSG_CONVERSATION_OPEN;

    /// Mon 2026-11-30 12:25 in Buenos Aires.
    const T0: i64 = 1_796_052_300_000;
    /// Fri 2026-12-04 09:00 in Buenos Aires.
    const DUE: i64 = 1_796_385_600_000;
    const MINUTE: i64 = 60_000;
    const DAY: i64 = 24 * 60 * MINUTE;

    /// The conversation the ED's mailbox opens with someone new (`tasks_tools::tests::opened`).
    fn new_conversation(person: &str) -> CapabilityConversation {
        CapabilityConversation {
            thread_id: "thread:sha256:nueva".to_string(),
            person_ilk: Some(person.to_string()),
            io_node: MAILBOX.to_string(),
            channel: Some("email".to_string()),
            ich: Some("ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    fn origin_in(conversation: CapabilityConversation) -> TurnOrigin {
        TurnOrigin {
            conversation: Some(conversation),
            ..TurnOrigin::default()
        }
    }

    /// The case tools of a turn from `origin` whose ED is `ed`, and what they send.
    fn tools_of(
        sy_timer: &SyTimer,
        ed: Option<&str>,
        origin: TurnOrigin,
    ) -> (CaseAccess, mpsc::UnboundedReceiver<Message>) {
        let files = Arc::new(TurnFiles::of_turn(&origin));
        tools_with(sy_timer, ed, origin, files)
    }

    /// `tools_of`, with the turn's files `files`.
    fn tools_with(
        sy_timer: &SyTimer,
        ed: Option<&str>,
        origin: TurnOrigin,
        files: Arc<TurnFiles>,
    ) -> (CaseAccess, mpsc::UnboundedReceiver<Message>) {
        let (sent, received) = mpsc::unbounded_channel();
        let access = CaseToolsProvider::new(
            sy_timer.cases(),
            sy_timer.timers(),
            Outbox::into_channel(sent),
            ed.map(str::to_string),
            zone(),
            origin,
            files,
        )
        .access;
        (access, received)
    }

    /// A second connection of the ED's: the IO node that connects its chat.
    const CHAT: &str = "IO.slack.ed4qm7k2xa@worker1";

    /// An SY.timer whose identity gives the ED two media: its mailbox and a chat.
    fn with_a_chat() -> SyTimer {
        let sy_timer = SyTimer::new();
        sy_timer.state().directory.channels.push(IdentityChannel {
            ich_id: "ich:laura-chat".to_string(),
            channel_type: "slack".to_string(),
            ilk_id: ED.to_string(),
            node: CHAT.to_string(),
        });
        sy_timer
    }

    /// A conversation by the ED's chat with `person`, in `thread`.
    fn chat_conversation(person: &str, thread: &str) -> CapabilityConversation {
        CapabilityConversation {
            thread_id: thread.to_string(),
            person_ilk: Some(person.to_string()),
            io_node: CHAT.to_string(),
            channel: Some("slack".to_string()),
            ich: Some("ich:laura-chat".to_string()),
            takes_answer: true,
            sender_name: None,
            others_read: false,
        }
    }

    /// What the chat's node answers an open with: the one conversation it has with `person`.
    fn chat_opens(person: &str, thread: &str) -> Value {
        json!({"ok": true, "thread_id": thread, "person_ilk": person,
            "ich": "ich:laura-chat", "channel": "slack"})
    }

    /// What the chat's node answers an open with when it has no address of the person.
    fn chat_has_no_address() -> Value {
        json!({"ok": false, "error": {"code": "no_address",
            "message": "identity holds no address of theirs in this channel"}})
    }

    /// The nodes asked to open a conversation, in order.
    fn asked_to_open(sy_timer: &SyTimer) -> Vec<String> {
        sy_timer
            .requests(MSG_CONVERSATION_OPEN)
            .iter()
            .map(|request| match &request.routing.dst {
                Destination::Unicast(node) => node.clone(),
                _ => String::new(),
            })
            .collect()
    }

    /// Pedro's case as §1.1 has it: asked in his conversation, Ana written to in a new one, an
    /// alarm, and the lines of both.
    fn pedros_case(store: &CaseStore) -> CaseId {
        let new = NewCase {
            what: "whether Ana can deliver on the 15th".to_string(),
            people: vec![
                CasePerson {
                    ilk: PEDRO.to_string(),
                    role: CaseRole::For,
                    label: "Pedro Ruiz".to_string(),
                },
                CasePerson {
                    ilk: ANA.to_string(),
                    role: CaseRole::Asked,
                    label: "Ana López".to_string(),
                },
            ],
            conversations: vec![
                CaseConversation {
                    conversation: conversation(),
                    joined: CaseJoin::AskedIn,
                },
                CaseConversation {
                    conversation: new_conversation(ANA),
                    joined: CaseJoin::Opened,
                },
            ],
            alarm: Some(CaseAlarm {
                task: TaskId::parse("t7k2qm").unwrap(),
                due_ms: DUE,
            }),
            lines: vec!["You wrote to Ana López, in a new conversation (email).".to_string()],
            ..NewCase::default()
        };
        store
            .open_case(&new, T0 + MINUTE)
            .expect("the store")
            .expect("opened")
    }

    fn all_cards() -> Vec<ToolCard> {
        vec![
            CaseOpenTool::card(),
            CaseWriteTool::card(),
            CaseTellTool::card(),
            CaseNoteTool::card(),
            CaseReadTool::card(),
            CaseCloseTool::card(),
            CasePassTool::card(),
        ]
    }

    #[test]
    fn the_cards_are_complete_and_fit_the_model_apis() {
        for card in all_cards() {
            assert_eq!(card.validate(), Ok(()), "{}", card.name);
            let description = card.model_definition().description;
            assert!(
                description.chars().count() <= TOOL_DESCRIPTION_MAX_CHARS,
                "{}: {} characters",
                card.name,
                description.chars().count()
            );
            assert_eq!(card.present_when, CASES_PRESENT_WHEN);
            assert_eq!(card.errors[0].code, NOT_CONFIRMED);
        }
        let write = CaseWriteTool::card().model_definition().description;
        for said in [
            "on mail, its first line is `Subject: …`",
            "It goes by one of your own channels: `channel`, else this conversation's first",
            "a name finds the case's people, else people known by one",
            "An unregistered address goes only if written in the message you answer",
            "Without it, a case about `what` opens in this conversation, for its person",
            "To write again to someone the case has, open or closed, use case_tell",
        ] {
            assert!(write.contains(said), "{said}: {write}");
        }
        let tell = CaseTellTool::card().model_definition().description;
        assert!(
            tell.contains(
                "Never for this conversation's person: your answer goes to them, except on a notice."
            ),
            "{tell}"
        );
        let codes = |card: ToolCard| {
            card.errors
                .into_iter()
                .map(|error| error.code)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            codes(CaseWriteTool::card()),
            [
                NOT_CONFIRMED,
                WHAT_MISSING,
                TOO_LONG,
                NO_SUCH_CASE,
                CASE_FULL,
                TOO_MANY_CASES,
                NO_CHANNEL,
                NOT_REGISTERED,
                SEVERAL_PEOPLE,
                NO_SUCH_PERSON,
                NOT_OPENED,
                IN_CONVERSATION,
                THIS_CONVERSATION,
                NOT_FORWARDABLE,
                "no_such_file",
                "two_files_named",
                "file_gone",
                "file_not_here",
                "file_not_written",
                NOT_SENT,
                NOT_RECORDED,
                CASES_UNAVAILABLE
            ]
        );
        assert_eq!(
            codes(CaseTellTool::card()),
            [
                NOT_CONFIRMED,
                TOO_LONG,
                NO_SUCH_CASE,
                TOO_MANY_CASES,
                NOT_IN_CASE,
                SEVERAL_PEOPLE,
                THIS_CONVERSATION,
                NOT_FORWARDABLE,
                "no_such_file",
                "two_files_named",
                "file_gone",
                "file_not_here",
                "file_not_written",
                NOT_SENT,
                NOT_RECORDED,
                CASES_UNAVAILABLE
            ]
        );
        // A closed case refuses a note, a second close and a pass (one passed already goes on), and
        // nothing that works in it (§2.3).
        for card in all_cards() {
            let refuses =
                [CASE_NOTE_TOOL, CASE_CLOSE_TOOL, CASE_PASS_TOOL].contains(&card.name.as_str());
            let name = card.name.clone();
            assert_eq!(
                codes(card).contains(&CASE_CLOSED.to_string()),
                refuses,
                "{name}"
            );
        }
        // The store's codes are the cards'.
        for (refusal, code) in [
            (CaseRefusal::TooManyCases, TOO_MANY_CASES),
            (
                CaseRefusal::CaseFull {
                    holds: "people",
                    max: CASE_PEOPLE_MAX,
                },
                CASE_FULL,
            ),
            (CaseRefusal::NoSuchCase, NO_SUCH_CASE),
            (CaseRefusal::CaseClosed, CASE_CLOSED),
            (
                CaseRefusal::TooLong {
                    field: "what",
                    chars: 2,
                    max: 1,
                },
                TOO_LONG,
            ),
        ] {
            assert_eq!(refusal.code(), code);
        }
    }

    /// §3.2: until identity confirms the ED, no tool reaches its cases, opens or sends anything.
    #[tokio::test]
    async fn the_tools_answer_not_confirmed_until_identity_confirms_the_ed() {
        let sy_timer = SyTimer::new();
        let (access, mut sent) = tools_of(&sy_timer, None, mail_origin());
        let case = json!("c22222");
        for answer in [
            call(
                &CaseOpenTool {
                    access: access.clone(),
                },
                json!({"what": "x"}),
            )
            .await,
            call(
                &CaseWriteTool {
                    access: access.clone(),
                },
                json!({"to": "Ana", "text": "Hola", "what": "x"}),
            )
            .await,
            call(
                &CaseTellTool {
                    access: access.clone(),
                },
                json!({"case": case, "whom": "Ana", "text": "Hola"}),
            )
            .await,
            call(
                &CaseNoteTool {
                    access: access.clone(),
                },
                json!({"case": case, "line": "x"}),
            )
            .await,
            call(
                &CaseReadTool {
                    access: access.clone(),
                },
                json!({"case": case}),
            )
            .await,
            call(
                &CaseCloseTool { access },
                json!({"case": case, "outcome": "x"}),
            )
            .await,
        ] {
            assert_eq!(answer["error_code"], json!(NOT_CONFIRMED), "{answer}");
            assert_eq!(answer["retryable"], json!(false));
        }
        assert!(sent.try_recv().is_err(), "nothing went");
        assert!(sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty());
        assert_eq!(sy_timer.store().open_count().unwrap(), 0);
    }

    /// §3.2: `case_open` opens a case in this conversation, for its person, and answers the same
    /// person's other open cases; on a turn with no conversation, a case of the ED's own. Its
    /// bounds refuse it, and so does an ED with all its open cases.
    #[tokio::test]
    async fn case_open_opens_a_case_for_this_conversations_person() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let older = pedros_case(&store);
        let (access, _sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let open = CaseOpenTool { access };
        let answer = call(&open, json!({"what": " the new\nquote "})).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let id = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        assert_eq!(
            answer["opened"],
            json!(format!(
                "Case {id} opened, for Pedro Ruiz, in this conversation."
            ))
        );
        let same = answer["same_person"].as_array().expect("same_person");
        assert_eq!(same.len(), 1, "{answer}");
        let line = same[0].as_str().unwrap();
        assert!(
            line.starts_with(&format!(
                "- {older} · whether Ana can deliver on the 15th · for Pedro Ruiz \
                 · alarm Fri 2026-12-04 09:00"
            )),
            "{line}"
        );
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.what, "the new quote");
        assert_eq!(case.people.len(), 1);
        assert_eq!(case.people[0].role, CaseRole::For);
        assert_eq!(case.conversations[0].conversation, conversation());
        assert!(case.log.is_empty() && case.alarms.is_empty());

        let (own_access, _sent) = tools_of(&sy_timer, Some(ED), TurnOrigin::default());
        let answer = call(
            &CaseOpenTool { access: own_access },
            json!({"what": "stock"}),
        )
        .await;
        let own = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        assert_eq!(
            answer["opened"],
            json!(format!("Case {own} opened, of your own."))
        );
        assert_eq!(answer.get("same_person"), None, "{answer}");

        let answer = call(&open, json!({"what": "x".repeat(CASE_WHAT_MAX_CHARS + 1)})).await;
        assert_eq!(answer["error_code"], json!(TOO_LONG), "{answer}");
        assert_eq!(answer["field"], json!("what"));
        assert!(AgentTool::call(&open, json!({"what": " "})).await.is_err());
        for index in store.open_count().unwrap()..OPEN_CASES_MAX {
            a_case(&store, &format!("case {index}"));
        }
        let answer = call(&open, json!({"what": "one more"})).await;
        assert_eq!(answer["error_code"], json!(TOO_MANY_CASES), "{answer}");
    }

    /// §1.1, §3.2, §3.3 and §9.1: `case_write` given no case and no `what` opens nothing. With
    /// `what`, it finds the person, opens their conversation through the ED's mailbox, sends the
    /// text now, as it goes, into it, and opens the case in this conversation for its person with
    /// both people and both conversations, in one write. Given a case, it adds to it; an address
    /// nobody registered goes when the message answered has it written.
    #[tokio::test]
    async fn case_write_opens_a_conversation_sends_now_and_records_it() {
        let sy_timer = SyTimer::new();
        let mut asked = mail_origin();
        asked.written = Some(
            "Subject: the quote Please write to Ventas@Papelera.example for the signed copy."
                .to_string(),
        );
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let write = CaseWriteTool { access };
        let text = "Subject: Entrega del 15\n\nHola Ana, ¿podés entregar el 15?";
        let answer = call(&write, json!({"to": "ana lopez", "text": text})).await;
        assert_eq!(answer["error_code"], json!(WHAT_MISSING), "{answer}");
        assert!(sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty());

        let answer = call(
            &write,
            json!({"to": " ana lopez ", "text": text, "what": "whether Ana delivers on the 15th"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let opened = sy_timer.requests(MSG_CONVERSATION_OPEN);
        assert_eq!(opened.len(), 1);
        assert!(matches!(
            &opened[0].routing.dst,
            Destination::Unicast(dst) if dst == MAILBOX
        ));
        assert_eq!(opened[0].payload, json!({"person_ilk": ANA}));
        // It went now, into the new conversation, as the text was written.
        let message = sent.try_recv().expect("the message");
        assert!(matches!(
            &message.routing.dst,
            Destination::Unicast(dst) if dst == MAILBOX
        ));
        assert_eq!(
            message.meta.thread_id.as_deref(),
            Some("thread:sha256:nueva")
        );
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(ANA));
        assert_eq!(message.payload["content"], json!(text));
        // By the mailbox's connection, with no way back in it.
        assert_eq!(message.meta.ich, new_conversation(ANA).ich);
        assert!(
            message
                .meta
                .context
                .as_ref()
                .and_then(|context| context.get("io"))
                .is_none(),
            "{:?}",
            message.meta.context
        );
        let id = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        assert_eq!(answer["to"], json!("Ana López"));
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Ana López went by email, in a new conversation \
                 of the case."
            )
        );
        assert_eq!(
            answer["opened"],
            json!(format!(
                "Case {id} opened, for Pedro Ruiz, in this conversation."
            ))
        );
        let store = sy_timer.store();
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.what, "whether Ana delivers on the 15th");
        assert_eq!(
            case.people
                .iter()
                .map(|person| (person.ilk.as_str(), person.role, person.label.as_str()))
                .collect::<Vec<_>>(),
            [
                (PEDRO, CaseRole::For, "Pedro Ruiz"),
                (ANA, CaseRole::Asked, "Ana López")
            ]
        );
        assert_eq!(
            case.conversations,
            [
                CaseConversation {
                    conversation: conversation(),
                    joined: CaseJoin::AskedIn,
                },
                CaseConversation {
                    conversation: new_conversation(ANA),
                    joined: CaseJoin::Opened,
                }
            ]
        );
        assert_eq!(
            case.log
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["You wrote to Ana López, in a new conversation (email)."]
        );

        // Given the case: an address nobody registered, written in the message answered.
        let answer = call(
            &write,
            json!({"to": "ventas@papelera.example", "text": "Subject: Copia\n\nHola", "case": id.as_str()}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer.get("opened"), None, "{answer}");
        assert_eq!(
            sy_timer.requests(MSG_CONVERSATION_OPEN)[1].payload,
            json!({"address": "ventas@papelera.example", "register": true}),
            "written in the message answered: the mailbox may register it"
        );
        assert!(sent.try_recv().is_ok(), "the second went");
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.people.len(), 3);
        assert_eq!(case.people[2].ilk, PROVISIONED);
        // Nobody showed a name for it: the part of the address before its `@`, never the address.
        assert_eq!(case.people[2].label, "ventas");
        assert_eq!(store.open_count().unwrap(), 1, "no second case");

        // An address nobody registered and nobody wrote goes nowhere: the software says it is not
        // written in the message answered, and the mailbox's node refuses to register it.
        let answer = call(
            &write,
            json!({"to": "compras@papelera.example", "text": "x", "case": id.as_str()}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_REGISTERED), "{answer}");
        assert_eq!(
            sy_timer.requests(MSG_CONVERSATION_OPEN)[2].payload,
            json!({"address": "compras@papelera.example", "register": false})
        );
        assert!(sent.try_recv().is_err(), "nothing went");
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.people.len(), 3, "nobody joined the case");
    }

    /// §3.2: with no mailbox of the ED's, a name nobody has, the ED's own address, a mailbox that
    /// refuses, answers no conversation or is not there, a case that is not the ED's, and a
    /// runtime that does not send, nothing is recorded: the refusal says why, and
    /// whether trying again may help.
    #[tokio::test]
    async fn case_write_says_why_it_did_not_write() {
        // No IO connects the ED's mail: it speaks through no channel.
        let no_mailbox = IdentityDirectory {
            channels: Vec::new(),
            ..directory()
        };
        let refusal =
            |code: &str| Some(json!({"ok": false, "error": {"code": code, "message": "scripted"}}));
        for (identity, open, unreachable, to, code, retryable) in [
            (no_mailbox, None, false, "Ana López", NO_CHANNEL, false),
            (directory(), None, false, "Mariana", NO_SUCH_PERSON, false),
            // The ED's own address, and one nobody registered that the turn's message does not
            // write: the mailbox's node refuses each (docs/ich-and-identifiers-v1.md §7.1).
            (
                directory(),
                refusal("own_address"),
                false,
                "laura@acme.example",
                NO_SUCH_PERSON,
                false,
            ),
            (
                directory(),
                refusal("not_registered"),
                false,
                "otra@papelera.example",
                NOT_REGISTERED,
                false,
            ),
            (
                directory(),
                refusal("no_address"),
                false,
                "Ana",
                NOT_REGISTERED,
                false,
            ),
            (
                directory(),
                refusal("not_allowed"),
                false,
                "Ana",
                NOT_OPENED,
                false,
            ),
            (
                directory(),
                refusal("node_busy"),
                false,
                "Ana",
                NOT_OPENED,
                true,
            ),
            (
                directory(),
                Some(json!({"ok": true})),
                false,
                "Ana",
                NOT_OPENED,
                true,
            ),
            (directory(), None, true, "Ana", NOT_OPENED, true),
        ] {
            let sy_timer = SyTimer::new();
            {
                let mut state = sy_timer.state();
                state.directory = identity;
                state.open = open;
                state.unreachable = unreachable;
            }
            let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
            let answer = call(
                &CaseWriteTool { access },
                json!({"to": to, "text": "Hola", "what": "the signed quote"}),
            )
            .await;
            assert_eq!(answer["status"], json!("error"), "{to}: {answer}");
            assert_eq!(answer["error_code"], json!(code), "{to}: {answer}");
            assert_eq!(answer["retryable"], json!(retryable), "{to}: {answer}");
            assert!(sent.try_recv().is_err(), "nothing went: {to}");
            assert_eq!(sy_timer.store().open_count().unwrap(), 0, "{to}");
        }

        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let (access, _sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let answer = call(
            &CaseWriteTool { access },
            json!({"to": "Ana", "text": "Hola", "case": "c22222"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NO_SUCH_CASE), "{answer}");
        assert!(sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty());

        // A runtime that does not run sends nothing, and nothing is recorded.
        let stopped = CaseToolsProvider::new(
            sy_timer.cases(),
            sy_timer.timers(),
            crate::runtime::RuntimeLoad::new().outbox(),
            Some(ED.to_string()),
            zone(),
            mail_origin(),
            Arc::default(),
        );
        let answer = call(
            &CaseWriteTool {
                access: stopped.access,
            },
            json!({"to": "Ana", "text": "Hola", "what": "x"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_SENT), "{answer}");
        assert_eq!(answer["retryable"], json!(true));
        assert_eq!(store.open_count().unwrap(), 0, "nothing opened");
    }

    /// FINDINGS A-530 (decided 2026-12-22): `case_write` opens no second conversation by mail with
    /// someone the case named already talks with. It says where to write, `case_tell` or the
    /// turn's answer, and nothing goes. A passed case's contact, whom the case has no conversation
    /// with yet, is written to once; a conversation that takes no answer, or on another channel,
    /// does not count.
    #[tokio::test]
    async fn case_write_opens_no_second_conversation_with_someone_of_the_case() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let held = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let write = CaseWriteTool { access };
        let to = |to: &str, case: &CaseId| json!({"to": to, "text": "Subject: Otra\n\nHola", "case": case.as_str()});
        // Ana, by name: the case wrote to her in a conversation of its own. Asked before it opens.
        let answer = call(&write, to("Ana", &id)).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert_eq!(answer["retryable"], json!(false), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(
            said.contains("case_tell") && said.contains("Ana López") && said.contains(id.as_str()),
            "{said}"
        );
        assert!(sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty());
        // By her address: her mailbox says who holds it, and nothing goes.
        let answer = call(&write, to("ana@papelera.example", &id)).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert_eq!(sy_timer.requests(MSG_CONVERSATION_OPEN).len(), 1);
        // Pedro, whose conversation the turn answers.
        let answer = call(&write, to("Pedro", &id)).await;
        assert_eq!(answer["error_code"], json!(THIS_CONVERSATION), "{answer}");
        assert!(
            answer["message"]
                .as_str()
                .unwrap()
                .contains("your answer goes to them"),
            "{answer}"
        );
        assert!(sent.try_recv().is_err(), "nothing went");
        assert_eq!(
            store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case"),
            held,
            "the case is as it was"
        );
        // On a notice, whose answer reaches no one, Pedro's conversation is `case_tell`'s.
        let notice = TurnOrigin {
            notice: true,
            ..mail_origin()
        };
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), notice);
        let answer = call(&CaseWriteTool { access }, to("Pedro", &id)).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert!(sent.try_recv().is_err(), "nothing went");

        // A passed case's contact: its new owner writes first, once.
        let case_for_ana = |conversations: Vec<CaseConversation>| {
            store
                .open_case(
                    &NewCase {
                        what: "Ana's order, passed to this ED".to_string(),
                        people: vec![CasePerson {
                            ilk: ANA.to_string(),
                            role: CaseRole::For,
                            label: "Ana López".to_string(),
                        }],
                        conversations,
                        ..NewCase::default()
                    },
                    Utc::now().timestamp_millis(),
                )
                .unwrap()
                .unwrap()
        };
        let passed = case_for_ana(Vec::new());
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), TurnOrigin::default());
        let write = CaseWriteTool { access };
        let answer = call(&write, to("Ana", &passed)).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            sent.try_recv()
                .expect("the message")
                .meta
                .dst_ilk
                .as_deref(),
            Some(ANA)
        );
        let answer = call(&write, to("Ana", &passed)).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert!(sent.try_recv().is_err(), "the second did not go");

        // A machine's mail takes no answer, and a chat is another channel: neither is a
        // conversation `case_write` would part in two.
        let mut machine = new_conversation(ANA);
        machine.takes_answer = false;
        let mut chat = new_conversation(ANA);
        chat.thread_id = "thread:slack:ana".to_string();
        chat.channel = Some("slack".to_string());
        for conversation in [machine, chat] {
            let case = case_for_ana(vec![CaseConversation {
                conversation,
                joined: CaseJoin::AskedIn,
            }]);
            let answer = call(&write, to("Ana", &case)).await;
            assert_eq!(answer["status"], json!("ok"), "{answer}");
            assert!(sent.try_recv().is_ok(), "it went");
        }
    }

    /// docs/digital-executive-v1-writes-first.md §2.6: with no `channel`, a first message is tried
    /// by the medium of the turn's conversation, then by the ED's next one where that connection
    /// has no address of the person; the answer says which it went by and which had none. Off
    /// mail a first `Subject:` line is left out.
    #[tokio::test]
    async fn a_first_message_goes_by_this_conversations_channel_then_by_another() {
        let text = "Subject: Entrega del 15\n\nHola Ana, ¿podés entregar el 15?";
        let to_ana = json!({"to": "Ana López", "text": text,
            "what": "whether Ana delivers on the 15th"});
        // The turn answers Pedro in the chat, which has no address of Ana: it falls to mail, as
        // mail takes it.
        let sy_timer = with_a_chat();
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_has_no_address())];
        let asked = origin_in(chat_conversation(PEDRO, "thread:slack:pedro"));
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let answer = call(&CaseWriteTool { access }, to_ana.clone()).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT, MAILBOX]);
        let message = sent.try_recv().expect("the message");
        assert!(matches!(
            &message.routing.dst,
            Destination::Unicast(dst) if dst == MAILBOX
        ));
        assert_eq!(message.payload["content"], json!(text));
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Ana López went by email (your slack connection has no address \
                 of theirs), in a new conversation of the case."
            )
        );
        let id = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        let case = sy_timer
            .store()
            .case(&id, CASE_LOG_KEPT)
            .unwrap()
            .expect("the case");
        assert_eq!(case.conversations[1].conversation, new_conversation(ANA));
        assert_eq!(
            case.log
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["You wrote to Ana López, in a new conversation (email)."]
        );

        // The chat has an address of hers: it goes there, with no subject line, and no mail opens.
        let sy_timer = with_a_chat();
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_opens(ANA, "thread:slack:ana"))];
        let asked = origin_in(chat_conversation(PEDRO, "thread:slack:pedro"));
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let answer = call(&CaseWriteTool { access }, to_ana.clone()).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT]);
        let message = sent.try_recv().expect("the message");
        assert!(matches!(
            &message.routing.dst,
            Destination::Unicast(dst) if dst == CHAT
        ));
        assert_eq!(message.meta.thread_id.as_deref(), Some("thread:slack:ana"));
        assert_eq!(
            message.payload["content"],
            json!("Hola Ana, ¿podés entregar el 15?")
        );
        assert_eq!(
            answer["sent"],
            json!("Your message to Ana López went by slack, in a new conversation of the case.")
        );
        let id = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        let case = sy_timer
            .store()
            .case(&id, CASE_LOG_KEPT)
            .unwrap()
            .expect("the case");
        assert_eq!(
            case.conversations[1].conversation,
            chat_conversation(ANA, "thread:slack:ana")
        );
        assert_eq!(
            case.log
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["You wrote to Ana López, in a new conversation (slack)."]
        );

        // A turn by mail tries mail first, and the chat is not asked.
        let sy_timer = with_a_chat();
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let answer = call(&CaseWriteTool { access }, to_ana.clone()).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [MAILBOX]);
        assert!(sent.try_recv().is_ok(), "it went");

        // No connection has an address of hers: nothing goes, and both are named.
        let sy_timer = with_a_chat();
        sy_timer.state().opens = vec![
            (CHAT.to_string(), chat_has_no_address()),
            (MAILBOX.to_string(), chat_has_no_address()),
        ];
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let answer = call(&CaseWriteTool { access }, to_ana).await;
        assert_eq!(answer["error_code"], json!(NOT_REGISTERED), "{answer}");
        assert_eq!(answer["retryable"], json!(false), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(
            said.contains("none of your connections (email, slack) has an address of Ana López"),
            "{said}"
        );
        assert_eq!(asked_to_open(&sy_timer), [MAILBOX, CHAT]);
        assert!(sent.try_recv().is_err(), "nothing went");
        assert_eq!(sy_timer.store().open_count().unwrap(), 0, "nothing opened");
    }

    /// §2.6: a `channel` the model names is the only one tried. One the ED has no connection of is
    /// `no_channel`, which names those it has; one with no address of the person is
    /// `not_registered`, which names the ED's others; an address in `to` is a mail address.
    #[tokio::test]
    async fn the_model_names_the_channel_a_first_message_goes_by() {
        let sy_timer = with_a_chat();
        // The turn answers Pedro by mail.
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let write = CaseWriteTool { access };
        let to_ana = |channel: &str| {
            json!({"to": "Ana López", "text": "Subject: Entrega\n\nHola Ana", "channel": channel,
                "what": "whether Ana delivers on the 15th"})
        };
        // A medium the ED has no connection of: no node is asked.
        let answer = call(&write, to_ana("whatsapp")).await;
        assert_eq!(answer["error_code"], json!(NO_CHANNEL), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(said.contains("your channels are email, slack"), "{said}");
        assert!(asked_to_open(&sy_timer).is_empty());
        // The chat, which has no address of hers: mail is not tried, and is named.
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_has_no_address())];
        let answer = call(&write, to_ana(" Slack ")).await;
        assert_eq!(answer["error_code"], json!(NOT_REGISTERED), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(
            said.contains("your slack connection has no address of Ana López")
                && said.contains("Your other channels: email"),
            "{said}"
        );
        assert_eq!(asked_to_open(&sy_timer), [CHAT]);
        assert!(sent.try_recv().is_err(), "nothing went");
        assert_eq!(sy_timer.store().open_count().unwrap(), 0, "nothing opened");
        // The chat, which has one: it goes there alone, though the turn's medium is mail.
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_opens(ANA, "thread:slack:ana"))];
        let answer = call(&write, to_ana("slack")).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT, CHAT]);
        let message = sent.try_recv().expect("the message");
        assert!(matches!(
            &message.routing.dst,
            Destination::Unicast(dst) if dst == CHAT
        ));
        assert_eq!(message.payload["content"], json!("Hola Ana"));
        assert_eq!(
            answer["sent"],
            json!("Your message to Ana López went by slack, in a new conversation of the case.")
        );
        // An address is a mail address: with the chat named it goes nowhere, and by mail it goes.
        let by_address = |channel: &str| {
            json!({"to": "ana@papelera.example", "text": "Subject: Copia\n\nHola",
                "channel": channel, "what": "the signed copy"})
        };
        let answer = call(&write, by_address("slack")).await;
        assert_eq!(answer["error_code"], json!(NO_SUCH_PERSON), "{answer}");
        assert_eq!(asked_to_open(&sy_timer).len(), 2, "no node was asked");
        let answer = call(&write, by_address("email")).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT, CHAT, MAILBOX]);
        assert!(sent.try_recv().is_ok(), "it went");
    }

    /// §2.6: a medium with one conversation per person gives back the conversation the turn
    /// answers when the model writes first to the person it is answering: nothing goes, since the
    /// turn's answer does, and the ED's other media are named. Named, another medium takes it.
    #[tokio::test]
    async fn a_first_message_never_lands_in_the_conversation_the_turn_answers() {
        let sy_timer = with_a_chat();
        // The turn answers Pedro in the chat, whose one conversation with Pedro is that one.
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_opens(PEDRO, "thread:slack:pedro"))];
        let asked = origin_in(chat_conversation(PEDRO, "thread:slack:pedro"));
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let write = CaseWriteTool { access };
        let answer = call(
            &write,
            json!({"to": "Pedro Ruiz", "text": "Hola Pedro", "what": "the quote"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(THIS_CONVERSATION), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(
            said.contains("your answer goes to them") && said.contains("(email)"),
            "{said}"
        );
        assert_eq!(asked_to_open(&sy_timer), [CHAT]);
        assert!(sent.try_recv().is_err(), "nothing went");
        assert_eq!(sy_timer.store().open_count().unwrap(), 0, "nothing opened");
        // By mail, named: another conversation with him, which goes.
        let answer = call(
            &write,
            json!({"to": "Pedro Ruiz", "text": "Subject: La cotización\n\nHola Pedro",
                "channel": "email", "what": "the quote"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT, MAILBOX]);
        let message = sent.try_recv().expect("the message");
        assert!(matches!(
            &message.routing.dst,
            Destination::Unicast(dst) if dst == MAILBOX
        ));
        assert_eq!(
            answer["sent"],
            json!("Your message to Pedro Ruiz went by email, in a new conversation of the case.")
        );
    }

    /// FINDINGS A-530, by medium (§2.6): with no `channel`, a conversation the case named has
    /// with them by any of the ED's media is where to write, and no node is asked; with one
    /// named, only a conversation by that medium counts, and a first message by another goes.
    #[tokio::test]
    async fn a_cases_person_is_written_to_where_the_case_talks_with_them() {
        let sy_timer = with_a_chat();
        sy_timer.state().opens = vec![(CHAT.to_string(), chat_opens(ANA, "thread:slack:ana"))];
        let store = sy_timer.store();
        // Pedro's case talks with Ana by mail; the turn answers Pedro in the chat.
        let id = pedros_case(&store);
        let asked = origin_in(chat_conversation(PEDRO, "thread:slack:pedro"));
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let write = CaseWriteTool { access };
        let to_ana = |channel: Option<&str>| {
            json!({"to": "Ana", "text": "Subject: Otra\n\nHola", "case": id.as_str(),
                "channel": channel})
        };
        // None named: the chat is tried first, but the case talks with her by mail.
        let answer = call(&write, to_ana(None)).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        let said = answer["message"].as_str().unwrap();
        assert!(
            said.contains("by email") && said.contains("case_tell"),
            "{said}"
        );
        assert!(asked_to_open(&sy_timer).is_empty());
        // Mail named: the same.
        let answer = call(&write, to_ana(Some("email"))).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert!(asked_to_open(&sy_timer).is_empty());
        assert!(sent.try_recv().is_err(), "nothing went");
        // The chat named: a first message by it, asked for apart, goes.
        let answer = call(&write, to_ana(Some("slack"))).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(asked_to_open(&sy_timer), [CHAT]);
        let message = sent.try_recv().expect("the message");
        assert_eq!(message.meta.thread_id.as_deref(), Some("thread:slack:ana"));
        assert_eq!(message.payload["content"], json!("Hola"));
        // Once: the case now talks with her by the chat too.
        let answer = call(&write, to_ana(Some("slack"))).await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert!(
            answer["message"].as_str().unwrap().contains("by slack"),
            "{answer}"
        );
        assert_eq!(asked_to_open(&sy_timer).len(), 1, "no node was asked again");
        assert!(sent.try_recv().is_err(), "the second did not go");
    }

    /// §2.6: by mail a first message goes as it is, its first line the subject; by any other
    /// medium a first `Subject:` line is left out; and the answer names the medium it went by and
    /// those that had no address.
    #[test]
    fn a_subject_line_is_mails_alone() {
        let text = "Subject: Entrega del 15\n\nHola Ana";
        assert_eq!(text_by(text, "email"), text);
        assert_eq!(text_by(text, " Email "), text);
        assert_eq!(text_by(text, "slack"), "Hola Ana");
        assert_eq!(text_by("subject:Entrega\nHola", "slack"), "Hola");
        // A subject and nothing else goes as its words; a text with no subject line as it is.
        assert_eq!(
            text_by("Subject: Entrega del 15", "slack"),
            "Entrega del 15"
        );
        assert_eq!(
            text_by("Hola Ana\nSubject: no", "slack"),
            "Hola Ana\nSubject: no"
        );
        assert_eq!(text_by("Subject:", "slack"), "Subject:");
        assert_eq!(text_by("Hola", "slack"), "Hola");
        assert_eq!(went_by("slack", &[]), " by slack");
        assert_eq!(
            went_by("email", &["slack".to_string()]),
            " by email (your slack connection has no address of theirs)"
        );
        assert_eq!(
            went_by("sms", &["slack".to_string(), "email".to_string()]),
            " by sms (your slack, email connections have no address of theirs)"
        );
    }

    /// §1.1, §3.2: `case_tell` writes now in the conversation the case has with `whom`, named by
    /// name, address or label, and logs it; never into this conversation, nor to someone the case
    /// does not hold or names twice.
    #[tokio::test]
    async fn case_tell_writes_in_the_conversation_the_case_has_with_them() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        // Ana's answer, in her conversation.
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), origin_in(new_conversation(ANA)));
        let tell = CaseTellTool { access };
        for whom in ["Pedro", "pedro ruiz", "Pedro Ruiz"] {
            let answer = call(
                &tell,
                json!({"case": id.as_str(), "whom": whom, "text": "Ana entrega el 15."}),
            )
            .await;
            assert_eq!(answer["status"], json!("ok"), "{whom}: {answer}");
            assert_eq!(answer["to"], json!("Pedro Ruiz"));
            let message = sent.try_recv().expect("the message");
            assert_eq!(
                message.meta.thread_id.as_deref(),
                Some("thread:sha256:cotizacion")
            );
            assert_eq!(message.meta.dst_ilk.as_deref(), Some(PEDRO));
            assert_eq!(message.payload["content"], json!("Ana entrega el 15."));
        }
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some("You wrote to Pedro Ruiz, in their conversation (email).")
        );

        for (whom, code) in [
            ("Ana", THIS_CONVERSATION),
            ("Mariana", NOT_IN_CASE),
            ("mariana@papelera.example", NOT_IN_CASE),
            // An address is looked up nowhere, its holder's in the case or not.
            ("pedro@client.example", NOT_IN_CASE),
        ] {
            let answer = call(
                &tell,
                json!({"case": id.as_str(), "whom": whom, "text": "x"}),
            )
            .await;
            assert_eq!(answer["error_code"], json!(code), "{whom}: {answer}");
        }
        // Two people the name fits.
        store
            .join(
                &id,
                &CaseJoining {
                    person: Some(CasePerson {
                        ilk: "ilk:7a1f0c3e-6666-4c2b-9d3e-0123456789ab".to_string(),
                        role: CaseRole::Asked,
                        label: "Pedro Gómez".to_string(),
                    }),
                    ..CaseJoining::default()
                },
                Utc::now().timestamp_millis(),
            )
            .unwrap()
            .unwrap();
        let answer = call(
            &tell,
            json!({"case": id.as_str(), "whom": "Pedro", "text": "x"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(SEVERAL_PEOPLE), "{answer}");
        // One with no conversation in the case.
        let answer = call(
            &tell,
            json!({"case": id.as_str(), "whom": "Pedro Gómez", "text": "x"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_IN_CASE), "{answer}");
        assert!(sent.try_recv().is_err(), "nothing more went");
    }

    /// Ana's mail with a PDF, as the turn of her conversation has it: one to forward.
    fn anas_mail() -> crate::turn_origin::Forwardable {
        crate::turn_origin::Forwardable {
            io: json!({
                "ich": "ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab",
                "src_ilk": ANA,
                "channel": "email",
                "sender": {"kind": "user", "name": "Ana López"},
                "message": {"id": "a1@papelera.example", "timestamp": "2026-12-11T13:30:00Z"}
            })
            .as_object()
            .cloned()
            .expect("an object"),
            payload: json!({"type": "text",
                "content": "Subject: Remito\nFrom: Ana López <ana@papelera.example>\n\nVa el remito firmado.",
                "attachments": [{"type": "blob_ref", "blob_name": "remito_0123456789abcdef.pdf",
                    "size": 10, "mime": "application/pdf", "filename_original": "remito.pdf",
                    "spool_day": "2026-12-11"}]}),
            writer: "Ana López".to_string(),
        }
    }

    /// docs/digital-executive-v1-forwards.md §2: `forward` sends the turn's message below the ED's,
    /// as its IO wrote it, with its files, and the case's line and the answer say so. On a turn with
    /// none, nothing goes, nor any conversation opens.
    #[tokio::test]
    async fn the_turns_message_is_forwarded_only_when_it_has_one() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let origin = TurnOrigin {
            forwardable: Some(anas_mail()),
            ..origin_in(new_conversation(ANA))
        };
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), origin);
        let answer = call(
            &CaseTellTool { access },
            json!({"case": id.as_str(), "whom": "Pedro", "text": "Pedro, Ana mandó el remito.",
                   "forward": true}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Pedro Ruiz went, in their conversation \
                 (email), forwarding the message of Ana López."
            )
        );
        let message = sent.try_recv().expect("the message");
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(PEDRO));
        assert_eq!(
            message.payload["content"],
            json!("Pedro, Ana mandó el remito.")
        );
        assert_eq!(message.meta.ich, conversation().ich, "Pedro's conversation");
        let io = &message.meta.context.as_ref().expect("a context")["io"];
        let mut forward = Value::Object(anas_mail().io);
        forward["payload"] = anas_mail().payload;
        assert_eq!(io["forward"], forward);
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some(
                "You wrote to Pedro Ruiz, in their conversation (email), \
                 forwarding the message of Ana López."
            )
        );

        // Without `forward`, nothing is forwarded.
        let (access, mut sent) = tools_of(
            &sy_timer,
            Some(ED),
            TurnOrigin {
                forwardable: Some(anas_mail()),
                ..origin_in(new_conversation(ANA))
            },
        );
        let answer = call(
            &CaseTellTool { access },
            json!({"case": id.as_str(), "whom": "Pedro", "text": "Pedro, ya está."}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let message = sent.try_recv().expect("the message");
        let io = &message.meta.context.as_ref().expect("a context")["io"];
        assert_eq!(io.get("forward"), None);

        // A turn with no message to forward: a notice's, a task's.
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), origin_in(new_conversation(ANA)));
        let answer = call(
            &CaseTellTool {
                access: access.clone(),
            },
            json!({"case": id.as_str(), "whom": "Pedro", "text": "x", "forward": true}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_FORWARDABLE), "{answer}");
        let answer = call(
            &CaseWriteTool { access },
            json!({"to": "ana lopez", "text": "x", "what": "y", "forward": true}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_FORWARDABLE), "{answer}");
        assert!(sent.try_recv().is_err(), "nothing went");
        assert!(
            sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty(),
            "nothing opened"
        );
        // A short text goes as it came; its files are blobs already.
        assert_eq!(
            forward_payload(&anas_mail().payload).unwrap(),
            anas_mail().payload
        );
    }

    /// A blob store of a test's own, and a file written there as an IO writes a message's.
    fn blob_store(tag: &str) -> fluxbee_sdk::blob::BlobConfig {
        fluxbee_sdk::blob::BlobConfig {
            blob_root: std::env::temp_dir().join(format!(
                "fluxbee-case-files-{tag}-{}",
                uuid::Uuid::new_v4().simple()
            )),
            ..fluxbee_sdk::blob::BlobConfig::default()
        }
    }

    fn written(blob: &fluxbee_sdk::blob::BlobConfig, name: &str) -> fluxbee_sdk::blob::BlobRef {
        let toolkit = fluxbee_sdk::blob::BlobToolkit::new(blob.clone()).expect("a blob store");
        let written = toolkit
            .put_bytes(b"%PDF-1.7 remito", name, "application/pdf")
            .expect("put");
        toolkit.promote(&written).expect("promote");
        written
    }

    /// The names of a message's files.
    fn attached(message: &Message) -> Vec<String> {
        message.payload["attachments"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .map(|file| {
                        file["filename_original"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// docs/digital-executive-v1-files.md §1, §2: a file the ED made goes to Ana with its message,
    /// written to the blob, and leaves the turn's answer; the answer and the case's line say so.
    /// A name the turn has no file of is refused, and nothing goes nor opens.
    #[tokio::test]
    async fn a_file_the_ed_made_goes_in_its_message_and_leaves_the_answer() {
        let sy_timer = SyTimer::new();
        let blob = blob_store("made");
        let files = Arc::new(TurnFiles::default().in_blob(blob.clone()));
        files.keep(crate::output::AiUserArtifact::new(
            b"PK sheet".to_vec(),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "pedidos-semana.xlsx",
        ));
        files.keep(crate::output::AiUserArtifact::new(
            b"Pedro's".to_vec(),
            "text/plain",
            "para-pedro.txt",
        ));
        let (access, mut sent) = tools_with(&sy_timer, Some(ED), mail_origin(), files.clone());
        let write = CaseWriteTool { access };

        let answer = call(
            &write,
            json!({"to": "ana lopez", "text": "Subject: Pedidos\n\nVa la planilla.",
                   "what": "the week's orders for Ana", "files": ["factura.pdf"]}),
        )
        .await;
        assert_eq!(answer["error_code"], json!("no_such_file"), "{answer}");
        assert!(sent.try_recv().is_err(), "nothing went");
        assert!(sy_timer.requests(MSG_CONVERSATION_OPEN).is_empty());

        let answer = call(
            &write,
            json!({"to": "ana lopez", "text": "Subject: Pedidos\n\nVa la planilla.",
                   "what": "the week's orders for Ana", "files": ["Pedidos-Semana.xlsx"]}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Ana López went by email, in a new conversation \
                 of the case, with pedidos-semana.xlsx."
            )
        );
        let message = sent.try_recv().expect("the message");
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(ANA));
        assert_eq!(attached(&message), ["pedidos-semana.xlsx"]);
        let file: fluxbee_sdk::blob::BlobRef =
            serde_json::from_value(message.payload["attachments"][0].clone()).expect("a blob");
        let toolkit = fluxbee_sdk::blob::BlobToolkit::new(blob.clone()).expect("blob");
        assert!(toolkit.exists(&file), "in the blob's active/");
        // The answer carries only the file no message took.
        assert_eq!(
            files
                .take()
                .made
                .iter()
                .map(|file| file.filename.as_str())
                .collect::<Vec<_>>(),
            ["para-pedro.txt"]
        );
        let id = CaseId::parse(answer["case"].as_str().unwrap()).expect("an id");
        let case = sy_timer
            .store()
            .case(&id, CASE_LOG_KEPT)
            .unwrap()
            .expect("the case");
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some(
                "You wrote to Ana López, in a new conversation (email), \
                 with pedidos-semana.xlsx."
            )
        );
        let _ = std::fs::remove_dir_all(&blob.blob_root);
    }

    /// Step 4 (docs/digital-executive-v1-layer-3.md §14): a file a capability returned goes in the
    /// turn's answer unless a message takes it. Named in one to Ana, it goes with it, by its blob,
    /// and leaves the answer; the one nothing named stays in it.
    #[tokio::test]
    async fn a_file_a_capability_returned_leaves_the_answer_when_a_message_takes_it() {
        let sy_timer = SyTimer::new();
        let blob = blob_store("returned");
        let informe = written(&blob, "informe.pdf");
        let anexo = written(&blob, "anexo.pdf");
        let origin = TurnOrigin {
            returned: vec![informe.clone(), anexo.clone()],
            ..mail_origin()
        };
        let files = Arc::new(TurnFiles::of_turn(&origin).in_blob(blob.clone()));
        let (access, mut sent) = tools_with(&sy_timer, Some(ED), origin, files.clone());
        let write = CaseWriteTool { access };

        let answer = call(
            &write,
            json!({"to": "ana lopez", "text": "Subject: Informe\n\nVa el informe.",
                   "what": "the report for Ana", "files": ["informe.pdf"]}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        let message = sent.try_recv().expect("the message");
        assert_eq!(message.payload["attachments"], json!([informe]));
        assert_eq!(files.take().returned, [anexo]);
        let _ = std::fs::remove_dir_all(&blob.blob_root);
    }

    /// FINDINGS A-552: once its message to someone else went, `case_tell` and `case_write` say
    /// after it whom the turn's answer goes to, on a turn that answers the person who wrote. They
    /// say nothing of it once the model left the message unanswered, while a registration holds
    /// the answer, or in a conversation that takes no answer; nor where the node gave them no
    /// turn's answer, as every other test here has it.
    #[tokio::test]
    async fn a_message_to_someone_else_says_whom_the_turns_answer_goes_to() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let told = json!({"case": id.as_str(), "whom": "Pedro", "text": "Pedro, Ana puede el 15."});
        let went = "Your message to Pedro Ruiz went, in their conversation (email).";
        let tell = |origin: TurnOrigin, answer: &Arc<TurnAnswer>| {
            let (mut access, sent) = tools_of(&sy_timer, Some(ED), origin);
            access.answer = Some(answer.clone());
            (CaseTellTool { access }, sent)
        };

        // The turn answers Ana, who wrote: what the ED tells Pedro goes, and its answer is Ana's.
        let answer = Arc::new(TurnAnswer::default());
        let (tool, _sent) = tell(origin_in(new_conversation(ANA)), &answer);
        let result = call(&tool, told.clone()).await;
        assert_eq!(result["status"], json!("ok"), "{result}");
        assert_eq!(
            result["sent"],
            json!(format!(
                "{went} What you write as this turn's answer goes to Ana López."
            ))
        );
        // Left unanswered, nothing of the turn goes to her.
        let left = call(
            &NoAnswerTool::new(answer.clone()),
            json!({"why": "Ana asked for no answer to her message"}),
        )
        .await;
        assert_eq!(left["status"], json!("ok"), "{left}");
        let result = call(&tool, told.clone()).await;
        assert_eq!(result["sent"], json!(went), "{result}");

        // Held for a registration, the frontdesk writes to her and the turn's answer does not go.
        let held = Arc::new(TurnAnswer::default());
        held.hold_for_registration();
        let (tool, _sent) = tell(origin_in(new_conversation(ANA)), &held);
        let result = call(&tool, told.clone()).await;
        assert_eq!(result["sent"], json!(went), "{result}");

        // A conversation that takes no answer: the turn's answer reaches no one.
        let mut machine = new_conversation(ANA);
        machine.takes_answer = false;
        let (tool, _sent) = tell(origin_in(machine), &Arc::new(TurnAnswer::default()));
        let result = call(&tool, told.clone()).await;
        assert_eq!(result["sent"], json!(went), "{result}");

        // `case_write`, in Pedro's conversation, with no case yet: the turn's answer is Pedro's.
        let sy_timer = SyTimer::new();
        let (mut access, _sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        access.answer = Some(Arc::new(TurnAnswer::default()));
        let written = call(
            &CaseWriteTool { access },
            json!({"to": "ana lopez", "text": "Subject: Informe\n\nVa el informe.",
                   "what": "the report for Ana"}),
        )
        .await;
        assert_eq!(written["status"], json!("ok"), "{written}");
        assert_eq!(
            written["sent"],
            json!(
                "Your message to Ana López went by email, in a new conversation of the case. \
                 What you write as this turn's answer goes to Pedro Ruiz."
            )
        );
    }

    /// §2: a file of the message the ED answers goes alone, by name, beside a forward of that
    /// message or without it: the forward's files and the ED's, each by its blob.
    #[tokio::test]
    async fn a_file_of_the_message_answered_goes_by_name() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let blob = blob_store("received");
        let remito = written(&blob, "remito.pdf");
        let origin = TurnOrigin {
            forwardable: Some(anas_mail()),
            received: vec![remito.clone()],
            ..origin_in(new_conversation(ANA))
        };
        let files = Arc::new(TurnFiles::of_turn(&origin).in_blob(blob.clone()));
        let (access, mut sent) = tools_with(&sy_timer, Some(ED), origin, files.clone());
        let tell = CaseTellTool { access };
        let answer = call(
            &tell,
            json!({"case": id.as_str(), "whom": "Pedro", "text": "Pedro, el remito de Ana.",
                   "files": ["remito.pdf"]}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Pedro Ruiz went, in their conversation \
                 (email), with remito.pdf."
            )
        );
        let message = sent.try_recv().expect("the message");
        assert_eq!(message.payload["attachments"], json!([remito]));
        let io = &message.meta.context.as_ref().expect("a context")["io"];
        assert_eq!(io.get("forward"), None, "the file alone, not Ana's mail");
        assert!(
            files.take().is_empty(),
            "a received file never goes in the answer"
        );

        let answer = call(
            &tell,
            json!({"case": id.as_str(), "whom": "Pedro", "text": "Pedro, el mail de Ana.",
                   "forward": true, "files": ["remito.pdf"]}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(
            answer["sent"],
            json!(
                "Your message to Pedro Ruiz went, in their conversation \
                 (email), forwarding the message of Ana López, with \
                 remito.pdf."
            )
        );
        let message = sent.try_recv().expect("the message");
        assert_eq!(attached(&message), ["remito.pdf"]);
        let io = &message.meta.context.as_ref().expect("a context")["io"];
        assert_eq!(io["forward"]["payload"], anas_mail().payload);
        let _ = std::fs::remove_dir_all(&blob.blob_root);
    }

    /// §2.3: writing in a closed case opens it again, to someone it has (`case_tell`) or to someone
    /// new (`case_write`): the message goes, and the answer and its log say the case is open. A
    /// refusal leaves it closed; and with no room among the open ones nothing goes.
    #[tokio::test]
    async fn writing_in_a_closed_case_opens_it_again() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let close = || {
            store
                .close(&id, "Ana delivers", Utc::now().timestamp_millis())
                .unwrap()
                .unwrap();
        };
        let held = || store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        let last_lines = || {
            let log = held().log;
            log[log.len() - 2..]
                .iter()
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        };
        let mut asked = mail_origin();
        asked.written = Some("Copy ventas@papelera.example on it, please.".to_string());
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), asked);
        let tell = CaseTellTool {
            access: access.clone(),
        };
        let write = CaseWriteTool { access };

        close();
        let answer = call(
            &tell,
            json!({"case": id.as_str(), "whom": "Mariana", "text": "x"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_IN_CASE), "{answer}");
        assert!(held().closed.is_some(), "a refusal leaves it closed");

        // Pedro asks for one more thing: Ana reads it in the conversation she has.
        let told = json!({"case": id.as_str(), "whom": "Ana", "text": "Vení con remito."});
        let reopened = json!(format!(
            "Case {id} was closed: it is open again. Close it once this is done."
        ));
        let answer = call(&tell, told.clone()).await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["reopened"], reopened);
        let message = sent.try_recv().expect("the message");
        assert_eq!(
            message.meta.thread_id.as_deref(),
            Some("thread:sha256:nueva")
        );
        assert_eq!(held().closed, None);
        assert_eq!(
            last_lines(),
            [
                "Opened again.",
                "You wrote to Ana López, in their conversation (email)."
            ]
        );
        // Open, the answer says nothing of it.
        let answer = call(&tell, told.clone()).await;
        assert_eq!(answer.get("reopened"), None, "{answer}");
        assert!(sent.try_recv().is_ok(), "the second went");

        close();
        // Ana has her conversation in the case, closed or not: `case_write` leaves it closed.
        let answer = call(
            &write,
            json!({"to": "Ana", "text": "Subject: Copia\n\nHola", "case": id.as_str()}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(IN_CONVERSATION), "{answer}");
        assert!(held().closed.is_some(), "a refusal leaves it closed");
        assert!(sent.try_recv().is_err(), "nothing went");
        let answer = call(
            &write,
            json!({"to": "ventas@papelera.example", "text": "Subject: Copia\n\nHola",
                   "case": id.as_str()}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["case"], json!(id.as_str()));
        assert_eq!(answer.get("opened"), None, "{answer}");
        assert_eq!(answer["reopened"], reopened);
        assert!(sent.try_recv().is_ok(), "it went");
        assert_eq!(held().closed, None);
        assert_eq!(last_lines()[0], "Opened again.");
        assert_eq!(store.open_count().unwrap(), 1, "no second case");

        close();
        for index in 0..OPEN_CASES_MAX {
            a_case(&store, &format!("case {index}"));
        }
        let opened = sy_timer.requests(MSG_CONVERSATION_OPEN).len();
        for answer in [
            call(&tell, told).await,
            call(
                &write,
                json!({"to": "Ana", "text": "Hola", "case": id.as_str()}),
            )
            .await,
        ] {
            assert_eq!(answer["error_code"], json!(TOO_MANY_CASES), "{answer}");
        }
        assert!(sent.try_recv().is_err(), "nothing went");
        assert_eq!(sy_timer.requests(MSG_CONVERSATION_OPEN).len(), opened);
        assert!(held().closed.is_some());
    }

    /// FINDINGS A-484: after a machine's mail in Ana's conversation (an out-of-office answer), the
    /// case still writes to her by the route it had; and in that mail's own turn, whose answer is
    /// never sent, `case_tell` writes to her there. One whose only conversation came from a machine
    /// is refused, never told it went.
    #[tokio::test]
    async fn case_tell_reaches_them_after_a_machines_mail() {
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let mut machine = new_conversation(ANA);
        machine.takes_answer = false;
        assert_eq!(
            case_arrival(&store, &machine, Utc::now().timestamp_millis()).unwrap(),
            vec![id.clone()]
        );
        let notice = TurnOrigin {
            notice: true,
            ..origin_in(machine.clone())
        };
        let told = json!({"case": id.as_str(), "whom": "Ana", "text": "¿Podés el 15?"});
        for origin in [mail_origin(), notice] {
            let (access, mut sent) = tools_of(&sy_timer, Some(ED), origin);
            let answer = call(&CaseTellTool { access }, told.clone()).await;
            assert_eq!(answer["status"], json!("ok"), "{answer}");
            let message = sent.try_recv().expect("the message");
            assert_eq!(message.meta.dst_ilk.as_deref(), Some(ANA));
            assert_eq!(message.meta.ich, new_conversation(ANA).ich);
        }

        // A case of a machine's mail alone.
        let alone = store
            .open_case(
                &NewCase {
                    what: "Ana's automatic mail".to_string(),
                    people: vec![CasePerson {
                        ilk: ANA.to_string(),
                        role: CaseRole::For,
                        label: "Ana López".to_string(),
                    }],
                    conversations: vec![CaseConversation {
                        conversation: machine,
                        joined: CaseJoin::AskedIn,
                    }],
                    ..NewCase::default()
                },
                Utc::now().timestamp_millis(),
            )
            .unwrap()
            .unwrap();
        let (access, mut sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let answer = call(
            &CaseTellTool { access },
            json!({"case": alone.as_str(), "whom": "Ana", "text": "x"}),
        )
        .await;
        assert_eq!(answer["error_code"], json!(NOT_IN_CASE), "{answer}");
        assert!(sent.try_recv().is_err(), "nothing went");
    }

    /// §3.2: `case_note` adds the ED's line, `case_read` gives the case whole, and `case_close`
    /// closes it with its outcome and cancels its pending tasks on SY.timer; a closed case takes
    /// no note and is read still.
    /// Step 3 (docs/digital-executive-v1-layer-3.md): `case_pass` hands a case to its owner, an ED
    /// of the legal entity, by the internal path, with its contact, its log and the message
    /// answered; the case closes as passed, and what goes to its contact in the turn goes with the
    /// new owner in copy. Its contact's next message goes on the same way. `case_write` consults an
    /// ED by the same path. Never back to whoever passed it, to itself, or to someone outside the
    /// legal entity. No count bounds a matter (FINDINGS A-550): past what the fuse refused a pass
    /// goes, and its result says the matter's count, which this turn reads nowhere else.
    #[tokio::test]
    async fn case_pass_hands_a_case_to_its_owner_by_the_internal_path() {
        use crate::org_chart::tests::{papeles_source, LAURA, LAURA_NODE, TEMPORAL};
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let mut origin = mail_origin();
        origin.written = Some("¿Pueden entregar el 15?".to_string());
        let (mut access, mut sent) = tools_of(&sy_timer, Some(TEMPORAL), origin);
        access.chart = Some(papeles_source());
        let pass = CasePassTool {
            access: access.clone(),
        };

        let passed = call(
            &pass,
            json!({"case": id.as_str(), "to": "Laura Sur", "why": "Las entregas las ve ventas."}),
        )
        .await;
        assert_eq!(passed["status"], "ok", "{passed}");
        assert_eq!(passed["to"], "Laura Sur (Asistente de ventas)");
        let introduce = passed["introduce"].as_str().unwrap();
        assert!(
            introduce.contains("Your answer to Pedro Ruiz"),
            "{introduce}"
        );
        assert!(introduce.contains("in copy"), "{introduce}");
        let message = sent.recv().await.expect("the pass");
        assert!(
            matches!(&message.routing.dst, Destination::Unicast(node) if node == LAURA_NODE),
            "{:?}",
            message.routing.dst
        );
        assert_eq!(message.meta.dst_ilk.as_deref(), Some(LAURA));
        let context = message.meta.context.clone().expect("its context");
        let case = store.case(&id, CASE_LOG_SHOWN).unwrap().unwrap();
        assert_eq!(context["between_eds"]["kind"], "pass");
        assert_eq!(context["between_eds"]["pass"]["contact"]["ilk"], PEDRO);
        // Named by name, with the medium they talked by and no address
        // (docs/ich-and-identifiers-v1.md §7.2).
        assert_eq!(
            context["between_eds"]["pass"]["contact"],
            json!({"ilk": PEDRO, "name": "Pedro Ruiz", "channel": "email"})
        );
        // Not forwarded, the message answered is the history's last turn.
        assert_eq!(
            context["between_eds"]["pass"]["history"][0]["text"],
            "¿Pueden entregar el 15?"
        );
        assert_eq!(
            context["between_eds"]["pass"]["history"][0]["from"],
            "Pedro Ruiz"
        );
        assert_eq!(context["case"]["ref"], case.reference.as_str());
        assert_eq!(
            message.meta.thread_id.as_deref(),
            Some(case_thread(&case.reference).as_str())
        );
        assert!(case.closed.is_some());
        assert_eq!(
            case.passed_to.as_ref().map(|to| to.ilk.as_str()),
            Some(LAURA)
        );
        // The new owner goes in copy by ILK: the IO node finds her address.
        assert_eq!(
            access.copies.of_thread(&conversation().thread_id),
            vec![LAURA.to_string()]
        );
        assert_eq!(
            store
                .matter_count(&case.root)
                .unwrap()
                .map(|matter| matter.count),
            Some(1)
        );

        // Its contact's next message goes on to the new owner.
        let again = call(
            &pass,
            json!({"case": id.as_str(), "to": "Laura Sur", "why": "Pedro escribió de nuevo."}),
        )
        .await;
        assert_eq!(again["status"], "ok", "{again}");
        let message = sent.recv().await.expect("the next message, on");
        assert_eq!(message.meta.context.unwrap()["between_eds"]["kind"], "pass");
        // Unless it copies the new owner, who got it and answers it.
        let mut copied = access.clone();
        copied.origin.written = Some(
            "Subject: Re: entregas\nFrom: Pedro Ruiz <pedro@client.example>\nTo: Temporal \
             <temporal@lab.test>\nCc: Laura Sur <Laura@ed.example>\n\nGracias, quedo atento."
                .to_string(),
        );
        let held = call(
            &CasePassTool { access: copied },
            json!({"case": id.as_str(), "to": "Laura Sur", "why": "Pedro respondió."}),
        )
        .await;
        assert_eq!(held["status"], "ok", "{held}");
        assert!(
            held["sent"].as_str().unwrap().starts_with("Nothing went"),
            "{held}"
        );
        assert!(sent.try_recv().is_err());

        // A consult goes by the same path, and opens nothing at the other ED's.
        let other = a_case(&store, "stock de resmas");
        let consult = call(
            &CaseWriteTool {
                access: access.clone(),
            },
            json!({"case": other.as_str(), "to": "Laura Sur", "text": "¿Hay stock de resmas?"}),
        )
        .await;
        assert_eq!(consult["status"], "ok", "{consult}");
        let message = sent.recv().await.expect("the consult");
        assert!(
            matches!(&message.routing.dst, Destination::Unicast(node) if node == LAURA_NODE),
            "{:?}",
            message.routing.dst
        );
        assert_eq!(
            message.meta.context.unwrap()["between_eds"]["kind"],
            "consult"
        );

        // Never to itself, nor to someone outside the legal entity.
        let open = pedros_case(&store);
        let itself = call(
            &pass,
            json!({"case": open.as_str(), "to": "Temporal", "why": "x"}),
        )
        .await;
        assert_eq!(itself["error_code"], TO_ITSELF, "{itself}");
        let outside = call(
            &pass,
            json!({"case": open.as_str(), "to": "Juana Nadie", "why": "x"}),
        )
        .await;
        assert_eq!(outside["error_code"], NOT_A_MEMBER, "{outside}");

        // Never back to whoever passed it.
        let came = store
            .open_case(
                &NewCase {
                    what: "un reclamo".to_string(),
                    people: vec![CasePerson {
                        ilk: PEDRO.to_string(),
                        role: CaseRole::For,
                        label: "Pedro Ruiz".to_string(),
                    }],
                    passed_by: Some(CaseParty {
                        ilk: LAURA.to_string(),
                        label: "Laura Sur".to_string(),
                    }),
                    ..NewCase::default()
                },
                T0,
            )
            .unwrap()
            .unwrap();
        let back = call(
            &pass,
            json!({"case": came.as_str(), "to": "Laura Sur", "why": "x"}),
        )
        .await;
        assert_eq!(back["error_code"], PASSED_BY, "{back}");

        // Nor by an ED that holds no position in it: the other ED would not take it. Its case_write
        // to Laura Sur is no message between EDs either.
        let (mut unplaced, _) = tools_of(&sy_timer, Some(ED), mail_origin());
        unplaced.chart = Some(papeles_source());
        assert!(unplaced.member_ed("Laura Sur", ED).is_none());
        assert!(access.member_ed("Laura Sur", TEMPORAL).is_some());
        let outside = call(
            &CasePassTool { access: unplaced },
            json!({"case": open.as_str(), "to": "Laura Sur", "why": "x"}),
        )
        .await;
        assert_eq!(outside["error_code"], NO_LEGAL_ENTITY, "{outside}");
        assert!(
            outside["message"]
                .as_str()
                .unwrap()
                .contains("you hold no position in Papeles del Sur S.A.'s structure"),
            "{outside}"
        );

        // With no legal entity, nobody to pass it to.
        let (bare, _) = tools_of(&sy_timer, Some(TEMPORAL), mail_origin());
        let none = call(
            &CasePassTool { access: bare },
            json!({"case": open.as_str(), "to": "Laura Sur", "why": "x"}),
        )
        .await;
        assert_eq!(none["error_code"], NO_LEGAL_ENTITY, "{none}");
        assert!(sent.try_recv().is_err());

        // No count bounds a matter: with 24 messages between EDs on it, past what the fuse
        // refused, the pass goes, and its result says the count.
        let root = store.case(&open, 1).unwrap().unwrap().root;
        for _ in 0..24 {
            store.count_between_eds(&root, T0).unwrap();
        }
        let goes = call(
            &pass,
            json!({"case": open.as_str(), "to": "Laura Sur", "why": "x"}),
        )
        .await;
        assert_eq!(goes["status"], "ok", "{goes}");
        assert!(
            goes["sent"]
                .as_str()
                .unwrap()
                .contains("So far: 25 messages between EDs on this matter since 20"),
            "{goes}"
        );
        assert!(sent.try_recv().is_ok());
    }

    /// FINDINGS A-497: a pass made in its contact's conversation forwards the message answered
    /// once, below the ED's text, and not again as the history's last turn; its contact, and a
    /// writer the memory package gives no name, are named by name and ICH, the address their
    /// message came from.
    #[tokio::test]
    async fn a_pass_carries_the_message_answered_once() {
        use crate::org_chart::tests::{papeles_source, TEMPORAL};
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let id = store
            .open_case(
                &NewCase {
                    what: "the signed delivery note".to_string(),
                    people: vec![CasePerson {
                        ilk: ANA.to_string(),
                        role: CaseRole::For,
                        label: "ana@papelera.example".to_string(),
                    }],
                    conversations: vec![CaseConversation {
                        conversation: new_conversation(ANA),
                        joined: CaseJoin::AskedIn,
                    }],
                    ..NewCase::default()
                },
                T0,
            )
            .unwrap()
            .unwrap();
        let earlier: fluxbee_sdk::protocol::MemoryTurn = serde_json::from_value(json!({
            "direction": "in", "writer": {"ilk": ANA}, "text": "¿Recibieron el remito?",
            "ts": "2026-12-11T13:00:00Z"
        }))
        .expect("a memory turn");
        let mail = anas_mail();
        let origin = TurnOrigin {
            written: TextV1Payload::from_value(&mail.payload)
                .ok()
                .and_then(|payload| payload.content),
            forwardable: Some(mail),
            recent: vec![earlier],
            ..origin_in(new_conversation(ANA))
        };
        let (mut access, mut sent) = tools_of(&sy_timer, Some(TEMPORAL), origin);
        access.chart = Some(papeles_source());
        let passed = call(
            &CasePassTool { access },
            json!({"case": id.as_str(), "to": "Laura Sur", "why": "Los remitos los ve ventas."}),
        )
        .await;
        assert_eq!(passed["status"], "ok", "{passed}");
        let message = sent.recv().await.expect("the pass");
        let text = message.payload["content"].as_str().expect("its text");
        assert_eq!(text.matches("Va el remito firmado.").count(), 1, "{text}");
        let context = message.meta.context.clone().expect("its context");
        let pass = &context["between_eds"]["pass"];
        assert_eq!(
            pass["contact"],
            json!({"ilk": ANA, "name": "Ana López", "channel": "email"})
        );
        assert_eq!(
            pass["history"],
            json!([{"from": "Ana López", "text": "¿Recibieron el remito?",
                    "at": "2026-12-11T13:00:00Z"}])
        );
    }

    /// FINDINGS A-498: a case passed already, whose contact writes again in a new conversation,
    /// goes on with that message forwarded; the new conversation joins the case, which stays
    /// closed as passed, and the answer in it goes with the new owner in copy.
    #[tokio::test]
    async fn a_passed_case_s_message_in_a_new_conversation_goes_on() {
        use crate::org_chart::tests::{papeles_source, LAURA, TEMPORAL};
        let sy_timer = SyTimer::new();
        let store = sy_timer.store();
        let old = CapabilityConversation {
            thread_id: "thread:sha256:vieja".to_string(),
            ..new_conversation(ANA)
        };
        let id = store
            .open_case(
                &NewCase {
                    what: "the signed delivery note".to_string(),
                    people: vec![CasePerson {
                        ilk: ANA.to_string(),
                        role: CaseRole::For,
                        label: "ana@papelera.example".to_string(),
                    }],
                    conversations: vec![CaseConversation {
                        conversation: old,
                        joined: CaseJoin::AskedIn,
                    }],
                    ..NewCase::default()
                },
                T0,
            )
            .unwrap()
            .unwrap();
        let laura = CaseParty {
            ilk: LAURA.to_string(),
            label: "Laura Sur (Asistente de ventas)".to_string(),
        };
        store
            .pass(&id, &laura, "You passed it to Laura Sur.", None, T0)
            .unwrap()
            .unwrap();
        let closure = store
            .case(&id, CASE_LOG_SHOWN)
            .unwrap()
            .unwrap()
            .closed
            .expect("closed as passed");
        // Ana writes again, in a new conversation.
        let mail = anas_mail();
        let origin = TurnOrigin {
            written: TextV1Payload::from_value(&mail.payload)
                .ok()
                .and_then(|payload| payload.content),
            forwardable: Some(mail),
            ..origin_in(new_conversation(ANA))
        };
        let (mut access, mut sent) = tools_of(&sy_timer, Some(TEMPORAL), origin);
        access.chart = Some(papeles_source());
        let passed = call(
            &CasePassTool {
                access: access.clone(),
            },
            json!({"case": id.as_str(), "to": "Laura Sur", "why": "Ana escribió de nuevo."}),
        )
        .await;
        assert_eq!(passed["status"], "ok", "{passed}");
        let introduce = passed["introduce"].as_str().unwrap();
        assert!(introduce.contains("Your answer to"), "{introduce}");
        let message = sent.recv().await.expect("her message, on");
        let text = message.payload["content"].as_str().expect("its text");
        assert_eq!(text.matches("Va el remito firmado.").count(), 1, "{text}");
        let case = store.case(&id, CASE_LOG_SHOWN).unwrap().unwrap();
        assert_eq!(case.closed, Some(closure), "it stays closed as passed");
        assert!(case
            .conversations
            .iter()
            .any(|entry| entry.conversation.thread_id == "thread:sha256:nueva"));
        assert_eq!(
            access.copies.of_thread("thread:sha256:nueva"),
            vec![LAURA.to_string()]
        );
        assert!(access.copies.of_thread("thread:sha256:vieja").is_empty());
    }

    /// A person is named by name alone (docs/ich-and-identifiers-v1.md §6.3): identity's, else the
    /// one their medium showed; by ILK only when there is neither. No identifier of theirs is read,
    /// so an address identity holds makes no name and finds nobody of a case (§3.4).
    #[test]
    fn a_person_is_named_by_name_alone() {
        const TOMAS: &str = "ilk:7a1f0c3e-9999-4c2b-9d3e-0123456789ab";
        const VENTAS: &str = "ilk:7a1f0c3e-aaaa-4c2b-9d3e-0123456789ab";
        let mut all = directory();
        all.ilks.push(person(TOMAS, None, false));
        all.ilks.push(person(VENTAS, None, false));
        identify(
            &mut all,
            VENTAS,
            "email",
            "Ventas@papelera.example",
            TENANT,
            IDENTIFIER_SOURCE_IO,
        );
        let label = |ilk: &str, shown: Option<&str>| person_label(&all, ilk, shown);
        assert_eq!(label(PEDRO, Some("P. Ruiz")), "Pedro Ruiz");
        assert_eq!(label(VENTAS, Some(" Ventas Papelera ")), "Ventas Papelera");
        assert_eq!(
            label(VENTAS, None),
            VENTAS,
            "identity's address makes no name"
        );
        assert_eq!(label(TOMAS, Some("Tomás")), "Tomás");
        assert_eq!(label(TOMAS, Some("  ")), TOMAS);
        assert_eq!(label("ilk:nobody", None), "ilk:nobody");

        let people = [
            CasePerson {
                ilk: ANA.to_string(),
                role: CaseRole::For,
                label: "Ana López".to_string(),
            },
            CasePerson {
                ilk: TOMAS.to_string(),
                role: CaseRole::Asked,
                label: "Tomás".to_string(),
            },
        ];
        let found = |whom: &str| {
            named_people(&people, whom, &IlkAliases::default())
                .iter()
                .map(|person| person.ilk.clone())
                .collect::<Vec<_>>()
        };
        for whom in ["Ana", "ana lop", "ANA LÓPEZ", ANA] {
            assert_eq!(found(whom), [ANA], "{whom}");
        }
        assert_eq!(found("tomas"), [TOMAS]);
        // An address is looked up nowhere: it names nobody of the case.
        for whom in [
            "ana@papelera.example",
            "email://ana@papelera.example",
            "<ana@papelera.example>",
            "email",
        ] {
            assert!(found(whom).is_empty(), "{whom}");
        }
    }

    #[tokio::test]
    async fn case_note_read_and_close() {
        let sy_timer = SyTimer::new();
        sy_timer
            .state()
            .timers
            .push(timer("task:t7k2qm", DUE, "ask Ana again"));
        let store = sy_timer.store();
        let id = pedros_case(&store);
        let (access, _sent) = tools_of(&sy_timer, Some(ED), mail_origin());
        let answer = call(
            &CaseNoteTool {
                access: access.clone(),
            },
            json!({"case": id.as_str().to_uppercase(), "line": "Ana prefers\nmornings"}),
        )
        .await;
        assert_eq!(answer, json!({"status": "ok", "case": id.as_str()}));
        let read = call(
            &CaseReadTool {
                access: access.clone(),
            },
            json!({"case": id.as_str()}),
        )
        .await;
        let text = read["text"].as_str().expect("the case");
        assert!(
            text.starts_with(&format!("Case {id} · open since ")),
            "{text}"
        );
        assert!(
            text.ends_with(" · Your note: Ana prefers mornings"),
            "{text}"
        );

        let close = CaseCloseTool {
            access: access.clone(),
        };
        let answer = call(
            &close,
            json!({"case": id.as_str(), "outcome": "Ana delivers on the 15th; Pedro told"}),
        )
        .await;
        assert_eq!(answer["status"], json!("ok"), "{answer}");
        assert_eq!(answer["canceled"], json!(["t7k2qm"]));
        assert_eq!(answer.get("not_canceled"), None);
        assert_eq!(sy_timer.state().timers[0].status, TimerStatus::Canceled);
        for answer in [
            call(&close, json!({"case": id.as_str(), "outcome": "again"})).await,
            call(
                &CaseNoteTool {
                    access: access.clone(),
                },
                json!({"case": id.as_str(), "line": "late"}),
            )
            .await,
        ] {
            assert_eq!(answer["error_code"], json!(CASE_CLOSED), "{answer}");
        }
        let read = call(&CaseReadTool { access }, json!({"case": id.as_str()})).await;
        let text = read["text"].as_str().expect("the case");
        assert!(
            text.lines()
                .next()
                .unwrap()
                .ends_with("by you: Ana delivers on the 15th; Pedro told"),
            "{text}"
        );
        assert!(text.contains("\nAlarms: none\n"), "{text}");
    }

    /// §1.1: a case, whole, as a turn shows it.
    #[test]
    fn a_case_reads_whole_in_its_template() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-render-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let id = pedros_case(&store);
        store
            .note(&id, "Ana prefers mornings", T0 + 2 * MINUTE)
            .unwrap()
            .unwrap();
        let case = store.case(&id, CASE_LOG_SHOWN).unwrap().expect("the case");
        assert_eq!(
            render_case(
                &case,
                zone(),
                Some("thread:sha256:cotizacion"),
                &IlkAliases::default()
            ),
            format!(
                "Case {id} · open since Mon 2026-11-30 12:26 (America/Argentina/Buenos_Aires)\n\
                 What: whether Ana can deliver on the 15th\n\
                 For: Pedro Ruiz, in this conversation\n\
                 Asked: Ana López, in their conversation (email)\n\
                 Alarms: t7k2qm due Fri 2026-12-04 09:00\n\
                 Log, its last 2 lines:\n\
                 - Mon 2026-11-30 12:26 · You wrote to Ana López, in a new \
                 conversation (email).\n\
                 - Mon 2026-11-30 12:27 · Your note: Ana prefers mornings"
            )
        );
        // In Ana's conversation, Pedro's is his.
        let there = render_case(
            &case,
            zone(),
            Some("thread:sha256:nueva"),
            &IlkAliases::default(),
        );
        assert!(
            there.contains("\nFor: Pedro Ruiz, in their conversation (email)\nAsked: Ana López, in this conversation\n"),
            "{there}"
        );
    }

    /// A case kept under the ILK a contact wrote from, once identity merged that ILK into a
    /// person's, is shown in that person's turn, and its heading says it is this same person: the
    /// label a case keeps is the contact's old name, which alone reads as somebody else's (FINDINGS
    /// A-527, seen live on 0.1.220: the ED told the person it held no case of theirs).
    #[test]
    fn a_joined_persons_cases_are_headed_as_this_same_persons() {
        const CONTACT: &str = "ilk:00000000-0000-4000-8000-0000000000b7";
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-turn-joined-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let mut merged = IlkAliases::default();
        merged.insert(CONTACT, PEDRO);
        let people =
            crate::cases::CasePeople::read_by(std::sync::Arc::new(move || Ok(merged.clone())));
        let store = CaseStore::open_knowing(&dir, people).expect("the store");
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let open = |ilk: &str, label: &str, what: &str| {
            store
                .open_case(
                    &NewCase {
                        what: what.to_string(),
                        people: vec![CasePerson {
                            ilk: ilk.to_string(),
                            role: CaseRole::For,
                            label: label.to_string(),
                        }],
                        ..NewCase::default()
                    },
                    now_ms,
                )
                .unwrap()
                .unwrap()
        };
        let theirs_before = open(CONTACT, "Sofia", "a credit note");
        let turn = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert_eq!(turn.whole.len(), 1);
        assert!(turn.whole.contains(&theirs_before));
        assert!(
            turn.block.contains(&format!(
                "Your other cases with this conversation's person, the same person as Sofia \
                 (identity joined them; a case keeps the name it was opened \
                 with):\nCase {theirs_before} · "
            )),
            "{}",
            turn.block
        );
        // One more under the person's own ILK: the heading still says who the other name is.
        let theirs_now = open(PEDRO, "Pedro Ruiz", "an invoice");
        let turn = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert_eq!(turn.whole.len(), 2);
        assert!(turn.whole.contains(&theirs_now));
        assert!(
            turn.block.contains(
                "the same person as Sofia (identity joined them; a case \
                 keeps the name it was opened with):"
            ),
            "{}",
            turn.block
        );
        assert!(
            !turn.block.contains("Your other cases with Pedro Ruiz"),
            "{}",
            turn.block
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// §3.1: a turn reads, whole, the case of its due task, then its conversation's cases, then
    /// its person's in other conversations, up to three; then the map of the others, the soonest
    /// alarm first, headed by the rule that a case is told only to its own people, and each line
    /// marked when the person writing is in it or it holds this conversation (A-486); and the
    /// cases the cap closed, once. With none: it says so.
    #[test]
    fn a_turn_reads_its_cases() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-turn-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let none = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert_eq!(none.block, "You have no open cases.");

        let here = pedros_case(&store);
        store.log(&here, "moved", now_ms).unwrap().unwrap();
        // Pedro's other case, with no conversation; one of the ED's own with an alarm; one with
        // none.
        let elsewhere = store
            .open_case(
                &NewCase {
                    what: "Pedro's invoice".to_string(),
                    people: vec![CasePerson {
                        ilk: PEDRO.to_string(),
                        role: CaseRole::For,
                        label: "Pedro Ruiz".to_string(),
                    }],
                    ..NewCase::default()
                },
                now_ms,
            )
            .unwrap()
            .unwrap();
        let soon = store
            .open_case(
                &NewCase {
                    what: "check the stock".to_string(),
                    alarm: Some(CaseAlarm {
                        task: TaskId::parse("tsoon2").unwrap(),
                        due_ms: now_ms + DAY,
                    }),
                    ..NewCase::default()
                },
                now_ms,
            )
            .unwrap()
            .unwrap();
        let idle = a_case(&store, "someday");
        let turn = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        let block = &turn.block;
        assert_eq!(turn.whole, [here.clone(), elsewhere.clone()]);
        assert!(
            block.starts_with(&format!("Your cases in this conversation:\nCase {here} · ")),
            "{block}"
        );
        assert!(
            block.contains(&format!(
                "\n\nYour other cases with Pedro Ruiz:\nCase {elsewhere} · "
            )),
            "{block}"
        );
        assert!(
            block.ends_with(&format!(
                "\n\nYour other open cases (2, the soonest alarm first):\n{TOLD_TO_ITS_PEOPLE} \
                 {IN_NONE_OF_THEM}\n- {soon} · check the stock · your own · alarm {}\n- {idle} · \
                 someday · your own · no alarm",
                zone().day_date_time(at(now_ms + DAY))
            )),
            "{block}"
        );

        // The same turn in a conversation others read (docs/io/io-slack-v1.md §12.17, detail 11):
        // its own cases alone are whole, and Pedro's other case is a line of the map, marked as
        // the person writing's, under the map's rule.
        let mut group = mail_origin();
        if let Some(conversation) = group.conversation.as_mut() {
            conversation.others_read = true;
        }
        let turn = cases_turn_block(&store, zone(), now, &group).unwrap();
        let block = &turn.block;
        assert_eq!(turn.whole, std::slice::from_ref(&here));
        assert!(!block.contains("Your other cases with"), "{block}");
        assert!(
            block.contains(&format!(
                "\n\nYour other open cases (3, the soonest alarm first):\n{TOLD_TO_ITS_PEOPLE}\n"
            )),
            "{block}"
        );
        assert!(!block.contains(IN_NONE_OF_THEM), "{block}");
        let line = block
            .lines()
            .find(|line| line.starts_with(&format!("- {elsewhere} · ")))
            .expect("Pedro's other case is a line of the map");
        assert!(line.ends_with(WITH_THE_PERSON_WRITING), "{line}");

        // On the due turn of the stock's alarm, in no conversation: its case first, whole.
        let due = TurnOrigin {
            due_case: Some(soon.clone()),
            ..TurnOrigin::default()
        };
        let turn = cases_turn_block(&store, zone(), now, &due).unwrap();
        assert!(
            turn.block
                .starts_with(&format!("The case of your task due now:\nCase {soon} · ")),
            "{}",
            turn.block
        );
        // No person: the rule, and nothing said of whom the cases are with.
        assert!(
            turn.block.contains(&format!(
                "\n\nYour other open cases (3, the soonest alarm first):\n{TOLD_TO_ITS_PEOPLE}\n- "
            )),
            "{}",
            turn.block
        );

        // More than three in this conversation: three whole, the rest in the map.
        for index in 0..3 {
            store
                .open_case(
                    &NewCase {
                        what: format!("another {index}"),
                        conversations: vec![CaseConversation {
                            conversation: conversation(),
                            joined: CaseJoin::AskedIn,
                        }],
                        ..NewCase::default()
                    },
                    now_ms,
                )
                .unwrap()
                .unwrap();
        }
        let turn = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert_eq!(turn.whole.len(), CASES_TURN_WHOLE, "{}", turn.block);
        assert!(
            !turn.block.contains("Your other cases with"),
            "{}",
            turn.block
        );
        assert!(turn
            .block
            .contains("\n\nYour other open cases (4, the soonest alarm first):\n"));
        // Past the three, Pedro's other case and one of this conversation's are in the map, each
        // marked: the head does not say the person writing is in none of them.
        assert!(
            turn.block.contains(&format!(
                "\n- {elsewhere} · Pedro's invoice · for Pedro Ruiz · no \
                 alarm · with the person writing"
            )),
            "{}",
            turn.block
        );
        // The fourth case of this conversation, Pedro's own or another, is marked too.
        assert_eq!(
            turn.block.matches(" · this conversation's").count()
                + turn.block.matches(WITH_THE_PERSON_WRITING).count(),
            2,
            "{}",
            turn.block
        );
        assert!(!turn.block.contains(IN_NONE_OF_THEM), "{}", turn.block);
    }

    /// §1.6, §3.1: a turn shows the closed cases its message may go on with, one line each: to whom
    /// it was for and to whom was asked, each in their conversation, and by their person in another;
    /// to no one else, nor on a task's due turn.
    #[test]
    fn a_turn_shows_the_closed_cases_its_message_may_go_on_with() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-closed-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let id = pedros_case(&store);
        store
            .close(
                &id,
                "Ana delivers on the 15th; Pedro told",
                T0 + 10 * MINUTE,
            )
            .unwrap()
            .unwrap();
        let read =
            |origin: &TurnOrigin| cases_turn_block(&store, zone(), at(T0 + DAY), origin).unwrap();
        let in_another = CapabilityConversation {
            thread_id: "thread:sha256:otra".to_string(),
            ..new_conversation(ANA)
        };
        for origin in [
            mail_origin(),
            origin_in(new_conversation(ANA)),
            origin_in(in_another),
        ] {
            let turn = read(&origin);
            assert_eq!(
                turn.block,
                format!(
                    "You have no open cases.\n\n\
                     Closed cases, this conversation's first, then its person's. If this message \
                     goes on with one, use its id: writing to someone of it (case_tell), or a task \
                     in it (task_add), opens it again.\n\
                     - {id} · whether Ana can deliver on the 15th · for Pedro Ruiz \
                     · asked Ana López · closed Mon \
                     2026-11-30 12:35: Ana delivers on the 15th; Pedro told"
                )
            );
            assert_eq!(turn.closed, vec![id.clone()]);
            assert!(turn.whole.is_empty());
        }

        let stranger = CapabilityConversation {
            thread_id: "thread:sha256:otra".to_string(),
            ..new_conversation("ilk:7a1f0c3e-7777-4c2b-9d3e-0123456789ab")
        };
        let due = Task::of_timer(&timer("task:t7k2qm", DUE, "ask Ana again")).expect("a task");
        for origin in [
            origin_in(stranger),
            TurnOrigin {
                conversation: Some(conversation()),
                ..TurnOrigin::of_task(&due)
            },
        ] {
            let turn = read(&origin);
            assert_eq!(turn.block, "You have no open cases.");
            assert!(turn.closed.is_empty());
        }
    }

    /// §3.1, §2.5: up to ten closed cases, the last closed first, each in one line however long its
    /// texts and however many were asked; and within what the open ones leave of the 8 KiB.
    #[test]
    fn the_closed_cases_shown_are_few_and_short() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-closed-few-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let here = CaseConversation {
            conversation: conversation(),
            joined: CaseJoin::AskedIn,
        };
        let mut closed = Vec::new();
        for index in 0..CASES_CLOSED_SHOWN as i64 + 2 {
            let people = (0..5)
                .map(|asked| CasePerson {
                    ilk: format!("ilk:asked-{asked}"),
                    role: CaseRole::Asked,
                    label: format!("asked{asked}@papelera.example"),
                })
                .collect();
            let new = NewCase {
                what: "w".repeat(CASE_WHAT_MAX_CHARS),
                people,
                conversations: vec![here.clone()],
                ..NewCase::default()
            };
            let id = store.open_case(&new, T0).unwrap().unwrap();
            store
                .close(&id, &"o".repeat(CASE_LINE_MAX_CHARS), T0 + index * MINUTE)
                .unwrap()
                .unwrap();
            closed.insert(0, id);
        }
        let read = || cases_turn_block(&store, zone(), at(T0 + DAY), &mail_origin()).unwrap();
        let turn = read();
        assert_eq!(turn.closed, closed[..CASES_CLOSED_SHOWN]);
        let line = turn.block.lines().last().expect("a line");
        assert!(
            line.contains(
                "… · your own · asked asked0@papelera.example, asked1@papelera.example, \
                 asked2@papelera.example and 2 more · closed "
            ),
            "{line}"
        );
        assert!(line.chars().count() < 450, "{line}");

        // Two open ones, long: the closed ones take what is left.
        for index in 0..2 {
            let new = NewCase {
                what: format!("big {index}"),
                conversations: vec![here.clone()],
                ..NewCase::default()
            };
            let id = store.open_case(&new, T0 + DAY).unwrap().unwrap();
            for _ in 0..CASE_LOG_SHOWN {
                store
                    .note(&id, &"x".repeat(CASE_LINE_MAX_CHARS), T0 + DAY)
                    .unwrap()
                    .unwrap();
            }
        }
        let turn = read();
        assert!(
            turn.block.len() <= CASES_BLOCK_MAX_BYTES,
            "{}",
            turn.block.len()
        );
        assert_eq!(turn.whole.len(), 1, "one fits");
        assert!(
            (1..CASES_CLOSED_SHOWN).contains(&turn.closed.len()),
            "{}",
            turn.closed.len()
        );
        assert_eq!(turn.closed, closed[..turn.closed.len()]);

        // One the cap closed says so.
        let forgotten = store
            .open_case(
                &NewCase {
                    what: "forgotten".to_string(),
                    ..NewCase::default()
                },
                T0,
            )
            .unwrap()
            .unwrap();
        store.sweep(T0 + CASE_IDLE_DAYS * DAY).unwrap();
        let case = store.case(&forgotten, 0).unwrap().expect("the case");
        assert_eq!(
            closed_line(&case, zone()),
            format!(
                "- {forgotten} · forgotten · your own · closed by the software {}",
                zone().day_date_time(at(T0 + CASE_IDLE_DAYS * DAY))
            )
        );
    }

    /// §2.5, §2.3: the blocks keep within 8 KiB, the map first, and a case that does not fit is
    /// named by id; a case the cap closed is named once, its alarms given back to cancel.
    #[test]
    fn a_turns_cases_keep_their_bound_and_the_cap_is_named_once() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-bound-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        let mut big = Vec::new();
        for index in 0..3 {
            let id = store
                .open_case(
                    &NewCase {
                        what: format!("big {index}"),
                        conversations: vec![CaseConversation {
                            conversation: conversation(),
                            joined: CaseJoin::AskedIn,
                        }],
                        ..NewCase::default()
                    },
                    now_ms,
                )
                .unwrap()
                .unwrap();
            for line in 0..CASE_LOG_SHOWN {
                store
                    .note(&id, &format!("{line} {}", "x".repeat(480)), now_ms)
                    .unwrap()
                    .unwrap();
            }
            big.push(id);
        }
        let expired = store
            .open_case(
                &NewCase {
                    what: "forgotten".to_string(),
                    alarm: Some(CaseAlarm {
                        task: TaskId::parse("tlost2").unwrap(),
                        due_ms: now_ms + DAY,
                    }),
                    ..NewCase::default()
                },
                now_ms - (CASE_IDLE_DAYS + 1) * DAY,
            )
            .unwrap()
            .unwrap();
        let turn = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert!(
            turn.block.len() <= CASES_BLOCK_MAX_BYTES,
            "{}",
            turn.block.len()
        );
        assert_eq!(turn.whole.len(), 1, "one fits");
        assert!(
            turn.block.contains("\n\nNot shown whole, for room: "),
            "{}",
            turn.block
        );
        assert!(turn.block.ends_with(&format!(
            "Closed by the software, as nothing moved in them for {CASE_IDLE_DAYS} days: \
             {expired} (forgotten). Tell whom you owed, if anyone."
        )));
        assert_eq!(turn.expired.len(), 1);
        assert_eq!(turn.expired[0].id, expired);
        assert_eq!(turn.expired[0].alarms, [TaskId::parse("tlost2").unwrap()]);
        let again = cases_turn_block(&store, zone(), now, &mail_origin()).unwrap();
        assert!(
            !again.block.contains("Closed by the software"),
            "named once"
        );
        assert!(again.expired.is_empty());
    }

    /// §2.1: a person's message renews each case that holds their conversation with
    /// them, and where they were asked, an open case logs that they wrote; someone else's message in
    /// the same thread renews nothing.
    #[test]
    fn a_persons_message_renews_their_cases_and_logs_who_wrote() {
        let dir = std::env::temp_dir().join(format!(
            "fluxbee-case-arrival-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let store = CaseStore::open(&dir).expect("the store");
        let id = pedros_case(&store);
        let now_ms = Utc::now().timestamp_millis();
        let answered = new_conversation(ANA);
        assert_eq!(
            case_arrival(&store, &answered, now_ms).unwrap(),
            vec![id.clone()]
        );
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.conversations[1].conversation, answered);
        assert_eq!(
            case.log.last().map(|line| line.text.as_str()),
            Some("Ana López wrote, in their conversation (email).")
        );
        // Pedro, in his: renewed, and nothing logged.
        let lines = case.log.len();
        assert_eq!(
            case_arrival(&store, &conversation(), now_ms).unwrap(),
            vec![id.clone()]
        );
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.log.len(), lines);
        // Someone else in Ana's thread.
        let stranger = new_conversation("ilk:7a1f0c3e-7777-4c2b-9d3e-0123456789ab");
        assert!(case_arrival(&store, &stranger, now_ms).unwrap().is_empty());
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.conversations[1].conversation, answered);
        // Ana, once it closed: it is renewed, and the case stays closed with no new line.
        store.close(&id, "done", now_ms).unwrap().unwrap();
        let closed = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(
            case_arrival(&store, &answered, now_ms).unwrap(),
            vec![id.clone()]
        );
        let case = store.case(&id, CASE_LOG_KEPT).unwrap().expect("the case");
        assert_eq!(case.conversations[1].conversation, answered);
        assert_eq!((&case.closed, &case.log), (&closed.closed, &closed.log));
    }
}
