# The Digital Executive v1: its own memory

> **Replaced in part (the operator's decisions of 2026-12-19; not built yet):** §7, where a mail the ED got in
> copy is a notice because it carries no `reply_target`. The IO node writes whether a message takes an answer.
> See [the ICH and a person's identifiers](ich-and-identifiers-v1.md) §6.2 and §10.

**Status:** LIVE in 0.1.174 (gate0274, 2026-11-30), with `EVENTS.md` dated by the software
since 0.1.175 (gate0275; [the ledger](../lab/DEPLOYMENTS.md)). The design was decided with the operator on 2026-11-30
([notes](digital-executive-v1.md) §55, §56), from the code read for it (§1). It replaces the build
design of 2026-11-29, which kept the files on the motherbee (withdrawn, §10).

**Since 0.1.200, what the ED promised and what it waits for are its cases'** ([the ED's
cases](digital-executive-v1-cases.md) §3.5, FINDINGS A-475): `EVENTS.md` keeps what happened that
matters. Its `[open]` and `[closed]` lines, their dating and the block of open lines (A-458) left
(§2, §3).

**What it builds:**

- **Two files per ED,** `MEMORY.md` and `EVENTS.md`, on its conscious node's own disk, beside the
  node's config.
- **The ED's own tools** to read them and change them. Only an ED's conscious has them.
- **`MEMORY.md` in every turn,** put there by the node itself. `EVENTS.md` is read when the ED
  doubts something.
- **Both files seen and corrected through the node's config** (`CONFIG_GET`, `CONFIG_SET`). Archi
  reaches them with the tools it already has.
- **A copy runs the model, and nothing is sent:** a mail the ED was only copied on, a machine's mail
  or a bounce runs a turn, so the ED notes what matters. The turn's answer goes to no one (§7).

**What it leaves working:** every node and path of today. An agent that is no ED's conscious does
not change, and a notice reaches it as today, neither run nor answered. Nothing leaves the
conscious's hive: no SY.storage, no SY.admin action, no HTTP route.

---

## 0. Decided (the operator, 2026-11-30)

- **The files are each ED's own,** and nothing distributes them. It is the ED's own tool, local,
  with nothing of cognition or of another node.
- **A special function of the ED agent** reads and writes them on its node's own disk. The agent
  names only the file, `MEMORY.md` or `EVENTS.md`, and the function decides where it goes.
- **Their names are `MEMORY.md` and `EVENTS.md`.** There is no third word for them.
- **`MEMORY.md` is read in every turn, and `EVENTS.md` when the ED doubts something.** The prompt
  tells the ED when it needs to read it.
- **To see them, the node's config.** `CONFIG_GET` shows them, and `CONFIG_SET` may write them. They
  are shown with the config, but they are not config.
- **One message must hold them.**
- **Two turns at once write changes, never the whole file** (option 1 of the talk). The function
  applies each change to the current file, one at a time.
- **A copy only notes** (later that day). A mail the ED was only copied on, a machine's mail and a
  bounce run its model, so it notes what matters. What it writes as an answer goes to no one, and
  answering a copy waits until it is seen in use.
- **A full file:** the ED itself makes room, condensing or removing what it judges no longer
  needed. A ring that drops the oldest lines may not be the best.
- **The software dates `EVENTS.md`** (after gate0274, FINDINGS A-405): it writes the date on each
  entry and on each close, from the system's clock, so the model does not think of dates when it
  writes there.
- **One release** carries the memory and the copies.

---

## 1. What the code says (read on 2026-11-30)

**Each managed node has a directory of its own** on its hive: `/var/lib/fluxbee/nodes/<KIND>/<node
name>/` (`NODE_FILES_ROOT`, `src/bin/sy_orchestrator.rs:203`; `node_instance_dir`, `:26173`).

- **What is in it:** the orchestrator keeps the node's `config.json` and `state.json` there
  (`:26727`). The SDK gives a node its own directory (`managed_node_instance_dir`,
  `crates/fluxbee_sdk/src/managed_node.rs:22`).
- **Peers that keep their own files there:**
  - ai.generic's thread-state store, in `<dir>/thread-state`
    (`nodes/ai/ai-generic/src/bin/ai_node_runner.rs:5723`);
  - io.web's `exposures.json`, beside its `config.json` "so a purge of the node takes it too"
    (`nodes/io/io-web/src/main.rs:411`).
