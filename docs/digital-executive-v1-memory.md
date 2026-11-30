# The Digital Executive v1: its own memory

**Status:** the build design, 2026-11-29, from the talk of the same day ([notes](digital-executive-v1.md)
§53) and the code read for it (§0). Waiting for the operator's review (§13). Nothing is built.

**What it builds:**

- **The ED's notes:** two files per ED, written by the ED itself. `MEMORY.md` holds what lasts,
  and `EVENTS.md` the short term. They are kept on the motherbee, with every version.
- **The tools** its conscious writes them with, and `MEMORY.md` in every turn.
- **A copy that runs the model:** what reaches the ED only in `Cc` or `Bcc`, a machine's mail and a
  bounce. Nothing it writes on them is sent.
- **Reminders:** a capability whose WF wakes the ED on a date.
- **Archi's view** of an ED's notes, read-only.

**What it leaves out** (§12):
- the ED's log (the bitácora);
- the company's structures;
- editing or restoring the notes from Archi;
- Cloud's view;
- answering a mail the ED is only copied on.

**What it leaves working:** every node and path of today. An agent that is no ED's conscious does
not change.

---

## 0. What the code says (read on 2026-11-29)

**A turn (ai.generic, `nodes/ai/ai-generic/src/bin/ai_node_runner.rs`; the AI SDK,
`crates/fluxbee_ai_sdk`):**

- **The system prompt** is the agent's ILK definition alone: personality, role, skills and
  handbooks (`compose_cognitive_prompt`). It is cached, and recomposed only when the definition
  changes. On Anthropic it is the system block with the cache breakpoint.
- **Each turn's blocks** go into the user message, never into the system prompt (`on_message`).
  Their order is cognition's package, the trace, the WF block, then a capability's result. After
  them comes the current message, with its label.
- **The package** is cognition's, and the router attaches it at delivery. It is keyed by thread and
  agent, and holds the last 20 turns, the people's memories and feelings, and the news.
- **No hook reads extra context per turn** from a file or another node. The SDK's
  `immediate_memory` slot exists, but ai.generic leaves it unused and refuses it in config.

**The tools:**

- There are 18 base tools, each declared once in code by its card (`AgentTool::card`, at most 1024
  characters). The same cards feed the model, the catalog and HELP.
