# ai.generic

The runner every `AI.*` node runs.

- **Names:** package `fluxbee-ai-nodes`, binary `ai_node_runner`, published as the runtime
  `ai.generic`. A live node has a full L2 name, for example `AI.sales@motherbee`.
- **Build** from the repo root, as `scripts/publish-ia-runtime.sh` does:

  ```bash
  cargo build --release -p fluxbee-ai-nodes --bin ai_node_runner
  ```

To create and configure a node, follow [docs/ai-nodes-deploy-runbook.md](../../../docs/ai-nodes-deploy-runbook.md).

## Start

- **What the orchestrator gives it:** `run_node` launches the node with `FLUXBEE_NODE_NAME`,
  `FLUXBEE_NODE_ILK_ID` and `FLUXBEE_NODE_TENANT_ID`, and no `--config` argument.
- **Its one config** is `/var/lib/fluxbee/nodes/AI/<node@hive>/config.json`:
  - only the spawn boilerplate (no operator config): **UNCONFIGURED**;
  - a valid config: **CONFIGURED**;
  - an invalid one: **FAILED_CONFIG**, until a valid `CONFIG_SET` arrives.
- **Until it is CONFIGURED**, it answers every `user` message with a `node_not_configured` error and
  reports `DEGRADED` to `NODE_STATUS_GET`, with its `lifecycle_state` and, for a rejected
  `config.json`, the reason in `last_error`. CONFIGURED reports `HEALTHY`, unless its AI runtime
  turned work away in the last 30 s (`NODE_STATUS_GET`, below).
- **A `user` message needs `meta.thread_id`.** Without it the node answers an `invalid_payload`
  error.
- **Without `FLUXBEE_NODE_ILK_ID`** the node has no SY.vault client: it cannot read its key, and it
  has neither `publish_html_page` nor `unpublish_html_page`.

## Control plane

- **Who may ask:** a verb runs only as the router's authority gate delivers it, a `system` message
  with the verb in its own case, and only from the node that sends it (the AI SDK's
  `control_request`):
  - `CONFIG_GET` and `CONFIG_SET` from SY.admin@motherbee, which sends them straight to the node on
    any hive;
  - `NODE_STATUS_GET` and `NODE_HELP` from the orchestrator of the node's own hive: SY.admin asks
    the motherbee's orchestrator, which asks the node or the orchestrator of its hive;
  - `PING` and `STATUS` from either.

  Anything else that names a verb is refused, with a WARN in the journal and an `unauthorized`
  answer under the verb's response: an `admin` message, the verb in another case (`config_set`),
  another node, another hive's orchestrator.
- **A notice or a reply is never answered,** only logged (the AI SDK's
  `is_infrastructure_message`, which SY.frontdesk.gov runs too): a message the router made, which
  carries no `src_l2_name` (`UNREACHABLE`, `TTL_EXCEEDED`), or one named as a notice or a reply
  (`HELLO`, `ANNOUNCE`, `WITHDRAW`, any `*_RESPONSE`, `NOT_TAKEN`, an error answer `<msg>.error`).
  A router notice is a WARN with its trace and its reason. An answer to one would go to the
  router's own UUID, and the two would bounce it forever (FINDINGS A-112). SY.timer and wf-generic
  leave the same ones unanswered (FINDINGS A-218), SY.timer a `NOT_TAKEN` and a `<msg>.error` since
  0.1.141.
- **A `NOT_TAKEN` is a WARN too** (since 0.1.142, FINDINGS A-339; before, the node answered it, and
  a `<msg>.error`, with `unknown_system_msg`): a node took nowhere a message this one sent, most
  often its answer to a WF whose queue is full (`node_busy`, since 0.1.141), and nothing of it ran
  there. The line, *a message this node sent was not taken*, names that node (`refused_by`), the
  trace and thread, the `reason`, `retryable` and the `detail`, at a router notice's rate. The node
  does not send its answer again, so the WF goes on as if the agent had not answered.
- **SY.vault's `VAULT_SECRET_CHANGED` broadcast is not answered either** (since 0.1.142, FINDINGS
  A-325; the AI SDK's `is_vault_secret_changed`): it is an event, which SY.vault takes no answer
  to, and the node asks SY.vault for its key at each turn, so it has nothing to refresh. Its
  line is at debug. Before, the node answered each one, at every change of a secret and once per
  secret at SY.vault's start, with an `unknown_system_msg` error that SY.vault dropped. Any other
  `system` message from a node that is no control verb is still answered `unknown_system_msg`.
- **A tap copy is neither handled nor answered,** whatever its kind: the AI SDK's runtime takes no
  message with `meta.via_tap` to the node (FINDINGS A-248). The node used as a tap's target runs
  no model and no control verb for another node's message, and sends nothing to its sender. The
  journal shows the copies as `tap_copies_ignored` in the `ai runtime metrics` line (every 30 s);
  each copy's own line is at debug.
