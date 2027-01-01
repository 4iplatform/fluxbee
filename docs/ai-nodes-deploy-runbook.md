# AI nodes runbook (`ai.generic`)

## 1) The model

- **`ai.generic` is the only AI runtime.** The `.deb` bakes it
  (`/var/lib/fluxbee/dist/runtimes/ai.generic/<version>`), and every install registers that version as
  `current`.
- **An AI node (`AI.<name>@<hive>`) is an instance of `ai.generic`:**
  - `run_node` creates it, for a tenant;
  - `CONFIG_SET` gives it its behavior;
  - `set_ilk_definition` on its ILK gives it its role, skills, handbooks and personality.
- **No instance starts with the base install.** Instances are created for something concrete; test
  ones are ephemeral and do not stay in the base.
- **`SY.frontdesk.gov` is not a runtime** and is not deployed with this runbook. It is a core system
  node (`sy-frontdesk-gov.service`), updated with the `.deb`.

Variables used in the examples:

```bash
BASE="http://127.0.0.1:8080"           # SY.admin on the motherbee
HIVE_ID="motherbee"                    # the node's hive: motherbee or worker1
NODE="AI.sales@motherbee"
TENANT_ID="tnt:<uuid>"                 # the tenant the node works for
```

SY.vault and the identity writes live on the motherbee, so their calls below always use
`/hives/motherbee/...`, wherever the node runs.

---

## 2) Prerequisite: the provider's key

- **The provider is the node's** (agent-tools-v1 T8): `behavior.provider`, `openai` or `anthropic`
  (step 4). Without it, the node uses the installation's: `ai.default_provider` in the installation
  file (`/var/lib/fluxbee/dist/installation/installation.json`, the same on every hive; the hive's
  own hive.yaml only while its hive holds no file), or `openai` when there is no `ai`, read on each
  request. One
  node may run on Claude and another on OpenAI; `CONFIG_GET` shows the one in effect in
  `ai_provider`.
- **So is the model** (FINDINGS A-104): `behavior.model`, or else the installation's model for the
  node's provider, `ai.providers.<provider>.model`, read on each request too (`gpt-5.5` for OpenAI
  when there is no `ai`). `CONFIG_GET` shows it in `ai_model`. With neither, every message
  fails with `missing_ai_model`, which names both settings.
- **The node reads its key on every request,** from SY.vault, by its provider's `resource_type`
  (`openai` or `anthropic`), only in its own tenant:
  - a key the node owns;
  - else a key assigned to it;
  - else the tenant's general key (no owner, no assigned node).

  The key's name does not matter.
- **A tenant's general key** is loaded once with that tenant's `tenant_id` and no owner:

  ```bash
  curl -sS -X POST "$BASE/hives/motherbee/vault/secrets" -H 'content-type: application/json' \
    -d '{"key":"ai:openai:general","value":{"api_key":"sk-..."},"metadata":{"tenant_id":"'"$TENANT_ID"'","resource_type":"openai"}}'
  ```

- **The root tenant's key is the core's.** A key loaded without `metadata.tenant_id` goes to the root
  tenant. That one is read by SY.architect, SY.admin's executor, SY.cognition and SY.frontdesk.gov,
  never by a tenant's AI node (`docs/ilk-tenant-model-v1.md` §2.2).
- **SY.vault hands out a tenant's key only while the tenant is active.**
- **The node names no key.** A config with `behavior.vault_key` is refused.
- **Without a usable key**, the node answers each person with the fixed text of a provider that
  gives no answer, and a WF's menu or a response envelope with a `missing_ai_api_key` error whose
  `reply` is that text; its journal says `missing AI api key for <provider>`.

---

## 3) Create a node

```bash
curl -sS -X POST "$BASE/hives/$HIVE_ID/nodes" -H 'content-type: application/json' \
  -d '{"node_name":"'"$NODE"'","runtime":"ai.generic","runtime_version":"current","tenant_id":"'"$TENANT_ID"'"}'
```

- **`tenant_id` goes at the top level.**
  - Without a tenant the spawn fails (`IDENTITY_REGISTER_FAILED`).
  - A `config.tenant_id` that names another tenant is refused (`INVALID_REQUEST`); the same one, or
    none, is fine.
  - The tenant must be active (`TENANT_NOT_ACTIVE` otherwise).
  - It must not be the root tenant (`TENANT_ROOT_NOT_ALLOWED`).