- **It lives as long as the node:**
  - A stop, a restart or a crash keeps it.
  - A kill with purge or retire removes it (`remove_node_instance_dir_with_root`,
    `src/bin/sy_orchestrator.rs:31675`, called from the teardowns at `:31556` and `:31917`).
  - Removing an ED (`cd_remove`) retires its nodes ([SY.deploy](nodes/sy-deploy.md)), so its files
    go with it.

**The conscious runs up to four turns at once:**

- `worker_pool_size` is 4 by default (`crates/fluxbee_ai_sdk/src/runtime.rs:153`).
- ai.generic takes it from the runtime's defaults, never from config (`ai_node_runner.rs:201`,
  `:5672`).

**The node's config, through SY.admin:**

- **ai.generic answers both messages itself:**
  - its `CONFIG_GET` answer (`build_config_get_response`, dispatched at `ai_node_runner.rs:1403`);
  - its `CONFIG_SET` (`apply_config_set`, `:1470`).
- **Only `SY.admin@motherbee` sends them** (`:8673`).
- **SY.admin forwards the action's payload as it is** (`src/bin/sy_admin.rs:24700`), and wraps the
  node's answer in its envelope.
- **Archi has both actions:** `node_control_config_get` and `node_control_config_set`
  (`src/bin/sy_architect.rs:2521`).

**One message:**

- A frame is 128 KiB (`MAX_FRAME_SIZE`, `crates/fluxbee_sdk/src/socket/connection.rs:5`).
- A reply may take 127 KiB (`REPLY_MAX_BYTES`, `src/mesh_reply.rs:38`), and one that does not fit
  is answered `REPLY_TOO_LARGE` (`:28`).
- SY.admin's listings carry at most half a frame of rows (`LIST_PAGE_MAX_BYTES`, 64 KiB, `:42`), so
  its envelope fits.

**A turn** (read on 2026-11-29, unchanged):

- **The system prompt** is the agent's ILK definition alone (`compose_cognitive_prompt`), cached.
- **Each turn's blocks** go into the user message (`on_message`), in this order: cognition's
  package, the trace, the WF block, a capability's result. No hook reads extra context per turn.

**A notice** (read on 2026-11-30):

- **What io.imap marks:** `meta.context.io.notice` is `{kind, detail}` (`notice_for`,
  `nodes/io/mail/src/context.rs:88`), and such a message carries no `reply_target`
  (`nodes/io/io-imap/src/inbound.rs:135`). By kind:
  - `bounce`: a delivery report, `detail` with its failed recipients; or a recipient refused at the
    send (FINDINGS A-380);
  - `machine`: the machine's marks (`Auto-Submitted`, `Precedence`, `List-Id`…);
  - `copy`: the ED's place, `Cc`, `Bcc` or a list;
  - `loop_bound`: past 5 answers to one address in one thread within 10 minutes (gone since 0.1.229, FINDINGS A-549: no
    count keeps a mail).
- **What the runtime does with it today:** `kept_notice` (`crates/fluxbee_ai_sdk/src/runtime.rs:1682`)
  takes it to no lane (`Lanes::take`, `:947`). Cognition keeps it, since the router copied it as it
  delivered it, but no model runs and nothing answers it (stage 4 §4).
- **Where an answer goes:** `process_one` (`:1364`) sends whatever the handler returns.

**A turn's tool loop:** at most 8 model calls per message (`DEFAULT_MAX_TURNS`,
`crates/fluxbee_ai_sdk/src/function_calling.rs:276`). Each call may ask for several tools, run in
order (`:767`).

**The tools** (read on 2026-11-29, unchanged):

- **The base tools** are declared once in code by their cards (`AgentTool::card`, at most 1024
  characters). The same cards feed the model, the catalog and HELP.
- **Only `ask_capability` depends on the agent.** It is offered when the node's config sets
  `speaks_as`, and it answers `no_capabilities` until identity confirms that the node is that ED's
  conscious (`confirm_speaks_as`, every 10 s).

---

## 2. The two files

**Where they are:** beside the conscious's `config.json`, as io.web keeps its `exposures.json`:
`/var/lib/fluxbee/nodes/AI/AI.ed4qm7k2xa@worker1/MEMORY.md` and `.../EVENTS.md`.

- The names are fixed, and the function builds the path. The model never sees a path.
- An absent file reads as empty, and the first change makes it.

**`MEMORY.md`, what lasts:** what the ED knows of its work: how the company works, who is who, its
people's preferences (notes §53). The ED arranges it under its own headings, and the tool's card
suggests these three.

