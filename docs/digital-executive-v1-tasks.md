# The Digital Executive v1: its tasks, and its time

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §3.1 and §3.4, where a task's
> payload holds the conversation with its `entrypoint` and its `reply_target`. A task keeps the thread, the
> person's ILK, the node, the ICH and the medium's type, and when it is due the IO node continues the
> conversation from its last message. See [the ICH and a person's identifiers](ich-and-identifiers-v1.md) §6.2
> and §10.

**Status:** LIVE in 0.1.176 (gate0276, 2026-11-30; [the ledger](../lab/DEPLOYMENTS.md)), from the
operator's calls of 2026-11-30 ([notes](digital-executive-v1.md) §58) and the code read for it (§1),
reviewed by the operator the same day (§9). Found in its gate: FINDINGS A-406..A-408. A-406 and
A-407 fixed in 0.1.177; A-408's fix, §3.7, LIVE in 0.1.178 (gate0278).

**Since 0.1.200 a task is an alarm of one of the ED's cases** ([the ED's
cases](digital-executive-v1-cases.md) §3.4, FINDINGS A-475): `task_add` takes `case`, and its `for`
and `to` left it (§3.2, §3.3); the block of pending tasks became the map of open cases (§3.7); a due
task's turn reads its case, whole, where it read the open lines of `EVENTS.md` (§3.4).

**What it builds:**

- **The ED's time:**
  - `EVENTS.md` dated in the ED's own zone, with the zone written beside the date;
  - the ED's date and time now, in every turn.
- **Its tasks:** a to-do with a due date, written by the ED in a fixed template through four
  functions.
  - Each task is a timer of the ED's conscious in SY.timer.
  - When it is due, it runs as a turn in the conversation it was set in, and the ED's answer
    reaches that person.

**What it leaves working:** every other node. A WF's timers do not change. An agent that is no ED's
conscious has neither the functions nor the line of the time. SY.timer, the router and SY.admin
change in nothing.

---

## 0. Decided (the operator, 2026-11-30)

- **The zone:** the software dates `EVENTS.md` in the ED's zone, by itself, and writes the zone
  beside the date, so the agent does not get confused.
- **The time in every turn,** so the ED sets a due date without asking.
- **A task is the AI agent's own timer.** It goes through no WF, so there are two kinds of timers: a
  WF's and an agent's tasks.
- **Who reaches them:** an agent like the ED has functions to reach its list. Not every agent does,
  and those functions reach that kind of timer alone.
- **A fixed template,** as fixed as possible. The ED writes when it is due, what to do and for
  whom, and the software writes the rest.
- **Four functions:** `task_add`, `task_list`, `task_close`, `task_move`.
- **When it is due,** it runs in the conversation it was set in, and the ED's answer reaches that
  person, as a capability's result does. This is stage 3's boundary (§6.1): the ED speaks to a
  person without being written to only to answer its own earlier request, in that person's
  conversation. WhatsApp allows it within 24 hours of the person's last message. With no person to
  answer, nothing is sent.
- **An ED that gives a task to someone else:** stage 3 §6.1 already does it, through a capability
  whose WF waits (§7). The agent never writes to the person, since a capability never talks with
  people.

---

## 1. What the code says (read on 2026-11-30)

**The ED's zone:**

- Every ED has one. `plain-ed` 2 takes `personality.timezone` at the birth
  (`packaging/solutions/plain-ed/2.json:41`, `:82`, since removed).
- The conscious loads it with its definition (`LoadedPersonalityAsset`,
  `nodes/ai/ai-generic/src/bin/ai_node_runner.rs:2236`), and refuses a definition without it
  (`:2780`).
- It is already in the system prompt, as "Timezone: …" (`:2927`).

**SY.timer** ([its page](nodes/sy-timer.md), "Timers", "Firing", "After a restart"):