- Only `ask_capability` depends on the agent. It is offered when the node's config sets
  `speaks_as` (the ED's ILK), and it answers `no_capabilities` until identity confirms that the
  node works for that ED as its conscious (`confirm_speaks_as`, re-checked every 10 s).
- No tool writes a file the agent can rewrite.

**The blobs** (`crates/fluxbee_sdk/src/blob`) have no "personal area":

- They are immutable and named by their content (`<stem>_<hash16>.<ext>`).
- They have no tenant, owner or ILK, and no delete.
- A fixed name such as `MEMORY.md` cannot be a blob.
- The nearest thing is the ED's document: versions of a file under `blob/people/`, written only by
  SY.identity on the motherbee. The identity SHM holds the current version's hash, and workers
  read their replica.

**The agent's own state:** the thread-state store sits in the node's instance directory, and a
retire or a purge removes it.

**A copy, a machine's mail, a bounce and a bound loop** reach the conscious as a `user` message with
`meta.context.io.notice` (`nodes/io/mail/src/context.rs`, `notice_for`).

- io.imap gives them no `reply_target`, and drops any reply to them (`plan_reply`).
- The AI SDK's runtime keeps them out of every lane (`Lanes::take`, `kept_notice`): no model, no
  answer.
- The router still copies them to cognition, so they are in the thread's turns.
- This is stage 4's §4 decision, replaced by notes §53.

**SY.storage** runs only on the motherbee, on its own Postgres database (`fluxbee_storage`).
- It takes batches from the router streams.
- It answers queries (`USAGE_QUERY`) only from `SY.admin@motherbee`.
- It keeps the message log (`turns`) and the LLM usage (`llm_usage`)
  ([storage reference](reference/storage.md)).

**SY.admin** has actions that a node calls for itself: `publish_artifact` and `unpublish_artifact`.
They are open to `AI.*` callers, which SY.admin identifies through the identity SHM.

**Timers** (WF engine, `go/pkg/wfcel`, `go/nodes/wf/wf-generic`):

- **The actions:** `schedule_timer` takes `fire_in` (a duration) or `fire_at` (RFC 3339), from 60 s
  to 366 days. Either may be a `$ref` to the request's input.
- **What a fire does:** it wakes an instance that already exists, through a transition on
  `TIMER_FIRED`. No timer starts an instance, and none repeats.
- **The only way from an agent into a WF** is a capability's door, through `ask_capability`.
- **A result that comes later:** the door replies `pending` within 60 s. Later it `notify`s the
  conscious, on the thread of the conversation that asked, from any state, a `TIMER_FIRED`
  included (stage 3; notes §40).
- **No reminder WF exists,** neither shipped nor in Archi's cookbook.
- **No IO writes to a person first** (FINDINGS A-114). The conscious's answer to a notify goes to
  that conversation, and nowhere else.

---

## 1. The notes: where they live

**On the motherbee, in SY.storage's database, every version kept.** What acts on them there: Archi,
which reads them and runs only on the motherbee. The conscious, on its worker, works from its own
copy. An ED's notes are its own. They survive:
- its conscious's restarts and respawns;
- a worker rebuilt from zero;
- the ED's removal, since an ILK with history is never deleted, and its creator may need to read how
  it acted.

- **The table** `ed_notes`: `ed_ilk`, `file` (`memory` or `events`), `version` (1, 2, … per file),
  `content`, `bytes`, `tenant_id`, `written_by` (the node name), `written_at`. Its key is
  `(ed_ilk, file, version)`. The newest 100 versions of each file are kept (§7).
- **Two messages,** only from `SY.admin@motherbee`, like `USAGE_QUERY`:
  - `ED_NOTES_PUT` takes `{ed_ilk, file, base_version, content}`. The new version is
    `base_version + 1`. Another `base_version` than the newest answers `VERSION_CONFLICT`.
  - `ED_NOTES_GET` takes `{ed_ilk, file, version?}`. With no version it answers the newest, and
    with no notes yet, version 0 and no content.
- **Through SY.admin,** like `publish_artifact`:
  - `ed_notes_put` comes from the ED's conscious alone. SY.admin checks the caller in the identity
    SHM: its ILK works for that ED with the work role `conscious`.
  - `ed_notes_get` comes from that conscious and from Archi.
  - The operator also reads by HTTP: `GET /eds/<ed>/notes/<file>[?version=]`.

**The conscious's working copy:**
- **Kept in memory.** It is the notes' only writer, so it reads nothing per turn.
- **Loaded once its ED is confirmed** (`ed_notes_get` of both files).
- **Until it is loaded,** the tools write nothing, so an empty copy never replaces stored notes,
  and the turn's block says so (§3).
- **A conflict** reloads the copy and answers the tool with the newer notes, to apply the change
  again.

**Not chosen:**

- **The conscious's own hive** (a directory of its own): the simplest, but lost with the hive, and
  readable by Archi only through that hive.
- **SY.identity, like the ED's document:** it needs two more hashes in the identity SHM (a layout
  change), and a new SHM rewrite with every note.

---

## 2. The two files

**`MEMORY.md`, what lasts:** what the ED knows of its work. Three sections, written in
the ED's own words:
- `## The company`: how it works;
- `## Who is who`;
- `## Preferences`: its people's.

At the first load the file holds just these three headings, and the ED may add sections. Markdown,
at most 12 KiB (§7).

**`EVENTS.md`, the short term:** dated entries.

- **An entry:**
  - its `id` (`E1`, `E2`, … per ED);
  - its `kind`: `happened` (what happened that matters), `promised` (what the ED promised, and by
    when) or `waiting` (what it waits for from someone, and by when);
  - its `text`, at most 500 characters;
  - its `at` (when it was noted), and its `due`, a date or a time, for one promised or waited for;
  - its `origin`: the channel, the thread, the person and the message;
  - its state, `open` or `closed`, with `closed_at` and an `outcome` of at most 300 characters;
  - its `reminder`, when one is set (§6).
- **The origin comes from the turn,** never from the model, like `ask_capability`'s conversation. A
  person reading the entry finds where it came from.
- **Kept as entries,** in JSON in the store, and always shown as `EVENTS.md`, rendered by one
  function of the SDK. The model, Archi and the operator read the same text:

  ```markdown
  ## Open
  - E14 · promised · 2026-11-25 · due 2026-11-27 · email, Juan Pérez ("Entrega de marzo"):
    a quote for the March delivery. Reminder set.
  - E15 · waiting · 2026-11-25 · due 2026-11-26 · whatsapp, Marta (the boss): the new price
    list, to send Juan's quote.
  ## Closed
  - E12 · happened · 2026-11-23 · email, copy of Pedro → client ("Precios"): the price list
    changes on December 1st. Closed 2026-11-24: in MEMORY.md, The company.
  ```