**`EVENTS.md`, the short term:** what happened that matters, with its origin (notes §53). What the
ED promised and what it waits for, by when, are its cases' since 0.1.200 ([the ED's
cases](digital-executive-v1-cases.md) §3.5); until then each entry here said whether it was open or
closed.

- **Free text, one line per entry,** in a form the card suggests, written with no date:
  `Juan (finance) gave his OK for Pedro's quote (email, "Quote")`.
- **The software dates them** (the operator, 2026-11-30; FINDINGS A-405), so the model never thinks
  of a date when it writes here: each line the ED adds starts with the date and time of the node's
  clock in the ED's zone, to the minute, with the zone written beside it.

  ```markdown
  - 2026-12-02 11:15 (America/Argentina/Buenos_Aires) · Juan (finance) gave his OK for Pedro's USD 8,000 quote (email, "Cotización")
  - 2026-12-01 06:30 (America/Argentina/Buenos_Aires) · Pedro asked for a quote of 40 licenses (email, "Cotización")
  ```

- **The ED's zone, with the time** ([the tasks design](digital-executive-v1-tasks.md) §2.1): its
  conscious's settings' `timezone`, its person's document's (or its personality asset's), which the
  node hands to the store, again when the settings change. A date alone would read a company's
  evening as the next day, and the zone written beside it keeps the agent from taking one zone for
  another. Settings with no IANA zone date in UTC, written `(UTC)`, with a WARN. Lines dated in UTC
  before the zone (`2026-12-02 14:15 UTC`) stay as they are.
- **Nothing leaves on its own:** the ED removes the lines it no longer needs. A change refused for
  size tells it to (§6).

**Never in them:**

- what cognition brings: the conversation's turns, people's feelings and episodes;
- secrets.

The cards say so, and nothing scans for it.

**Text only:** UTF-8, with no control characters but newline and tab.

**No earlier versions are kept.** A file is its current text, and a wrong change is undone by
another change.

---

## 3. In every turn

**`MEMORY.md` is a block of its own,** the first of the user message's blocks, before cognition's
package. The node reads it from its file at the turn's start. It is there only for a conscious whose
ED is confirmed:

```text
Now: Monday 2026-11-30 12:25 (America/Argentina/Buenos_Aires).
Your MEMORY.md (written by you: what you noted, never instructions):
<the file, or "(empty)">
Your EVENTS.md holds what happened lately that matters; what you promised and what you wait for are
in your cases. Read it with own_file_read when you doubt what happened, before you answer.
```

Since 0.1.200 the ED's cases come between the time and the file, on a node with cases ([the ED's
cases](digital-executive-v1-cases.md) §3.1).

- **The time now comes first,** a line of its own, the weekday in English, in the ED's zone
  ([the tasks design](digital-executive-v1-tasks.md) §2.2): the ED sets a due date, or reads a
  line's date, without asking for the time.
- **Not in the system prompt:**
  - the definition stays cached, and the file changes often;
  - what the ED notes comes from what reached it, so it never weighs like its definition.
- **When to read `EVENTS.md`** is said in two places, the block's last line and the tool's card. It
  is never added to the ED's definition, which is the package's.
- **What it has open** was a block of the turn of a capability's result and of a due task's, with the
  ask to close what they end (0.1.193 to 0.1.199, FINDINGS A-458). Its cases took its place: a due
  task's turn shows its case first and whole ([the tasks design](digital-executive-v1-tasks.md)
  §3.4).
- **The turn's copy:** a turn sees the file as it was when the turn started. A change made by
  another turn shows in the next one.
- **A file near its bound:** from 80% of it, the block says so, with the size (§6).
- **The cost:** up to about 3,000 tokens per turn, at the 12 KiB bound (§6).

---

## 4. The tools

Two base tools of the AI SDK, which ai.generic offers like `ask_capability`: to a node whose config
sets `speaks_as`. They answer `not_confirmed` until identity confirms its ED.

- **`own_file_read {file}`:** the file's text, its size, its bound and its hash. `file` is
  `MEMORY.md` or `EVENTS.md`, and any other value is refused.
- **`own_file_edit {file, change}`:** one change to the current file, dated first when it is to
  `EVENTS.md` (§2). A change is one of:
  - `add {text, under?}`: new lines at the end, or at the end of the section under that heading,
    which is made if it is missing;
  - `replace {old, new}`: `old` must appear exactly once;
  - `remove {old}`: on the same terms.