- **A timer's row** has its owner, its target, a `client_ref` and its time. It also holds a
  `payload` and a `metadata`, each up to 32 KiB.
  - The `client_ref` is at most 255 characters, unique per owner among the pending.
  - The target is the owner: a node schedules only for itself (FINDINGS A-115).
- **Its limits:** a one-shot is due between 60 s and 366 days ahead, and an owner holds at most
  10,000 pending timers.
- **When it fires,** `TIMER_FIRED`, a system message, goes to the owner. It carries the
  `user_payload`, the `client_ref` and the `metadata`.
  - While the owner is unreachable, or answers a retryable `NOT_TAKEN`, the fire is sent again
    after 5, 10, 20 and 40 s, then each minute, for up to an hour.
- **It is kept in a database:** a fire missed while SY.timer was down follows the timer's missed
  policy.
- **SY.admin's routes are read-only,** among them the list of an owner's timers (`GET
  /hives/{hive}/timer/timers?owner_l2_name=`).

**The Rust SDK's `TimerClient`** (`crates/fluxbee_sdk/src/timer.rs`) does what tasks need:

- it schedules (`fire_at_utc_ms`, `client_ref`, `payload`, `metadata`, `missed_policy`);
- it reads, lists its own timers (`list_mine`), cancels and moves them by `client_ref`;
- ai.generic's `get_current_time` already reaches `SY.timer@<its hive>` with it, through the node's
  dispatcher (`ai_node_runner.rs:5440`).

**What exists around it:**

- **A removal takes a node's timers:** the orchestrator purges them before a teardown
  (`purge_owner_timers_before_teardown`, `src/bin/sy_orchestrator.rs:32631`, called at `:31538`
  and `:31904`). So removing an ED takes its tasks.
- **ai.generic does nothing with a `TIMER_FIRED` today.**
- **A turn's conversation:** `CapabilityConversation::of_turn`
  (`crates/fluxbee_ai_sdk/src/capabilities.rs:166`) gives the thread, the person's ILK, the IO node
  and the `reply_target`, from the turn and never from the model.
  - A capability's result answers into it (`address_to_conversation`, `:337`).
- **The conversation's memory:** the router puts cognition's package only on a `user` message to an
  agent, with a thread (`should_enrich_with_memory_package`, `src/router/mod.rs:7828`).
  - A capability's `notify` is such a message, on the person's thread
    (`go/nodes/wf/wf-generic/node/capability.go:346`).
  - A `TIMER_FIRED` is a system message, with no thread: it gets none (§3.6).
- **A busy node:** the Rust protocol has `NOT_TAKEN` with `node_busy`, retryable
  (`crates/fluxbee_sdk/src/protocol.rs:638`), which SY.timer answers by sending the fire again.
- **Zones in Rust:** `chrono-tz` is in the workspace's lock, through arrow and datafusion, but not in
  the AI SDK.

---

## 2. The ED's time

### 2.1 `EVENTS.md` in the ED's zone