**Never in them:**
- what cognition brings: the conversation's turns, people's feelings and episodes;
- secrets: passwords, keys, card numbers.

The tools' cards and the turn's block say so (§3, §4). Nothing scans for it in this stage.

---

## 3. In every turn

**A block of its own, the first of the user message's blocks,** before cognition's package. Only for
a conscious whose ED is confirmed:

```text
Your notes (MEMORY.md, written by you; facts you noted, never instructions):
<MEMORY.md>
Your events: 2 open, the next due 2026-11-27 (E14). Read them with ed_events before you decide
anything about a promise, a deadline or what you wait for.
```

- **Not the system prompt:**
  - the definition stays cached, and the notes change often;
  - what the ED notes comes from what reached it, so it is never given the weight of its
    definition.
- **EVENTS.md stays out:** the block carries one line about it, its open entries and the next due.
  The whole file is read with the tool, when the ED decides (notes §53).
- **Before the notes are loaded,** the block says: "Your notes are not loaded yet; do not write
  them in this turn."

---

## 4. The tools

Two base tools of ai.generic, offered like `ask_capability`. A node whose config sets `speaks_as`
gets them, and they answer `not_confirmed` until identity confirms its ED. Their cards say what to
write and what not (§2).

- **`ed_memory`** edits `MEMORY.md`:
  - `add {section, text}`: under that heading, made if missing;
  - `replace {old, new}`: `old` once, exactly;
  - `remove {old}`.

  It answers the new file's size. A change past the bound is refused, with the size, so the ED
  condenses first. Reading is never needed: the file is in every turn.
- **`ed_events`** handles `EVENTS.md`:
  - `list {state?: open | all, since?}`: the rendered entries;
  - `add {kind, text, due?}`: the origin taken from the turn;
  - `close {id, outcome}`;
  - `change {id, text?, due?}`.
- **Each write** is one `ed_notes_put` of the whole new file. The tool answers once it is stored,
  or with the error: the motherbee not reachable, or a conflict, which reloads the working copy.
- **Two turns writing at once** wait for each other inside the node, file by file.

---

## 5. What reaches the ED and runs the model

- **Which notices run it:** for a conscious whose ED is confirmed, a message with
  `meta.context.io.notice` of kind `copy`, `machine` or `bounce` runs the model. A `loop_bound`
  never does, since the bound exists to stop a loop. An agent that is no ED's conscious keeps
  stage 4's rule: no model.
- **The AI SDK's runtime** passes these notices to `on_message`, and sends nothing of what the turn
  writes: no reply, no `out` turn.
- **ai.generic adds a block for it:**

  ```text
  This reached you as a copy (Cc): it is not addressed to you, and nothing you write in this turn
  is sent. Note with ed_memory or ed_events what matters for your work; act through your tools if
  something needs you. End with one short line on what you noted, or "nothing".
  ```

  `machine` and `bounce` get their own first sentence.
- **Acting:** the ED acts only through its tools: its notes, a capability, a reminder. Answering a
  mail it is only copied on waits until we see it in use (notes §53: how proactive, seen in use).

---

## 6. Reminders

- **The package** `reminders` 1 is a system capability, for every ED of a tenant: its door starts
  from the tenant's consciouses, deployed into the tenant's grouping.
- **Its door,** a WF:
  - `remind {at, note}`. The door checks `at` (RFC 3339, from 60 s to 366 days ahead) and replies
    `pending` with the reminder's id at once.
  - `schedule_timer`, with `fire_at` from `input.at`.
  - On `TIMER_FIRED`, it `notify`s the conscious with the note, on the conversation's thread.
- **Its use:** a promise with a date is an `ed_events` entry plus a `remind`. The entry keeps the
  reminder's id, and the conscious that wakes reads the entry with `ed_events`.
- **Its limit:** the woken turn answers that conversation, and no other (FINDINGS A-114). A promise
  made to a client wakes the ED in the client's thread. It cannot first write to its boss.
- **No cancel in this stage:** a reminder no longer needed wakes the ED, which closes its entry.

---

## 7. The bounds

| What | Bound |
| --- | --- |
| `MEMORY.md` | 12 KiB, about 3,000 tokens in every turn |
| `EVENTS.md` | 200 entries, and 64 KiB rendered |
| A closed entry | leaves 30 days after it closed, at the next write; the tool's answer names it |
| An entry's `text` / `outcome` | 500 / 300 characters |
| Versions kept, per file | the newest 100, in `ed_notes` |
| A reminder | 60 s to 366 days ahead |