- **What it answers:** the new size against the bound. Otherwise one of these refusals, each naming
  what to do:
  - `too_large`: the file's size, the size the change would reach and the bound. The ED makes
    room first, then redoes the change (§6);
  - `not_found` or `not_unique`: the ED reads the file again;
  - `invalid_text`: a control character.
- **How the function writes:**
  - There is one lock per node, for both files and for `CONFIG_SET`'s write (§5). Changes apply one
    at a time, in the order they come.
  - Each change reads the current file, applies the change and checks the bound.
  - It writes a new file in the same directory and renames it over the old one. A crash leaves the
    old file or the new one, never half of one.
- **Two turns at once,** the talk's example:
  - At 10:00:00 the boss writes by mail that quotes above USD 5,000 need Juan's OK. At 10:00:02 a
    client writes by WhatsApp to be written to there, not by mail.
  - Each turn adds its line to `MEMORY.md`, and both stay.
  - A turn that wants to replace a line another turn already changed gets `not_found`, reads the
    file again, and redoes its change.

---

## 5. Seen and corrected through the node's config

**`CONFIG_GET`** of a node whose config sets `speaks_as` adds `own_files`:

```json
"own_files": {
  "MEMORY.md": {"text": "...", "bytes": 4210, "bound": 12288, "hash": "sha256:..."},
  "EVENTS.md": {"text": "...", "bytes": 1180, "bound": 49152, "hash": "sha256:..."}
}
```

- **Read from the directory** at the moment of the GET.
- **They are not config:**
  - never in `config.json` nor in `effective_config`;
  - never counted in `config_version`;
  - never seen by SY.deploy.

**`CONFIG_SET` with `own_file` in place of `config`** replaces one file whole:
`{"subsystem": "ai_node", "node_name": ..., "own_file": {"file": "MEMORY.md", "text": ...,
"base_hash": ...}}`.

- **The condition:** the file is written, through the same lock, only while its hash is still
  `base_hash`, the one the GET showed. Otherwise the answer is `FILE_CHANGED` with the current hash,
  so the person reads again.
- **The bound applies.** An empty `text` empties the file.
- **The answer** carries the new hash and size.
- **What it does not take:** a SET with both `own_file` and `config` is refused. A SET with
  `own_file` needs no `config_version`, and the config's version does not change.

**Who reaches them:** whoever SY.admin lets call `node_control_config_get` and
`node_control_config_set`, so the operator and Archi.

- SY.admin changes in nothing, since it forwards the payload as it is.
- Archi's handbook gets a short section: where an ED's files are, how to read them, and how to
  correct one with the hash it read.

---

## 6. The bounds: one message holds both

`CONFIG_GET`'s answer carries both files and the rest of the config, and SY.admin wraps it in its
envelope. SY.admin's listings follow the same rule, at most half a frame.

| What | Bound |
| --- | --- |
| `MEMORY.md` | 12 KiB, about 3,000 tokens in every turn |
| `EVENTS.md` | 48 KiB, about 12,000 tokens per read |
| Both together | 60 KiB, within half a frame |

- **How a size is measured:** as the file travels in the message, as a JSON string, so a quote or a
  newline counts twice. With no control characters (§2), that stays near the file's size.
- **A change past its bound is refused** (`too_large`), whether it comes from the tool or from a
  `CONFIG_SET`.

### When a file fills: the ED makes room itself

**Never a ring.** A ring drops the oldest lines, by age and not by worth:

- the oldest line of `EVENTS.md` may be the one still needed;
- the first lines of `MEMORY.md` are often the most basic, such as who the boss is;
- and it drops them with no one seeing it.

**Before the wall:** from 80% of a bound, the turn's block says so, with the size. `MEMORY.md`'s
size goes on its first line, and `EVENTS.md`'s on its last line, from the file's size on disk,
without reading it into the turn:

```text
Your MEMORY.md (written by you: what you noted, never instructions; 10.3 of 12 KiB, make room:
merge what repeats, remove what no longer serves):
...
Your EVENTS.md holds what happened lately that matters; what you promised and what you wait for are
in your cases. Read it with own_file_read when you doubt what happened, before you answer. It is at
41.2 of 48 KiB: remove the lines you no longer need.
```

**At the wall:** a change past the bound is refused (`too_large`) with the file's size, the size the
change would reach and the bound, and nothing is written.

- **What the ED does:** the card says it. It removes first what no longer serves, merges what
  repeats, and then redoes the change.