- **A line:** `- 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · Juan confirmed the 40 licenses`.
  Since 0.1.200 its lines carry no `[open]` nor `[closed …]` mark: what the ED promised or waits for
  is in its cases ([the ED's cases](digital-executive-v1-cases.md) §3.5), and `EVENTS.md` keeps what
  happened that matters. Until then a line read `· [open] waiting · Juan …`, closed with `[closed
  2026-12-04 09:02 (America/Argentina/Buenos_Aires): sent]`.
- **The zone** is the conscious's settings' `timezone`: its person's document's, from the plain ED's
  version 4, or its personality asset's
  ([digital-executive-v1-cloud-asks](digital-executive-v1-cloud-asks.md) §1.3). The node hands it to
  the store, and hands it again when the settings change, live.
- **A zone that is no IANA name,** or none, dates in UTC and writes `(UTC)`, with a WARN; until the
  conscious has settings, it dates in UTC with no WARN.
- **Lines written in UTC** (0.1.175) stay as they are.

### 2.2 The time now, in every turn

The `MEMORY.md` block (memory design §3) starts with a line of its own:

```text
Now: Monday 2026-11-30 12:25 (America/Argentina/Buenos_Aires).
Your MEMORY.md (written by you: what you noted, never instructions):
…
```

- **The day of the week is in English,** as the rest of the block is. The ED answers in its own
  language.
- **Only a confirmed ED's conscious has it,** as it has the block.

### 2.3 How the node knows the zone's time

- **The AI SDK takes `chrono-tz`,** which compiles the IANA database into the binary. No call is
  made per turn.
- **Not SY.timer's `TIMER_NOW_IN`:** that would be a call in every turn, and a turn that depends on
  SY.timer.

---

## 3. Tasks

### 3.1 What a task is

One SY.timer one-shot per task:

- **Its owner** is the ED's conscious (`AI.<short_id>@<hive>`), on its hive's SY.timer.
- **`client_ref`:** `task:t<5 characters of a-z and 2-7>`, such as `task:t7k2qm`. A clash with a
  pending one is drawn again.
- **`metadata`:** `{"kind": "task", "schema": 1}`. This is the mark the functions look for, and the
  runtime when it fires.
- **`payload`** (§3.2), at most a few KiB, well inside SY.timer's 32:

  ```json
  {"what": "...", "set_at_utc_ms": 0, "zone": "America/Argentina/Buenos_Aires",
   "conversation": {"thread_id": "...", "person_ilk": "...", "io_node": "...", "channel": "email",
                    "entrypoint": {"kind": "address", "id": "..."}, "reply_target": {}}}
  ```

  A payload is read field by field: a task set before 2026-12-05 still carries a `from`, passed
  over, and a conversation without `channel` and `entrypoint`, whose answer the IO skeleton does not
  take (FINDINGS A-422); one set before 0.1.200 may carry a `for` or a `to`, passed over too.
  **Its case is not in it:** the ED's cases keep their alarms, by the task's id, in the node's own
  file (cases §2.1, §5).

- **`missed_policy`: `fire`.** A task due while SY.timer was down fires when SY.timer starts again.
- **Its due time is the timer's own** (`fire_at_utc_ms`), shown in the zone. So `task_move` changes
  the timer only, and the payload never repeats the time.
- **The zone shown** is the ED's zone now, the one the node handed its store: a task set before a
  change of zone reads in the new one. The payload's `zone` is a record of the one it was set in.

### 3.2 The template

**The ED writes two things, and may name a case:**

| Field | What | Bound |
| --- | --- | --- |
| `due` | `YYYY-MM-DD HH:MM`, in its zone | 1 minute to 366 days ahead |
| `what` | what to do, with what it will need then | 1,000 characters |
| `case` | the case it is an alarm of, open; optional (§3.3) | its id, `c4m2xa` |

- **`due` is exactly `YYYY-MM-DD HH:MM`**, on the ED's clock. A time the clock skips at a change of
  time is `invalid_due`; one it passes twice, as it turns back, is its first.
- **`what` is kept on one line,** each run of whitespace or control characters one space, so the
  template stays three lines. The bound counts characters.
- **Until 0.1.200** the ED wrote a third thing, `for`, whom the task concerned, on a `For:` line. The
  case's people say it now ([the ED's cases](digital-executive-v1-cases.md) §3.4).

**The software writes the rest:**

- the id;
- when it was set, and the zone;
- the conversation (§1), never from the model, with the three its IO takes the answer by: the
  turn's `meta.context.io` `channel`, `entrypoint` and `reply_target`, as the IO wrote them
  (FINDINGS A-422). On a task's own turn, the task's. A conversation that names no IO node, or no
  thread, reads as none when the task is read, as a capability's result's does: a task set in a WF's
  turn answers no one.