- **The orchestrator registers the node's ILK** (an `agent` ILK) and launches the node with
  `FLUXBEE_NODE_ILK_ID` and `FLUXBEE_NODE_TENANT_ID`. To find it later, list
  `GET $BASE/hives/motherbee/identity/ilks` and take the entry whose `node_name` is the node.
- **The node starts UNCONFIGURED** and answers `node_not_configured` until it gets its `CONFIG_SET`.
  `run_node` also takes a `config`, the same object `CONFIG_SET` takes; with it the node starts
  configured.

---

## 4) Configure it (`CONFIG_SET`)

1. `POST .../nodes/<node>/control/config-get` and read `payload.response.config_version`.
2. `POST .../nodes/<node>/control/config-set` with `config_version + 1`.

```bash
CURRENT=$(curl -sS -X POST "$BASE/hives/$HIVE_ID/nodes/$NODE/control/config-get" \
  -H 'content-type: application/json' -d '{}' | jq -r '.payload.response.config_version')

curl -sS -X POST "$BASE/hives/$HIVE_ID/nodes/$NODE/control/config-set" \
  -H 'content-type: application/json' -d @- <<EOF
{
  "node_name": "$NODE",
  "subsystem": "ai_node",
  "schema_version": 1,
  "config_version": $((CURRENT + 1)),
  "apply_mode": "replace",
  "config": {
    "behavior": {
      "kind": "ai_chat",
      "model_settings": { "max_output_tokens": 1024 }
    }
  }
}
EOF
```

- **The minimum for an `ai_chat` node** is `behavior.kind`: the node then runs on the hive's
  provider and model (step 2). Name a provider or a model only when the node needs its own.
- **The config fields:**
  - `behavior.kind`: `ai_chat`, or `echo` (no model call; for tests);
  - `behavior.provider`: `openai` or `anthropic`; without it, the hive's (step 2);
  - `behavior.model`: without it, the hive's for the node's provider (step 2). A model must belong
    to the node's provider;
  - `behavior.model_settings`: `max_output_tokens`. An answer cut at that limit is a
    `provider_output_truncated` error. Without it, a node on Anthropic asks for 8,192 tokens at
    the most (4,096 until 0.1.241);
  - `behavior.base_url`: it needs `behavior.provider`, and it must be `https` on that provider's
    host (`api.openai.com` or `api.anthropic.com`);
  - `behavior.multimodal`: `true` by default;
  - `speaks_as`, at the top level: the `ilk:<uuid>` of the person the agent speaks as, a Digital
    Executive's, for its conscious; SY.deploy writes it. The node's solution replies carry that
    person as `src_ilk` while identity confirms it (the node's ILK works for the person as its
    `conscious`), its own ILK otherwise; its status's `extensions.speaks_as` says which and why. It
    is read at start: a change takes effect at the next start
    ([digital-executive-v1-stage-2](digital-executive-v1-stage-2.md) §6.1). A node started with it
    keeps its ED's own files, `MEMORY.md` and `EVENTS.md`, beside this `config.json`;
    `CONFIG_GET` shows them as `own_files`, never as config
    ([digital-executive-v1-memory](digital-executive-v1-memory.md)).

  Each field is described in `nodes/ai/ai-generic/README.md`.
- **Leave `temperature` out:** current models reject it (gpt-5.5, Claude 5; FINDINGS A-69).
- **The prompt is not config.** It is the agent ILK's definition (step 5). Until the node has one, it
  runs a fixed "unconfigured" prompt.
- **There is one config:** `config.json` in the node's directory
  (`/var/lib/fluxbee/nodes/AI/<node@hive>/config.json`).
  - `CONFIG_SET` validates it, applies it without a restart, and writes it.
  - `PUT .../nodes/<node>/config` only writes it; the node reads it at its next start.
  - A `CONFIG_SET` with the current `config_version` changes nothing; a lower one is refused
    (`stale_config_version`).
- **`CONFIG_SET` refuses:**
  - secrets: `config.secrets.*`, `behavior.api_key`, `behavior.api_key_env`, `behavior.openai`;
  - `behavior.vault_key`;
  - a `behavior.base_url` without `behavior.provider`, or on the other provider's host;
  - cognitive assets (`config.assets`), which go through `set_ilk_definition`;
  - `runtime.immediate_memory`: ai.generic no longer keeps a memory of its own. It kept that one
    per sender, which mixed customers in a WF's consultation; an agent's memory is cognition's
    package, per conversation (FINDINGS A-133). Every `config.json` a `CONFIG_SET` wrote before its
    removal has it: such a node boots FAILED_CONFIG until a `CONFIG_SET` without it;
  - any unknown field under `behavior` or `runtime`, `behavior.instructions` included.