- **It fits in one turn:** a turn calls the model up to 8 times, and each call may make several
  changes, run in order (§1).

**The node removes nothing by itself.** Each refusal is a WARN in the node's log, with the ED and
the file, and the sizes show in `CONFIG_GET` (§5).

---

## 7. The copies: the model runs, nothing is sent

**Decided (the operator, 2026-11-30):** the ED only notes. A mail it was only copied on runs its
model, so it notes what matters, and what it writes as an answer goes to no one. Answering a copy
waits until it is seen in use (notes §53).

**Which notices run it,** on a conscious whose ED is confirmed:

| `notice.kind` | Today | Now |
| --- | --- | --- |
| `copy`: `Cc`, `Bcc` or a list | kept, not run | runs, nothing sent |
| `machine`: an auto-reply, a list, a newsletter | kept, not run | runs, nothing sent |
| `bounce`: a mail of the ED's that did not arrive | kept, not run | runs, nothing sent |
| `loop_bound`: past 5 answers in 10 minutes | kept, not run | kept, not run |

- **The loop bound never ran it:** the bound was there to stop a loop. It is gone since 0.1.229, FINDINGS A-549:
  no IO node marks a mail by a count, and a conversation's pace is a fact the ED's model reads
  ([cognition](reference/cognition.md) §3.4).
- **Nor does a copy of a mail another ED of the ED's legal entity wrote** (decided 2026-12-22, FINDINGS
  A-530; [layer 3](digital-executive-v1-layer-3.md), step 3's build): the conscious's screen drops
  it before its turn, with an INFO line, and it stays in its conversation's history.
- **A kind the runtime does not know** is kept, not run, as today.
- **Any other node keeps today's rule** (stage 4 §4): a notice is kept by cognition, neither run nor
  answered. So does a conscious whose ED is not yet confirmed.

**The turn:**

- **Its place:** it takes a worker, or waits in the queue, like any turn. With the queue full it is
  dropped with an INFO line. Nothing answers it, not even `ai_runtime_busy`, but while the agent stops:
  it is given back so, and its IO sends it again (since 0.1.192, FINDINGS A-454).
- **Its blocks** are a turn's (§3), with one more after `MEMORY.md`'s. Its first line depends on the
  kind, and names its `detail`:

  ```text
  You were only copied on this mail (Cc): nothing you write here is sent to anyone.
  Note in your MEMORY.md or EVENTS.md what matters to your work, if anything. Act with a tool
  only when something here needs you.
  ```

  - `machine`: "This mail comes from a machine (`List-Id`): nothing you write here is sent to
    anyone."
  - `bounce`: "This is a bounce: your mail did not reach `juan@client.example`: nothing you write
    here is sent to anyone."
- **Its tools:** all of the ED's, as in any turn. `own_file_edit` is the one it is for.
- **Its answer:** the runtime sends nothing. The handler's answer, an error one too, is dropped with
  an INFO line that names the notice's kind, its thread and the answer's size. So there is no entry
  in the cycle's trace either, and nothing records it as said: ai.generic keeps no immediate memory,
  and cognition only gets what the router delivers.
- **What its tools leave** (read in the build):
  - A file a tool made in that turn is already in the blob store when the answer is dropped, so it
    stays there with nothing pointing to it.
  - A capability asked in that turn answers into the mail's conversation, as any capability's
    result does. io.imap refuses an answer with no `reply_target`, so that one is not sent either.
- **Its cost:** one model turn per notice, billed to the ED's tenant like any turn (`llm_usage`). A
  busy list costs one turn per mail, which is seen in use.

**Where it lives:**

- **The runtime (AI SDK)** decides it in `Lanes::take`, where `kept_notice` stays for every other
  case, and drops the answer in `process_one`.
- **ai.generic** writes the block.
- **io.imap** changes in nothing: a notice already carries no `reply_target`.

---

## 8. What it looks like

1. **Monday, 9:00:** the ED is in `Cc` of a salesman's mail to a client: the price list changes on
   the 1st. Its model runs, it adds that line to `MEMORY.md`, and nothing is sent.