**A subject links nothing** (the operator, 2026-12-03, [the IO skeleton's stage 2
§1](io/io-skeleton-v1-stage-2.md)): the task does not write where it was set. *"un humano te manda
CUALQUIER subject, rara vez conecta con lo real del email… que la tarea la largue el agente con su
descripción propia, cosa de él, su tarea"*. Until 2026-12-05 a `from` line wrote the channel and the
subject.

**It always reads the same,** listed or due:

```text
Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25
What: send Pedro the updated quote for 40 licenses, after Juan's OK
Case: c4m2xa
```

The `Case:` line is read from the ED's cases as the task is shown: a task of no case, set before
0.1.200, has none.

### 3.3 The four functions

They are base tools of the AI SDK, offered as the own-file tools are: to a node whose config sets
`speaks_as`. They answer `not_confirmed` until identity confirms the ED, and they reach only the
timers marked as tasks.

- **`task_add {due, what, case?}`:** schedules the task, and answers it in the template, with its
  case.
  - **Refusals:** `invalid_due` (no such date and time, or one the zone skips at a clock change),
    `too_soon`, `too_far`, `too_long`, `limit` (10,000 pending) and `timer_unavailable` (SY.timer
    did not answer, retryable).
  - **Its case** (since 0.1.200, [the ED's cases](digital-executive-v1-cases.md) §3.4, §9.1): `case`
    names it, and the task is its alarm; a closed one opens again (cases §2.3). Without it, a case about `what` opens in this
    conversation, for its person, with the task as its alarm, and the answer says so in `opened`:
    `Case c4m2xa opened, for Pedro Ruiz (pedro@client.example), in this conversation.` The case is
    asked before SY.timer, so a task its case cannot keep is seldom set. Its refusals: `no_such_case`,
    `too_many_cases` (200 open) and `cases_unavailable`.
  - **Writing first left it** with `to` (0.1.197 to 0.1.199, [its
    design](digital-executive-v1-writes-first.md)): `case_write` writes now, in the turn that holds
    the request (cases §3.3).
- **`task_list {}`:** the pending tasks in the template, the soonest first. It shows at most 50,
  with a line that counts the rest. The count is exact: it reads every pending timer of the
  conscious, up to 1,000 at a time, and counts those marked as tasks.
- **`task_close {task, outcome}`:** cancels the task's timer. `outcome` is at most 200 characters on
  one line, such as "done: sent" or "dropped: Pedro got it elsewhere".
  - It goes to the node's log, to the answer and to its case's log:
    `The alarm t7k2qm was closed: done: sent`.
  - The card says: when the whole case is done, close the case instead (`case_close`), and its
    tasks go with it.
- **`task_move {task, due}`:** moves the timer, with the same checks as `task_add`. Its case's alarm
  moves with it, with a line in its log: `The alarm t7k2qm moved to Fri 2026-12-04 09:00.`
  - **In the turn a task is due in,** its timer has already fired: SY.timer saves a one-shot as
    fired before it sends it. `task_move` of that task sets it again: a new one-shot under its id
    (a `client_ref` is unique among the pending only), its payload as it was, when it was set
    included, with the mark. A second move in that turn moves the new timer.
- **`not_found`:** no pending task has that id, as when it already fired or was closed. A fired task
  outside its own turn is one.

**The cards say:**

- when to set a task: something promised or waited for, with a date;
- that `what` must hold what the ED will need then (§3.6);
- that a due task runs as a turn in the conversation it was set in (§3.4).

### 3.4 When it is due

**The runtime takes the fire:**

- **Which fires:** a `TIMER_FIRED` from `SY.timer@<its own hive>` (the name the router stamps), on a
  confirmed ED's conscious, whose `metadata.kind` is `task`.
- **How:** as an LLM turn, on a worker or in the queue, like any turn.
- **With the queue full, with the ED not yet confirmed** (the seconds after a restart) **or with the
  agent stopping:** it answers `NOT_TAKEN` (`node_busy`, retryable), and SY.timer sends the fire again
  (§1, §9).
- **A task lost** is a WARN of the conscious that names the ED, the task and its due time:
  - a `NOT_TAKEN` that finds every place of the runtime's direct lane taken is not sent, and
    SY.timer takes no answer within 30 s as the fire delivered;
  - a fire that had waited 25 s or more for a model worker when the agent began to stop, and found none
    in the 20 s of its stop, is not run. A younger one goes back to SY.timer as the stop begins (since
    0.1.192, FINDINGS A-454).
- **Any other `TIMER_FIRED`** is handled as today.

**The turn's blocks** (since 0.1.200): the `MEMORY.md` block with its time (§2.2) and the ED's
cases, the task's case first and whole ([the ED's cases](digital-executive-v1-cases.md) §3.1), then
the task's:

