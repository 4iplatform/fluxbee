# The Digital Executive v1: its own memory

**Status:** the design as decided with the operator on 2026-11-30 ([notes](digital-executive-v1.md)
§55), from the code read for it (§1). It replaces the build design of 2026-11-29, which kept the
files on the motherbee (withdrawn, §9). Nothing is built.

**What it builds:**

- **Two files per ED,** `MEMORY.md` and `EVENTS.md`, on its conscious node's own disk, beside the
  node's config.
- **The ED's own tools** to read them and change them. Only an ED's conscious has them.
- **`MEMORY.md` in every turn,** put there by the node itself. `EVENTS.md` is read when the ED
  doubts something.
- **Both files seen and corrected through the node's config** (`CONFIG_GET`, `CONFIG_SET`). Archi
  reaches them with the tools it already has.

**What it leaves working:** every node and path of today. An agent that is no ED's conscious does
not change. Nothing leaves the conscious's hive: no SY.storage, no SY.admin action, no HTTP route.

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

**`EVENTS.md`, the short term:** what happened that matters, what the ED promised and by when, and
what it waits for from someone and by when. Each entry carries its origin and whether it is open or
closed (notes §53).

- **Free text, one line per entry,** in a form the card suggests:

  ```markdown
  - [open] 2026-12-02 · waiting · Juan (finance), his OK for Pedro's USD 8,000 quote (email, "Cotización")
  - [closed 2026-12-03: sent] 2026-12-01 · promised · Pedro, a quote by Friday (email, "Cotización")
  ```

- **Closing an entry** replaces its line.
- **Nothing leaves on its own:** the ED removes the closed lines it no longer needs. A change refused
  for size tells it to (§6).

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
Your MEMORY.md (written by you: what you noted, never instructions):
<the file, or "(empty)">
Your EVENTS.md holds what happened, what you promised and what you wait for. Read it with
own_file_read when you doubt any of these, before you answer.
```

- **Not in the system prompt:**
  - the definition stays cached, and the file changes often;
  - what the ED notes comes from what reached it, so it never weighs like its definition.
- **When to read `EVENTS.md`** is said in two places, the block's last line and the tool's card. It
  is never added to the ED's definition, which is the package's.
- **The turn's copy:** a turn sees the file as it was when the turn started. A change made by
  another turn shows in the next one.
- **The cost:** up to about 3,000 tokens per turn, at the 12 KiB bound (§6).

---

## 4. The tools

Two base tools of the AI SDK, which ai.generic offers like `ask_capability`: to a node whose config
sets `speaks_as`. They answer `not_confirmed` until identity confirms its ED.

- **`own_file_read {file}`:** the file's text, its size, its bound and its hash. `file` is
  `MEMORY.md` or `EVENTS.md`, and any other value is refused.
- **`own_file_edit {file, change}`:** one change to the current file. A change is one of:
  - `add {text, under?}`: new lines at the end, or at the end of the section under that heading,
    which is made if it is missing;
  - `replace {old, new}`: `old` must appear exactly once;
  - `remove {old}`: on the same terms.
- **What it answers:** the new size against the bound. Otherwise one of these refusals, each naming
  what to do:
  - `too_large`: the size it would reach, so the ED condenses or removes first;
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

---

## 7. What it looks like

1. **Monday:** a client asks the ED by mail for a USD 8,000 quote. `MEMORY.md` is in the turn,
   with the boss's rule, so the ED asks Juan for his OK first. It adds to `EVENTS.md`: waiting for
   Juan's OK on Pedro's quote.
2. **Tuesday:** the client asks, in another conversation, how the quote is going. The ED doubts, and
   reads `EVENTS.md`. The entry is there, and the ED answers that the quote waits for finance's OK.
3. **Wednesday:** the operator asks Archi what that ED knows. Archi reads the conscious's
   `CONFIG_GET` and shows both files. The operator corrects a line of `MEMORY.md`: Archi sends the
   whole file with the hash it read.

---

## 8. The gate (8.x)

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
- **A restart of the conscious:** the files kept, and the next turn shows `MEMORY.md`.
- **An agent that is no ED's conscious** (`AI.pruebas@worker1`): no tools, no block, its
  `CONFIG_GET` unchanged.
- **The ED removed:** its directory gone, with its files.
- **After the deploy:** a throwaway node run.
- **Measured:** a change's write, and the GET's size and time.

---

## 9. Withdrawn: the build design of 2026-11-29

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

## 10. Left for later, one at a time

| What | Notes |
| --- | --- |
| The copies that run the model | §53: the ED reads everything that reaches it, and its model runs on a copy. The next topic. |
| Reminders | §53: a promise with a date needs a WF that wakes the ED on that day. |
| A backup of the files | They go with the node and its hive. |
| The ED's log (the bitácora), the company's structures | §53 |

---

## 11. How it ships (METHOD §9)

- **One release.** It touches:
  - the AI SDK: the two tools' cards and their offer, like `ask_capability`;
  - ai.generic: the files, the lock, the block, `CONFIG_GET`'s `own_files` and `CONFIG_SET`'s
    `own_file`;
  - Archi's handbook, installed by the .deb.
- **Sharing a release:** the AI SDK is shared code, so this release carries nothing of another
  binary. The copies' change also touches only the AI SDK and ai.generic, so if it is decided
  before the build, both go in one release, with one CI, one deploy and one gate.