- **`CONFIG_GET`** returns:
  - the contract;
  - the effective config, redacted;
  - `api_key_source` (`vault` or `missing`);
  - `ai_provider`: the provider in effect, `{name, source}`, where `source` is
    `behavior.provider` or `hive` (with an `error` when hive.yaml cannot say);
  - `ai_model`: the model in effect, `{name, source}`, where `source` is `behavior.model` or
    `hive` (with an `error` when the hive has no model for the node's provider);
  - the state of the agent definition (`definition_state`, `definition`, `active_prompt_chars`);
    `definition.settings_source` (`document` or `asset`) says where its settings came from, and
    `definition.person_document_hash` names the person's document they came from
    ([Its settings](#its-settings));
  - `own_files`, on a node whose config named the person it speaks as when it started
    ([The ED's own files](#the-eds-own-files)): `{"MEMORY.md": {text, bytes, bound, hash},
    "EVENTS.md": {...}}`, read from the node's directory at the GET. They are not config: never in
    the effective config, and `config_version` does not count them. A file that cannot be read
    shows its `bound` and the `error`.
- **`NODE_STATUS_GET`** returns the SDK's managed answer for the config state (above), then its AI
  runtime's load (since 0.1.142, FINDINGS A-290; the AI SDK's `RuntimeLoad`):
  - `extensions.ai_runtime`: `state`, `serving` or `saturated`; `window_s` (30);
    `last_turned_away_ms_ago`; `model_workers` (4) and `model_workers_busy`; `turns_waiting` and
    `queue_capacity` (128); `direct_capacity` (64) and `direct_running`; and since the node
    started `turns_refused`, `direct_dropped`, `busy_answers_dropped` and `replies_too_large`.
  - `saturated` means it turned work away in the last 30 s: a turn refused `ai_runtime_busy` (its 4
    workers busy and 128 more waiting), a control request dropped with its 64 places taken, or a
    busy answer not sent. A CONFIGURED node then reports `DEGRADED`, with `last_error`
    `ai_runtime_saturated` and a message that says when, the bounds and the counts; 30 s after the
    last one it reports `HEALTHY` again, though turns may still wait. A node `DEGRADED` by its
    config keeps its config's `last_error`.
  - Since 0.1.136 the node answers its status at once however busy, so before 0.1.142 a saturated
    node read `HEALTHY`, its saturation only in its journal (FINDINGS A-290).
  - `extensions.speaks_as`, while the config the node started with names a person it speaks as
    ([`config.speaks_as`](#configspeaks_as)): `{ilk, confirmed, reason?}`, the person, whether
    identity confirms it, and why not. Its health stays as the rest makes it: a conscious just
    born, before its relation is set, reads `confirmed: false` and `HEALTHY`. Absent while the
    config names none.
- **`NODE_HELP`** returns the runtime's tool catalog: `{status: "ok", node_name, runtime,
  runtime_version, tools}`, the cards of [Tools](#tools). `runtime_version` is the one the
  orchestrator launched it at (`_system.runtime_version` of its `config.json`), `null` for a node
  started by hand. Like `NODE_STATUS_GET`, it is answered in any state.
- **`CONFIG_SET`** (`subsystem: "ai_node"`, `apply_mode: "replace"`) validates the config, applies it
  without a restart, and writes it to `config.json`.
  - A `config_version` lower than the current one is refused (`stale_config_version`).
  - An equal one changes nothing.
  - A config whose model cannot be resolved then is refused (`invalid_config`, naming
    `behavior.model` and `ai.providers.<provider>.model`): a provider other than the hive's
    default needs `behavior.model`, unless the hive's `ai` lists a model for it. So is one that
    leaves its provider or its model to an installation file no reader can use, or to a hive.yaml
    that cannot be read while the hive holds no file.
  - Its answer shows `ai_provider` and `ai_model`, as `CONFIG_GET` does.
  - **`own_file` `{file, text, base_hash}` in place of `config`** writes one of the ED's own files
    whole ([The ED's own files](#the-eds-own-files)): no `schema_version`, `config_version` or
    `apply_mode`, and the config's version does not change. Written under the node's lock only
    while the file's hash is still `base_hash`, the one `CONFIG_GET` showed; otherwise
    `FILE_CHANGED`, the current hash in its message and in `own_file.hash`. Within its bound
    (`too_large`, with `own_file.bytes`, `would_be` and `bound`, and a WARN that names the ED);
    an empty `text` empties the file. Refused with `config` beside it (`invalid_config`), on a node
    with no own files (`no_own_files`), without its three strings (`invalid_own_file`), for any
    other file (`unknown_file`) and with a control character other than newline and tab
    (`invalid_text`). Its answer is `{ok: true, ..., own_file: {file, bytes, bound, hash}}`.

### `config.behavior`

| Field | Meaning |
| --- | --- |
| `kind` | `ai_chat`, or `echo` (answers `Echo: <input>`, no model call) |
| `model` | a model of the node's provider, such as `gpt-5.5` on OpenAI. Without it, the hive's model for the node's provider (`ai.providers.<provider>.model`), read on each request; with neither, every message fails with `missing_ai_model`, which names both. Name one only when the node needs its own |
| `provider` | `openai` or `anthropic`: the API the node speaks and the key it reads ([The key](#the-key)). Without it, the hive's, read on each request |
| `model_settings` | `max_output_tokens`; an answer cut at it is a `provider_output_truncated` error. `temperature` and `top_p` are accepted too, but current models reject `temperature` (gpt-5.5, Claude 5): leave it out |
| `base_url` | optional, and rarely needed: the full URL the request is posted to. It needs `provider`, and it must be `https` on that provider's host (`api.openai.com` or `api.anthropic.com`); the node's environment can lift the host rule with `FLUXBEE_AI_ALLOW_INSECURE_BASE_URL` |
| `multimodal` | `true` by default: images and documents reach the model. With it off, the input goes as plain text, memory and WF blocks included, and whole |

`behavior.vault_key`, `behavior.api_key`, `behavior.api_key_env`, `behavior.openai`,
`config.secrets` and `config.assets` are refused, as is any other unknown field under `behavior`,
`behavior.instructions` included: the prompt is the agent definition (below), never config.

### `config.runtime`

- **`runtime.cognitive_definition`:** `poll_interval_secs` (default 10, between 1 and 300). It
  applies at the next start. The node's blob is the hive's, the SDK's root (`/var/lib/fluxbee/blob`),
  for its assets, identity's documents and its turns' files alike: since 0.1.216 a `blob_root` is
  refused, and the `null` the configs before carry is read and never written again (FINDINGS A-499).
- **Nothing else:** any other `runtime` field is refused. Timeouts, workers and queue are the AI
  runtime's (`RuntimeConfig::default()`); see [Messages](#messages).
- **`runtime.immediate_memory` is refused with its reason** (FINDINGS A-133): the node kept that
  memory per sender, so a WF's consultation mixed customers, and it no longer has one. An agent's
  memory is cognition's package, per conversation ([Messages](#messages)). Every `config.json` a
  `CONFIG_SET` wrote before its removal has it, the default included: such a node boots
  FAILED_CONFIG until a `CONFIG_SET` without it.

### `config.speaks_as`

The person this agent speaks as, an `ilk:<uuid>`, at the config's top level: a Digital
Executive's, for its conscious, which SY.deploy writes at `run_node`
([digital-executive-v1-stage-2](../../../docs/digital-executive-v1-stage-2.md) §6.1).

- **Read at start** into the AI runtime's `RuntimeConfig::speaks_as`. A `CONFIG_SET` that changes it
  is kept in `config.json` and takes effect at the next start; until then the status names the
  person the node runs with.
- **Confirmed by identity:** while the node's own ILK's entry in its hive's identity SHM works for
  that person (`works_for`) as its `conscious` (`work_role`), the node's solution replies carry the
  person as `src_ilk` ([Messages](#messages)). Otherwise they carry its own ILK, the status says why,
  and the journal WARNs at most once a minute. The entry is read at start, every second until the
  person is confirmed and every 10 s from then on. One that could not be read changes nothing: a
  confirmed person stays (since 0.1.194, FINDINGS A-467).
- **Blank or absent:** nothing is read and nothing changes.
- **A node that starts with one** is a Digital Executive's conscious: it has `ask_capability` and
  `no_answer` ([Tools](#tools)), its ED's own files ([The ED's own files](#the-eds-own-files)) and its
  ED's tasks ([The ED's tasks](#the-eds-tasks)), and a copy, a machine's mail, a bounce or a task that
  is due runs its model while identity confirms the person ([Messages](#messages)).

## The ED's own files

A Digital Executive's conscious keeps its ED's two files
([digital-executive-v1-memory](../../../docs/digital-executive-v1-memory.md)), the AI SDK's
`OwnFiles`:

- **Where:** `MEMORY.md` and `EVENTS.md` in the node's own directory, beside its `config.json`
  (`/var/lib/fluxbee/nodes/AI/<node@hive>/`), where its thread-state store lives too, so a purge
  or a retire of the node takes them. A stop, a restart or a crash keeps them. An absent file reads
  as empty, and the first change makes it.
- **What:** `MEMORY.md` holds what lasts (how the company works, who is who, its people's
  preferences), `EVENTS.md` the short term (what happened, what the ED promised and what it waits
  for, one line per entry, open or closed). Text only: UTF-8 with no control character but newline
  and tab.
- **Bounds:** 12,288 bytes for `MEMORY.md` and 49,152 for `EVENTS.md`, measured as the text's JSON
  string (a quote, a backslash, a newline or a tab counts twice), so one message holds both. A
  change past its bound is refused (`too_large`) and nothing is written; the node removes nothing
  by itself, and each refusal is a WARN that names the ED and the file.
- **Writes:** one lock per node for both files and for `CONFIG_SET`'s `own_file`; each change
  reads the current file, applies the change, checks the bound, writes a new file in the same
  directory and renames it over the old one. No earlier versions are kept. A file's hash is
  `sha256:<hex>` of its bytes.
- **Dated in the ED's zone** ([digital-executive-v1-tasks](../../../docs/digital-executive-v1-tasks.md)
  §2.1): a change to `EVENTS.md` is dated by the node's clock in the ED's zone, its settings'
  `timezone` ([Its settings](#its-settings)), with the zone written beside it: `2026-11-30 12:25
  (America/Argentina/Buenos_Aires)`. The definition poll hands the zone to the store once the agent
  has a definition with settings, after each poll, so a new zone is taken live, with no restart, and
  the store logs only a change (an INFO line). Settings with no IANA zone, or none, date in UTC,
  written `(UTC)`, with a WARN; until the agent has settings, the store dates in UTC too, with no
  WARN.
- **Who reaches them:** the conscious through its two tools ([Tools](#tools)) and its turn's block
  ([Messages](#messages)); the operator and Archi through `CONFIG_GET` and `CONFIG_SET`
  ([Control plane](#control-plane)).

## The ED's tasks

A Digital Executive's conscious keeps its ED's tasks
([digital-executive-v1-tasks](../../../docs/digital-executive-v1-tasks.md)), the AI SDK's
`TaskTimers`. Since 0.1.200 each is an alarm of one of its cases ([The ED's cases](#the-eds-cases)):

- **What a task is:** a one-shot of the node's own on SY.timer of its hive, which the node reaches
  with the Rust SDK's `TimerClient` over its dispatcher, as `get_current_time` does. Its
  `client_ref` is `task:<id>` (`t` and five of a-z and 2-7, `task:t7k2qm`), its `metadata` the mark
  `{"kind": "task", "schema": 1}`, its payload `{what, set_at_utc_ms, zone, conversation}`, its
  missed policy `fire`, and it is due at the timer's own time.
- **Its template,** listed or due, in the ED's zone, with the case it is an alarm of:

  ```text
  Task t7k2qm · due Fri 2026-12-04 09:00 (America/Argentina/Buenos_Aires) · set Mon 2026-11-30 12:25
  What: send Pedro the updated quote for 40 licenses, after Juan's OK
  Case: c4m2xa
  ```

- **Where it was set** is the turn's, never the model's (the AI SDK's `TurnOrigin`): its
  conversation (`CapabilityConversation::of_turn`: the thread, the person, the IO node, the ICH it
  came by, the medium's type and whether it takes an answer). On a task's own turn, the task's.
- **Who reaches them:** the conscious through its four tools ([Tools](#tools)), and the turn a task
  is due in ([Messages](#messages)); the operator and Archi read them with SY.admin's timer list
  (`GET /hives/<hive>/timer/timers?owner_l2_name=<node>`). Nothing but the conscious writes them.
  A purge or a retire of the node takes them: the orchestrator purges an owner's timers before a
  teardown.

## The ED's cases

Since 0.1.200 a Digital Executive's conscious keeps the work it carries between people as cases
([digital-executive-v1-cases](../../../docs/digital-executive-v1-cases.md)), the AI SDK's `cases`
and `cases_tools` modules
([its README](../../../crates/fluxbee_ai_sdk/README.md#a-digital-executives-cases-files-and-place)):

- **Where they are:** `cases.db`, a SQLite file of the node's own beside its `config.json` (§5
  there). A purge of the node takes it, as it takes its files.
- **What a turn reads of them:** its cases' block, after the `Now:` line ([Messages](#messages)).
- **Its tools:** `case_open`, `case_write`, `case_tell`, `case_note`, `case_read`, `case_close` and
  `case_pass`, and the tasks, their alarms ([Tools](#tools)).
- **Their files** ([digital-executive-v1-files](../../../docs/digital-executive-v1-files.md)): a
  message of a case, or an alarm, takes the turn's files by name (`files`).
- **Between EDs, and its place in its legal entity**
  ([digital-executive-v1-layer-3](../../../docs/digital-executive-v1-layer-3.md)): another ED's
  message and the case it carries, `case_pass`, `org_chart`, and a capability's responsibilities.

## The key

At its start, and on every request, the node reads the key of its provider from SY.vault:

- **the provider** is `behavior.provider`; without it, the hive's `ai.default_provider`
  ([The hive's ai](#the-hives-ai)), or OpenAI without an `ai`;
- **the lookup** is by `resource_type` `openai` or `anthropic`, only in its tenant: a key the node
  owns, else one assigned to it, else the tenant's general key (no owner, no assigned node);
- **with a vault that does not answer, or cannot say yet,** as with the motherbee down, the turn goes
  on with the last key the vault gave this node (since 0.1.195, FINDINGS A-466), held in its memory
  alone. The node asks for it at its start, in the background, so a first turn has one too. With none
  yet, as for a node started with the motherbee down, the turn asks again for up to 60 s; nothing of
  it has run by then;
- **a failed lookup** is a provider that gives no answer: the person gets the fixed text, and a
  WF's menu or a response envelope a `missing_ai_api_key` error whose `reply` is that text (see
  [Messages](#messages)).

## The hive's ai

What a node leaves to the hive (its provider without `behavior.provider`, its model without
`behavior.model`) is read on each request that needs it, and only then: a node that names both
reads nothing of the hive's ([hive-config-update-v1](../../../docs/hive-config-update-v1.md) §4).

- **The installation file** once the hive holds one: `<dist.path>/installation/installation.json`,
  under the dist its `hive.yaml` names, found at the node's start (`installation_file_of_hive`).
  The motherbee writes it, and every hive receives it; every provider it names has its model.
- **`ai:` in `/etc/fluxbee/hive.yaml`** while the hive holds no file. It is read only then, so an
  old `ai` there never stops a node once the file is there.
- **A file that is there and that no reader can use** is never a fallback to hive.yaml: the
  request fails with `installation_ai_settings_invalid`, not retryable, its reason in `details`.
  A hive.yaml that cannot be read while the hive holds no file fails as before
  (`hive_ai_config_unreadable`).
- **The log:** the node logs where the hive's `ai` came from (the file's version and hash, or
  hive.yaml), or why it could not be read, when that changes; the first request that reads it
  counts as a change.

## The agent definition

- **The node finds its own ILK** in its hive's identity SHM by `handler_node` (its node name). It
  looks every `poll_interval_secs`, and only an `agent` ILK counts.
- **The ILK carries the hashes:** `role_hash`, `skill_hashes` (up to 16), `handbook_hashes` (up to 8)
  and `personality_hash`. Each names a JSON asset, `blob://agent-assets/<hash>.json`, which is
  `/var/lib/fluxbee/blob/agent-assets/<hash>.json` on the node's hive.
  - Archi (SY.architect) writes the assets.
  - `set_ilk_definition` (SY.admin) puts the hashes on the ILK.
  - An asset loads only if it is a regular file of at most 256 KB, its SHA-256 equals its name,
    and its `asset_type` matches the slot. Schema:
    [docs/identity-v2.1-agent-definition-addendum.md](../../../docs/identity-v2.1-agent-definition-addendum.md).
  - The name is opened without following a link or waiting (`O_NOFOLLOW | O_NONBLOCK`) and at most
    256 KB plus one byte is read: a symlink, a FIFO or a directory under it is an invalid asset.
- **The node composes the prompt** from them: personality, role, skills, then handbooks, cut at
  64 KB. It composes it again, without a restart, when the hashes change.
- **Which prompt runs:**

  | The node's ILK | `definition_state` | Prompt |
  | --- | --- | --- |
  | has a definition | `composed`, or `partial` when some asset failed | the composed prompt |
  | has no hashes, or none of its assets loaded | `empty`, `error` | a fixed prompt: the model answers only `{"status": "unconfigured", ...}` |
  | not found before its first definition, or no longer an `agent` ILK | `unresolved` | the same fixed prompt |

  Every model call has a system prompt, and the tools are the same in every state.
- **Once the agent has a definition, only a definite new one replaces it:** the ILK is there, is
  an agent, and every asset it names was read. An asset that is there but invalid (wrong hash, JSON
  or type, not a regular file) is left out of it, and an ILK that is no longer an agent is definite
  too. Anything else changes nothing: the identity SHM unreadable, the ILK absent from it (a degraded
  identity replica), an asset missing or unreadable. The agent keeps its definition,
  `definition.last_poll_error` in `CONFIG_GET` says why, and the next poll tries again.
- **Before its first definition** the agent takes what a poll finds: the fixed prompt while its ILK
  is not found or an asset cannot be read, and a definition without the assets that are missing.

- **On a worker:** Archi (SY.architect) writes the assets on the motherbee, and the Syncthing folder
  `fluxbee-dist-agent-assets` (send-only on the motherbee, receive-only on every worker) brings
  `blob/agent-assets/` to every worker, about 10 to 20 s after they are written; the ILK's new
  hashes arrive in about 1 s.
  - An agent with a definition keeps it until the new assets are there, then takes the new one at
    the next poll (`poll_interval_secs`, 10 s by default).
  - An agent that starts before its assets arrive answers with the "unconfigured" prompt and picks
    its definition up at a poll after they arrive.
  - An ED's agent (its config names the person it speaks as) never answers a person so: while it
    runs the fixed prompt, a person's message is given back not run, `ai_runtime_busy` and
    `retryable`, with no model call, and its IO brings it again (5, 10, 20 s…) until the definition
    is there (since 0.1.197, FINDINGS A-472). An ED just born on a worker is so for some 20 s; until
    0.1.196 a person who wrote then got the fixed JSON as the ED's mail.

### Its settings

The agent's settings are its zone, country, region and default language, and what an ED deals with
([digital-executive-v1-cloud-asks](../../../docs/digital-executive-v1-cloud-asks.md) §1.3). They
come from one source, never mixed field by field:

| The agent | Its settings | `settings_source` |
| --- | --- | --- |
| speaks as a person identity confirms ([`config.speaks_as`](#configspeaks_as)), who has a document | the person's document: its `personality`'s `timezone`, `country_code`, `region_code`, `primary_language` and `deals_with` | `document` |
| speaks as no confirmed person, or the person has no document yet | its personality asset's `system_fields`, when the asset has them | `asset` |

- **The document** is read at each poll: its hash's first 16 hex from the person's ILK in the
  identity SHM (`document_hash`), then `blob/people/person-<uuid>_<hash16>.json` on the node's hive,
  opened without following a link, at most 64 KiB. It counts only if its SHA-256 starts with the
  16 hex. A new document (SY.admin's `set_person_document`, Fluxbee Cloud's `set_ed_settings`)
  recomposes the prompt and hands the new zone to the own files at the next poll, live, with no
  restart. `definition.person_document_hash` names the document taken.
- **A document not there yet** (the people folder, `fluxbee-dist-people`, brings it to a worker
  after the person's new hash), one whose bytes do not hash to its name, or the identity SHM
  unreadable: the agent keeps its definition, `definition.last_poll_error` says why, the poll logs a
  WARN, and the next poll tries again. Before its first definition, the agent composes one without
  the settings (`partial`, the document among `failed_hashes`).
- **The asset's `system_fields`** are optional; an asset that has them is checked as before.
- **No settings:** the prompt says none, no zone is handed, and the own files date in UTC.
- **In the prompt**, the personality block says `Timezone`, `Country`, `Region` and
  `Default language` from the settings; `Additional languages` only from an asset's.
- **What an ED deals with** (`deals_with`, only a document's; docs/digital-executive-v1.md §64) is said
  there too, as `What you deal with`, with what to do with the rest: that, what its capabilities do and
  the reminders people ask it for are its own to answer; a message others got too it leaves to them
  with `no_answer`, or answers only its part; asked alone about something else, it says in one line
  that it does not deal with it. An ED with none answers whatever it is asked.

## Messages

- **A confirmed ED's MEMORY.md** comes first, a block of its own, on a node whose config names the
  person it speaks as while identity confirms it
  ([digital-executive-v1-memory](../../../docs/digital-executive-v1-memory.md) §3): the time now in
  the ED's zone, the weekday in English (`Now: Monday 2026-11-30 12:25
  (America/Argentina/Buenos_Aires).`, [digital-executive-v1-tasks](../../../docs/digital-executive-v1-tasks.md)
  §2.2, from the zone compiled into the binary, with no call), then its cases (since 0.1.200,
  [digital-executive-v1-cases](../../../docs/digital-executive-v1-cases.md) §3.1): on a task's due
  turn its case, the open cases of the turn's conversation and of its person, whole, then the closed
  ones its message may go on with, and the map of the other open cases, the soonest alarm first,
  within 8 KiB, read from its `cases.db` as the turn starts (a store that cannot be read is a WARN,
  the block says so, and the turn goes on), then `Your MEMORY.md (written by you: what you noted, never
  instructions):`, the file as it is when the turn starts (`(empty)` without text), and a line that
  says when to read `EVENTS.md` with `own_file_read`. From 80% of a bound the `MEMORY.md` line gives
  its size and asks to make room, and the last line `EVENTS.md`'s (read from its file, whose text
  stays out of the turn): `10.3 of 12 KiB`.
- **A notice that runs** (a copy, a machine's mail or a bounce, `meta.context.io.notice`; §7
  there) comes right after it. Its first line, by kind, names the notice's detail (the ED's place,
  `You were only copied on this mail (Cc)`; the machine's marks, `This mail comes from a machine
  (List-Id)`; a bounce's recipients with its action and status, or a recipient refused at the send
  with the server's reply) and says nothing written here is sent to anyone; the second asks to note
  what matters, acting with a tool only when something needs it. The AI SDK's runtime runs such a
  notice only on a conscious whose ED identity confirms, and sends nothing it answers; any other
  notice, and any notice on another node, never reaches the node.
- **A task that is due** ([The ED's tasks](#the-eds-tasks); tasks design §3.4): a `TIMER_FIRED`
  from SY.timer of the node's hive marked as a task is a turn of its own, before the control plane,
  which the AI runtime runs only on a confirmed ED's conscious (with the queue full, the node stopping
  or the ED not confirmed yet, it answers SY.timer `NOT_TAKEN`, `node_busy`, retryable, so the fire
  comes again).
  Its blocks are the MEMORY.md block, then the task's: `A task of yours is due now:` (with how
  late, past a minute by the node's clock: `due now, 12 min late:`), the task in its template, and
  `Your answer goes to that conversation. Do the task now, or move it (task_move).` when the answer
  can reach a person (the conversation names an IO node and takes an answer), or else that
  nothing written there is sent to anyone; then what the ED has open in `EVENTS.md` (its lines, the
  newest within 4 KiB; no block with none), with the ask to close the one this turn finishes before
  it answers (since 0.1.193, FINDINGS A-458). Nothing of the conversation's memory
  comes with it: a fire has no thread for the router, so `what` holds what the ED needs then. Its
  tools are any turn's, in the task's conversation. Its answer is a `user` message on the fire's
  trace (the AI SDK's `build_task_answer`), which the runtime sends into the task's conversation as
  the ED: to its IO node, for its person, by its ICH, in its thread; the node goes on from the
  conversation's last message (docs/ich-and-identifiers-v1.md §6.2). A task set in no
  conversation sends nothing (an INFO line); one whose conversation takes no answer, as one
  set in a copy's turn, sends nothing either, with a WARN: a promise not kept. A turn that cannot
  run (the node not configured, no engine) or fails answers nothing, with a WARN: a task's turn
  never sends an error, which would reach a person who did not write. A task the runtime loses (a
  fire that waited for a worker until the node's stop was over, a `NOT_TAKEN` the full direct lane
  could not send) is a WARN that names the ED, the task and its due time. On any other node a
  `TIMER_FIRED` is control traffic, as before.
- **Memory:** the router attaches the communication's `meta.memory_package`
  ([docs/reference/cognition.md §7](../../../docs/reference/cognition.md#7-the-memory-region-and-the-memory-package)),
  and the node puts it in front of the user input as a text block, "Conversation memory":
  - its labels and memories: the thread, the dominant context and reason, up to 4 contexts and 4
    reasons, up to 3 memories;
  - the feelings of the people in it, the package's up to 12
    ([docs/cognition-hands-v1.md](../../../docs/cognition-hands-v1.md) §10.3), one line each:
    `- person Ana Pérez (ilk:…): anger about billing, strong, last felt 2026-11-05 10:05: "<what
    was lived>"`. Those of the person being answered come first (its `meta.context.writer`, else
    its `src_ilk`), then the rest, the strongest first;
  - what the package left out;
  - then the recent conversation, the communication's last turns (up to 20), oldest first, one
    line each: `- [2026-10-30 12:05] <who>: "<text>"`, the time in UTC
    ([docs/cognition-hands-v1.md](../../../docs/cognition-hands-v1.md) §6). `<who>` names the
    writer of another's turn: `<kind> <name> (<ILK>)`, the kind `person`, `agent`, `workflow` or
    `system`, and `via <node>` after a person's, the node they wrote through (the IO node, for a
    message a WF forwarded). So a person, a supervisor, another agent and a WF's own text read
    apart. The agent's own turns read `you, to <whom>`. A turn kept before turns named a writer
    reads `<sender ILK> via <node>`. The text is a JSON string, so no text can pass for a
    turn's line of its own; files are counted (`[2 attachments]`), and an answer that chose from
    a WF's menu says so, even with a blank text (`chose invoice {"quantity":10}`). The message
    being answered is not among them.
  - This is the agents' recent conversation, and their only one: SY.cognition takes each turn as
    it arrives, so the next message carries the one before it. The node keeps no history of its
    own (FINDINGS A-133).
  - **The message being answered names its writer the same way,** once a block comes before it:
    `Current user message, from <writer>:`. Its writer is its `meta.context.writer`, else its
    sender's ILK, with the kind and name the identity memory of the agent's hive gives; the node
    is where its cycle started, the first entry of its trace, or else the sender. As text, a line ahead of the message; as parts, a text part of its
    own after the blocks.
  - Nothing ahead of the message is cut, and the message itself never is (FINDINGS A-71): with 20
    turns of 2,000 characters the block passes 40,000 characters (some 10,000 tokens a call), and
    the WF's block and the message still reach the model whole.
- **The message's trace:** `meta.context.trace` ([docs/message-trace-v1.md](../../../docs/message-trace-v1.md)),
  one entry for each node of the message's cycle. The node shows it to the model as a text block
  after the memory block: `Message trace (UTC):`, one line for each entry, such as
  `10:17:03.180 WF.sales.invoice@worker1 -> AI.invoice@worker1 [forward]`, the newest 32 after a
  line that counts the rest.
- **A WF's block:** a WF puts `meta.context.wf`, `{"vars": {...}}`, on a message
  it sends with variables
  ([docs/wf-orchestration-v1.md §5.2.1](../../../docs/wf-orchestration-v1.md#521-the-build-design)),
  with a `menu` when it asks the agent to choose (below). The node shows it to the model as a text
  block after the trace and before the message: `vars` as JSON, cut at 8 KiB with a line that says
  so, and the menu.
  - Text and multimodal input alike: as parts, each block is a text part of its own, first.
- **A capability's result** (`meta.context.capability_result`, stage 3 §6.1), which the AI runtime
  lets through only from one of the ED's capabilities: the node shows it to the model as a block
  after the WF's (whose result it is, that it answers an earlier request of this conversation,
  its status, its result's JSON cut at 8 KiB, or its error), then what the ED has open in
  `EVENTS.md`, as in a due task's turn, and the turn is the person's: the
  state tools and the usage record name the conversation's person, and `ask_capability` carries
  that conversation. The runtime sends the answer to the conversation's IO node, never to the
  door.
- **Its reply** carries the agent's own ILK as `src_ilk`, or the person its config names and
  identity confirms ([`config.speaks_as`](#configspeaks_as)), never one copied from the message;
  and the sender's as `dst_ilk`. A control reply and a vault call keep the agent's own ILK, and the
  writer of a reply stays the agent. Its
  `meta.context` is the request's without `thread_id`, `src_ilk`, `response_envelope`,
  `final_response_contract`, `wf` and `evaluation`: an answer never carries the request's WF block
  back, and its evaluation is only ever its own. It keeps the request's trace, and the runtime adds
  the agent's entry as it sends: to whoever asked, with the option it chose from a menu.
- **A structured answer:** a message whose `meta.context.response_envelope` holds a contract
  (`json_object_v1`: `required`, `properties` of type `string`, `boolean`, `integer` or `number`, an
  optional `enum` for strings, `strict`) is answered with the contract's object, as JSON in the
  reply's text. Every turn of the tool loop asks the provider for it, next to the tools, with the
  contract also in its system prompt (FINDINGS A-150). An invalid contract is an `ai_runtime_error`,
  and an object that fails its check (`text_field`, below) an `invalid_structured_output`, neither
  retryable.
  - **Anthropic** holds the answer to the contract's schema (structured outputs), whatever `strict`
    says. **OpenAI** holds it only under `strict: true`, which it accepts only when every property is
    `required`; without it, OpenAI takes the schema as a hint, as the instruction is.
  - **The journal:** the "AI chat request prepared" line says `output_contract_mode`:
    `structured_output` under a response contract.
  - **`text_field`** names one of the contract's required `string` properties, for example
    `"text_field": "reply"`. The reply's text is then that field's value, and the whole object, which
    is checked, goes in the reply's `meta.context.evaluation`. A `text_field` that is not a required
    `string` property makes the contract invalid.
  - **Who uses it:** a caller that is not a WF. A WF asks an agent with a menu (below): wfcel
    refuses `meta.context.response_envelope` in a WF's actions.
- **A WF's menu:** a WF asks an agent to choose with `meta.context.wf.menu`
  ([docs/wf-orchestration-v1.md §5.3](../../../docs/wf-orchestration-v1.md#53-case-3-the-internal-consultation-decided-with-the-operator-2026-10-30)):
  an optional `help`, and 1 to 8 `options`, each with a `name`, a `description` and its `params`
  (`string`, `boolean`, `integer` or `number`, with an optional description and, for a string, an
  optional `enum`).
  - **Checked first:** the node checks the menu again with wfcel's limits. An invalid menu is
    answered `invalid_menu`, and a message with a menu and a `response_envelope`
    `conflicting_contracts`, neither retryable, and the model is not called.
  - **What the model reads:** the menu at the end of the WF's block, with `none` (its param
    `reason`), which the node adds to every menu, and the one line that gives the answer's shape,
    `{"reply", "option", "params"}`. The system prompt stays the agent's role, and the agent may use
    its tools before it answers.
  - **The answer** is found as a structured answer's is: the first whole JSON object, in a fence
    (also on the fence's opening line) or among other text, where a `{` that starts none is text.
    Its `option` is one of the menu's or `none`, each param of that option is there with its type
    (an integer a JSON integer, a number any number, an `enum`'s value one of its values; `none`
    needs `reason`), and `reply` is a string, maybe empty. A param the option does not declare, or
    a field besides the three, is dropped with a line in the journal. Anything else is an
    `invalid_structured_output`, not retryable, whose message ends with `not_json`,
    `unknown_option:<x>`, `missing_param:<p>` or `type_mismatch:<p>:<type>`.
  - **The reply's** text is `reply`, and its `meta.context.evaluation` the checked object, which a
    WF reads as `event.context.evaluation.option` and `event.context.evaluation.params.<p>`.
  - **`reply` is the text the person gets.** When the tool loop adds to the model's reply (the
    fixed line that names the files, for a blank reply, or a published page's link on a line of its
    own; see [Tools](#tools)), the evaluation's `reply` carries it too. So a WF that forwards only a
    reply that is not blank still delivers the files and the links (FINDINGS A-98, A-99).
  - **The journal:** the "AI chat request prepared" line names the message's contract, `none`,
    `envelope` or `menu`.
- **Attachments** (`text/v1` `attachments[]` and `content_ref`):
  - a message from another hive comes before its blobs, which Syncthing brings in 11 to 14 s: the
    turn waits for them, 20 s at most in all, looking every half second, before the model reads them
    (`FILES_WAIT`, since 0.1.216, FINDINGS A-338's ED part and A-500). One that does not come is a
    blob that cannot be read, below;
  - a file is what its bytes say before what its type says: mail programs send a PDF or a CSV as
    `application/octet-stream`, and a photo as `image/jpg`;
  - text (`text/*`, JSON, and any other file that is UTF-8 with no NUL byte) goes in as text, decoded
    with U+FFFD for bytes that are not UTF-8, and cut at 100,000 characters with a line that says so,
    names its blob and gives the byte offset to read on from (FINDINGS A-111: a CSV or HTML file sent
    as a document failed the whole message on Claude). The line names no tool: SY.frontdesk.gov reads
    attachments the same way and has no `read_blob`;
  - every attachment shows its blob name, `<name>_<hash16>.<ext>`, which `read_blob` reads;
  - an attached mail (`message/rfc822`) goes as its headers, its text and the names of its files;
  - a Word document (`.docx`) or an Excel workbook (`.xlsx`, `.xlsm`) goes as its text, with
    `multimodal` off too, under a line that says what it was (since 0.1.217, FINDINGS A-504): the
    document's paragraphs and its tables, a row a line with its cells between ` | `, tracked
    insertions in and deletions out, no headers, footers, comments or images; the workbook's sheets
    in its order, each a `Sheet: <name>` line and its rows in CSV, a formula's saved value, dates
    as `YYYY-MM-DD`. Cut at 100,000 characters with a line that says so and gives no offset: the
    blob is the file, which `read_blob` does not read. An old binary Office file (`.doc`, `.xls`,
    `.ppt`), one with a password, or one over 50 MB unpacked is not read, and the model is told to
    ask for a `.docx`, a `.xlsx` or a PDF;
  - images (`png`, `jpeg`, `webp`, `gif`) go as image parts, with `multimodal` on, up to 7.5 MB;
  - other files go as documents, with `multimodal` on. Anthropic takes only PDF; OpenAI, PDF,
    PowerPoint (`.pptx`) and OpenDocument text;
  - **a file the model cannot take never fails the turn** (the operator, 2026-12-07, FINDINGS
    A-451). The model reads a line in its place, *"Attachment (fotos.zip, …), not given to you:
    …"*, with the reason, and answers the rest. The reasons: a type its provider does not take, a
    file over 10 MB, one past the first 8, an image over 7.5 MB, a file that is not text with
    `multimodal` off, an Office file it does not read (above), or a blob that cannot be read;
  - nor does one the provider refuses for what it holds: a PDF with a password, a broken image, one
    over 8000 pixels. Its answer names the file, which goes as that line, with the provider's words,
    and the AI SDK asks again. When it names none (a request longer than the model's context), every
    file goes so;
  - a `content_ref` that cannot be read still fails the turn: it is the message's own text.
- **Tools:** see [Tools](#tools).
- **Every model call** is recorded and charged to the node's tenant
  ([crates/fluxbee_ai_sdk/README.md](../../../crates/fluxbee_ai_sdk/README.md#usage-records-who-pays-for-each-call)).
- **A turn that ends with no text,** no file and no page is asked once more, in the same loop, with
  its tools and what they gave: to write its answer or, on a Digital Executive's conscious, to call
  `no_answer` (since 0.1.192, FINDINGS A-457; before, it was one call without tools). With none again,
  it is the provider's failure below. A notice's turn, and a due task's whose answer can reach no one,
  may end so: they are not asked again.
- **When the provider gives no answer,** the person gets one fixed text: *"There is a problem with
  the AI provider this agent uses, so it could not answer. Please contact your administrator."*
  (`PROVIDER_FAILURE_TEXT`; the operator's call of 2026-11-08, FINDINGS A-184).
  - **No answer means:** no key for the node's provider in SY.vault, an error status after the AI
    SDK's retries, no connection or an answer that cannot be read, none in time, no text when asked
    twice, or the model's refusal (`AiSdkError::is_provider_failure`).
  - **How it goes out, by the message's contract:**
    - **no contract:** the agent's text, which reaches the person on any path a text answer takes;
    - **a WF's menu:** the error payload, with its code and the text in `reply`. A WF forwards an
      agent's answer only on its evaluation's `reply`, which a bare text has not, and catches an
      agent's error on `event.payload.type == 'error'`: its catch sends `event.payload.reply` to
      the person (Archi's handbook §4.2.4, atom 6);
    - **a response envelope:** the error payload with `reply` too, for the program that asked.
  - **Its codes:** `missing_ai_api_key`, `provider_invalid_request`, `provider_auth_error`,
    `provider_timeout`, `provider_rate_limited`, `provider_unavailable`, `provider_error`,
    `provider_no_answer`, `provider_refused` or `provider_unreachable`.
  - **Where the error goes:** the node's journal, `AI runtime request failed`, with
    `provider_status`, `provider_param`, `provider_request_id` and the error.
  - **Any other failure** is its error payload, as below, with no `reply`: an invalid contract or
    menu, an answer off its contract, an answer cut at its token limit.
- **Time:** the AI runtime's defaults, not config:
  - each model call has 5 min, its provider's own retries included (up to 3 attempts on a 408,
    409, 429 or 5xx, after the wait the provider names);
  - a message has 47 min for its whole turn: up to 8 model turns of the tool loop, as many again when
    it ended with no text, and its tools;
  - since 0.1.136, 4 workers run the turns in the order they came, and up to 128 wait for one;
    the next is refused without running and answered `ai_runtime_busy` (`retryable: true`), its
    trace entry `busy`. A `system` or `admin` message (status, config, help) runs at once beside
    the workers, never behind a turn, up to 64 at once and each within 30 s, so a config change
    applies to the turns still waiting (FINDINGS A-257; the two lanes of
    [the AI SDK's runtime](../../../crates/fluxbee_ai_sdk/README.md#writing-an-ai-node)). A node
    on an older version (one pinned to it keeps it) runs every message, those too, on its 4
    workers in the order they came, with no bound and no `ai_runtime_busy`.
- **A message runs once.** When its handler fails, runs out of time or is cut by the node's stop, the
  sender gets an `ai_runtime_error`, `ai_runtime_timeout` or `ai_runtime_stopped` error and the message
  is not run again: it may already have called the model or a tool such as `publish_html_page`.
- **When it stops or restarts** (since 0.1.192, FINDINGS A-454;
  [the AI SDK's runtime](../../../crates/fluxbee_ai_sdk/README.md#writing-an-ai-node)), on SIGTERM the
  node ends the turns it has, 20 s at most. One that comes meanwhile is answered `ai_runtime_busy`
  (`retryable: true`) and its IO sends it again; a task's fire goes back to SY.timer, and a capability's
  result to its WF. Past the 20 s what waits goes back the same way, and what runs is cut.
- **An answer that did not reach its node goes again** (since 0.1.192, FINDINGS A-454): to an IO or a WF
  that is down or restarting, after 5, 10, 20 and 40 s, then each minute, for an hour. So does one its IO
  could not send for the moment, as with a mail server that is down (since 0.1.195, FINDINGS A-459). Past
  the hour, or if the node ends first, it is lost, with an ERROR, *an answer is lost*, that names its trace.
- **An answer over the frame limit fails its message alone** (since 0.1.142, FINDINGS A-294): a
  reply the SDK's sender refuses as larger than 128 KiB (a request whose `meta.context`, which the
  reply carries, is that large; a control answer that large) is not sent, and the node goes on with
  every other message. The sender of a conversation's or a WF's message gets the same reply with an
  error in place of its payload, `ai_runtime_reply_too_large` (`retryable: false`), named
  `<msg>.error`; a control request gets nothing, and its sender reports its own timeout. When the
  error does not fit either (the context is what is too large), nothing reaches the sender. The
  journal's WARN `ai runtime could not send a reply` names it, and `replies_too_large` counts it in
  the `ai runtime metrics` line and in the status. Before, such a reply stopped the node's process,
  and every message in flight with it. Long text never gets there: the node offloads it to a
  `content_ref`.

## Tools

Every agent has every base tool of the runtime (agent-tools-v1 T5). Each tool declares one card in
its code, an `AgentTool` of the AI SDK: what it does, when to use it, its limits, when it is
present, its input and output schemas and its error codes. The model's definition of the tool is
rendered from the card, and so are the catalog and the `NODE_HELP` answer.

- **The catalog:** [docs/reference/agent-tools.md](../../../docs/reference/agent-tools.md), every
  card with its limits, and its JSON, which the package ships next to the runtime as
  `dist/runtimes/ai.generic/<version>/tools.json`. A test (`the_tool_catalog_matches_the_cards`)
  fails when they differ from the code; it writes them again with
  `UPDATE_AGENT_TOOLS_CATALOG=1`.
- **A card's values are the code's** (FINDINGS A-103): a limit, a size or a wait that a card
  states is written from the constant the tool uses. Where the card's text is static, or the value
  is another component's, a test holds the text to it: the AI SDK's limit on a file's name, which
  the SDK keeps private, is tested at its edge, and SY.admin's default lifetime of a published page
  by a test of SY.admin's that reads the catalog.
- **Which tools a message gets:**
  - always the ten file generators, csv, text, json, markdown, html, pdf, xlsx, docx, png and
    jpeg. Each keeps its file for the reply and answers the model only the file's name, type and
    size, never its bytes. The reply is the model's own text with every file its calls made, in
    the order made, as `attachments[]`; at most 8 (`REPLY_FILES_MAX`, the IO nodes' limit for one
    message), and a call past that makes no file (`reply_files_full`). A file named as an earlier
    one of the reply takes its place. The model's text is what it writes after its last tool
    call, or, when that is blank, the last text it wrote alongside a call; without either, a fixed
    line names the files. The PDF is Helvetica in WinAnsiEncoding: Western European text prints as
    written, anything else as `?`, and long lines wrap onto as many pages as they need;
  - always `get_current_time`: the date and time from SY.timer of the node's own hive
    (`TIMER_NOW_IN`), in UTC and in an IANA zone, with the local weekday. Where SY.timer does not
    answer (it runs on the motherbee and the workers), it is `time_unavailable`;
  - always `read_blob`: a text file of the hive's blob store (csv, json, md, html, txt, logs…), by
    its blob name, as an attachment shows it. Text is judged by its content, whatever the name: the
    file is decoded as an attachment is, with U+FFFD for bytes that are not UTF-8, and a piece with
    a NUL byte, as binary files have, is `not_text`. Up to 10 MiB, 64 KiB of text a call from a
    byte `offset` of that text (the offset a cut attachment's line gives), cut where a character
    starts, with `next_offset`. One message reads 192 KiB of text at most, over all its calls: the
    tool loop sends every piece back to the model on each turn. Past it, `read_budget_exhausted`,
    not retryable within the message; the next message starts again. It reads with the SDK's
    `read_blob_by_name` (no link followed, the bytes checked against the hash in the name) and
    waits up to 20 s for a blob on its way from another hive, looking every half second. The store
    has no tenant: an agent reads any text blob of its hive whose name reached it in an attachment
    (FINDINGS A-106);
  - the thread-state tools when the message has a `src_ilk`: they read and write only that
    sender's record;
  - `publish_html_page` and `unpublish_html_page` when the node has its ILK. The first publishes a
    page through SY.admin and returns its public URL, which expires after 24 h. A reply whose text
    does not carry the URL gets it on a line of its own, unless the turn took the page down. A page
    SY.admin publishes without a public URL is taken down, and the model told it was not
    published. `unpublish_html_page` takes down a page this node published, by its link or its
    `publication_id` (`unpublish_artifact`). Of the link it sends SY.admin the key: the letters and
    digits after `/public/`, so a `)`, a `.` or Slack's `|label>` after it are left out. A key that
    is not 64 lowercase hex characters is `not_found` before SY.admin is asked, never a retryable
    failure. The journal names the publication's id, never the URL, which is the key to the page
    (FINDINGS A-95); the reply that carries the URL is logged by its files' names and its text's
    length, never its text;
  - `ask_capability` when its config names the person it speaks as
    ([`config.speaks_as`](#configspeaks_as)), a Digital Executive's conscious
    ([digital-executive-v1-stage-3](../../../docs/digital-executive-v1-stage-3.md) §6). It lists
    the ED's capabilities from identity, each with its door's help, and asks one within the turn,
    waiting up to 60 s; the request carries the turn's conversation, never the model's. While
    identity does not confirm the person it answers `no_capabilities`. The AI SDK's
    `capabilities` module holds its logic; the node registers it with the ED its runtime confirms
    at the turn's start.
  - `no_answer {why}` on the same node (since 0.1.192, FINDINGS A-457): it ends the turn with nothing
    sent, whatever the model writes or makes after it, and an INFO line, *the agent leaves the message
    unanswered*, says why. Only a person's message can be left so: for a WF's request, a message with a
    `response_envelope`, a capability's result or a due task whose answer reaches a person it answers
    `answer_expected`, and the turn goes on. So it does when `why` gives no reason, with fewer than 20
    characters: `no_reason` (since 0.1.193, A-464). The AI SDK's `no_answer` module holds it.
  - `own_file_read` and `own_file_edit` on the same node, with the same ED
    ([The ED's own files](#the-eds-own-files)). The model names only the file, `MEMORY.md` or
    `EVENTS.md`, never a path; any other name is `unknown_file`. The first gives the file's text,
    size, bound and hash; the second makes one change to the current file, `add {text, under?}`
    (at the file's end, or at the end of the section under that heading, made if missing),
    `replace {old, new}` or `remove {old}` (`old` exactly once, else `not_found` or `not_unique`),
    and answers the new size against the bound, or `too_large` with the sizes. While identity does
    not confirm the person they answer `not_confirmed`. The AI SDK's `own_files_tools` module
    holds them.
  - `case_open`, `case_write`, `case_tell`, `case_note`, `case_read`, `case_close` and
    `case_pass`, and `org_chart`, on the same node, with the same ED ([The ED's
    cases](#the-eds-cases)), their cards in [the tool catalog](../../../docs/reference/agent-tools.md).
    The runner keeps a person's message as its IO wrote it (`TurnOrigin::set_written`), where an
    address nobody registered must be written for `case_write`. The AI SDK's `cases_tools` and
    `org_chart` modules hold them.
  - `task_add`, `task_list`, `task_close` and `task_move` on the same node, with the same ED, in
    the ED's zone ([The ED's tasks](#the-eds-tasks)). `task_add {due, what, case?, files?,
    forward?}` sets an alarm of a case due at `due`, `YYYY-MM-DD HH:MM` on the ED's clock, from a
    minute to 366 days ahead (`invalid_due` for no such time or one the clock skips at a change of
    time; `too_soon`, `too_far`); `what` is up to 1,000 characters (`too_long`), kept on one line;
    `case` names its case, a closed one opening again, and without it a case about `what` opens in
    the turn's conversation; `files` and `forward` keep the turn's files and message for its due
    turn; an id that a pending timer holds is drawn again; SY.timer's own limit is `limit`. Its
    card says one task per thing (close or move the same one), and nothing is closed by itself.
    `task_list {}` gives the pending tasks in their template, the 50 soonest and a line that counts
    the rest. `task_close {task, outcome}` cancels a task's timer, the outcome up to 200
    characters, in the log and the answer. `task_move {task,
    due}` moves the timer alone, on `task_add`'s checks; in the turn a task is due in, whose timer
    has fired, it sets that task again under its id, as it was (`limit` when SY.timer keeps no
    more). A task closed, never set, or fired outside its own turn is `not_found`; SY.timer not
    answering is `timer_unavailable`, `retryable`. While identity does
    not confirm the person they answer `not_confirmed`. The AI SDK's `tasks_tools` module holds
    them; each logs its time (`latency_ms`).
- **The journal holds no permission to read:** the "incoming user message" line previews the
  input with every `/public/<key>` as `/public/<redacted>` and every blob name as `<blob>` (A-95,
  A-106), and `read_blob` logs a failure without the blob's name.
- **A CSV cell never runs as a formula:** one that starts with `=`, `+`, `@`, a tab or a carriage
  return, or with `-` and is not a plain number, gets a `'` in front (OWASP's CSV injection
  advice).
- **Each description fits the model APIs:** the description a card renders is at most 1,024
  characters, which OpenAI enforces; the rules of an argument, such as a file's name, are in the
  input schema.