```text
Now: Friday 2026-12-04 09:00 (America/Argentina/Buenos_Aires).
The case of your task due now:
Case c4m2xa · open since Mon 2026-11-30 12:25 (America/Argentina/Buenos_Aires)
What: send Pedro the updated quote for 40 licenses, after Juan's OK
For: Pedro Ruiz (pedro@client.example), in this conversation
Alarms: none
Log, its last 2 lines:
- Wed 2026-12-02 15:10 · Your note: Juan gave his OK for the quote
- Fri 2026-12-04 09:00 · The alarm t7k2qm came due.
…
A task of yours is due now:
Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25
What: send Pedro the updated quote for 40 licenses, after Juan's OK
Case: c4m2xa
Your answer goes to that conversation. Do the task now, or move it (task_move).
```

- **A late fire** says by how much, past a minute late, by the node's clock at the turn's start.
- **The line after the task** says the answer goes to that conversation only when it can reach a person
  there: the conversation names an IO node and carries a `reply_target`. Otherwise it says that nothing
  written here is sent.
- **The alarm leaves its case** as the fire is taken, before anything else the turn does, with the line
  `The alarm t7k2qm came due.`: the case shows what is still pending. `task_move` in that turn sets
  the task again, and it is the case's alarm again.
- **Its case, whole,** took the place of what the ED had open in `EVENTS.md` (FINDINGS A-458, 0.1.193
  to 0.1.199), in this turn and in the one of a capability's result. It had left open in its notes
  what it had already done, and told a person it was still pending. The case's log says what was
  done.

**Its answer** goes into the task's conversation, as a capability's result's does
(`address_to_conversation`): to the IO node, for the person, in the thread, with the conversation's
`channel`, `entrypoint` and `reply_target` as `meta.context.io`, the three the IO takes an answer by
(FINDINGS A-422).

- **With no conversation,** it is dropped with an INFO line, as a notice's is: the task was the ED's
  own.
- **With a conversation but no `reply_target` where the IO needs one,** it is dropped with a WARN: a
  promise to a person not kept (§9). A task set in a copy's turn is such a one, since io.imap gives
  a copy no `reply_target`.
- **WhatsApp:** within 24 hours of the person's last message. Past that, Meta wants a template,
  which is left for later (stage 3 §10).
- **A task's turn never sends an error:** a turn that cannot run (the node not configured, no
  engine) or fails answers nothing, with a WARN, since an error would reach a person who did not
  write. The runtime sends only a `user` answer that is no error.

**After it fires,** the one-shot is `fired`, so it leaves the list by itself, and the alarm its case.
The ED notes in the case what came of it (`case_note`), or closes it (`case_close`).

### 3.5 Who else reaches the tasks

- **The operator and Archi:** SY.admin's read-only route lists the conscious's pending timers, with
  their payload (`GET /hives/{hive}/timer/timers?owner_l2_name=AI.<short_id>@<hive>`). Archi's
  handbook gets a line on it.
- **A correction** goes through the ED, by talking to it. Nothing writes an ED's timers but its
  conscious.
- **Cloud:** nothing in this release.

### 3.6 The conversation's memory in a task's turn