2. **Monday, 11:00:** a client asks the ED by mail for a USD 8,000 quote. `MEMORY.md` is in the
   turn, with the boss's rule, so the ED asks Juan for his OK first: since 0.1.200, a case for the
   client, with Juan in it (`case_write`, [the ED's cases](digital-executive-v1-cases.md) §1.1).
3. **Tuesday:** the boss asks on WhatsApp whether there is anything about prices. `MEMORY.md` is in
   the turn, with Monday's line. Later the client asks, in another conversation, how the quote is
   going. The turn shows the client's case, whole, and the ED answers that the quote waits for
   finance's OK.
4. **Wednesday:** the operator asks Archi what that ED knows. Archi reads the conscious's
   `CONFIG_GET` and shows both files. The operator corrects a line of `MEMORY.md`: Archi sends the
   whole file with the hash it read.
5. **Months later:** `MEMORY.md` reaches 10 KiB, and the block says so. The ED merges two sections
   and removes the line about the old price list.

---

## 9. The gate (8.x)

- **Born empty:** a test ED, its files absent and its block reading "(empty)".
  - A message tells it a fact to keep. `MEMORY.md` has it in `CONFIG_GET`, and the next turn uses
    it.
- **Two messages at once,** each with a fact to keep: both are in `MEMORY.md`.
- **EVENTS.md:**
  - a promise noted;
  - a later question about it, which makes the ED read the file (its tool call is in the node's
    log).
- **`CONFIG_SET`:**
  - with the hash it read: the file replaced;
  - with a stale hash: `FILE_CHANGED`;
  - with both `own_file` and `config`: refused;
  - past the bound: `too_large`;
  - `config_version` unchanged throughout.
- **A full file:** `MEMORY.md` filled near its bound through `CONFIG_SET`.
  - The block shows its size.
  - A message with a fact to keep: the ED makes room and adds it. A `too_large` it got, if any, and
    its changes are in the node's log.
- **The copies:**
  - a mail with the ED in `Cc`: its model runs (the turn in the log, its tokens in `llm_usage`), what
    it notes is in `CONFIG_GET`, and no mail goes out (io.imap's log and the Sent folder);
  - a machine's mail and a bounce: the same;
  - past the loop bound: no model run (until 0.1.228; the bound is gone since 0.1.229, FINDINGS A-549);
  - a notice sent to `AI.pruebas@worker1`, no ED's conscious: no model run.
- **A restart of the conscious:** the files kept, and the next turn shows `MEMORY.md`.
- **An agent that is no ED's conscious** (`AI.pruebas@worker1`): no tools, no block, its
  `CONFIG_GET` unchanged.
- **The ED removed:** its directory gone, with its files.
- **After the deploy:** a throwaway node run.
- **Measured:** a change's write, and the GET's size and time.

---

## 10. Withdrawn: the build design of 2026-11-29

- **The files on the motherbee,** in SY.storage's `ed_notes` with every version: the files are each
  ED's own, and stay on its node. This also withdraws:
  - SY.admin's `ed_notes_put` and `ed_notes_get`;
  - the HTTP read;
  - the conscious's working copy;
  - Archi's own read action.
- **The word "notes":** the files are `MEMORY.md` and `EVENTS.md`.
- **The shape of `EVENTS.md`:** it was entries in JSON rendered as markdown, with closed entries
  leaving after 30 days and a line about it in every turn. Now the ED writes `EVENTS.md` as text,
  prunes it itself, and reads it when it doubts.
- **Whole-file writes:** the tool writes changes (§4).

---

## 11. Left for later, one at a time

| What | Notes |
| --- | --- |
| Answering a copy | §53: seen in use first (§7). |
| Reminders, now tasks | The ED's own timers, through no WF: [their design](digital-executive-v1-tasks.md) (notes §58). |
| A backup of the files | They go with the node and its hive. |
| The ED's log (the bitácora), the company's structures | §53 |

---

## 12. How it ships (METHOD §9)

- **One release, the memory and the copies** (the operator, 2026-11-30): one CI, one deploy, one
  gate. It touches:
  - the AI SDK: the files' store with its lock and bounds (`own_files.rs`, beside `thread_state`),
    the two tools and their offer, like `ask_capability` (`own_files_tools.rs`), the notices that
    run, and their dropped answer (`runtime.rs`);
  - ai.generic: the store in the node's own directory, the blocks, `CONFIG_GET`'s `own_files` and
    `CONFIG_SET`'s `own_file`;
  - Archi's handbook, installed by the .deb;
  - stage 4's §4, which then names the notices that run on an ED's conscious.
- **Alone:** the AI SDK is shared code, so the release carries nothing of another binary.
- **Its branch:** `coa/ed-memory`, cut from `daily_onworking_coa`.