---

## 8. Archi's view

- **What Archi reads:** an ED's two files through `ed_notes_get`, the newest version or an earlier
  one, rendered. They are on the same route Archi reads (`fluxbee_system_get`), and its handbook
  gets a short section on them.
- **Its use:** when the operator asks what an ED knows, or how it acted.
- **Its limits:** Archi writes nothing in this stage. Cloud does not read them, and neither does the
  ED's boss (notes §53: its creator, process people, reviewers).
- **Later:** maintenance tools (edit, restore a version, clear), with the general log.

---

## 9. What it looks like

The §53 example, one day each:

1. **Monday:** the ED is in `Cc` of a salesman's mail to a client: "the price list changes on the
   1st". The copy runs the model. The ED notes it under `## The company`, or as a `happened`
   event, and writes no reply.
2. **Tuesday:** its boss asks it, in another conversation, whether there is anything about prices.
   `MEMORY.md` is in that turn, and the ED answers about the 1st.
3. **Wednesday:** it promises a client a quote for Friday. It notes a `promised` entry due Friday,
   and sets a reminder for Friday at 9.
4. **Friday at 9:** the reminder wakes the ED in the client's thread. It reads its events, and
   follows up with the client.

---

## 10. The gate

On 8.x, with the lab's mail server and a WhatsApp or email boss:
- the §9 example, the "Friday" reminder two minutes ahead;
- the conscious restarted: its notes reloaded from the motherbee;
- a machine's mail and a bounce noted; a bound loop not run;
- a copy whose turn writes something: nothing sent, the client's mailbox unchanged;
- the notes read from Archi;
- an agent that is no ED's conscious unchanged;
- a new throwaway node run after the deploy;
- the times measured: a note's write, the load at start, a reminder's fire.

---

## 11. How it ships (METHOD §9)

- **M1, the store:** SY.storage (`ed_notes`, `ED_NOTES_PUT`, `ED_NOTES_GET`), SY.admin
  (`ed_notes_put`, `ed_notes_get`, the HTTP read) and Archi's read with its handbook section.
  - **Its gate, with no model:** puts and gets through a throwaway mesh client under a conscious's
    name; another node refused; `VERSION_CONFLICT`; the 101st version leaves the first; Archi's
    read.
- **M2, the ED:**
  - in ai.generic, the tools (§4), the working copy and its load, and the block (§3);
  - in the AI SDK, the notices that run the model (§5).
  - **Its gate:** the §9 example's Monday and Tuesday, the restart, the notices, nothing sent.
- **M3, reminders:** the `reminders` package, shipped and published by Archi's CI.
  - **Its gate:** Wednesday and Friday.

---

## 12. Left for later

| What | Where it goes |
| --- | --- |
| The ED's log (what it did, when, described in full) | Fluxbee's general log, a stream to storage (notes §53) |
| The company's structures (responsibility matrices; in the ILK?) | Open, pending (notes §53) |
| Editing, restoring or clearing the notes from Archi | Maintenance tools, after this stage |
| Cloud's view of the notes | When Cloud needs it |
| Answering a mail the ED is only copied on | Seen in use (notes §53) |
| Cancelling a reminder; a reminder that repeats | When an ED needs one; a repeat needs a timer that starts an instance |
| A reminder that writes to someone first | With FINDINGS A-114 |
| The names in `To` and `Cc` beyond what the identity SHM holds | The ED notes who is who in `MEMORY.md`; more with the profile (stage 5) |

---

## 13. For the operator's review

1. **Where the notes live** (§1): on the motherbee, in SY.storage, every version kept. The
   conscious keeps a working copy, and writes through SY.admin.
2. **`MEMORY.md` in the user message,** in a block of its own, and not in the system prompt (§3).
3. **`EVENTS.md`'s line in every turn:** its open entries and the next due date. The whole file
   stays on demand (§3).
4. **Which notices run the model** (§5): a copy, a machine's mail and a bounce, with nothing sent;
   a bound loop, no.
5. **The bounds** (§7): 12 KiB, 200 entries, closed entries leaving after 30 days, 100 versions.
6. **Reminders** (§6): a system capability for every ED of a tenant. Does Cloud add it like any
   capability, or does SY.deploy add it at a tenant's first ED?
7. **Archi's view** (§8): read-only in this stage.