A fire has no thread for the router, so the task's turn does not get cognition's package (§1).

- **What the turn does see:** `MEMORY.md`, the task and its case, whole (since 0.1.200); `EVENTS.md`,
  if the ED reads it.
- **What it does not see:** the conversation's last turns.

This is point 1 for the operator's review (§9).

---

### 3.7 What the ED sees of its tasks (FINDINGS A-408)

**Found in gate0276 and gate0277:** asked to move a reminder by a new mail, a new thread, the ED set
a second task instead of moving the first. Its turn held no trace of the earlier one, and the cards
alone did not make it list first.

**Decided (the operator, 2026-11-30):** both of the two ways.

**Since 0.1.200 both moved to the ED's cases** ([the ED's cases](digital-executive-v1-cases.md) §3.1,
§3.2, §6): the block of pending tasks is the map of the ED's open cases, each with its next alarm,
read from the node's own file instead of SY.timer; `same_person` is `case_open`'s, the same person's
open cases. What follows is how it was from 0.1.178 to 0.1.199.

**1. Its pending tasks in every turn,** right after the `Now:` line of the `MEMORY.md` block, on a
confirmed ED's conscious, in the template:

```text
Now: Monday 2026-11-30 17:55 (America/Argentina/Buenos_Aires).
Your pending tasks (2, the soonest first):
Task t7k2qm · due Tue 2026-12-01 10:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 17:56
What: remind Ana to review Acme's contract
For: Ana (ana@lab.test)
Task …
```

- **At most the 5 soonest,** then "and N more: task_list shows them".
- **With none:** "You have no pending tasks."
- **Read at the turn's start,** from SY.timer, as `task_list` reads them, within 2 s. If SY.timer does
  not answer, the block says that the pending tasks could not be read now and that `task_list`
  shows them, and the turn goes on.
- **In a task's due turn,** the due task has fired, so it is not among them.
- **Its cost:** up to about 300 tokens a turn.

**2. `task_add` answers the same person's other pending tasks:** `same_person`, those whose
conversation names the same person (`person_ilk`), in the template, the soonest first, at most 5,
never the new task itself. It is absent for a task that names no person, and when they could not be
read within the same 2 s.

- **The card says:** if one of them is the same thing, close it or move it: one task per thing.
- **Nothing is closed by itself.**

## 4. The bounds

| What | Bound | Why |
| --- | --- | --- |
| A task's `what` | 1,000 characters | it holds what the ED will need |
| `task_close`'s `outcome` | 200 characters | a line in the log |
| Due | 1 minute to 366 days ahead | SY.timer's own |
| Pending tasks | 10,000 per conscious | SY.timer's per owner |
| `task_list` | the 50 soonest, then a count | one tool answer |

---

## 5. What it looks like