- **`runtime` has one part,** `runtime.cognitive_definition` (`poll_interval_secs`), which applies
  at the next start. Since 0.1.216 a `blob_root` is refused: the node's blob is the hive's, the SDK's
  root; the `null` the configs before carry is read (FINDINGS A-499).
- **When the provider gives no answer** (no key for it in SY.vault, an error status after the AI
  SDK's retries, no connection, none in time, no text when asked twice, or a refusal), the person
  gets one fixed text in English, that the agent's AI provider has a problem and to contact the
  administrator; the node's journal has the error, `AI runtime request failed`. A WF's menu or a
  response envelope gets the error payload instead, `missing_ai_api_key` for a missing key, with
  that text in `reply` for the WF's catch to send (FINDINGS A-184;
  [nodes/ai/ai-generic/README.md](../nodes/ai/ai-generic/README.md)).
- **Timeouts, workers and queue are the AI runtime's, not config:**
  - each model call has 5 min, its provider's own retries included;
  - a message has 47 min for its whole turn: up to 8 model turns of a tool loop, as many again when it
    ended with no text, and its tools;
  - since 0.1.136, 4 workers run the turns in the order they came, and up to 128 wait for one;
    the next is refused without running and answered `ai_runtime_busy` (`retryable: true`). A
    `system` or `admin` message (status, config, help) runs at once beside the workers, never
    behind a turn, up to 64 at once and each within 30 s (FINDINGS A-257;
    [the AI SDK's runtime](../crates/fluxbee_ai_sdk/README.md#writing-an-ai-node)). So a busy
    agent still answers `get_node_status` and `node_help` at once, and a config change applies to
    the turns still waiting.
  - since 0.1.192 a stop or a restart takes up to 20 s more, in which the agent ends the turns it has,
    and gives back what it does not run (FINDINGS A-454).
  - since 0.1.142 its status shows its saturation (FINDINGS A-290): `get_node_status` has
    `extensions.ai_runtime` (`state`, `serving` or `saturated`, the workers busy, the turns
    waiting, and what it turned away since it started), and a node that turned work away in the
    last 30 s (a turn refused `ai_runtime_busy`, a request dropped past its 64 places) reads
    `DEGRADED` with `last_error` `ai_runtime_saturated`, `HEALTHY` again 30 s after the last one.
    On 0.1.136 to 0.1.141 the status read `HEALTHY`, the saturation only in the journal
    (`turns_refused` in the `ai runtime metrics` line).
  - a node on an older version of `ai.generic` (one pinned to it keeps it: section 6, step 3) runs
    every message on its 4 workers in the order they came, with no bound and no
    `ai_runtime_busy`. While they are busy its status, config and help requests wait behind its
    turns: its status is the orchestrator's inference past 2 s
    (`health_source: ORCHESTRATOR_INFERRED`), `node_help` answers `help: null` past 3 s, and
    SY.admin answers a config request `TIMEOUT` past 25 s.
- **A message runs once.** When it fails or runs out of time, the sender gets an `ai_runtime_error` or
  `ai_runtime_timeout` error and the message is not run again: it may already have called the model
  or a tool such as `publish_html_page`.
- **An answer over the frame limit (128 KiB) fails its message alone** (since 0.1.142, FINDINGS
  A-294): the sender gets `ai_runtime_reply_too_large` in its place (nothing, for a control
  request, or when the request's own context is what is too large), and the node goes on. Before,
  it stopped the node's process and every message in flight; systemd started it again.

---

## 5) Give it its role (`set_ilk_definition`)

1. **Archi (SY.architect) writes the assets.** Each one is a role, skill, handbook or personality,
   stored as `blob://agent-assets/<sha256>.json`; Archi returns its hash. Archi does it with its
   asset tools, or with `POST /api/agent-assets` on its own HTTP API, as
   `scripts/agent_cognitive_definition_e2e.sh` does. Schema:
   `docs/identity-v2.1-agent-definition-addendum.md`.
2. **Find the node's ILK** (step 3).
3. **Apply the hashes:**

   ```bash
   ILK="ilk:<uuid>"
   curl -sS -X POST "$BASE/hives/motherbee/identity/ilks/$ILK/definition" \
     -H 'content-type: application/json' \
     -d '{"definition":{"role_hash":"<64 hex>","skill_hashes":["<64 hex>"],"handbook_hashes":[],"personality_hash":null}}'
   ```

   Up to 16 skills and 8 handbooks. `null` or `[]` clears a part.
4. **The node picks it up without a restart,** within `runtime.cognitive_definition.poll_interval_secs`
   (10 s by default). `CONFIG_GET` then shows `definition_state: "composed"`, or `"partial"` if an
   asset failed to load.

What the agent says:

- **With no hashes, when no asset loads, or while the node has not found its agent ILK,** the agent
  runs a fixed prompt and the model answers only `{"status": "unconfigured", ...}`. An ED's agent
  (its config names the person it speaks as) gives a person's message back instead, not run,
  `ai_runtime_busy` and `retryable`, with no model call, so its IO brings it again once the
  definition is there (since 0.1.197, FINDINGS A-472).
- **Once the agent has a definition, only a definite new one replaces it:** its ILK is there, is an
  agent, and every asset it names was read (an asset that is there but invalid, wrong hash or not a
  regular file, is left out). A poll that cannot read the identity SHM, does not find the ILK in it
  (a degraded identity replica) or misses an asset changes nothing: the agent keeps its definition,
  and `CONFIG_GET` shows why in `definition.last_poll_error`.
- **Its settings** (zone, country, region, default language) come from one source: the document of
  the person it speaks as, while identity confirms that person and the person has a document (read
  from `/var/lib/fluxbee/blob/people/`, which the Syncthing folder `fluxbee-dist-people` brings to
  every worker); its personality asset's `system_fields` otherwise. A new document is taken at the
  next poll, with no restart. `CONFIG_GET` says which in `definition.settings_source` (`document` or
  `asset`) and `definition.person_document_hash`
  ([digital-executive-v1-cloud-asks](digital-executive-v1-cloud-asks.md) §1.3).
- **Assets are read on the node's own hive** (`/var/lib/fluxbee/blob/agent-assets/`). Archi writes
  them on the motherbee, and the Syncthing folder `fluxbee-dist-agent-assets` (send-only on the
  motherbee, receive-only on every worker) brings them to every worker, about 10 to 20 s after they
  are written, while the ILK's new hashes arrive in about 1 s. Meanwhile an agent on a worker keeps
  its previous definition and takes the new one at the next poll after the assets arrive (10 s by
  default); one that starts before its assets arrive answers with the "unconfigured" prompt until
  then, or, an ED's, gives a person's messages back until then.

---

## 6) Update `ai.generic` without a new `.deb` (development)

The standard path: publish the runtime on the motherbee and update the node's hive. A node that
follows `current` then moves on its own; a restart through SY.admin moves it at once.

1. **Build and publish**, on the motherbee, from the repo:

   ```bash
   bash scripts/publish-ia-runtime.sh --runtime ai.generic --version 0.1.99 --set-current --sudo
   ```

   - It builds `ai_node_runner` (`--skip-build` publishes `target/release/ai_node_runner` as it is)
     into `/var/lib/fluxbee/dist/runtimes/ai.generic/0.1.99/`.
   - It writes every file of the version first: the binary, its `bin/start.sh` and `tools.json`,
     the tool catalog with the version in it (`docs/reference/agent-tools.json` of the checkout,
     or `--catalog <path>`), which `get_runtime` answers to Archi. The manifest goes last, so the
     orchestrator never moves a node onto a version that is not all there (FINDINGS A-110). A
     missing or unreadable input fails before anything is written.
   - `--set-current` makes it the version `current` points at.
   - It prints `manifest_version=` and `manifest_hash=`; the update takes both.
2. **Update the node's hive** (`POST /hives/{hive}/update`):

   ```bash
   curl -sS -X POST "$BASE/hives/$HIVE_ID/update" -H 'content-type: application/json' \
     -d '{"category":"runtime","manifest_version":<n>,"manifest_hash":"<hash>","runtime":"ai.generic","runtime_version":"0.1.99"}'
   ```

   - `runtime` and `runtime_version` limit the check to this runtime, so drift in another one does
     not block it.
   - `sync_pending` (HTTP 202) means the hive does not have the new manifest or files yet: Syncthing
     has not delivered them. Send the same request again.
   - On a worker, a scan on the motherbee announces them at once (a scan on the worker pulls
     nothing):

     ```bash
     curl -sS -X POST "$BASE/hives/motherbee/sync-hint" -H 'content-type: application/json' \
       -d '{"channel":"dist","folder_id":"fluxbee-dist-runtimes"}'
     ```

3. **The node moves.** The update restarts no node, but the orchestrator of the node's hive
   relaunches a node launched with `runtime_version: current` on the new version within a minute
   of the version's files reaching that hive: its journal has "running node follows 'current' and
   the pointer moved; relaunching it on the new version". A node pinned to a version of
   `ai.generic` keeps it. A config-only AI package (the ones Archi builds on `ai.generic`) runs
   `ai.generic`'s `current`, so it restarts onto every new `current` of `ai.generic`, pinned or
   not. To move the node at once, restart it through SY.admin
   (`POST /hives/{hive}/nodes/{node}/restart`):

   ```bash
   curl -sS -X POST "$BASE/hives/$HIVE_ID/nodes/$NODE/restart"
   ```

   - The restart recreates the node's unit at the version `current` now points at, for a node
     launched with `runtime_version: current`; a node pinned to a version keeps it. The answer's
     `version` is the one it runs, and `NODE_HELP` and the node's status report it too.
   - Until the new version's files, its binary included, are on the node's hive, the restart
     answers `RUNTIME_NOT_PRESENT` and leaves the node running: retry it.
   - It works on any hive: SY.admin sends it to the motherbee's orchestrator, which passes it to
     the node's hive.
   - Do not restart the unit with a local `systemctl`: that relaunches the binary the unit was
     created with.

### Rolling back to 0.1.86

0.1.87 lets a node leave `behavior.model` to the hive, and 0.1.86 requires it: a node whose
`config.json` has no `behavior.model` boots FAILED_CONFIG at 0.1.86. Before its restart at 0.1.86,
give it the model it runs on, which `CONFIG_GET` shows in `ai_model`, or send a `CONFIG_SET` with a
`behavior.model` after the restart.

**A new node** with the new version is a `run_node` (step 3).

**Removing a node** is a `kill_node` with `purge_instance`, the full teardown:

```bash
curl -sS -X DELETE "$BASE/hives/$HIVE_ID/nodes/$NODE" -H 'content-type: application/json' \
  -d '{"purge_instance":true}'
```

- Its instance directory and its `config.json` go.
- Its ILK goes too, so a new node with the same name gets a new ILK and needs its definition again
  (step 5).
- Without `purge_instance` the node only stops, and a `run_node` with its name answers
  `NODE_ALREADY_EXISTS`.

---

## 7) Attachments

**In:** `AI.*` reads `text/v1` `content_ref` and `attachments[]` through the AI SDK, up to 8
attachments of 10 MB each. A file's bytes say what it is before its type does.

| Attachment | Reaches the model as |
| --- | --- |
| text (`text/*`, JSON, any other file that is UTF-8 with no NUL byte) | text, with its blob name; cut at 100,000 characters with a line that names the blob and the byte offset to read on from, where `read_blob` reads on (FINDINGS A-111) |
| a mail (`message/rfc822`) | its headers, its text and the names of its files |
| an image (`png`, `jpeg`, `webp`, `gif`), with `multimodal` on, up to 7.5 MB | an image: OpenAI `input_image` with a data URL, Anthropic an `image` block |
| any other file, with `multimodal` on | a document: OpenAI `input_file` (`file_data` as a data URL, plus `filename`); Anthropic takes PDF only |
| one the model cannot take: its type, its size, past the first 8, not text with `multimodal` off, a blob that cannot be read | a line that names it and says why; the turn runs (FINDINGS A-451) |
| one the provider refuses for what it holds: a PDF with a password, a broken image | the same line, with the provider's words: the AI SDK asks again without it |

**Out:**

- **The reply carries `attachments[]`,** and IO.slack uploads them to Slack, one upload each.
  IO.wapp sends the text only, for now.
- **The runner's tools make the files:** csv, text, json, markdown, html, pdf, xlsx, docx, png, jpeg.
  - Every file the reply's tool calls make goes out with the model's own reply text, in the order
    made, up to 8, the IO nodes' limit for one message (`REPLY_FILES_MAX`). A call past that makes
    no file, and the model is told (`reply_files_full`).
  - The model gets back each file's name, type and size, never its bytes (FINDINGS A-98, A-99).
  - The PDF prints Western European text (Windows-1252), wraps long lines and takes as many pages
    as the text needs (FINDINGS A-97).
- **`publish_html_page`** publishes an HTML page with a public URL, through SY.admin. It exists only
  when the node has its ILK, and the link expires after 24 h; `unpublish_html_page` takes it down
  sooner.
- **Every tool, with its limits:** the tool catalog,
  [reference/agent-tools.md](reference/agent-tools.md), generated from the code. A running node
  answers the same cards to `NODE_HELP`.