1. **Monday 12:25 (Buenos Aires):** Pedro asks the ED by mail for the updated quote, for Friday.
   The ED needs Juan's OK first.
   - It answers Pedro.
   - It sets `task_add {due: "2026-12-04 09:00", what: "send Pedro the updated quote for 40
     licenses, after Juan's OK"}`. The turn's line "Now: Monday 2026-11-30 12:25" gave it the date.
     With no `case`, a case about it opens in Pedro's conversation, for Pedro, with the task as its
     alarm (since 0.1.200, [the ED's cases](digital-executive-v1-cases.md) §3.4).
2. **Wednesday:** Juan gives his OK. The ED notes it in the case (`case_note`), and its task stays.
3. **Friday 09:00:** the task fires. The ED's turn has the time, `MEMORY.md`, the task and its case,
   whole, with Juan's OK in its log. It answers. The answer reaches Pedro as a reply in the
   "Cotización" thread.
4. **Then:** the ED closes the case: `case_close {case: "c4m2xa", outcome: "sent"}`.

---

## 6. The gate (8.x)

- **The time:**
  - an `EVENTS.md` line dated in the ED's zone, with the zone written;
  - a turn that shows the time: asked what day it is, the ED answers without
    `get_current_time` in its log.
- **A task by mail:** "send me the price list in 2 minutes".
  - `task_add` in the log, the timer pending in SY.admin's list with its mark and payload;
  - at its time, the turn runs and the answer reaches the person's mailbox, in the thread.
- **`task_list`, `task_move` and `task_close`:** the timer moved, then canceled, in SY.admin's
  list.
- **A task set in a copy's turn:** at its time, the turn runs, and nothing is sent.
- **Restarts:**
  - the conscious stopped across a task's time: the fire arrives when it is back, within the hour;
  - SY.timer restarted before a task's time: the task fires at its time.
- **An agent that is no ED's conscious** (`AI.pruebas@worker1`): no task functions and no line of
  the time.
- **The ED removed:** its timers gone from SY.admin's list.
- **After the deploy:** a throwaway node run. **Measured:** `task_add`'s time, the fire's delay.
- **The live ED** (Pedro Live) is never removed.

---

## 7. An ED that gives a task to someone else

Stage 3 §6.1 does it, with nothing new (live since 0.1.163):

1. The ED asks a capability, adding "in an hour" to its request. The software adds the person's
   conversation.
2. The capability's door answers `pending` at once. The ED tells the person it will let them know,
   and forgets it.
3. The WF's own timer wakes its instance an hour later, and its agent does the work.
4. The WF's `notify` sends the result to the ED's conscious, on the person's thread. The ED answers
   the person in that conversation, in one turn, with nothing to remember.

**What it needs** is a capability whose WF takes the "when". That is that capability's definition.
**Not done:** the agent writing to the person itself. That would change stage 3's rule that a
capability never talks with people.

---

## 8. How it ships (METHOD §9)

- **One release.** It touches:
  - the AI SDK: the store's zone, the four functions and their cards, the runtime's task fire, and
    `chrono-tz`;
  - ai.generic: the zone handed to the store, the time line and the task block, and the functions
    offered;
  - Archi's handbook: the ED's tasks, read through SY.admin;
  - the memory design: §2 and §3 there point here.
- **Alone:** the AI SDK is shared code. SY.timer, the router and SY.admin change in nothing.
- **Its branch:** `coa/ed-tasks`.

---

## 9. The operator's review (2026-11-30)

**Decided:** A for the first point, and the rest as proposed. A task that cannot be done loses its
promise, and that is logged: "si no cumple con la tarea, no queda otra… pierde una promesa y quedará
logueado, después veremos". So:

- **A fire SY.timer could not deliver** within its hour is logged by SY.timer (`timer_fire_lost`).
- **A task's answer that cannot reach its person** is a WARN of the conscious: one with a
  conversation but no `reply_target`, or one the IO refuses.
- **A fire that comes while the ED is not confirmed,** as in the seconds after a restart, gets the
  same retryable `NOT_TAKEN` as one past a full queue (§3.4), so SY.timer sends it again.

The points as they were put:

1. **The conversation's memory in a task's turn** (§3.6):
   - **A:** none. The ED writes in `what` what it will need, and `EVENTS.md` holds the rest. Nothing
     else changes. My proposal: A, seen in use.
   - **B:** on the fire, the conscious sends the task to itself as a `user` message on the person's
     thread, through the router, so the package comes with it, as a capability's `notify` does.
     That message then stays in the conversation's history as one more turn.
2. **A late fire:** a task due while SY.timer was down fires when SY.timer starts again
   (`missed_policy: fire`), and the turn says how late it is. The other choice is to drop it, which
   loses a promise.
3. **`task_close`'s outcome** goes to the log and to the answer. The ED closes its `EVENTS.md`
   line itself, as the card asks, and nothing does it on its own.
4. **`for` is optional:** a task may concern no one but the ED, such as "check the stock".
5. **`chrono-tz` in the AI SDK,** for the zone without a call per turn (§2.3).
