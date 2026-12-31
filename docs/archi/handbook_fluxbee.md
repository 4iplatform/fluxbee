# Fluxbee Pipeline Handbook

**Audience:** internal pipeline agents used by Archi: Designer, RealProgrammer, PlanCompiler, and Archi as coordinator  
**Status:** v3  
**Date:** 2026-04-29

---

## 1. Quick Decision Guide

Use this section first. If the task is clear here, do not overcomplicate it.

### 1.1 Which tool family should solve the problem?

| Situation | Correct path |
| --- | --- |
| The operator wants to inspect state, logs, inventory, runtimes, routes, workflows, or node status | `fluxbee_system_get` / read-only tools |
| The operator wants a clear mutation on existing platform primitives | `fluxbee_plan_compiler` |
| The operator wants broad desired-state design across topology, runtimes, nodes, routing, workflow deployment, or OPA deployment | `fluxbee_start_pipeline` |

### 1.2 Workflow vs routing vs taps vs OPA

| Need | Prefer |
| --- | --- |
| Deterministic choreography between known nodes | `wf_deployments` / `wf_rules_compile_apply` |
| Prefix- or hive-based forwarding between known destinations | `routing` / `add_route` |
| Secondary copy of unicast traffic to an additional node | `router taps` / `add_tap` |
| Policy-based target resolution when destination is not explicit | `opa` (one user policy for every hive) / `opa_compile_apply` |

Rules:
- If the operator already names the participating nodes, do **not** default to OPA.
- If the operator wants fan-out or ordered business flow that depends on message content, think **workflow first**, then routing.
- Use OPA when the business wants policy-driven target selection, not when the path is already explicit.

### 1.3 IO, AI, WF, SY boundaries

| Prefix | Role | What it is for | What it is not for |
| --- | --- | --- | --- |
| `AI.*` | conversational / reasoning nodes | language behavior, agent work, interpretation | external integrations |
| `WF.*` | orchestration / deterministic process | workflow steps, branching, stateful orchestration | generic chat nodes |
| `IO.*` | integration boundary | HTTP, Slack, WhatsApp, email, external ingress/egress | default internal relay/router |
| `SY.*` | infrastructure | admin, storage, routes config, identity, policy plumbing | normal application-level business nodes |

Rules:
- Do not invent a new `IO.*` node as an internal relay unless the operator explicitly wants a dedicated integration/relay runtime.
- Do not propose creating or modifying `SY.*` nodes for ordinary operator work.
- For internal message choreography, prefer `WF.*` or routing before proposing new `IO.*` or `SY.*`.

### 1.4 Mutation path rule

Archi does not mutate the system directly.

- For mutations, Archi should end at `fluxbee_plan_compiler` or `fluxbee_start_pipeline`.
- The emitted executor plan is what eventually calls admin actions.
- SCMD is user-directed system control and is not part of the pipeline reasoning model. An
  operator's SCMD runs at once, with no `CONFIRM`, and each change it makes is recorded in the
  chat's operations.

---

## 2. Core Mental Model

Fluxbee is a distributed node platform. Each **hive** is a host machine. Each hive runs one or more managed **nodes** created from published **runtimes**.

```text
human / client
      |
      v
  [IO node] <-> [AI node] <-> [WF node]
                                  |
                              [SY infra]
```

### 2.1 Runtime vs node

| Concept | Meaning | Analogy |
| --- | --- | --- |
| Runtime | published package/template | Docker image |
| Node | managed instance created from a runtime | running container |

Rules:
- Publishing a runtime does not create a node.
- A node can exist as a persisted managed instance even if the process is stopped.
- A live process is not the same thing as a persisted managed instance.

### 2.2 Naming

#### Node names

Pattern: `TYPE.name@hive`

Examples:
- `AI.sales@motherbee`
- `WF.invoice@motherbee`
- `IO.api.support@motherbee`
- `SY.admin@motherbee`

A node name holds only ASCII letters, digits, `.`, `-` and `_` on each side of its one `@`, at
most 256 bytes in all. The orchestrator refuses other characters at launch (`invalid node_name`),
and the router refuses any other name, a longer one too, when the node connects: such a node never
comes up.

#### Runtime names

Runtime/package names are **lowercase** and do **not** include `@hive`.

Examples:
- `ai.generic`
- `wf.engine`
- a channel IO's runtime is `io.<function>.<provider or technology>`: `io.email.imap` for a mailbox on
  IMAP, installed since 0.1.189, and `io.email.gmail` for Google's mail, not yet (§4.3)

Rules:
- Do not create new mixed-case runtime names.
- Node identity and runtime key are different concepts.
- `AI.sales@motherbee` is a node (an instance of `ai.generic`).
- `ai.generic` is a runtime.
- `SY.*` nodes are core services, not runtimes: never `run_node` them.

---

## 3. Placement, Hive, and Scope

### 3.1 How to choose a hive

Resolve hive in this order:
1. If the operator names a hive explicitly, use it.
2. If the operator names an existing node with `@hive`, use that hive.
3. If the system has only one hive, use that hive without asking.
4. If several hives exist and the target is genuinely ambiguous, ask one concise clarification.

### 3.2 When to use `motherbee` vs `worker-*`

| Situation | Prefer |
| --- | --- |
| Shared general-purpose node | `motherbee` |
| Heavy compute or special hardware | `worker-*` |
| Tenant isolation by host | dedicated `worker-*` |
| LAN-only deployment needs outbound internet (LLM APIs, registries) | `egress` hive (NAT gateway) |

If a worker hive does not exist yet, include topology/VPN creation in desired state. If it already exists, do not recreate topology.

**Egress hives.** When internal hives have no internet access and need outbound HTTPS, provision a hive with `add_hive role=egress`. It runs a minimal profile (only `SY.config.routes` plus the implicit `RT.gateway`/`SY.orchestrator`) and applies OS-level NAT so internal hives can reach the internet through it. Egress provisioning requires host-specific params in the `add_hive` body under `egress` (`lan_cidr`, `wan_iface`, `lan_iface`; optional `edge_ip`/`ipv6`) — query `get_admin_action_help add_hive` for the field contract. If the deployment already has a physical router for internet, do **not** create an egress hive; the motherbee declares that router as `egress.gateway_ip` instead. Only a worker that joins after the declaration gets the gateway route by itself, at its join. A worker that joined before keeps its own route until the operator puts it behind the egress with `set_hive_egress` (§4.4.5); `GET /versions` shows it as `egress.state: not_behind`.

**A join over a password asks the operator one thing first** (FINDINGS A-165). A join that logs in
with `ssh_password` revokes its own access at its end, and nothing else closes password logins on
the box. So with `ssh_password` and no `ssh_key`, `add_hive` requires `harden_ssh`, and refuses the
request without it:
- `true` turns password logins off at the join's end. Afterwards only the hypervisor's console,
  or a key of the operator's own, gets in.
- `false` leaves them on, and the join's answer warns when it logged in over the password.

Ask the operator which, with that consequence, and never choose for them. A join with `ssh_key`
needs no such answer: next to it, a password only feeds `sudo`. A join re-run after one that failed
late finds the worker running and touches no SSH: its answer says so, and `harden_ssh` is not
applied.

**A box that still runs another hive** (FINDINGS A-331, since 0.1.139). Before it installs
anything, a join reads the box: when its `/etc/fluxbee/hive.yaml` names another hive id and
something of that install is still there (one of its Fluxbee services runs, a managed node's unit
runs, or a managed node's directory of another hive is left), the join fails
`BOX_RUNS_ANOTHER_HIVE`, nothing installed. The hive's record (`GET /hives/<hive>`) has it in
`join.error_code`, and `join.result` names `box_hive_id`, `box_role`, `running_units`,
`running_node_units` and `left_node_dirs`. The message starts with *"check the address"*: a typo
may have reached a box in use. Ask the operator to check the address first, and stage nothing that
stops or removes that box until the operator confirms it is the one meant:
- **It is a motherbee** (the message says so: this motherbee's own hive id, or role `motherbee`):
  the address is wrong. Nothing there is ever stopped; ask for the right address.
- **It is a hive of this motherbee** (`join.result.box_hive_status`, `box_hive_address`): most
  likely a wrong address too, above all when that hive is `connected`. Only when the operator
  confirms that box is meant for the new hive, stage `remove_hive` of that hive (with the box
  reachable, so its cleanup stops that install), then the join again.
- **Any other box**: only to reuse it, the operator stops that install on the box first, as the
  message lists (its core units, its managed nodes' units, their directories), or uses a fresh
  box; then the join is asked again.

A box joined again under its own name joins as before.

---

## 4. Node Family Guidance

### 4.1 AI nodes

Use when the work is conversational, interpretive, or agentic.

Every AI node is an instance of the `ai.generic` runtime; there is no other AI runtime, and no AI
node boots with the base install. To make one:
- `run_node` with `runtime: ai.generic` and the node's tenant;
- `CONFIG_SET` its operational config: `behavior.kind: ai_chat`. Optional:
  - `behavior.provider`, `openai` or `anthropic`, and `behavior.model`: without them the node runs
    on the installation's `ai.default_provider` and on that provider's model
    (`ai.providers.<provider>.model` in the installation file, the same on every hive). Name them
    only when the agent needs its own, and a model always of the node's provider. Naming a
    provider other than the default needs its `behavior.model` too, unless the installation file
    lists a model for that provider. `CONFIG_SET` refuses a config whose
    model it cannot resolve (`invalid_config`); its answer and `CONFIG_GET` show both in effect,
    in `ai_provider` and `ai_model`;
  - `behavior.multimodal`, whether the model receives images (true when absent;
    `behavior.capabilities` is refused).

  It carries no prompt: `CONFIG_SET` refuses `instructions`;
- give it its behavior through its ILK definition: a role, skills, handbooks and optionally a
  personality, created as agent assets and set with `set_ilk_definition` on its ILK (§8.1.2). The
  ILK definition is the agent's only prompt source.

The provider is the node's: two agents of one hive may run on different providers. The node does
not name a Vault key: it uses the key SY.vault gives it for its provider (resource_type `openai` or
`anthropic`): one it owns, one assigned to it, or its tenant's general one (no owner, no assigned
node). The root tenant's keys are the core's; a tenant's node never falls back to them. So a node
runs on a provider only when its tenant has that provider's key (`vault_list` shows the metadata).
The SY nodes (Archi, cognition, the frontdesk) keep the hive's provider. The installation's provider
and models change only with `set_installation_ai` (§4.4.3).

When an agent's provider gives no answer (no key for it, an error status after the AI SDK's
retries, no connection, none in time, an answer with no text, or the model's refusal), the person
gets one fixed text: *"There is a problem with the AI provider this agent uses, so it could not
answer. Please contact your administrator."* A person who reports it points to the agent's key or
its provider: the node's log has the error, `AI runtime request failed`. `missing AI api key` is
a tenant with no key for the agent's provider (`vault_list`); otherwise `provider_status` says
which (401 or 403: the key; 429: its rate or quota; 5xx: the provider). A WF that asks the
agent with a menu gets the error payload instead, with its code, and the same text in `reply`: its
catch sends it to the person (§4.2.4, atom 6). A program that asks under a response envelope gets
the same payload.

**An agent that cannot keep up** (since 0.1.142, FINDINGS A-290). An AI node runs 4 conversation
turns at once and lets 128 more wait; the next is refused at once, `ai_runtime_busy`
(`retryable`: the person may send it again). Its status
(`GET /hives/{hive}/nodes/{node_name}/status`) says so: `extensions.ai_runtime.state` is
`saturated` while it turned work away in the last 30 s (`window_s`), and the node then reads
`DEGRADED` with `last_error.code` `ai_runtime_saturated`,
whose message says when and how much; 30 s after the last refusal it reads `HEALTHY` again, though
turns may still wait. `extensions.ai_runtime` also has `model_workers_busy` of `model_workers`,
`turns_waiting` of `queue_capacity`, and since the node started `turns_refused` and
`direct_dropped`. Tell the operator the agent is overloaded, not broken: its provider may be slow
(workers busy for minutes; its log says `AI runtime request failed` when calls fail) or its traffic
more than 4 workers serve. A node on an older `ai.generic` (`runtime.resolved_version` before
0.1.142) reports none of this: its saturation is in its log only. An agent whose answer is larger
than a message may carry (128 KiB) answers `ai_runtime_reply_too_large` instead (`retryable`
false: the message ran), or nothing when the request's own context is what is too large (nor to a
`system` or `admin` request), and goes on with the others; before 0.1.142 that stopped the node.

**An answer the WF does not take** (since 0.1.142, FINDINGS A-339). A WF node whose queue is full
answers an agent's answer `NOT_TAKEN` with reason `node_busy` (since 0.1.141), and one that cannot
use its store with `unavailable`, for an answer with a name; an answer without one, an agent's
usual answer, gets nothing back (read the WF's status, §4.2.7). The answer never reached the
instance, which goes on as if the agent had not answered: its timer for the answer, when the
definition sets one, runs out. The agent answers nothing back and does not send its answer again.
Its log has a warning, *a message this node sent was not taken*, that names the WF (`refused_by`),
the reason and the trace of the answer it did not take. The first `NOT_TAKEN` of each reason is a
warning at once, then at most one every 10 s, with how many came since (`notices`); the ones
between are debug lines, so a given turn may have no warning of its own. Tell the operator the WF
did not take it, not the agent: it was busy (`node_busy`), or without its store (`unavailable`,
which the WF's status explains).

### 4.1.1 Agent tools

What an AI agent can do beyond answering is its **tools**: the functions its model calls while it
works. Every AI agent loads the same **base tools**, built into `ai.generic`: no config adds or
removes one, and you never choose tools per agent. Each tool has a card: what it does, when to use
it, its limits, when it is present (some need the message to name its interlocutor, or the node to
have its own identity), its input and output, and its errors.

- **The catalog:** read it first with `fluxbee_system_get` on `/hives/motherbee/runtimes/ai.generic`
  (`get_runtime`), which answers it as `tool_catalog`: the cards the installed version ships, even
  before any AI agent runs. On a running AI node, `/hives/{hive}/nodes/{node_name}/help`
  (`node_help`) answers the same cards in `help.tools`. Any other node (only `ai.generic` describes
  itself) answers `help: null` at once, with the reason, and so does a stopped AI node. A running
  AI node on `ai.generic` 0.1.136 or later answers at once however busy its conversations keep it
  (FINDINGS A-257), so `help: null` after 3 s from one means it did not answer at all: it is stuck
  or restarting, or its 64 places for control requests were all taken; its journal says which.
  One on an older version (a node pinned to one; `get_node_status` names it in
  `runtime.resolved_version`) may only be busy: the request waits behind the conversation turns
  that came before it, past the 3 s. The same catalog is `docs/reference/agent-tools.md`,
  generated from the code with each runtime version.
- **Read it before you design a role, a skill or a handbook,** and design against it. Never write
  one that promises a tool the catalog does not list.
- **Roles stay reusable:** a role says what the agent does, never through which channel or tool, so
  one "sales" role serves an agent on WhatsApp and another on email. Skills and handbooks may name
  base tools, since every agent has them.

### 4.2 WF nodes and workflows

Use a workflow when the behavior is deterministic, step-based, branched, or must coordinate
several nodes. That covers business choreography, fan-out, ordered delivery, retries, dispatch,
and every conversation where several agents take part. Whenever a solution has several agents, a
WF sits at the IO node's exit.

This section is the reference for writing a WF; docs/wf-rules-quickstart.md covers deploying and
operating one.

- **Declaring it:** in `wf_deployments`, deployed with `wf_rules_compile_apply`. SY.wf-rules
  packages it, then creates and runs its `WF.<workflow_name>@<hive>` node. Never declare that node
  in `nodes`, and never `run_node` it: a manifest that declares a `WF.*` node is refused.
- **Wiring it:** each IO node whose messages the WF takes sends them to the WF: its config's
  `io.dst_node` is `WF.<workflow_name>@<hive>`. That covers the nodes of `start_from`, and the
  supervisors' io.slack of a consultation. Without it, the IO node keeps sending where it did, and
  the WF never hears from it.
- **Where it runs:** where SY.wf-rules runs, on the motherbee or a worker. Never on an ingress or
  an egress hive.
- **The atoms:** §4.2.6 has each mechanism as a small definition. The seeds `wf_node_with_workflow`
  and `workflow_definition` hold the basic loop, atom 1 with a catch, and §4.2.7 says how to check,
  deploy and operate a WF.

#### 4.2.1 The definition

SY.wf-rules checks it (`go/pkg/wfcel`), and an error names the exact path.

- **Its fields:** `wf_schema_version` (`"1"`), `workflow_type`, `description`, `start_from`,
  `input_schema` (the JSON Schema of the first message's payload), `initial_state`,
  `terminal_states`, `states` and, optionally, `catch`, `idle_timeout` and, for a capability's
  door, `request_actions` (§4.2.8). Any other field is refused. The language no longer has `meta.type`, `target_ref` or `thread_id_ref`.
- **`idle_timeout`** closes a conversation that went quiet: no event for that long, and no timer
  pending. A duration from `1h` to `7d`; `4d` when the definition leaves it out. It closes as a
  cancel does: the current state's exit actions, then the `cancelled` state's entry actions, if
  the definition has that state. The next message on the thread starts a new instance.
- **`start_from`** names the nodes whose messages start an instance: IO nodes or WFs, each with its
  hive, never a `SY.*` or `RT.*` node. An agent's message never starts one, because an agent only
  answers: an `AI.*` node in `start_from` is a capability's door's conscious, which starts an
  instance only with a request (§4.2.8).
- **One instance per conversation.** An instance lives on the thread of the message that started
  it.
  - Only the nodes the definition names drive the instance: those of `start_from`, those of an
    `event_match.src`, and the targets of its sends, the catch's included. SY.timer drives it too,
    for its own timers. Anyone else is dropped.
  - A `start_from` node's message on a thread that no instance holds starts a new instance. A
    message with no thread starts nothing: a WF never makes up a thread.
- **Nothing from an IO node ends in silence.** An IO node's message that nothing takes gets
  `NOT_TAKEN`, with its reason. io.slack shows it to whoever wrote; the other IO nodes ignore it
  for now. The reasons:
  - `no_conversation`: no instance holds its thread, and it starts none;
  - `no_thread`: it has no thread;
  - `invalid_input`: `input_schema` refuses it;
  - `not_expected`: the instance took nothing, neither a transition nor the catch;
  - `unavailable`: the WF node cannot use its instance store, and takes no message until it can.
    Its status says why (§4.2.7).
  - `node_busy` (since 0.1.141): the WF node holds all it can take now (1,024 messages or 8 MiB of
    the message's kind, system or not), and its SDK answered before the engine saw the message.
    Whoever sent it gets it, IO node or not, unless the message is a notice or a reply, which no one
    answers. Sent again later, the message is taken; SY.timer sends a timer's fire again by itself.

  Another sender gets the engine's reasons only for a named request. A sender the definition does
  not name gets none of them. Each `NOT_TAKEN` says whether sending again may pass (`retryable`):
  only `unavailable` and `node_busy` do. A WF node reads its system messages (status, config, a
  timer's fire, a cancel) before the user messages it holds, so a busy WF still answers its status.
  The other side of it: under a backlog, a timer's fire or a cancel goes before user messages that
  came before it. A person's reply that came in time, but that the node has not read yet, can lose
  to the timeout, and a reply queued behind a cancel finds no instance (from a `start_from` node, it
  starts a new one).
- **A state** has `name`, `description`, `entry_actions`, `exit_actions` and `transitions`. A state
  named `failed` must be terminal: an action that fails ends the instance there.
- **A transition:**
  - `event_match`: a `msg`, a `src`, or both;
  - `guard`: CEL;
  - `target_state`: without it, the transition is internal and stays in its state, with no exit
    or entry actions;
  - `actions`.

  A transition with a `target_state` runs the state's exit actions, then its own actions, then the
  target's entry actions. With both a `msg` and a `src`, both must match. The first transition
  whose match and guard pass is taken. A message that no transition of the
  state takes goes to the catch (§4.2.5); it is never queued for a later state.

#### 4.2.2 Guards (CEL)

- **Variables:**
  - `input`: the payload of the message that started the instance;
  - `state`: the variables `set_variable` writes;
  - `event`: the message that arrived. It has `msg`, `type`, `src` (as the router stamps it),
    `thread_id`, `trace_id`, `payload` and `context`, and on a `TIMER_FIRED` also `timer_key`.
- **Functions:**
  - CEL's standard library: `has`, `size`, `in`, `contains`, `startsWith`, `matches`;
  - the string extensions: `split`, `join`, `format` and the rest;
  - `now()`: the node's clock, in Unix milliseconds;
  - `json_parse(text)`: 64 KiB at most.
- **Numbers:** a JSON integer is an `int`, and any other number a `double`. Comparisons mix them.
  Arithmetic does not: write `double(state.n) * 1.1` or `int(state.n) % 2`.
- **Limits:** a guard runs for 10 ms at most. A guard that is stopped, or that errs, is false.

Common guards:
- `event.timer_key == 'consult_timeout'`
- `event.context.evaluation.option == 'consult'`
- `event.payload.type == 'error'`
- `state.retry_count < 3 && has(event.payload.ok)`

#### 4.2.3 Actions

**What every action has in common:**
- **`$ref`.** Values like `{"$ref": "state.order"}` are resolved when the action runs. They work in
  payloads, `meta.context`, `vars` and timer times.
  - A `$ref` is a dot path rooted at `input.`, `state.` or `event.`.
  - An object whose `$ref` holds `#`, `/` or `:` (a JSON Schema reference) is a literal.
  - A missing field fails the action, and a `null` field gives `null`.
  - `{"$ref": "event.context", "default": {}}` gives the literal default for a missing or `null`
    field. A `$ref` holds only `$ref` and `default`.
- **`on_error`.** `fail` is the default for sends, keeps, sets, emits, `reply` and `notify`: the
  transition halts, and the instance ends in `failed`. `continue` is the default for timer actions.

**The actions:**
- **`send_message`** sends a message the WF writes. Its fields are `target`, `meta.msg`,
  `meta.context`, `payload`, `vars`, `menu` and `subject`.
  - `target` is a node name written in the definition, never a `SY.*` or `RT.*` node. To choose
    among destinations, write one transition per destination, each with its guard.
  - Every message a WF sends is a `user` message, and carries the instance's thread.
  - A text (`{"type": "text", "content": ...}`) goes inline, however long, while its message fits
    one frame (128 KiB). Only a message over the frame goes with its text as a blob, its `content`
    replaced by a `content_ref` (since 0.1.141; before, it was never sent). An agent's long answer
    goes as a blob from about 62 KiB; a WF's waits for the frame, by the operator's call of
    2026-11-12 (FINDINGS A-264), so that what reached every reader before still does.
    - On the WF's own hive the reader has the blob at once.
    - On another hive the blob comes through Syncthing, about 10 s or more after the message. Today
      the readers do not wait that long: ai.generic reads it at once, and io.slack and io.wapp wait
      5 s. Such a text then fails at the reader, and io.slack does not post it.
    - A WF that receives it sees only the `content_ref`, as with an agent's long answer. io.api
      and io.linkedhelper do not read a `content_ref`.
    - A text of about 95 to 128 KiB reaches its reader, but not the conversation's turns or
      cognition (FINDINGS A-253).
  - A message the WF writes to an agent or a WF carries the instance's person: the `src_ilk` and
    `ich` that the messages of the person's IO node share: the IO node the person wrote from. On a thread several people write on,
    it carries none. Its writer is the WF (below): the agent reads it as the WF's, not as the
    person's words.
  - A message the WF writes to an IO node never names the person as its sender: the router's stamp
    names the WF. To the person's own IO node (the one whose message started the instance; another IO node of
    `start_from`, the team's say, is not the person's), it names the person as
    `dst_ilk`, and the person's channel as `ich`.
  - It carries no `io` context and needs none (docs/ich-and-identifiers-v1.md §6.2). What goes to
    the person's IO node finds its way by the person (`dst_ilk`), the connection (`ich`) and the
    thread, which the engine writes: the node keeps its own index of conversations. An agent's
    answer to a person's message names it (`meta.context.io.in_reply_to`) and is delivered as the
    answer to that message; anything else goes on from the conversation's last message.
- **`forward`** sends the event's message, or the one kept under `message`, as it was received. Its
  fields are `target`, `message`, `meta.context`, `vars`, `menu` and `subject`.
  - The payload goes byte for byte. The meta goes too, the `src_ilk` of whoever speaks included,
    but not `memory_package`.
  - The WF changes only the destination, the thread, the `meta.context` keys it writes, its own
    block, and, toward an IO node, whom the message names:
    - to the person's own IO node it names the person, as `dst_ilk` and `ich`, whoever the
      message answered: an agent's answer to a supervisor reaches the person as the person's;
    - to any other IO node, the team's say, it names no one, no `dst_ilk` and no `ich`, as a
      send: whoever the message was said to is not there. Cognition takes such a line as said to
      the last person who wrote through that IO node: sales' answer to a team member, sent back
      to the team, reads as said to that team member.
  - A forward has no `meta.msg` and no `payload`. It fails when there is no message: a
    `TIMER_FIRED`, an internal event, or a name not kept yet.
- **`keep_message`** (`name`) keeps the event's message, whole, for a later forward. A later keep
  under the same name replaces it. The kept message survives a restart, and goes when the instance
  ends.

  On a transition matched on `TIMER_FIRED`, a `keep_message` and a `forward` without `message` are
  refused.
- **`set_variable`** (`name`, `value`) writes a variable. `value` is a CEL expression written as a
  JSON string: `"'pending'"`, `"42"`, `"state.n + 1"`, `"event.payload.result"`.
  - A bare JSON number or boolean is refused.
  - The state keeps plain JSON.
  - A value has a cost limit; past it, the action fails.
- **`emit_internal_event`** (`meta.msg`, `payload`) queues an event for the same instance. It runs
  right after the transition. At most 100 follow one event; one more fails the instance.
- **Timer actions:** `schedule_timer` (`timer_key`, `fire_in` or `fire_at`, `missed_policy`),
  `cancel_timer` and `reschedule_timer`, all through SY.timer.
  - A timer fires from 60 s to 366 days ahead, SY.timer's minimum and maximum: a definition that
    asks more is refused, naming the path (`must be at most 366d`). A time may be a `$ref`; the
    bounds are then checked when the timer is set.
  - A timer SY.timer does not take (it restarts, its store fails, it does not answer in 30 s) goes
    again after 5, 10, 20 and 40 s, then each minute, until SY.timer takes it; one less than 60 s
    from its time is fired by the WF itself, on time. Meanwhile the WF node is `DEGRADED`,
    `timers_not_reconciled`, and its `last_error` names the timer and why.
  - A definition schedules at most 10 timer keys: the WF keeps one timer per conversation and key,
    so its keys are the most timers a conversation holds at once. A logic that needs more is two
    WFs.
  - A timeout is a `TIMER_FIRED` transition, guarded by `event.timer_key == '<key>'`. Every wait for
    an answer needs one.
  - `missed_policy` is `fire`, `drop` or `fire_if_within` (with `missed_within_ms`). It covers
    only a fire that SY.timer itself delivers late.
- **`reply` and `notify`** answer the capability request that started the instance, a capability's
  door's only (§4.2.8). Their fields are `status`, `result` (`$ref`-resolved), `error_code` (with
  status `error` only, and required with it), `message` (a literal text) and `files` (the files
  they carry, as blob refs).
- **`subject`,** on a send or a forward to an `IO.*` node only, tells the IO node where the message
  stands. The WF knows the subject; the IO node knows its places and places the message.
  - `new`: the message opens a subject;
  - `same`: it continues the subject of the WF's last message on this conversation to that node;
  - `end`: it ends that subject.

  io.slack keeps a subject in one Slack thread: `new` opens a post, `same` goes into its thread, and
  `end` closes the post's buttons and marks it closed. Without `subject`, the IO node does as always.
- **The WF's block.** Every send and forward carries `meta.context.wf`. An agent shows it to its
  model, and never sends it back. A send's `meta.context` never writes `wf`. The block holds:
  - `vars`: the action's `vars`, the facts the WF gives the receiver. io.slack shows them as a line
    under the post;
  - `menu`: the action's menu;
  - `subject`: the action's subject.
- **The message's trace.** Every message of a solution carries `meta.context.trace`: one entry for
  each node it went through in its cycle, from where it started (a person's message, a timer) to
  where it ends, with the time, the source, the destination and what the node did. Each node writes
  its own entry. The WF's entry names the actions of its step, the one that sent the message first
  (`["send_message", "schedule_timer"]`). An agent reads the trace before the message. It is for
  debugging and the log: `turns` keeps every message with it.
- **Who wrote it.** Every message also names its writer, `meta.context.writer`: the person a text
  of theirs comes from, an agent for its answer, the WF for its own `send_message`. A `forward`
  keeps the writer of what it passes on. An agent's memory names each line by its writer, and
  its cognition analyzes only what a person wrote, or what the agent answered a person. A
  definition never writes `writer`.

#### 4.2.4 Asking an agent or a person: the menu

A WF never puts routing rules in an agent's role. It hands the agent, with each message, a menu of
what the agent may answer, and the role keeps only the agent's trade. A person gets the same menu
through their IO node.

- **`menu`** goes on a send or a forward to an `AI.*` node, or to an `IO.*` node for the people
  there:

  ```json
  "menu": {
    "help": "The person is buying licenses. A discount above 10% needs a supervisor's approval.",
    "options": [
      {"name": "answer"},
      {"name": "invoice", "description": "They accepted the quote and ask for the invoice.",
       "params": {"quantity": {"type": "integer"}, "plan": {"type": "string", "enum": ["basic", "pro"]}}},
      {"name": "consult"}
    ]
  }
  ```

- **Its limits** (characters are Unicode code points):
  - `help` is optional, up to 600 characters. Use it to give the choice context.
  - 1 to 8 options. A name matches `^[a-z][a-z0-9_]{0,31}$`, is unique, and is never `none`. A
    description holds 1 to 200 characters.
  - Up to 8 params per option. A param's name matches the same pattern. Its type is `string`,
    `boolean`, `integer` or `number`, and its optional description holds up to 200 characters.
  - `enum` is for strings only: 1 to 20 values, each non-empty and unique.
  - The menu is literal (no `$ref`), and a field it does not define is refused.
- **Known options.** Write a known option by its name alone, `{"name": "consult"}`, and the compiler
  writes its description and params. A known name written with any other field is refused. An
  option of the definition's own, such as `invoice`, is written whole. What an option does is
  always the definition's: its transitions.

The known options:

<!-- known-options:start -->
| Name | Description | Params |
|---|---|---|
| `answer` | Your reply goes to the person. | |
| `consult` | A supervisor must approve something before you answer. Your reply tells the person you will check. | `question` (string): What you ask the supervisor, with the data to decide. |
| `decided` | The message decides the question: your reply tells the person the decision. | |
| `wait` | The message decides nothing yet, such as a remark among supervisors: your reply is empty. | |
| `answer_team` | The message asks you something: your reply goes to the team, not to the person. | |
| `handover` | A person of the team must take the conversation. Your reply tells the person; the summary goes to the team. | `summary` (string): What the team needs to take over: the person by name, what they want, what was done. No internal ids. |
| `handback` | Hand the conversation back to the agent. | `note` (string): What the agent must know: what was done and agreed. |
| `done` | Your part is done: your reply goes to the person, and the conversation goes back to the agent that had it. | |
<!-- known-options:end -->

- **`none`:** the agent node adds it to every menu, with the param `reason`.
- **A menu for people,** sent to an IO node: io.slack shows each option as a button on the post, and
  an option's params as a form, all of them required.
  - A click comes back as a message from whoever clicked, on the conversation's thread, with
    `event.context.evaluation` = `{option, params}`, and no `reply`.
  - Its text is the option's name, then each param as `name: value`, one per line. Forward it to an
    agent to pass it on in the person's own words.
  - Match a click by its IO node, `event_match.src`, and tell it from a text with
    `has(event.context.evaluation)`. An agent's answer has an evaluation too, and a known option
    may be on both menus.
  - A post's buttons stay until a new menu or a new post (`subject: new`) on the conversation, or
    an `end`, closes them. A click after that gets "This is no longer open." from io.slack.
- **The answer:**
  - it comes back with the request's `msg`. A forwarded message has none, so match the agent by
    `event_match.src`;
  - the text for the person is in `event.payload.content`;
  - `event.context.evaluation` is `{reply, option, params}`. Read
    `event.context.evaluation.option` and `event.context.evaluation.params.question`. Its `reply`
    is the text the person gets: the model's, or the line that names the agent's files and the
    links of its pages;
  - a guard, a `set_variable` or a `$ref` that names an option or a param that no menu of the
    definition has is refused, and so is a field of the evaluation other than those three. A WF
    reads only the answers to its own menus: to pass a choice on to another WF, send it in a
    payload built from `$ref`s.
- **Params are the person's words passed on by a model.** Guard them before acting on them, such as
  a price below the list price.
- **Errors:** an answer off the menu comes back as a payload of type `error`, code
  `invalid_structured_output`, with no retry. Off the menu means an unknown option, a missing or
  mistyped param, or no JSON. A timeout and a provider failure are errors too. A provider failure's
  error also carries `reply`, the operator's text for the person (§4.1): the catch sends it with
  `{"$ref": "event.payload.reply", "default": "<the WF's own text>"}` (atom 6). An error's `msg`
  is `<msg>.error` only when the request had a `msg`.
- **Delivering:**
  - to give the person the agent's reply, forward the agent's answer to the IO node. A reply may be
    empty: guard that forward with `event.context.evaluation.reply != ''`;
  - to hand the conversation to another agent, forward the person's kept message.

  An io.slack finds a conversation's place from its thread. Another IO node may need the person's
  `io` context written back (§4.2.3).
- **`meta.context.response_envelope` is refused in a WF:** a WF asks an agent with a menu.

#### 4.2.5 The catch, the default and the cap

- **`catch`** is a top-level list of transitions, as in .NET's try/catch.
  - It is tried in any state, when no transition of the current state takes an event. A catch
    transition with a `target_state` runs as a state's; without one, the instance stays.
  - Its `event_match` may be empty, which matches every event.
  - A state can take `none`, or an error, with its own transitions first.
  - Its actions are sends, forwards, `keep_message`, `set_variable`, `emit_internal_event`, `reply`
    and `notify`. Timers belong to states.
  - A `keep_message`, or a forward of the event, needs an `event_match.src`.
- **What reaches the catch:** an agent's `none`, an agent's error, and any event no transition
  took.
- **The default:** without a catch, or when the catch takes nothing, the event is logged locally,
  in the instance's log and the node's log, as `unhandled event`. The instance stays where it was.
  An IO node's message also gets `NOT_TAKEN` (`not_expected`, §4.2.1).
- **The cap:** at most 8 messages go to agents between two triggers. A trigger is a message from an
  IO node or another WF, or a timer fire.
  - Past the cap, the send is not made.
  - The instance gets one `AGENT_CALL_CAP` event (a payload of type `error`, code `agent_call_cap`),
    for its transitions or its catch.
  - The instance does not fail.

#### 4.2.6 The atoms

A solution is built from atoms. Each atom is one mechanism, written as the smallest definition that
runs it, and each compiles as it stands: a test compiles every definition in this handbook.

- **Combine them.** Take the states and transitions a mechanism needs, under the solution's names.
- **Never copy a whole case.** A case combines atoms: Case 4's handover is atom 4 with a second
  timer, "nobody took it".
- **The names are examples:** `IO.api.shop@worker1` is the person's IO node, `AI.sales@worker1` an
  agent, and `IO.slack.team@motherbee` the team's channel.

**Idioms the atoms share:**
- **A `start` state.** The message that starts an instance is the event of the initial state's entry
  actions. A state that a timer can enter never forwards the event on entry: a forward of a
  `TIMER_FIRED` is refused. So the first message is forwarded in `start`, which moves on with an
  internal event, and later messages are forwarded in transitions.
- **A reply may be empty.** Every forward of an agent's reply is guarded with
  `event.context.evaluation.reply != ''`. An option that changes the state has two transitions: one
  with a reply, one without.
- **Nothing of the person's `io` context is written back.** What goes to the person's IO node goes
  by the person, the connection and the thread the engine names. Keep `event.context.io` in
  `state` only for a fact the WF shows someone: the medium (`channel`) or the person's name
  (`sender.name`).
- **Every instance ends.** An `idle` timer closes a conversation nobody writes in, as soon as the
  solution needs. Without one, the WF closes a conversation that went quiet, with no timer pending,
  after its `idle_timeout`.

**Writing texts:**
- A text never repeats a value the definition holds elsewhere. Say "a while", never "30 minutes":
  the timer may change, and the text would not.
- What goes to the team names the person by name, never by an internal id (an ILK, an ICH, a node's
  name).

**Atom 1, a person talks with an agent.** For one agent that serves the person.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.answer",
  "description": "A person talks with one agent: each message of the person goes to AI.sales with a menu, and sales' reply goes to the person. A while with no message closes the conversation.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "talking",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "talking", "description": "The person's messages go to sales, and its replies to the person.",
      "entry_actions": [
        {"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}]}},
        {"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}
      ],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ]
}
```

**Atom 2, the conversation goes to another agent and comes back.** For a part of the conversation
that is another agent's trade. The agent that holds it gets every message of the person, with the
facts it needs in `vars`. It gives the conversation back with `done`, and an `idle` timer gives it
back too.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.redirect",
  "description": "Sales holds the conversation and may hand it to invoice, which holds it until it says done or a while passes with no message. Then sales holds it again.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "start",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "start", "description": "The first message is kept and goes to sales.",
      "entry_actions": [
        {"type": "keep_message", "name": "person"},
        {"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}, {"name": "invoice", "description": "They accepted a quote and ask for the invoice.", "params": {"order": {"type": "string", "description": "What they buy, how many, and at what price."}}}]}},
        {"type": "emit_internal_event", "meta": {"msg": "STARTED"}}
      ],
      "exit_actions": [],
      "transitions": [
        {"event_match": {"msg": "STARTED"}, "guard": "true", "target_state": "with_sales", "actions": []}
      ]
    },
    {
      "name": "with_sales", "description": "Sales holds the conversation. Its reply goes to the person; invoice hands the conversation to invoice, with the order and the person's last message.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "keep_message", "name": "person"}, {"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}, {"name": "invoice", "description": "They accepted a quote and ask for the invoice.", "params": {"order": {"type": "string", "description": "What they buy, how many, and at what price."}}}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'invoice' && event.context.evaluation.reply != ''", "target_state": "with_invoice", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}, {"type": "set_variable", "name": "order", "value": "event.context.evaluation.params.order"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'invoice'", "target_state": "with_invoice", "actions": [{"type": "set_variable", "name": "order", "value": "event.context.evaluation.params.order"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {
      "name": "with_invoice", "description": "Invoice holds the conversation. Its reply goes to the person; done gives the conversation back to sales, and so does a while with no message.",
      "entry_actions": [
        {"type": "forward", "target": "AI.invoice@worker1", "message": "person", "vars": {"order": {"$ref": "state.order"}}, "menu": {"help": "You hold the person's conversation about the order in vars.order. Say done when their business with invoicing is.", "options": [{"name": "answer"}, {"name": "done"}]}},
        {"type": "schedule_timer", "timer_key": "idle", "fire_in": "10m"}
      ],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "keep_message", "name": "person"}, {"type": "forward", "target": "AI.invoice@worker1", "message": "person", "vars": {"order": {"$ref": "state.order"}}, "menu": {"help": "You hold the person's conversation about the order in vars.order. Say done when their business with invoicing is.", "options": [{"name": "answer"}, {"name": "done"}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "10m"}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.option == 'done' && event.context.evaluation.reply != ''", "target_state": "with_sales", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.option == 'done'", "target_state": "with_sales", "actions": []},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "with_sales", "actions": []}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ]
}
```

**Atom 3, escalating a question.** For an agent that needs a person's decision, such as a
supervisor's approval, before it answers. The agent stays the person's voice. Only io.slack maps a
reply in its post's thread back to the instance's thread.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.consult",
  "description": "Sales may consult the team before it answers: its question goes to the team's channel, and each message of the team in that thread goes to sales, which says whether it decides the question. Sales stays the person's voice. When no decision comes, sales hears it and tells the person.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "start",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "start", "description": "The first message goes to sales.",
      "entry_actions": [
        {"type": "forward", "target": "AI.sales@worker1", "menu": {"help": "A discount above 10% needs the team's approval.", "options": [{"name": "answer"}, {"name": "consult"}]}},
        {"type": "emit_internal_event", "meta": {"msg": "STARTED"}}
      ],
      "exit_actions": [],
      "transitions": [
        {"event_match": {"msg": "STARTED"}, "guard": "true", "target_state": "talking", "actions": []}
      ]
    },
    {
      "name": "talking", "description": "Sales holds the conversation. Its reply goes to the person; consult tells the person that sales will check, and writes sales' question to the team.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"help": "A discount above 10% needs the team's approval.", "options": [{"name": "answer"}, {"name": "consult"}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'consult' && event.context.evaluation.reply != ''", "target_state": "consulting", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}, {"type": "send_message", "target": "IO.slack.team@motherbee", "subject": "new", "meta": {"msg": "QUESTION"}, "payload": {"type": "text", "content": {"$ref": "event.context.evaluation.params.question"}}}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'consult'", "target_state": "consulting", "actions": [{"type": "send_message", "target": "IO.slack.team@motherbee", "subject": "new", "meta": {"msg": "QUESTION"}, "payload": {"type": "text", "content": {"$ref": "event.context.evaluation.params.question"}}}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {
      "name": "consulting", "description": "The team has sales' question. Each message of the team goes to sales: decided goes to the person and ends the consultation, wait waits on, answer_team goes to the team in the question's thread. The person's messages still go to sales.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "no_decision", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "no_decision"}],
      "transitions": [
        {"event_match": {"src": "IO.slack.team@motherbee"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "decided"}, {"name": "wait"}, {"name": "answer_team"}]}}]},
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}]}}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'decided'", "target_state": "talking", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'wait'", "actions": []},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'answer_team'", "actions": [{"type": "forward", "target": "IO.slack.team@motherbee", "subject": "same"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'no_decision'", "target_state": "talking", "actions": [{"type": "send_message", "target": "AI.sales@worker1", "meta": {"msg": "NO_DECISION"}, "menu": {"options": [{"name": "answer"}]}, "payload": {"type": "text", "content": "Nobody of the team decided your question. Tell the person that you could not confirm it yet."}}]}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ]
}
```

- Sales' answer to the team's message names that message as the one it answers
  (`meta.context.io.in_reply_to`), since an agent answers what it was asked. The person's IO node
  does not know that id, so what goes from sales to the person while the team is consulted goes on
  from the last message of the person's conversation. The WF writes nothing for it: the IO node
  takes a message by its `meta.ich` and its thread, and finds the way in its own index
  (docs/ich-and-identifiers-v1.md §6.2).

**Atom 4, escalating the conversation.** For a person of the team who must take the conversation.
- The team's io.slack shows the menu as a button. A click comes back with
  `event.context.evaluation`, and a text without it.
- While the team holds the conversation, an agent's late answer is not delivered.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.escalate",
  "description": "Sales may hand the conversation to the team: its summary opens a post in the team's channel with a handback button, and the team and the person talk through the WF until the team hands it back or it goes quiet. Then sales holds it again and tells the person.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "start",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "start", "description": "The first message goes to sales.",
      "entry_actions": [
        {"type": "forward", "target": "AI.sales@worker1", "menu": {"help": "A credit note needs a person of the team.", "options": [{"name": "answer"}, {"name": "handover"}]}},
        {"type": "emit_internal_event", "meta": {"msg": "STARTED"}}
      ],
      "exit_actions": [],
      "transitions": [
        {"event_match": {"msg": "STARTED"}, "guard": "true", "target_state": "talking", "actions": []}
      ]
    },
    {
      "name": "talking", "description": "Sales holds the conversation. Its reply goes to the person; handover tells the person, and hands the conversation to the team.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"help": "A credit note needs a person of the team.", "options": [{"name": "answer"}, {"name": "handover"}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'handover' && event.context.evaluation.reply != ''", "target_state": "with_team", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'handover'", "target_state": "with_team", "actions": []},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {
      "name": "with_team", "description": "The team holds the conversation. Sales' summary opens a post with a handback button; the team's messages go to the person, and the person's to the post's thread. A handback, or a while with no message, gives the conversation back to sales, and sales' late answers are not delivered meanwhile.",
      "entry_actions": [
        {"type": "send_message", "target": "IO.slack.team@motherbee", "subject": "new", "meta": {"msg": "HANDOVER"}, "menu": {"help": "When you are done, hand the conversation back to sales with a note.", "options": [{"name": "handback"}]}, "payload": {"type": "text", "content": {"$ref": "event.context.evaluation.params.summary"}}},
        {"type": "schedule_timer", "timer_key": "quiet", "fire_in": "30m"}
      ],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "quiet"}],
      "transitions": [
        {"event_match": {"src": "IO.slack.team@motherbee"}, "guard": "!has(event.context.evaluation)", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}, {"type": "reschedule_timer", "timer_key": "quiet", "fire_in": "30m"}]},
        {"event_match": {"src": "IO.slack.team@motherbee"}, "guard": "event.context.evaluation.option == 'handback'", "target_state": "talking", "actions": [{"type": "send_message", "target": "IO.slack.team@motherbee", "subject": "end", "meta": {"msg": "TEAM_END"}, "payload": {"type": "text", "content": "Handed back to the agent."}}, {"type": "forward", "target": "AI.sales@worker1", "menu": {"help": "The team handed the conversation back to you, with this note. Tell the person what was done.", "options": [{"name": "answer"}]}}]},
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "IO.slack.team@motherbee", "subject": "same"}, {"type": "reschedule_timer", "timer_key": "quiet", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "true", "actions": []},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'quiet'", "target_state": "talking", "actions": [{"type": "send_message", "target": "IO.slack.team@motherbee", "subject": "end", "meta": {"msg": "TEAM_END"}, "payload": {"type": "text", "content": "The case went quiet; it went back to the agent."}}, {"type": "send_message", "target": "AI.sales@worker1", "meta": {"msg": "TEAM_QUIET"}, "menu": {"options": [{"name": "answer"}]}, "payload": {"type": "text", "content": "The conversation with the team went quiet, and it is yours again. Tell the person, and help them as you can."}}]}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ]
}
```

**Atom 5, a timer whose time an agent's answer gives.** For a time that an answer sets, such as a due
date or a reminder. Guard the time's shape before setting the timer. The minimum is 60 s.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.due_timer",
  "description": "Invoice issues an invoice and says when it falls due; the WF sets a timer at that time, and when it fires, payments writes the person.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "start",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "start", "description": "The first message goes to invoice.",
      "entry_actions": [
        {"type": "forward", "target": "AI.invoice@worker1", "menu": {"options": [{"name": "answer"}, {"name": "issued", "description": "You issued the invoice.", "params": {"invoice_number": {"type": "string"}, "due_in": {"type": "string", "description": "When it falls due, such as 2m, 1h or 30d."}}}]}},
        {"type": "emit_internal_event", "meta": {"msg": "STARTED"}}
      ],
      "exit_actions": [],
      "transitions": [
        {"event_match": {"msg": "STARTED"}, "guard": "true", "target_state": "talking", "actions": []}
      ]
    },
    {
      "name": "talking", "description": "Invoice holds the conversation. An invoice issued with a due time goes to the person and sets the timer; its other replies go to the person.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.invoice@worker1", "menu": {"options": [{"name": "answer"}, {"name": "issued", "description": "You issued the invoice.", "params": {"invoice_number": {"type": "string"}, "due_in": {"type": "string", "description": "When it falls due, such as 2m, 1h or 30d."}}}]}}, {"type": "reschedule_timer", "timer_key": "idle", "fire_in": "30m"}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.option == 'issued' && event.context.evaluation.params.due_in.matches('^[1-9][0-9]*[mhd]$')", "target_state": "due_pending", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}, {"type": "set_variable", "name": "invoice_number", "value": "event.context.evaluation.params.invoice_number"}, {"type": "set_variable", "name": "due_in", "value": "event.context.evaluation.params.due_in"}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {
      "name": "due_pending", "description": "The invoice is pending: the person's messages still go to invoice. When the timer fires, payments writes the person.",
      "entry_actions": [
        {"type": "schedule_timer", "timer_key": "payment_due", "fire_in": {"$ref": "state.due_in"}}
      ],
      "exit_actions": [],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.invoice@worker1", "menu": {"options": [{"name": "answer"}, {"name": "issued", "description": "You issued the invoice.", "params": {"invoice_number": {"type": "string"}, "due_in": {"type": "string", "description": "When it falls due, such as 2m, 1h or 30d."}}}]}}]},
        {"event_match": {"src": "AI.invoice@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'payment_due'", "target_state": "notifying", "actions": [{"type": "send_message", "target": "AI.payments@worker1", "meta": {"msg": "PAYMENT_DUE"}, "vars": {"invoice_number": {"$ref": "state.invoice_number"}}, "menu": {"options": [{"name": "answer"}]}, "payload": {"type": "text", "content": "The invoice in vars.invoice_number fell due and was not paid. Tell the person."}}]}
      ]
    },
    {
      "name": "notifying", "description": "Payments' reply goes to the person, and the conversation ends.",
      "entry_actions": [
        {"type": "schedule_timer", "timer_key": "payments_timeout", "fire_in": "120s"}
      ],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "payments_timeout"}],
      "transitions": [
        {"event_match": {"src": "AI.payments@worker1"}, "guard": "event.context.evaluation.reply != ''", "target_state": "closed", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "AI.payments@worker1"}, "guard": "true", "target_state": "closed", "actions": []},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'payments_timeout'", "target_state": "closed", "actions": []}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ]
}
```

**Atom 6, the catch.** For every definition with more than one state. It takes an agent's `none`,
its errors, and the answers that arrive after their wait. An error of the agent also tells the
person: when its provider gave no answer, the error carries the operator's text for the person in
`reply` (§4.1), and a `$ref` with a `default` sends the WF's own text for any other error.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "atom.catch",
  "description": "The basic loop with a wait for sales' answer and a catch: an agent's none and any error are noted in last_error, an error of sales' also tells the person, and sales' answer that comes after its wait still reaches the person.",
  "start_from": ["IO.api.shop@worker1"],
  "input_schema": {"type": "object", "required": ["type"], "properties": {"type": {"type": "string"}}},
  "initial_state": "thinking",
  "terminal_states": ["closed", "failed"],
  "states": [
    {
      "name": "thinking", "description": "The person's message goes to sales, which has a while to answer.",
      "entry_actions": [
        {"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}]}},
        {"type": "schedule_timer", "timer_key": "sales_timeout", "fire_in": "120s"}
      ],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "sales_timeout"}],
      "transitions": [
        {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'answer' && event.context.evaluation.reply != ''", "target_state": "listening", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]},
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "actions": [{"type": "forward", "target": "AI.sales@worker1", "menu": {"options": [{"name": "answer"}]}}]},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'sales_timeout'", "target_state": "listening", "actions": [{"type": "set_variable", "name": "last_error", "value": "'sales did not answer in time'"}]}
      ]
    },
    {
      "name": "listening", "description": "Waits for the person's next message.",
      "entry_actions": [{"type": "schedule_timer", "timer_key": "idle", "fire_in": "30m"}],
      "exit_actions": [{"type": "cancel_timer", "timer_key": "idle"}],
      "transitions": [
        {"event_match": {"src": "IO.api.shop@worker1"}, "guard": "true", "target_state": "thinking", "actions": []},
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'idle'", "target_state": "closed", "actions": []}
      ]
    },
    {"name": "closed", "description": "The conversation ended.", "entry_actions": [], "exit_actions": [], "transitions": []},
    {"name": "failed", "description": "An action failed.", "entry_actions": [], "exit_actions": [], "transitions": []}
  ],
  "catch": [
    {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.option == 'none'", "actions": [{"type": "set_variable", "name": "last_error", "value": "'sales answered none'"}]},
    {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.payload.type == 'error'", "actions": [{"type": "set_variable", "name": "last_error", "value": "'error: ' + event.payload.code"}, {"type": "send_message", "target": "IO.api.shop@worker1", "meta": {"msg": "SALES_ERROR", "context": {"io": {"$ref": "event.context.io", "default": {}}}}, "payload": {"type": "text", "content": {"$ref": "event.payload.reply", "default": "Sorry, something went wrong on our side. Could you write that again?"}}}]},
    {"event_match": {}, "guard": "event.payload.type == 'error'", "actions": [{"type": "set_variable", "name": "last_error", "value": "'error: ' + event.payload.code"}]},
    {"event_match": {"src": "AI.sales@worker1"}, "guard": "event.context.evaluation.reply != ''", "actions": [{"type": "forward", "target": "IO.api.shop@worker1"}]}
  ]
}
```

**Rules across atoms:**
- **Keep a conversation bounded:** `done` delivers the agent's answer, then waits for the person's
  next message. Never ask an agent again with the same message.
- **The catalog only grows:** a known option keeps its name and its params. A meaning that changes
  takes a new name.
- **Answers in any state:** a person who writes twice gets two answers, and a decision may cross an
  answer to the person. Handle an agent's answers wherever they can arrive, or in the catch.
- **Late events:** handle a message where it can arrive. Use an internal transition when it must
  not leave the state, and guard the catch with a state variable when it must not move the
  instance.
- **A handover between agents carries nothing by itself.** The agent that takes a conversation
  sees its own turns with the person, and what people said to each other while it held the
  conversation or before any agent did; never another agent's turns, so no agent takes over
  another's role.
- **What people said to each other reaches the agent; its role decides whether to use it.** Each
  such line names its writer and whom it was to. When the agent must not use it (what two people
  said in private, say), write that in its role. When it must
  know something to go on (a state, a result, an order's number), the workflow passes it on in the
  message it sends, as Case 4's `handback` carries its `note`. Otherwise the person tells it, or it
  asks.

#### 4.2.7 Checking, deploying and operating a WF

- **Check, show, deploy.** `wf_rules_check` validates a definition without staging or applying it,
  and names each error's exact path.
  - In chat, check every definition, show the operator what it does, and only then deploy.
  - In the pipeline, the designer's workflows are checked before the plan, and a refusal comes back
    to the designer.
- **A solution runs on one hive. This is a rule, not a preference.** A workflow and every agent
  (`AI.*`) and workflow (`WF.*`) its definition names run on the same hive: deploy the workflow on
  its agents' hive, and create a new agent on the hive of the workflows that will use it.
  - SY.wf-rules refuses any other definition, at the check and at the deploy: `COMPILE_ERROR`,
    `a solution's WFs and agents run on one hive, this one (<hive>)`, with each path it found.
  - IO nodes are the doors, and may run on any hive.
  - Why: cognition, on the agents' hive, takes the turns the workflow relays between people, so
    the agent that takes a conversation back sees what was said meanwhile.
- **A workflow's name** is lowercase letters and digits, in parts joined by dots, the first
  starting with a letter: `sales`, `sales.gate0195`, never `sales-gate`. Its runtime is
  `wf.<workflow_name>`, and the runtime naming policy has no hyphen; the check refuses one.
- **The manifest:** `desired_state.wf_deployments[i]` holds `hive`, `workflow_name`, `definition`
  and `ownership`, and `tenant_id` for a workflow its hive does not have yet. The pipeline deploys
  with `auto_spawn` and that tenant, so a node that does not exist is spawned.
- **In chat,** a first deploy is `wf_rules_compile_apply` with `auto_spawn: true` and `tenant_id`.
- **A deploy whose node does not run the definition is refused,** `502 WF_NODE_NOT_DEPLOYED`:
  the package is published and the definition is current (`config_version`), but its WF node was
  not moved onto it. `error_detail` says which step failed and why, after *"Package published"*:
  the rebind of the node's config (SY.wf-rules' `set_node_config` through SY.admin), the read of
  the node's state (`get_node_config`), its restart, or a first deploy's spawn (a tenant that
  does not exist, or none named); `wf_node` (`action`, `error` or `reason`) says the same.
  - It has no `retryable`, on purpose (FINDINGS A-344): nothing sends it again by itself. Never
    stage it again blindly: read what happened first.
  - *"rpc timeout"* (`target=SY.admin@motherbee`) means SY.admin, or the orchestrator of the WF
    node's hive behind it, did not answer within SY.wf-rules' 10 s (15 s for a restart or a
    spawn): that hive's core was slow or stuck (a hung Syncthing stalls its orchestrator, FINDINGS
    A-343). A rebind that timed out may have been written all the same, and the hive's
    orchestrator then moves the running node onto the new version within a minute.
  - Read `wf_rules_get_status`: `wf_node.deployed_version`, the version the node's config names
    (`0.0.<current_version>` once the deploy reached it), `wf_node.running` and `health_state`;
    and `get_node_status` of `wf_node.node_name`: `lifecycle_state`, `health_state`,
    `last_error`, `process.started_at`. A read that times out, or `wf_node.wf_node_timeout` true,
    says the hive does not answer yet: read again in a minute, and change nothing meanwhile.
  - Then: when the node's config names `0.0.<current_version>`, the deploy reached it: the node
    runs the definition from its first start after the deploy (`process.started_at`), which its
    hive's orchestrator makes within a minute; say so. When it still names the version before,
    once its hive answers, deploy the definition now current again, in a plan the operator
    confirms, with `wf_rules_compile_apply`: the same request after a compile_apply, and after an
    apply or a rollback, one of the definition `wf_rules_get_workflow` reads. It compiles it as
    the next version and deploys it, so it is safe to repeat; the backup is then the same
    definition, so a rollback no longer reaches the one before. A cause that is not the hive's
    answer (a tenant that does not exist, a spawn refused, a node that does not start: `FAILED`,
    its `last_error`) is the operator's: tell them what you read.
- **A change refused `409 BUSY` changed nothing** (FINDINGS A-307, since 0.1.139): a hive's
  SY.wf-rules takes one request at a time, and refuses at once a change (`wf_rules_compile_apply`,
  `wf_rules_compile`, `wf_rules_apply`, `wf_rules_rollback`, `wf_rules_delete`) whose turn came
  with less than 20 s left of SY.admin's 75 s wait for it, another request having run before it.
  `payload.retryable` is `true`: nothing changed, so the same request may go again as it was (in
  a plan, the step staged again for the operator's confirmation). Say so; never report it as a
  failed deploy or delete. A check and the reads are never refused so. A pipeline run whose step
  was refused so is blocked as "Pipeline execution stopped" (`failure_class` `EXECUTION_BUSY`,
  since 0.1.152): offer `retry`, which stages its plan again for the operator's `CONFIRM`.
- **A change answered `504 TIMEOUT` is no refusal, and may still complete:** a change whose turn
  came with 20 s or more of SY.admin's wait left runs with its 60 s, and can end past the 75 s.
  Never stage it again at once: first read `wf_rules_get_status`, which SY.wf-rules answers after
  the change has ended, in the order the requests came. Its `current_version` and
  `staged_version`, against what they were before, and its `wf_node` say what the change did;
  `WORKFLOW_NOT_FOUND` says a delete went through. A read that times out too is read again.
- **An update** starts from the deployed definition: read it with `GET
  /hives/{hive}/wf-rules?workflow_name=<name>` (`wf_rules_get_workflow`: its definition, version and
  hash), change only what the operator asked, and check it. Never rebuild it from memory. The
  update is one `wf_rules_compile_apply`, and the WF node restarts once.
  - A running instance keeps the definition it was born with, and a new conversation takes the new
    one.
  - `wf_rules_rollback` goes back to the version before.
- **A removal** ends the conversations still running. The pipeline's plan says how many there are,
  or that they could not be counted: a WF node that is not `RUNNING` keeps them, and the removal
  ends them. The operator's confirmation removes the workflow with `force`. To let them finish,
  wait; to end them one by one, cancel them.
  - Without `force` it is refused while the node runs instances (`INSTANCES_ACTIVE`) and when they
    cannot be counted (`INSTANCES_UNKNOWN`: the node is not `RUNNING`, or does not answer).
  - `ORCHESTRATOR_ERROR` from the WF node's config read, with `force` too (its detail says nothing
    was changed): ask again. Any other `ORCHESTRATOR_ERROR` may come from the node's kill, which
    may have stopped or removed it: read the workflow's status (`wf_rules_get_status`) before
    asking again.
  - A removal that answers ok has removed the workflow, its node and its state, also when
    `payload.packages_left` names versions of `wf.<workflow_name>` that stayed in the motherbee's
    dist: since 0.1.133 the purge of its versions never fails the delete. Each is `{runtime,
    version, error_code, detail, retryable, unanswered_hives}`: the version where the purge
    stopped and why (`RUNTIME_USAGE_UNKNOWN`, its `unanswered_hives` naming the hives not read;
    `RUNTIME_IN_USE`; `TIMEOUT`, no answer in time, 35 s at most, which SY.admin may still
    finish), and each after it `PURGE_STOPPED`; or one entry with no version, `DIST_UNREADABLE`,
    when the hive's dist could not be listed and none was removed. `retryable` says whether asking
    again, nothing changed first, may remove it: not for `RUNTIME_IN_USE` (its node is stopped or
    moved first), nor for a `RUNTIME_USAGE_UNKNOWN` SY.admin says is not retryable (a hive not
    read is a join that ended, whose `next` says what ends it, or the motherbee could not read its
    own nodes) and each `PURGE_STOPPED` after it, nor for `UNAUTHORIZED` and each `PURGE_STOPPED`
    after it (below). `payload.warning` says the workflow is deleted and what removes them. Say
    the workflow is deleted, and which versions stayed and why; never that the removal failed, and
    never run it again (it answers `WORKFLOW_NOT_FOUND`).
  - In a plan's answer cut to fit the frame, the step keeps `packages_left` short: each version's
    `runtime`, `version`, `error_code` and `retryable`, the first one's `detail` cut, and each hive
    not read with its `reason` and `next`. When that is cut too (`truncated_items`), read `GET
    /hives/motherbee/runtimes/wf.<workflow_name>` for the versions that stayed.
  - Those versions block nothing: a workflow created again under that name numbers its versions
    above them, and its deploy's purge removes them. To remove them sooner, offer one
    `remove_runtime_version` step each (hive `motherbee`) once every hive answers, in
    `packages_left`'s order, the runtime's current last (a step refused `RUNTIME_CURRENT_CONFLICT`
    goes after the others), in a plan the operator confirms.
  - A purge that stopped at `UNAUTHORIZED` (since 0.1.139) is the exception, for every version it
    left: another hive holds a `WF.<workflow_name>`, the node the first entry's `detail` names (a
    name deployed on two hives before 0.1.139, say), and SY.admin refuses this hive every version
    of the package alike (FINDINGS A-304). So the first entry is `UNAUTHORIZED` and each after it
    `PURGE_STOPPED`, none `retryable`, and any of them may be that node's current or backup. They
    stay until that hive's workflow is deleted, and meanwhile a deploy of the name on this hive is
    refused the same way (§7.5). Tell the operator which hive uses the name, and never offer to
    remove any of them: a `remove_runtime_version` the operator confirms is not refused so, and
    would take them from that hive.
  - `DIST_UNREADABLE` is the exception: it names no version, and until the hive's
    `dist/runtimes/wf.<workflow_name>` can be listed again, a compile of the name that names no
    version is refused (`WFRULES_ERROR`, nothing staged), so the workflow cannot be deployed again.
    Tell the operator to fix that folder first (the entry's `detail` says why); the versions to
    remove then come from `GET /hives/motherbee/runtimes/wf.<workflow_name>`, not from
    `packages_left`.
- **Operating instances** (the node is `WF.<workflow_name>`):
  - `wf_list_instances` (`hive`, `node_name`, `status`, `limit`): each instance's state, and its
    last change (`updated_at_ms`), which is not when it entered its state: that is its last
    `transition <from> → <state>` entry in `wf_get_instance`'s log;
  - `wf_get_instance` (`hive`, `node_name`, `instance_id`, `log_limit`): its input, its state
    variables (`waiting_for` and `last_error`, when the definition keeps them), and its last log
    entries;
  - `wf_cancel_instance` (`hive`, `node_name`, `instance_id`, `reason`): it ends the instance. Ask
    the operator first.

  An instance that waits long in one state is stuck when no timer of that state can fire: read its
  log.
- **A WF node that cannot use its instance store stays up** and says why in `get_node_status`:
  `DEGRADED` with `last_error` `store_unavailable` (a corrupt file, a full disk, a file system
  remounted read-only, a failed recovery), or `invalid_config` naming its `db_path` when that path
  cannot hold the store (a directory, a place it cannot write, a journal file `<db>-wal` or
  `<db>-shm` it cannot write), its config `FAILED_CONFIG` meanwhile. It takes no message (`NOT_TAKEN` `unavailable`), the instance
  verbs answer `STORE_ERROR` (`node_not_configured` for a bad `db_path`), and it opens the store
  again every 30 s, ready as soon as it opens. A `db_path` the operator changes is a config change,
  applied at the node's restart.
- **Which `wf.engine` a WF node runs** is in its `get_node_status`: `node_status.extensions.engine`,
  `{runtime, version, executable}` (the engine's version, and its binary's path), next to
  `runtime.resolved_version`, which is the workflow package's own version, not the engine's
  (FINDINGS A-302, since 0.1.139). `version` is null for an engine run by hand; a node on an engine
  before 0.1.139 shows no `engine`. After a release, a WF node moves to the new engine at its
  hive's next reconcile pass (60 s), once the engine has reached that hive.

#### 4.2.8 A capability's door

A capability's entry is a WF, its door (docs/wf-orchestration-v1.md §5.6): the ED's conscious asks
it within its turn, and the door talks to the capability's agents and connectors. A capability
never talks with people.

- **`start_from`** names the ED's conscious, `AI.<short_id>@<hive>`, which SY.deploy writes. A
  capability for all of a tenant's EDs has `[{"consciouses": "tenant"}]` instead.
  - The WF checks the sender in identity, as the conscious of an ED it serves. Anything else is
    answered `UNAUTHORIZED`.
- **Each request starts an instance of its own.** Its input is the request's `input`, which
  `input_schema` checks (`INVALID_INPUT` otherwise). Its thread is its own, the one its agents
  answer on.
  - The initial state's entry actions run on the request, a system message: never a
    `keep_message`, nor a forward of the event. Branch with an internal event, as atom 1 does.
  - `event.payload.ed_ilk` and `event.payload.conversation` hold the ED and the person's
    conversation: keep them with `set_variable` when an agent needs them.
- **`reply`** answers the request, once: `{"type": "reply", "status": "done", "result": {...}}`.
  - `status: error` takes an `error_code`, and `status: pending` says the result comes later.
  - The conscious waits 60 s for it, and a timer fires 60 s ahead at the earliest. A request that
    may take longer replies `pending` at once.
  - A second reply is not sent, and the log says so.
- **`notify`** gives the result after a reply `pending`, from any state, a timer's fire included:
  `{"type": "notify", "status": "done", "result": {...}}`. It goes to the conscious that asked, on
  the person's conversation; the conscious tells the person.
- **Files go with `files`,** on a `reply` or a `notify`: `{"$ref": "event.payload.attachments"}`
  passes on the files of the agent's answer, the ones it made (a PDF, a sheet). The WF never reads
  a file: it passes on the blob refs of the messages it gets, at most 8; anything else fails the
  action. The conscious gets them as its turn's files: its answer to the person carries them,
  unless its case tools send them by name.
- **Never send the conscious a message:** only `reply` and `notify` reach it. A send or a forward
  to it is a `COMPILE_ERROR`, since it would start a turn whose answer comes back (a loop). Nor
  wait for one from it: the WF drops every message of a conscious but its request.
- **An action for a registered person only:** add `"requires_registration": true` to the action in
  `request_actions` (docs/registration-by-capability-v1.md; from 0.1.228). Use it
  for what needs the person identified, an order or a sale, and leave it off what a stranger may
  ask, a price.
  - The door checks the person of the conversation before the WF runs. A registered person
    (`complete` or `partial` in identity) passes.
  - Anyone else is refused with `REGISTRATION_REQUIRED`, and the door asks the frontdesk to
    register them. The frontdesk asks the person their name through the ED's own channel, and the
    ED's answer of that turn is not sent. When the person is registered the ED asks the action
    again by itself.
  - Where there is no person to ask (a request from a turn with no human writer, or a conversation
    that takes no answer) the door answers `PERSON_REQUIRED`.
  - Every request to such a door must name its action in `input.action`: require it in
    `input_schema`, with the actions' names as its `enum`. An input that names none of them is
    `INVALID_INPUT`.
  - The person checked is who writes in the conversation. Someone an order is for is the order's
    datum.
- **The help is the interface.** The conscious reads `WF_HELP`: the `description`, the
  `input_schema` and the `request_actions`, each `{"name": "invoice_state", "description": "..."}`
  as `input.action` names it. Write them for the conscious's model.
  - It reads them in every turn, ahead of the message (since 0.1.199), so the `description` is
    what decides whether the conscious asks: say what the capability covers and when to ask it.
  - For a field the model also knows (a product's support, a policy), say to ask it every
    question of that field, even one it could answer itself: otherwise it answers alone.
- **A failed state** may hold both a `reply` and a `notify` of the error, each with `on_error:
  continue`. The one that fits goes.

The smallest door: an agent reads the CRM, and the door answers within the turn.

```json
{
  "wf_schema_version": "1",
  "workflow_type": "door",
  "description": "Invoices: the state of an invoice, by its number.",
  "start_from": ["AI.ed4qm7k2xa@worker1"],
  "request_actions": [{"name": "invoice_state", "description": "The state of an invoice, by its number."}],
  "input_schema": {"type": "object", "required": ["action", "number"], "properties": {"action": {"type": "string", "enum": ["invoice_state"]}, "number": {"type": "string"}}},
  "initial_state": "reading",
  "terminal_states": ["answered", "failed"],
  "states": [
    {
      "name": "reading",
      "entry_actions": [
        {"type": "send_message", "target": "AI.billing.ed4qm7k2xa@worker1", "meta": {"msg": "INVOICE_STATE"},
         "payload": {"type": "text", "content": "Read this invoice's state in the CRM."}, "vars": {"number": {"$ref": "input.number"}},
         "menu": {"options": [{"name": "found", "description": "The CRM has the invoice.", "params": {"state": {"type": "string", "enum": ["paid", "pending", "overdue"]}}}]}}
      ],
      "transitions": [
        {"event_match": {"src": "AI.billing.ed4qm7k2xa@worker1"}, "guard": "event.context.evaluation.option == 'found'", "target_state": "answered",
         "actions": [{"type": "reply", "status": "done", "result": {"state": {"$ref": "event.context.evaluation.params.state"}}}]},
        {"event_match": {"src": "AI.billing.ed4qm7k2xa@worker1"}, "guard": "true", "target_state": "answered",
         "actions": [{"type": "reply", "status": "error", "error_code": "INVOICE_NOT_FOUND"}]}
      ]
    },
    {"name": "answered"},
    {"name": "failed", "entry_actions": [{"type": "reply", "status": "error", "error_code": "CAPABILITY_FAILED", "on_error": "continue"}]}
  ]
}
```

A request that takes long: go/nodes/wf/examples/packages/wf.capability.billing (`reconcile`).

### 4.3 IO nodes

> **Only the mailbox and Slack, and only as connections.** Since 0.1.179 the channel IOs are
> written again, one by one, on the IO skeleton. Since 0.1.189 the first is installed:
> `io.email.imap`, an ED's mailbox over IMAP and SMTP. SY.deploy launches it as an ED's connection
> (`email-imap` 2, §4.4.7): never `run_node` it or stage it in a plan. A second is installed,
> `io.chat.slack` (`chat-slack` 2 since 0.1.241, a connection too): the ED is a member of the
> Slack workspace, through one Slack app for the whole workspace, and takes and answers direct
> messages. Channels and group conversations are not in yet: tell the operator so.
> No other channel IO is installed (WhatsApp, the HTTP API and the rest): never `run_node` one
> or stage it in a plan, and tell the operator that channel is not available yet. Where the
> workflow sections above name `io.slack`, `io.wapp` or `io.api`, they say how those IOs were.

**A channel its provider calls has one door** (Slack, since 0.1.241; docs/edge-ingress-spec-v6.md
§18). It is one public address on the installation's edge for the whole channel, shared by every
node of that channel.

- A node asks for its channel's door by itself when it starts. Opening or closing a door is never
  yours: do not plan `externalize` for a channel.
- Read it with `GET /channels/<channel>/door` (`get_channel_door`), for one
  `GET /channels/slack/door`: `open`, and with the door open `public_url`, the address the
  provider is given (for Slack, the app's events Request URL). A connection's `cd_get` shows the
  same `door` block beside its node.
- That address holds the door's key. Give it to the operator who asks for it, and never write it
  in a plan or a note.
- A node whose connection says `connecting` and whose status names `door.last_refusal` is
  waiting for its door: read the refusal's code and text to the operator. It asks again by
  itself.
- `door.calls` in the node's status counts the calls that reached it and the ones that passed
  its check. Calls that reach it and none that passes point to the provider's signing secret in
  the connection's vault entry.

Use for external ingress/egress only:
- HTTP/API
- Slack
- WhatsApp
- email
- webhooks

Do not assume an `IO.*` node should do:
- internal routing
- workflow branching
- policy resolution
- generic relay of business traffic

### 4.3.1 Public generated artifacts (`/public/<key>`)

Use this circuit when an `AI.*`, `IO.*`, or `WF.*` producer must expose an already-generated file
through the public edge, including a self-contained interactive HTML report.

The ownership and call path are fixed:

1. The producer writes and promotes the content with the Blob SDK and obtains a `BlobRef`.
2. The same producer calls `SY.admin@<hive>` with
   `RouterDispatcher::send_admin_rpc(AdminCommandRequest { action: "publish_artifact", target: None, ... })`.
3. The router-stamped producer identity is authoritative. Admin resolves its tenant, authorizes and
   records the publication, `SY.blob` curates the bytes, and `SY.edge` serves `/public/<key>`.
4. To revoke the link before it expires, the same producer calls `unpublish_artifact` on its own
   publication, with the returned `publication_id` or the key of the link (`/public/<key>`). Each
   publisher takes its own pages down, an `AI.*`, `IO.*` or `WF.*` node alike, and only its own
   (FINDINGS A-243, since 0.1.137; before, only `AI.*` might). Any page also ends at its expiry or
   by the operator.

**Taking a page down is the operator's,** whoever published it (FINDINGS A-120):

- Stage `unpublish_artifact` with `fluxbee_plan_compiler`: one step, with exactly one of
  `publication_id` (`pub:<uuid>`) or `key`, the last segment of the page's link. Of
  `https://<host>/public/<key>`, pass only `<key>`. The step takes no `hive`.
- The operator confirms the plan, and SY.admin's executor takes the page down as the operator. The
  link stops working at once, for everyone who has it.
- A page already down or expired answers `unpublished: false`; a link or id no publication has,
  `NOT_FOUND`.
- **Which pages are up:** read `/artifacts` with `fluxbee_system_get`
  (`list_published_artifacts`, FINDINGS A-212). Newest first, each page with its
  `publication_id`, `status`, `filename_original`, `content_type`, `size`, `tenant_id`,
  `publisher_l2_name`, `created_at` and `expires_at` (epoch seconds). It pages like the other long
  lists (§10.1.1). To take one down, stage `unpublish_artifact` with its `publication_id`.
- The list never shows a link's key, whole or in part: the key is the permission to read the page.
  Never ask for one, and never repeat one in a summary or the chat. When the operator pastes a
  link, its key may go in the `unpublish_artifact` step, as above (the logs keep only its
  SHA-256).
- A page stays up until it is taken down (`unpublish_artifact`; the factory reset takes every
  page down) or expires. Its expiry is fixed when it is published and never renews: 24 h by
  default, 30 days at most. Then the edge stops serving it, and SY.admin's sweep retires it.
- **No removal is refused for a page** (FINDINGS A-242). A node's purge (`kill_node` with
  `purge_instance`, `remove_node_instance`, `teardown_node`), a workflow's delete
  (`wf_rules_delete`) and `remove_hive` go on with the pages up, and the pages stay public until
  they expire. Do not stage `unpublish_artifact` steps before a removal, unless the operator asks
  for the pages to come down.
- **After the removal, say what stays public.** The removal's answer names the pages it left up
  in `payload.pages_left_up`: `count`, `pages` (each with its `publication_id`, `expires_at` in
  epoch seconds, `status`, `filename_original`, `publisher_l2_name`, `tenant_id` and
  `edge_node`), and `more`, the pages it did not name. The step's `result_preview` carries it.
  It names the pages that expire soonest first, so the ones it leaves out stay public longest.
  When `more` is more than 0, the answer was cut (`output_truncated`, or `pages_left_up` cut
  short) or `count` is null, read `/artifacts` and pick the rows whose `publisher_l2_name` is the
  removed node (a hive's: its nodes, or an `edge_node` on it): name every page that stays up,
  each with its date.
- **After a removal that failed or timed out,** the answer names no page, yet the node may be
  gone already: the orchestrator may finish a purge whose answer timed out, and a workflow's
  delete that fails at its WF node's kill or after it (an `ORCHESTRATOR_ERROR` other than the
  config read's: the kill refused or not answered in time) may have purged its WF node. Read
  `/artifacts` for the node's pages before you report to the operator, and say which stay public
  as below. A workflow's delete that answers ok names its WF node's pages also when
  `packages_left` names versions that stayed.
- When `count` is more than 0, tell the operator which pages stay public and until when: each
  `expires_at` as a date. Offer to take them down now, one `unpublish_artifact` step each, in a
  plan the operator confirms; never stage it without their yes.
- A publish of the node under way at its purge is not stopped: its page may still go up within
  110 s, and the removal's answer does not name it. Read `/artifacts` again when that matters.
- After `remove_hive`, a page whose `edge_node` is on the removed hive is served no more once the
  hive's cleanup stopped its edge; taking it down releases only its copy (`edge_skipped`).

Rules for Archi:

- Publishing is behavior implemented inside the producer runtime: `publish_artifact` is **not** an
  HTTP/SCMD Admin operation and must not be emitted as an Admin executor step. Taking a page down
  is one (above).
- When designing or packaging such a producer, require the runtime to use the existing Blob SDK and
  generic `send_admin_rpc` path. Do not invent an `IO.*` relay, a second public server, or a new edge API.
- `publish_artifact` accepts only `blob_ref`, optional `presentation` (`inline` or `attachment`), and
  optional `expires_in_secs`. It does not accept `tenant_id`, publisher identity, paths, public keys,
  raw headers, SHA-256 filenames, or CSP.
- Query `get_admin_action_help publish_artifact` and `get_admin_action_help unpublish_artifact` for
  the live request and response contracts before specifying implementation details.
- The v1 URL is a bearer capability: anyone with the link can read it until expiry or unpublish.
  There is no public listing, upload endpoint, login, or tenant/session check on each read yet.
- Inline HTML may contain self-contained JavaScript for local interaction. It cannot call network
  APIs; edge enforces the fixed sandbox/CSP policy. Multi-file sites and service workers are out of scope.
- If expiration is not specified, Admin defaults to 24 hours and clamps requested lifetimes to the
  supported range. Do not build independent expiry policy into the producer.

### 4.3.2 Web exposures (SY.web)

An exposure is one host on the public edge, `<label>.<main name>`, leading to one fixed upstream
(Archi, a worker and a port, or a private address and a port) through `SY.web@motherbee`, the
hive's web node, and opened for a window by an enablement. A person enters with a one-time link,
then a session cookie. Design: [io-web-v2-stage-2-1](../io-web-v2-stage-2-1.md).

The label is one DNS label: 1 to 63 lowercase letters, digits and hyphens, a letter or a digit at
each end, never hyphens as its 3rd and 4th characters (a reserved `??--` label, as `xn--` is,
which the CA refuses). Anything else is refused at publish, `400 INVALID_REQUEST`, and never
folded to lowercase.

**Fluxbee Cloud alone changes them.** `publish_exposure`, `enable_exposure`, `disable_exposure`,
`unpublish_exposure` and `issue_exposure_link` reach SY.admin only through SY.cloud, Fluxbee
Cloud's door. For you, the operator and the executor each answers `403 UNAUTHORIZED`: never stage
one in a plan, and if one comes back `UNAUTHORIZED`, say that the change is Fluxbee Cloud's and
never retry it.
When the operator wants an exposure published, opened, closed, removed or a link, it is done in
Fluxbee Cloud. You never see a link, and never ask for one. Closing all of them at once is the
operator's brake, next.

**The operator's brake: `close_all_exposures`** (since 0.1.182). It closes every enabled
exposure at once, as `disable_exposure` closes one, and leaves them published, closed until
Fluxbee Cloud enables them again.

- **Stage it only when the operator asks** (an incident, "close every exposure"), with
  `fluxbee_plan_compiler`: one `close_all_exposures` step with no args. The operator confirms the
  plan, and SY.admin's executor runs it as the operator. It is closed to the mesh: never send it
  as an `ADMIN_COMMAND` of your own (`403 UNAUTHORIZED`), nor as SCMD.
- **Say first what it does:** whoever is in an exposure is cut, every link and session failing at
  the next request, and Cloud has to enable each one again to reopen it.
- **It closes them all, never one by name:** a step with args is refused. Closing one exposure is
  Fluxbee Cloud's `disable_exposure`.
- **The answer:** `closed`, each closed exposure's view, and `count`; `count: 0` means none was
  enabled. `persisted: false`: SY.admin could not write its registry and tries again every minute;
  the exposures are closed all the same. `409 BUSY`: another exposure change was running; stage
  it again once the operator agrees. Report them.

**Reading them.** Read `/web/status` with `fluxbee_system_get` (`web_status`, a read; it always
answers 200). Its `exposures` part holds each exposure's view:

- `exposure_id` (`exp:<uuid>`), `label`, `host`, `url`, `upstream`, `published_at`;
- `state`: `closed`, or `enabled` until `enabled_until` (RFC 3339; Cloud renews before it ends);
- `certificate.state`, with `detail` and `retry_at`, and what each asks of the operator:
  - `covered`: the served certificate names the host. Nothing to do.
  - `pending`: an order is due or running, or the host's DNS name is resolved at the next check.
    Wait a few minutes and read again.
  - `waiting_dns`: the host's DNS name does not answer the main name's addresses (`detail` says
    what it resolves to). The operator adds or fixes the DNS record (a CNAME to the main name, or
    the same addresses); SY.admin resolves it again every 5 min (`retry_at`) and orders it then.
  - `failed`: the CA refused it (`detail` has its error: DNS, a CAA record, the edge); it is
    tried again after `retry_at`.
  - `held`: name-change orders go one per 15 min and five per 7 days, or the backoff or the CA's
    rate limit holds every order, until `retry_at`. To order now, the operator confirms a plan
    with `acme_renew` (`POST /acme/renew`; never past the CA's rate limit). With no `retry_at`, the
    served certificate is not this ACME account's: `acme_renew` replaces it.
  - `off`: no ACME client, or it is off (`/acme/status` says why): the operator certifies by hand.
- `route.state`: `acknowledged` (the edge serves the host), `pending` (pushed again every minute),
  or `no_edge` (no public edge resolves);
- `io_web.state`, SY.web's: `acknowledged` (SY.web holds the current set), or `pending` (SY.web
  has not taken it: stopped, restarting or slow; it gets it within a minute of its return).

`web` lists the published hosts (`state` `published`, `none`, or `unreadable`: the registry file
could not be read at SY.admin's start, `reason` says why, and every change is refused until the
operator removes the file and restarts SY.admin; Fluxbee Cloud then publishes again). The file is
removed, never repaired: a repaired one keeps its older generation, and SY.web refuses every set
SY.admin pushes (`io_web.exposures.last_answer`: `refused`, `STALE_GENERATION`) until Fluxbee
Cloud's next change. `io_web.exposures` says what SY.web last answered and whether it holds each
open exposure's key. `/acme/status` shows the certificate's names and DNS resolutions.

**What the operator does:**

- An exposure Cloud cannot publish to a worker (`409 HIVE_ADDRESS_REFUSED`, since 0.1.152): the
  hive registry records that worker at an address SY.web never dials, one outside 10/8,
  172.16/12, 192.168/16 and fc00::/7, loopback, link-local, one of the motherbee's own, none, or a
  name that does not resolve; the detail names the worker, the address and the rule, and
  `get_hive` shows the address recorded. An upstream is reached at a private address only: tell
  the operator.
- hive.yaml's `web:` section is retired: Archi's own host is the exposure Cloud publishes with the
  upstream `archi`. A `web:` left in hive.yaml is ignored.

**Cloud's origins** (since 0.1.150, [io-web-v2-stage-2-2](../io-web-v2-stage-2-2.md) §2).
`publish_cloud_endpoint` takes an optional `cloud_origins`: the origins of the page of the Fluxbee
Cloud that manages this hive, `https://cloud.fluxbee.ai` for one, the only page that may frame its
exposures.

- Each is `https://<host>` with an optional port, lowercase as written, with no path (not even
  `/`), no `:443` and never an IP; at most 4, none twice. Anything else is refused
  (`INVALID_REQUEST`, naming the origin and the rule) before anything is minted.
- Absent keeps the ones kept, so a run that only rotates a lost token names none. `[]` clears
  them: no page frames an exposure, which then opens only in its own tab.
- **Changing them is running `publish_cloud_endpoint` again**, in a plan the operator confirms, and
  that rotates Cloud's token: say so before staging it, and the new token goes to the Cloud's
  operator at once (§4.5.1). Ask the operator for the origins; never guess them.
- An origin outside the hive's own domain is taken, but the session cookie does not travel into
  its page, so an exposure does not open inside it.
- When SY.admin could not write them to its file, the run's `warning` says so: it holds them in
  memory and writes them again every minute. To see the origins kept, read `/web/status`:
  `web.cloud_origins`, and what the edge took, `routes.acknowledged_frame_origins`.
- Nothing changes for you: your own page works the same inside Cloud's frame as on your port.

### 4.4 SY nodes

Every `SY.*` node is a core node, system infrastructure (an `RT.*` name is the router's own, a
core service too):
- `SY.orchestrator`
- `SY.admin`
- `SY.architect` (you)
- `SY.storage`
- `SY.identity`
- `SY.cognition`
- `SY.timer`
- `SY.wf-rules`
- `SY.frontdesk.gov`
- `SY.vault`
- `SY.config.routes`
- `SY.opa.rules`
- `SY.deploy` (on the motherbee; §4.4.7)
- `SY.edge` (on an ingress)

Normal operator requests should not create or redesign these.

**No node action stops, starts, restarts or removes a core node** (FINDINGS A-323). Each runs
under its own systemd unit, never as a node `run_node` launched; only an installation update
(§4.4.4) restarts a hive's core services, onto the release the motherbee holds:
- `kill_node` and `remove_node_instance` refuse an `SY.*` or `RT.*` name with `INVALID_REQUEST`
  and do nothing (since 0.1.134), as `teardown_node`, `start_node` and `restart_node` do. Never
  plan any of them for a core node, nor a config change followed by one (§7.3).
- A core service that stops does not stay stopped: its hive's orchestrator checks the router and
  each of the hive's other core services every 5 s, and starts any that is not running, so it is
  back within seconds. `SY.orchestrator` itself is the exception: stopped on its host, it stays
  stopped until it is started there or the host restarts, and reads of that hive's nodes get no
  answer meanwhile.
- When the operator asks to stop, restart or remove a core node, stage nothing: say that Archi
  cannot and that its hive keeps it running, as above, and ask what the operator wants to
  achieve. For one that misbehaves, read its status
  (`GET /hives/{hive}/nodes/{node_name}/status`) and the hive's drift alerts
  (`GET /hives/{hive}/drift-alerts`), and say what they show.

**A node with no room for a message refuses it** (FINDINGS A-295; since 0.1.143). This
holds for every node built on the Rust SDK:
- every SY node but `SY.timer`, `SY.wf-rules` and `SY.opa.rules`;
- the routers' stream;
- every AI node and every IO node.

Each such node holds at most 1,024 waiting messages (or 8 MiB) in each of its queues, and its
`system` messages wait in a queue of their own that goes first. Past that, the next message is not
taken: nothing of it ran, its sender gets `NOT_TAKEN` with reason `node_busy` and
`retryable: true`, and the node logs a warning, *rpc command channel full*, naming the queue. The
nodes built on the Go SDK do the same since 0.1.141.
- An answer that says *not taken* with `node_busy` names a node that was busy, not broken. Say
  which node, and that asking again later may pass.
- Never plan a restart, a kill or a config change for it.
- When it keeps happening, read that node's status and say what it shows.

### 4.4.1 Node teardown semantics

- `purge_instance=true` is a real tabula-rasa for orchestrator-owned node state: instance directory, timers, `node_ilk_map`, ILK, and dedicated vault secrets are removed. Routes, VPNs, and taps are not auto-deleted; teardown returns `routing_references` so the operator can clean those deliberately.
- Public pages are not: they stay up until they expire, and the purge is never refused for them (FINDINGS A-242). Its answer names them (`pages_left_up`): tell the operator which pages stay public and until when, and offer to take them down (§4.3.1).

### 4.4.2 Clearing a hive's cognition

`cognition_clear` makes one hive's `SY.cognition` drop everything it keeps, in memory, in its
file and in its memory region: every communication (contexts, reasons, scopes, memories,
feelings and last turns) and every episode (FINDINGS A-160). It cannot be undone: the hive's
agents lose the memory of every conversation.

- Use it only when the operator asks to forget a hive's conversations. Tell the operator which
  hive and what goes, then stage it with `fluxbee_plan_compiler`: one step per hive, whose only
  arg is `hive`.
- The operator confirms the plan, and SY.admin's executor runs it as the operator. It is closed to
  the mesh: never send it as an `ADMIN_COMMAND` of your own, nor as SCMD.
- Only the motherbee and the workers run a cognition; an ingress or an egress has none.
- The answer says what it removed: `removed.file` and `removed.memory`, each with
  `communications` and `episodes`. The cognition keeps running, empty: a thread's next turn starts
  its communication again.
- Each hive keeps its own copy of each episode: clearing one hive leaves the other hives' copies.
- The factory reset clears every hive's cognition itself.

### 4.4.3 The installation's AI settings

The installation's `ai` is its default provider and each provider's model. The SY nodes run on
it (you, SY.admin's executor, SY.cognition, SY.frontdesk.gov), and so does every AI node that names
no provider or model of its own. It is one installation file, the same version on every hive.
Only the motherbee's orchestrator writes it, and only through `set_installation_ai`. It holds no
credential: each provider's key is in SY.vault (`resource_type` `openai` or `anthropic`).

- **Read it** with `get_installation` (`GET /installation`, a read):
  - `motherbee.ai`, the values now, and `motherbee.state`;
  - `expected_version`, the version a change names;
  - `versions`, the newest 20 versions with their values and their `source` (`migration`,
    `operator`), oldest first; `versions_total` says how many there are, and while older ones
    remain `versions_next_before` is what lists them: `GET /installation?versions_before=<it>`
    (`versions_limit`, 1 to 100, asks another count);
  - `hives`, each hive's copy: `state` (`current`, `behind`, `pending`, `edited_by_hand`,
    `unknown`), `version`, and `applied`, the version it applied last and what it restarted.

  `GET /versions` holds the same, in each hive's `config` (the motherbee's lists `versions`).
- **Change it** only when the operator asks. Tell them what changes and what restarts (below),
  then stage it with `fluxbee_plan_compiler`: one `set_installation_ai` step, args `ai` and
  `expected_version`.
  - `ai` is the whole new `ai`: `motherbee.ai` from `get_installation` with what changes, every
    provider listed with its model, the default provider among them.
  - `expected_version` is `get_installation`'s.
  - The operator confirms the plan, and SY.admin's executor runs it as the operator. It is closed
    to the mesh: never send it as an `ADMIN_COMMAND` of your own, nor as SCMD.
  - Switching the default provider: every reader of the default needs a key of the new provider,
    and SY.admin refuses the change when one has none (`PROVIDER_KEYS_MISSING`, below). Check it
    with the operator before staging: `vault_list` with that `resource_type` in the root tenant
    (you, the executor, SY.cognition and SY.frontdesk.gov read theirs there) and in the tenant of
    each AI node that names no provider of its own.
- **Undo a change** by setting a previous version's values: its `ai` from `versions`, with the
  current `expected_version`. It becomes a new version. A core rollback never touches the file.
- **The refusals** write nothing:
  - `NODES_LEFT_WITHOUT_ENGINE` (A-11): the change switches the default provider or drops a
    provider, and the nodes it names would lose their engine. A node that names its model and not
    its provider would ask the new default provider for a model of the old one; a node that names
    its provider and not its model loses that model when the provider is dropped. Fix each first,
    as the operator decides: give it `behavior.provider` and `behavior.model` with
    `set_node_config`, the ones it runs now, in its whole `behavior` (§7.3). For your own
    `config.ai.model`: set it to null before the switch, and to a model of the new provider after
    it.
  - `HIVES_NOT_CHECKED`: a hive's AI nodes could not be read for that check. Retry once it
    answers.
  - `PROVIDER_KEYS_MISSING`: the change switches the default provider, and the readers it names
    (`missing`: each node, its tenant and the `resource_type`) would find no key of the new
    provider in SY.vault: none of their own, none assigned to them, no general one in their
    tenant. Tell the operator: they put the key in SY.vault (only the operator handles a key's
    value), or give that AI node its own `behavior.provider` and `behavior.model` with
    `set_node_config`, in its whole `behavior` (§7.3). Then stage the change again.
  - `KEYS_NOT_CHECKED`: SY.vault did not list a tenant's keys for that check. Retry once it
    answers.
  - `JOIN_IN_PROGRESS`: a hive is joining or being removed. Change it once that ends.
  - `INSTALLATION_EDITED_BY_HAND`: someone edited the motherbee's file by hand (`motherbee.state`
    is `edited_by_hand`). Tell the operator: they restore it, or choose to replace the hand edit
    with this change. Only on that choice add `replace_hand_edit: true`; never choose it yourself.
  - `VERSION_CONFLICT`: the file changed since you read it. Read `get_installation` again, show the
    operator what changed, and decide again with them.
  - `INSTALLATION_UNCHANGED`: the current version holds these values already.
  - `INVALID_AI_SETTINGS`: a provider listed without its model, the default provider not listed,
    or a field `ai` does not take.
  - `INSTALLATION_NOT_WRITTEN`: the motherbee holds no file yet. The operator fixes `ai` in the
    motherbee's hive.yaml and restarts `sy-orchestrator`, which writes version 1.
  - `TIMEOUT` (or `TRANSPORT_ERROR`): the write did not answer within 30 s. It is no refusal: the
    write may still land, since the motherbee's orchestrator takes its messages one at a time.
    Read `get_installation`: when its `expected_version` is past the one you sent, the version
    was written and applied on no hive, so finish each hive with `update` (below); when it is the
    same, nothing was written, and you may stage the change again.
- **What restarts where:** only the nodes that read `ai` at their start, and only when their
  engine, the default provider with its model, changed: SY.cognition and SY.frontdesk.gov on the
  motherbee, SY.cognition on each worker, nothing on an ingress or an egress. AI nodes take it at
  their next message. You and the executor take it at your next use, never restarted, so the
  change's answer reaches you. Another provider's model restarts nothing, except where the hive
  cannot vouch for what a reader runs: the first change a hive takes (nothing recorded yet), and a
  reader restarted since the hive's last change. Those restart once.
- **The answer:** `version` and each hive's `status`. `ok` on every hive is done; `partial` names
  the hives that are not ok, each with a `next` that says what finishes it:
  - `sync_pending`: the file had not reached it within 90 s;
  - `not_answered`: it did not answer, and it may hold the version already;
  - `error`: its `error_code` says why. A hive on a release before 0.1.122 answers
    `MANIFEST_INVALID` (it takes no category `config`): its core update comes first.
    `INSTALLATION_HASH_MISMATCH`: its copy holds the version with another content (edited by
    hand): the operator restores it, then `update` that hive;
  - `left_to_task`: another task of the installation's update (§4.4.4) held it until too little of
    the change's time was left to apply it, named in `detail`, so the change sent it nothing. Once
    that task ends, `update_installation` finishes it.

  None of these means "not applied". Check with `GET /versions` (each hive's `config`), and finish
  a hive with `update` for that hive: `category: config`, `manifest_version` and `manifest_hash`
  the new version's (`get_installation`). The run is not verified until every hive applied it.
  `skipped` names each hive whose join did not finish: no change reaches it. Tell the operator:
  finish its join or remove it, then `update` it the same way.
- **The change opens the installation's update** (§4.4.4) with the new version as its target's
  file and the motherbee's core as its core: `update` in the answer is its `{id, state}`.
  - A hive that did not answer stays pending in it, and SY.admin finishes it once by itself when
    the hive answers again: its core too, when it comes back behind the motherbee's release.
  - It replaces an open update (another target): the new one reads every hive again.
  - A hive that joins after the change gets the version at the next `update_installation`, which
    restarts its readers once.
  - The change is refused while an update run is under way (`INSTALLATION_UPDATE_RUNNING`), and
    when SY.admin cannot read its registry of hives (`HIVE_REGISTRY_UNREADABLE`, nothing written:
    the operator checks it, then you stage the change again). When the motherbee's own core is
    rolled back, no update opens (`update.not_opened` says why; the version is still applied).

#### Where the installation keeps its blob

The same installation file says how the installation keeps its blob (the files of messages,
agents' assets and people's documents, under `/var/lib/fluxbee/blob`):

- `replicated`: each hive holds its own copy and Syncthing carries the blobs between hives. An
  installation that never changed it is replicated, and its file names no `blob`.
- `shared`: the motherbee and every worker mount one NFS share at the blob's root. A file one hive
  writes is there for the others at once, and Syncthing no longer carries the blob's trees
  (`fluxbee-blob`, `fluxbee-dist-agent-assets`, `fluxbee-dist-people`). An ingress or an egress
  keeps no blob; published pages (`blob/public`) still reach the ingress by Syncthing.

- **Read it** with `get_installation`: `motherbee.blob` is what the file names (`{store,
  source}`, `source` being the share), and `hives.<hive>.blob_store` is what each hive holds:
  `keeps_blob`, and for a hive that keeps it `mount`, what is mounted at its blob root (`{source,
  fs_type}`, or null when nothing is).
- **Packages travel by the share too.** In shared mode the motherbee copies its dist (the
  workers' core, the packages, the policy, the installation file) onto the share and each worker
  copies it to its own disk, every 20 seconds; nothing runs from the share. A hive's
  `blob_store.dist` shows it: `side` (`gives` on the motherbee, `takes` on a worker), and
  `pending` with its reason while a copy has not ended. A share that does not answer delays a new
  package on the workers and stops no running node: tell the operator it is the share.
- **Mounting the share is the infra's work, never yours and never the product's:** the operator
  mounts the same NFS export, by the same name (`host:/export`), at `/var/lib/fluxbee/blob` on the
  motherbee and on every worker, with the motherbee's blob copied into it first. You cannot do it
  and no action does.
- **Change it** only when the operator asks, with `fluxbee_plan_compiler`: one
  `set_installation_blob_store` step, args `store` (`shared` or `replicated`) and
  `expected_version` (`get_installation`'s). Never name the share: the motherbee's orchestrator
  writes the one it holds. Before staging, read `get_installation` and tell the operator what each
  hive holds; it is closed to the mesh, as `set_installation_ai` is.
- **What it does:** SY.admin checks every hive first, then the motherbee's orchestrator writes the
  next version and every hive applies it. A hive whose store changes restarts its orchestrator
  (`restarted` names `sy-orchestrator`); its nodes keep running.
- **The refusals** write nothing, and each names the hives:
  - `BLOB_STORE_NOT_MOUNTED`: nothing is mounted at the motherbee's blob root;
  - `BLOB_STORE_NOT_SHARED`: what is mounted there is a disk of its own, not NFS;
  - `BLOB_STORE_NOT_ON_EVERY_HIVE`: a worker holds nothing at its blob root, or another share: the
    operator mounts the same one there, then you stage the change again;
  - `BLOB_STORE_USER_DIFFERS`: on a hive that keeps the blob the `fluxbee` user is not under the
    number every hive gives it (the refusal names each hive with its uid and gid): a hive made
    before that number existed. The operator renumbers the user on that hive by hand (its nodes
    stopped); no action does it;
  - `BLOB_STORE_STILL_SHARED` (to `replicated`): two hives still hold the same share: the operator
    unmounts it on all but one first;
  - `HIVES_NOT_CHECKED`: a hive could not be read: retry once it answers;
  - `INSTALLATION_UNCHANGED`: the installation keeps its blob that way already.
- **A hive without its share starts nothing.** In shared mode, a motherbee or a worker whose share
  is not mounted waits at its start: no node runs there, its orchestrator logs it each minute and
  raises one alert (`blob_store_absent`), and it goes on by itself once the share is mounted. Tell
  the operator it is the mount, not the product.
- **When the share is gone for good**, a waiting motherbee can write no version: the operator stops
  `sy-orchestrator` on each waiting hive, edits the `blob` section of its installation file to
  what is there (or removes it), and starts it; then you stage `set_installation_blob_store` with
  `replace_hand_edit: true` so that store is recorded as the next version.

### 4.4.4 The installation's update

One update brings every hive to what the motherbee holds: its core (the release installed on the
motherbee) and its installation file (§4.4.3). SY.admin keeps it on disk, one at a time, until
every hive is on it.

- **Run it** (`update_installation`) only when the operator asks: after a release is installed on
  the motherbee, to bring every hive to it, or to finish an open update. Stage it with
  `fluxbee_plan_compiler`: one `update_installation` step, args `reason` (a few words) and, only on
  the operator's choice, `include_rolled_back` (below). The operator confirms the plan, and
  SY.admin's executor runs it as the operator. It is closed to the mesh: never send it as an
  `ADMIN_COMMAND` of your own, nor as SCMD.
  - Each hive gets its core first (its services restart onto the release), then its config.
  - The answer comes once every core update answered: `ok` when every hive is on the target
    (`done`), or when the update is `held` (below); `partial` while the update stays open, with
    `pending` naming each hive not on it. A core that answered `restarting` is normal: SY.admin
    follows it to its settle and then applies its config.
  - After the plan runs, its verification follows the update by itself, up to 10 minutes, while its
    hives only move (a core restarting or settling, its config after it, a hive not read yet). The
    run is verified once the update is `done` or `held`: tell the operator which hives a held
    update leaves on the core they rolled back to. A hive in error, without an answer,
    `sync_pending` at its bound or left as it is keeps the run unverified: name each one with its
    `next`.
  - One run at a time: a second is refused with `INSTALLATION_UPDATE_RUNNING`, naming the one under
    way (wait for it; `get_installation_update` follows it). `HIVE_REGISTRY_UNREADABLE`: SY.admin
    cannot read its registry of hives, and changed nothing; the operator checks it, then runs it
    again. `MOTHERBEE_ROLLED_BACK`: the motherbee's own core is rolled back, so it names no release
    to bring the hives to: the operator installs a release on the motherbee first.
- **The installation's rollback:** the operator installs the previous release on the motherbee,
  then runs the update. It moves every hive back to the motherbee's release. An update left open
  for another release says `stale_target`: nothing acts on it until the next run replaces it.
- **Read it** with `get_installation_update` (`GET /installation/update`, a read; `history: true`
  adds the closed ones):
  - `update`: the open update, or the last one closed: its `id`, `state` (`open`; `held`, every
    hive on the target but those the operator rolled back, named in `held`; `done`; `superseded`),
    `target` (`core.version`, `config.version`), `stale_target`, and `hives`;
  - each hive's `core` and `config`: `state` (`on_target`, `pending`, `in_flight`, `excluded` with
    its `exclusion`, `unknown`), `reason`, `outcome` (`status`: `sent`, `ok`, `restarting`,
    `settled`, `sync_pending`, `error` with its `error_code`, `not_answered`, `excluded`; `by`:
    `explicit`, `automatic` or `background`; `seen: true` when a read found the hive on the target
    and no attempt moved it there), and `next`, what moves it;
  - `automatic`: the automatic step's one attempt on the hive, when it made one.

  `GET /versions` and `get_installation` carry its summary (`installation_update`, `update`).
  `not_answered` never means "not applied": the hive may hold the target already.
- **A held update** is A-5's one allowed divergence: every hive is on the target but those the
  operator rolled back (`core_rollback`), each with its config on the target. It needs nothing
  from you: the operator's per-hive `update` that moves such a hive back closes it `done`.
- **The exclusions**, each with its reason and the per-hive action that moves it, which only the
  operator decides:
  - **A hive the operator rolled back** (`core_rollback`): the update keeps its core as it is, the
    one divergence the operator chose; its config is still applied. To move its core too: a plan
    with `include_rolled_back: ["<hive>"]`, or `update` for that hive with `category: core`.
  - **A copy edited by hand** (`config.state` `edited_by_hand`): no update applies config to it.
    The operator restores it; then the update, or `update` with `category: config`.
  - **A hive before 0.1.122** takes no category `config`: its core goes first.
  - **The motherbee's file edited by hand** gives the update no config to apply, on any hive:
    `target.config_note` says so. The operator restores it, or makes it a version (§4.4.3).
- **The automatic step**, SY.admin's own while an update is open: a hive that did not answer
  (`not_answered`) and answers again gets the update finished, once per hive and target, core then
  config, with the same waits. A core it finds already under way is only followed, and the step
  stays for later. It never acts on a hive rolled back by the operator, one ahead of the motherbee
  (on a newer release), or one with a copy edited by hand: each is recorded `excluded`. It never
  tries a hive twice: an error, or a copy that did not arrive in time, is left for the operator
  with its `next`. It opens nothing: only a run opens an update.
- **What SY.admin reads by itself** while an update is open: a hive in flight every 3 s, and again
  at once when its core update restarts it and a read gets no answer within 10 s (its
  orchestrator restarting itself, a few seconds off the mesh); a hive that did not answer, only
  once it shows up connected again (checked every 30 s, without asking it); a hive left as it is,
  or in error, every 10 minutes. The operator's per-hive `update` or `core_rollback`, a join and a
  removal make it look at that hive at once, and so does your read of `get_installation_update`. A
  core that did not settle stays pending until its record changes: run the update again, or the
  per-hive `update`.

### 4.4.5 A worker behind the egress

When the motherbee declares an egress (`egress.gateway_ip`), a worker that joins after it reaches
the internet through it. A worker that joined before keeps its own route until the operator puts it
behind the egress (docs/edge-egress-nat-spec.md §15). `set_hive_egress` does it, one worker at a
time; `clear_hive_egress` takes a worker back.

- **See where each worker stands** in `GET /versions` (or `GET /hives/<hive>/versions`): its
  `egress.state`, `behind`, `not_behind` (joined before the declaration), `other_gateway` (the
  declaration changed since), `drifted` (the section is right, the route is not), null without a
  declaration; and `egress.last_switch`, its last switch and how it ended. When a worker is
  `not_behind`, tell the operator. Never stage the action on your own.
- **Before staging, tell the operator what changes:**
  - the worker's agents reach the internet through the egress from then on, so the egress becomes
    their dependency: an egress down cuts every agent's provider on that worker;
  - a call an agent has in flight at the switch may fail once: run it while the agents are idle;
  - afterwards SSH reaches the box only from its own subnets and the more specific routes it has
    (the answer's `ssh_reachable_from`), and from the hypervisor's console. A network the operator
    manages it from that is reached through the default route needs a static route at the OS level
    first; name it in `access_from` so the check sees it. A session that comes through a tunnel (a
    VPN) passes the check, but the switch may cut it: say so when the operator works that way;
  - while the switch runs (under a minute), a core update or a core rollback of that worker is
    refused (`EGRESS_SWITCH_OPEN`): run them before or after it.
- **Stage it only when the operator asks**, with `fluxbee_plan_compiler`: one `set_hive_egress`
  step per worker, args `hive` and, when the operator names the networks they manage it from,
  `access_from` (IPv4 addresses or networks). The steps run one after the other: SY.admin runs one
  egress action at a time. The operator confirms the plan, and SY.admin's executor runs it as the
  operator. It is closed to the mesh: never send it as an `ADMIN_COMMAND` of your own, nor as
  SCMD.
- **What the worker does:** it checks before anything moves, switches its default route to the
  gateway with IPv6 off, probes the internet through the egress, and keeps the switch only once the
  motherbee confirms it within 15 s. Otherwise it puts the route, IPv6 and its files back.
- **The answer:** `status` `ok` with `outcome` `switched` (or `unchanged`: it was behind the declared
  egress already), the `gateway_ip`, the `previous_gateway`, `ipv6_blocked`, `internet_reachable`
  with the `probe` (`url`, `attempts`, `reason`), `ssh_reachable_from`, and `timings_ms` per step.
  Report them.
- **The way back** is `clear_hive_egress`, staged the same way (args `hive`, `access_from`, and
  `gateway_ip` only when the worker refuses with `PREVIOUS_GATEWAY_UNKNOWN`). It puts back the route
  the worker had before the egress, which the worker's record keeps, and its IPv6. It is the way
  around an egress outage while the egress is fixed. Its probe is reported and decides nothing.
- **The refusals change nothing** (`outcome: refused`). Each comes with what it means and what the
  operator can do:
  - `NOT_A_WORKER`: the motherbee (Fluxbee never rewrites its route), an ingress, an egress, or a
    hive whose join is not done.
  - `NO_EGRESS_DECLARED`: the motherbee declares no `egress.gateway_ip`. `NO_REACHABILITY_URL`: its
    `egress` names no `reachability_url`, and the switch is judged by a probe of it. Both are a hand
    edit of the motherbee's hive.yaml and a restart of its `sy-orchestrator`, the operator's.
    `EGRESS_DECLARATION_INVALID`: a declaration the join would refuse.
  - `INSTALLATION_UPDATE_RUNNING`: an installation update is under way, or acts on that worker.
    `JOIN_IN_PROGRESS`: the worker joins or is being removed. `EGRESS_SWITCH_OPEN`: another egress
    action runs, on that worker or another (one at a time), named in the refusal. Stage it again once
    that ends.
  - `INVALID_REQUEST`: among others, a body that names another hive than the step's `hive`.
  - `HIVE_UNREACHABLE`: the worker's orchestrator is not on the mesh.
  - `GATEWAY_NOT_ON_LINK`: the egress' gateway is not on a subnet the worker is connected to: the
    egress' LAN leg must be on the worker's network, or the worker's own router must send its
    traffic there.
  - `UPLINK_ON_DEFAULT_ROUTE`: the worker reaches the motherbee through its default route (or by a
    host name, over IPv6, or through a tunnel, whose own packets may take the default route): after
    the switch the mesh would go through the egress. The motherbee's network needs a route of its
    own on the worker first, on a connected subnet or through a route that is no tunnel.
  - `ACCESS_ON_DEFAULT_ROUTE`: a live SSH session, or an `access_from` entry, reaches the worker
    through its default route: the operator adds a static route at the OS level for it through the
    current gateway, both named in the refusal. Fluxbee adds no route of its own.
  - `DEFAULT_ROUTE_MULTIPATH`: the worker's default route is a multipath route (or goes through a
    nexthop object), which the switch could not put back: the operator gives it a default route
    through one gateway first.
  - `PROBE_UNAVAILABLE`: the worker has no `curl`. `EGRESS_GUARD_UNREADABLE`: a check could not
    read the worker's routes, sshd's ports or a device in time; retry once, then tell the operator.
  - `PREVIOUS_GATEWAY_UNKNOWN` (a clear): the worker joined after the declaration, so it keeps no
    route from before; ask the operator for the gateway, then stage the clear with `gateway_ip`.
- **A revert** (`outcome: reverted`) means the worker tried and put everything back:
  `EGRESS_PROBE_FAILED` (the internet does not answer through the egress; `probe.reason` says why:
  no DNS, no connection, a timeout), `EGRESS_IPV6_UNMANAGED`, `UPLINK_ROUTE_CHANGED`,
  `EGRESS_SWITCH_FAILED`, `EGRESS_COMMIT_FAILED`, `EGRESS_CONFIRM_MISSED`. Tell the operator which,
  with its message; the egress is the place to look for a probe that failed. A non-empty
  `revert_problems` lists what the revert could not put back: report each, and the operator checks
  the worker's route from its console.
- **`EGRESS_NOT_ANSWERED`** (`outcome: not_answered`, whatever its `step`), and an answer SY.admin
  did not get (`TIMEOUT`), never mean "not applied". Read `GET /hives/<hive>/versions` and report
  its `egress.state` and `egress.last_switch`: the worker kept the switch only if it got the confirm
  and committed, and otherwise reverted by itself; with `step: commit` it took the confirm and may
  still have committed. A worker on a release before this action ignores it, and nothing changed:
  the operator brings it to the motherbee's release first (`update_installation`).

### 4.4.6 A removed hive's system ILKs

Each hive's SY nodes have system ILKs, `SY.<node>@<hive>`. They are never deleted on their own: an
ILK is history, since what a node did names its ILK. When a hive is removed, or a release stops
running a node, its system ILKs are **retired** (FINDINGS A-191): marked, reversibly, out of every
lookup and of the identity SHM, their rows kept. `list_ilks` with `include_deleted=true` shows them,
`deleted_reason` `retired: hive` or `retired: node`.

- **After `remove_hive`**, read `payload.system_ilks_retired` in its answer (the step's
  `result_preview` carries it):
  - `count` a number: the hive's system ILKs are retired (`ilk_ids`; `already_retired` counts the
    ones retired before). Tell the operator.
  - `count` null: the hive is removed, its ILKs are not retired (`error_code` says why, and
    `warning` says so). Never stage `remove_hive` again: the hive is gone, and it would answer
    `NOT_FOUND`. Stage `retire_hive_ilks`, args `hive_id` (the removed hive), in a plan the operator
    confirms, once what failed answers again (`DB_NOT_READY`, a timeout).
- **Also after `remove_hive`**, read `identity_key_cleanup` in its answer. `delete_failed` means the
  removed hive's identity key is still on the motherbee, and a box the removal's cleanup did not
  reach (`remote_cleanup` other than `socket_ok`) may still run with that key. Tell the operator.
  A new `add_hive` under that name deletes that key before it writes anything, so that box no
  longer reads or writes the identity store with it (FINDINGS A-301, since 0.1.139); when it
  cannot delete it, the join is refused `IO_ERROR` naming the file, nothing written: the operator
  deletes `/var/lib/fluxbee/identity/keys/<hive>.key` on the motherbee (the orchestrator also
  deletes it at its next start), then the join is asked again.
- **A box `remove_hive` did not reach** (`remote_cleanup` other than `socket_ok`), whatever
  `identity_key_cleanup` says, keeps its install and its mesh certificate. The router admits that
  certificate again once a hive of that name is listed (leaf pinning is not built, FINDINGS A-48),
  and a join that finds that box's `SY.orchestrator` online takes it over the socket, even when
  the join's address names another box, with no identity key and no new certificate (FINDINGS
  A-335).
  Tell the operator, and do not stage `add_hive` under that name until the operator has stopped
  that box's install or confirms the box is gone.
- **`syncthing_peer_cleanup: kept_for_other_hive`** in a `remove_hive` answer (since 0.1.139,
  FINDINGS A-299): the removed hive's Syncthing device stays linked, because another hive's entry,
  named in `syncthing_peer_kept_for`, records the same device (the same box joined again under
  another name). Unlinked, it would cut that hive off. Tell the operator; the device goes with the
  last entry that records it. `kept_registry_unread`: the registry could not be read whole, and the
  motherbee removes the device later, once nothing records it.
- **A hive removed before this was built** (worker2, the throwaway gate workers before 0.1.133):
  its system ILKs are still active. On the operator's word, stage one `retire_hive_ilks` step per
  hive. Running it again is safe: it answers `count` 0.
- **It has no SCMD.** The catalog's example (`curl -X POST /hives/<hive>/system-ilks/retire`) is
  SY.admin's HTTP form: SCMD in this chat does not map it, and an operator's SCMD of it answers
  `unsupported SCMD path`. Never offer it as SCMD; stage the plan step.
- **Its refusals:** `HIVE_NOT_REMOVED` (409) for the motherbee and for a hive the registry still
  lists, a join in flight included: never retire a hive that runs, remove it first on the operator's
  word. `HIVE_REGISTRY_UNREADABLE` (503): retry once, then tell the operator. `INVALID_REQUEST`
  (400): a name that is no hive id.
- **SY.identity retires by itself** the ILKs of the SY nodes its release no longer runs on a hive
  (`retired: node`; SY.policy's since 0.1.79), and a hive joined again under the same name gets its
  ILKs back unmarked. Nothing to stage for either.
- **Purging a retired system ILK** (`purge_ilk`) is final. Stage it only on the operator's explicit
  word, and only for one that made no history: no LLM usage of its node (`get_llm_usage` grouped by
  node, over all its time), no message from or to it in the message log, no conversation SY.cognition
  keeps under it. When you cannot tell, it made history: leave it retired, and say why. SY.policy's,
  which ran in PROD for months, stay retired. SY.identity refuses to purge a system ILK that is not
  retired, and refuses `delete_ilk` and `restore_ilk` of any system ILK (`SYSTEM_ILK_PROTECTED`).
- **The operator can type an identity's lifecycle as SCMD** (since 0.1.152), on SY.admin's own
  paths: an ILK's mark (`DELETE /hives/<hive>/identity/ilks/<ilk_id>`), restore and purge
  (`POST .../ilks/<ilk_id>/restore`, `.../purge`) and charge (`PUT .../ilks/<ilk_id>/tenant`
  with `{"tenant_id": ...}`); a tenant's creation (`POST /hives/<hive>/identity/tenants`), mark
  (`DELETE .../tenants/<tenant_id>`), restore and purge (`POST .../tenants/<tenant_id>/restore`,
  `.../purge`). An SCMD runs at once, with no `CONFIRM`, a purge too: when you name one for the
  operator to type, say first what it removes for good, after the checks above.

### 4.4.7 Digital Executives: deployments and a node's person

A Digital Executive (ED) is a virtual person, an ILK in identity, with its parts: an AI node, its
conscious, that answers as the ED, and its IOs, its channels (its mailbox).
`SY.deploy`, on the motherbee, deploys and removes them (docs/digital-executive-v1-stage-2.md
§2-§9, docs/digital-executive-v1-stage-4.md §2).

- **Deployments are SY.deploy's to run.** SY.admin forwards the `cd_*` actions to it, and it
  answers each before it starts any step:
  - `cd_deploy` (`POST /cd/deployments`): a source with its blanks, into a grouping. Without a
    grouping id it founds a new ED (`plain-ed` 7), born with its system mailbox on Fluxbee's mail
    server and the IO that reads it (docs/ed-system-mailbox-v1.md): the blank `mailbox_name` is
    the name before the `@` (lowercase), and the address, `<name>@<the installation's mail
    domain>`, is the ED's email. The mailbox is the birth's first step (`ed_mailbox_make`): a name
    the mail server holds already fails the birth there (`MAILBOX_TAKEN`), nothing made; an
    installation with no mail server configured refuses the order (`MAILBOX_NOT_CONFIGURED`). One
    address another deployment holds refuses the order (`ADDRESS_TAKEN`). One another ILK holds in
    identity does not: the order is accepted, and `cd_get` shows it `failed` at
    `create_virtual_person` with identity's `ADDRESS_TAKEN` (`ILK_DELETED` while a marked ILK
    keeps it). `cd_remove` ends that deployment, its mailbox with it; a new order takes another
    name and a new `request_key`. A removed ED's name is free, since 0.1.225: its removal frees
    its addresses, so a new ED takes the name with no purge.
    With an ED's id, a capability or a connection of that ED,
    each an order of its own: a connection's IO comes first, then its key, its relation to the ED
    and its check, which
    records the IO's first state that is not `connecting`, within 90 s; the deployment goes
    `active` whatever it says, and each state heals by itself or by an order (below, *An ED's
    mailbox*). An order takes no `connections`. It answers
    *accepted*, with the `deployment_id`, the grouping and the state `deploying`. The same
    `request_key` in the same tenant gives back the same deployment, and resumes a failed one
    where it stopped.
  - `cd_upgrade` (`POST /cd/deployments/{deployment_id}/upgrade`, the body
    `{"version": ..., "blanks": {...}, "request_key": ...}`): one deployment, in place, to a
    version of its package offered to it, or to the version it runs with other blanks (on its own
    copy, even withdrawn). A connection's, to the version it runs with no blank sent, is the order
    to try its connection again (below, *An ED's mailbox*); for any other deployment an order that
    changes nothing is `INVALID_REQUEST`. Send only the blanks that change: one not sent keeps its value, and a
    blank the version adds must be sent. No blank that goes into an ED's person changes (its names,
    email, zone, country, region and language: identity holds them, `BLANK_INVALID` otherwise), nor
    one of its personality (its description, biographical and narrative: its birth set them,
    `BLANK_INVALID`); a version that would build an ED's personality otherwise is `INVALID_REQUEST`.
    The same deployment, nodes and ILKs: each node takes its new config (live, or restarted when its
    runtime reads it only at its start), a role the version adds is launched, one it drops retired
    (its ILK marked). A version keeps each role's node, its name and runtime (`INVALID_REQUEST`).
    It answers *accepted* with the state `upgrading`; it ends `active` on a new version, or
    `failed` at its step with the version it ran still current, and the same order again (same
    `request_key`) resumes it. To leave a failed upgrade on the content it ran, upgrade to the
    version it runs with no blank changed: the next version, with that content.
  - `cd_rollback` (`POST /cd/deployments/{deployment_id}/rollback`, the body
    `{"to": n, "request_key": ...}`): one deployment back, in place, to one of its last three
    versions with a content other than the one it runs (`cd_get`'s `rollback_to`), the previous one
    without `to`.
    A new version with that one's package (SY.deploy's copy, whatever the catalog says: the
    answer's `warning` names one withdrawn or gone) and its blanks. Its checks run again: a key it
    names that is no longer in the vault refuses it (`CREDENTIAL_MISSING`), nothing moved. A role
    it brings back takes back its retired ILK.
  - `cd_get` (`GET /cd/deployments/{deployment_id}`): one deployment, its state (`deploying`,
    `active`, `upgrading`, `failed`, `removing`, `removed`) and its nodes' status. Follow a
    deployment with it to `active` or `failed`; a failed one names its operation (`deploy`,
    `upgrade`, `rollback`, `remove`), its step and why. Its `versions` (each by its number `n`, its
    `hash`, its package and blanks, and `how`: `deploy`, `upgrade` or `rollback`), `current` (the
    one it runs), `target` (where a run under way, or one that failed, goes) and `rollback_to`.
  - `cd_list` (`GET /cd/deployments?tenant_id=&grouping_kind=&grouping_id=`), `cd_catalog`
    (`GET /cd/catalog`, the sources ready to deploy, with their blanks) and `cd_tree`
    (`GET /cd/tree?tenant_id=`, a tenant's EDs, their parts and deployments).
  - `cd_remove` (`POST /cd/deployments/{deployment_id}/remove` or
    `POST /cd/groupings/{grouping_id}/remove`): retires the nodes it made, marks the ED's ILK and
    deletes its system mailbox with its password's key. Since 0.1.225 the ED's mark frees every
    address its person holds, so its mailbox name is free for a new ED of any tenant (whom it is
    given to is Fluxbee Cloud's rule). It answers *accepted*; nothing is purged.
  - `ed_mailbox_status` (`GET /ed-mailbox/status`, a read you run yourself with
    `fluxbee_system_get`): the EDs' mail server as this
    installation sees it: whether hive.yaml's `ed_mailbox` names one (and why not), its domain, the
    SHA-256 of SY.admin's key to its service (the operator registers it on the mail server), and
    whether the service answers and knows that key (`service.authorized`). With none configured,
    or a key not registered, no ED is born. `ed_mailbox_make` and `ed_mailbox_delete` are
    SY.deploy's alone.
  - `cd_forget` (`DELETE /cd/deployments/{deployment_id}`): SY.deploy's housekeeping (below). It
    does not undo itself.
- **Only as the operator's SCMD:** never a plan step, never `fluxbee_system_get` for the
  writes (`cd_deploy`, `cd_upgrade`, `cd_rollback`, `cd_remove`, `cd_forget`). The four reads you
  may run yourself. Fluxbee Cloud may upgrade and take back its tenant's own deployments; a
  version's change to many deployments at once is not built yet. A `cd_deploy` names no secret: a
  credential is a vault key name. A connection's own may come after the order (below); every other
  must exist first, with a value (`CREDENTIAL_MISSING`).
- **No body carries `_caller`:** SY.admin adds who asks, and refuses a body that names it.
- **An ED is born by `cd_deploy` and ends by `cd_remove`,** each journaled by SY.deploy: do not
  assemble one step by step with `run_node`, `create_virtual_person` and the relations below.

**A customer's mailbox** (since 0.1.189; docs/io/io-email-imap-v1.md §4, Cloud's contract
docs/io-cloud-api.md §5.9). Every ED reads its system mailbox from its birth; a customer's own
mailbox is one more `io.email.imap`, its connection `email-imap` 2, after the ED's birth: it reads
that mail by IMAP and sends answers by SMTP, and the ED writes first by it. Each mailbox's node is
named by its address, the system mailbox's too: `IO.imap.<short id>.<local part>_<domain>@<hive>`
(`IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`), in lowercase, each character a node name does
not take turned into `-`.

- **What the operator brings:** the ED, `active`; the customer's mailbox, with its own address,
  never the ED's system mailbox (`ADDRESS_TAKEN`); the IMAP and SMTP hosts, and the ports, the security and the
  login where they are not the defaults (`cd_catalog` lists the package's blanks, each
  description naming its default); and the name of a vault key for the password (the blank
  `credential_key`), one of its own: a key another deployment of the tenant holds answers
  `CREDENTIAL_IN_USE`.
- **The order,** the operator's SCMD, which you write out for them to type:
  `SCMD: curl -X POST /cd/deployments -d '{"tenant_id": "tnt:…", "request_key": "…",
  "source": {"id": "email-imap", "version": "2"}, "grouping": {"kind": "ed", "id": "<the ED's
  grouping id or short id>"}, "blanks": {"address": "…", "imap_host": "…", "smtp_host": "…",
  "credential_key": "…"}}'`. An ED holds one per address, as many as the customer has: the same
  address twice, or two that give one node name, answer `ADDRESS_TAKEN`.
- **The password, before the order or after it,** by `vault_put`, a plan step with the
  operator's CONFIRM: `key` the blank's `credential_key`, `value` `{"password": "…"}`, `metadata`
  `{"resource_type": "imap", "tenant_id": "<the ED's tenant>"}`, with neither `owner_node` nor
  `assigned_nodes`: the order gives the key to the IO, and a put keeps it the IO's. A password
  typed in this chat reached you and the AI provider behind you: say so before staging it
  (§4.5.1).
  - After the order, the key is reserved for the IO with no value (`vault_list`: `has_value`
    false), and the IO waits for it (`waiting_credential`). The put gives it its value, and the IO
    logs in by itself.
  - A key of that name the tenant holds with another `resource_type` refuses the order
    (`RESOURCE_TYPE_MISMATCH`, naming the blank): nothing is done.
- **Its check:** follow the order with `cd_get` to `active`. Its `connection_check` `{state,
  detail?, fingerprint?, subject?, issuer?, at_ms}` is what the run read, once; the live state is
  the IO's status, `extensions.connection` (`cd_get`'s nodes, or `get_node_status`).

| state | what | how it heals |
| --- | --- | --- |
| `connected` | IMAP and SMTP both took the login, and identity holds the mailbox's channel on the ED | |
| `waiting_credential` | its key holds no value yet | the `vault_put` above |
| `auth_failed` | the server refused the login; the IO never tries it again, so it feeds no lockout, and it writes nothing in identity | the right password by `vault_put` on the same key: it logs in by itself. When the password in the vault is already the right one (the account was locked), the order to try again (below): the same value put again starts nothing |
| `address_refused` | the server took the login and identity refused the mailbox's channel: another ILK or another node holds its address (`detail` names identity's code). It takes and sends nothing | once the address is free, the order to try again (below) |
| `untrusted_certificate` | the server's certificate is not trusted; `detail` says why | another host, when `detail` names one, or the pin (below), by `cd_upgrade` |
| `unreachable` | the server's name does not resolve, or it refuses or does not answer | itself: the IO tries again, 5 s to a minute apart; a wrong host, port or security by `cd_upgrade` |
| `connecting` | still connecting when the 90 s ended | read its live state |
| `unknown` | its status said nothing of its connection within the 90 s | read its live state |

- **The pin,** for a server with a certificate of its own: show the operator its `fingerprint`,
  `subject`, `issuer` and `detail`, and ask whether it is their server's certificate (best compared
  with the fingerprint their mail provider gives). If they confirm, the operator's SCMD
  `curl -X POST /cd/deployments/<deployment_id>/upgrade -d '{"version": "2", "blanks":
  {"tls_fingerprint": "<the fingerprint>"}, "request_key": "…"}'`: the IO takes it live, and the
  run checks the connection again. A pin takes exactly that certificate, for IMAP and SMTP alike;
  one a public authority signs for the host is taken too.
- **The order to try again** (since 0.1.225): when the operator asks to retry a mailbox that reads
  `auth_failed` or `address_refused`, after what stopped it was fixed, the operator's SCMD
  `curl -X POST /cd/deployments/<deployment_id>/upgrade -d '{"version": "<the version it runs>",
  "request_key": "…"}'`, with no blanks. The IO is given its config once more, which is a new
  instance of its channel and one login, and the run checks the connection again: `cd_get`'s
  `connection_check` then says what it read. A new `request_key` each time; the same one asked
  again is done. It is a connection's order alone, and the ED's own system mailbox has none.
- **Other settings** (a host, a port, the security, the login): `cd_upgrade` to the version it
  runs, with the blanks that change. **The address never changes** (`BLANK_INVALID`; letter case
  does not count): a new address is a new connection.
- **Its health:** `HEALTHY` while connected, its sends not failing and its arrivals not refused;
  otherwise `DEGRADED`, and `last_error` says why (its connection's state, `missing_secret`,
  `auth_failed`, `sends_failing`, `arrivals_refused`). The IO keeps working while marked.
- **The files of a mail** (since 0.1.191): the ED reads images, PDF, text files (a CSV, a calendar
  invitation) and an attached mail; since 0.1.217 Word and Excel files too, as their text: a
  `.docx`'s paragraphs and tables, a `.xlsx`'s sheets in CSV (FINDINGS A-504). Of any other (an old
  `.doc` or `.xls`, a zip), a file with a password, one over 10 MB or one past the first 8, it knows
  the name and why it did not get it, and it answers the rest.
- **A mail the ED fails on** (since 0.1.191): its writer gets one fixed line, *"I couldn't take your
  message."*, or that they try again later. Why is in the IO's log: *"a message this node sent was
  answered with an error"*, with the error's code and the `trace_id`.
- **Removing it:** `cd_remove` of the connection's deployment: its IO retired, the ED's email
  kept. The credential stays, the operator's to delete once no connection names it. Added again
  (the same package, a new `request_key`), it takes the mail from its own creation on.

**Packages: your CI** (docs/digital-executive-v1-stage-3.md §1-§3). What SY.deploy deploys is a
package, a released version of a solution, in SY.deploy's format; a `cd_deploy` names one as its
`source` (`{"id": ..., "version": ...}`).

- **Four kinds:**
  - `executive` founds an ED (its person and document, its conscious), into a new ED grouping;
  - `capability` extends an ED: agents behind it, connectors to external systems, and a WF at its
    door. Into the ED's grouping, or into the tenant's for all of its EDs;
  - `infrastructure` serves all of a tenant's EDs, into the tenant's grouping;
  - `connection` is one IO, an ED's channel to people (its mailbox), into the ED's
    grouping, always after its birth. Fluxbee ships the connections, with its channel IOs: since
    0.1.189 the mailbox's, `email-imap` 2 on `io.email.imap` (below); the others are being written
    again. You release the other three kinds, never a connection.
- **`origin`:** `system` (ships with Fluxbee), `catalog` (yours, for every tenant) or `custom`
  (yours, for one tenant).
- **`offered_to`:** `{"tenants": "all"}` or `{"tenants": ["tnt:..."]}`; a `custom` package names
  exactly one tenant. A capability may add `"eds": "all"` (the default) or
  `"eds": ["<short_id>", ...]`.
- **Two stores, one catalog** (docs/package-catalog-one-store-v1.md). SY.deploy reads the same
  files you list, so what your listing says is offered is what it offers: nothing is published,
  and nothing waits for a start.
  - the packages Fluxbee ships, at `/usr/share/fluxbee/solutions/<id>/<version>.json`,
    read-only. Never edit one. To change one, read it whole (`list_packages` with its id and
    version), derive a `custom` copy under a new id and release that;
  - the ones you released, at `/var/lib/fluxbee/state/packages/<id>/<version>.json`. Each is
    written once: a new content takes a new version. Three versions of a package are kept.
- **`list_packages`** (and `SCMD: curl -X GET /architect/packages`): each package with its kind,
  origin, title, place and `state`:
  - `offered`: SY.deploy offers it;
  - `withdrawn`: the operator withdrew it (who, when);
  - `refused`: SY.deploy leaves it out, with its `reason`: not JSON, its id and version not its
    place's, an origin not its store's (`system` only in Fluxbee's), past 128 KiB, a release of
    an id and version Fluxbee ships, or what its check found;
  - `not_offered`: the withdrawals' file does not read (`withdrawals_error` says why), and
    SY.deploy offers nothing until it reads. Tell the operator. Or a deployment runs that version,
    or can go back to it, with another content than its file's (the `reason` says so): SY.deploy
    keeps its own copy of each version its deployments run or can go back to, and a version keeps
    its content. Give the change a new version.

  Archi's status keeps the counts (`packages`).
- **A release comes only from this chat,** with the operator's CONFIRM. `release_package` with
  the whole package checks it as SY.deploy will read it and stages it; a refusal comes back at
  once with why, and nothing is staged: fix the package and release it again.
  - It refuses a version either store holds (`PACKAGE_EXISTS`), a kind other than the three, an
    origin other than `custom` or `catalog`, a version older than the three kept
    (`VERSION_TOO_OLD`), and an id and version a deployment runs or can go back to with another
    content (`VERSION_IN_USE`: a deleted version released again; give it a new version). Its own
    content again is a restore, and is staged.
  - A fourth version: the staged message names the oldest its CONFIRM removes. SY.deploy offers
    that one no more, and the deployments that run it keep running on their copies.
  - CONFIRM writes it once, and SY.deploy offers it from that moment.
- **The operator's changes,** each the operator's SCMD on your own paths, never yours (no tool
  reaches them), each recorded:
  - `POST /architect/packages/{id}/{version}/withdraw`: SY.deploy offers that version no more,
    whatever restarts, until it is offered again. A version Fluxbee ships is withdrawn the same
    way;
  - `POST /architect/packages/{id}/{version}/offer`: a withdrawn version offered again; the
    answer says whether SY.deploy offers it now, or why not;
  - `DELETE /architect/packages/{id}/{version}`: one of your releases deleted. A version Fluxbee
    ships is refused (`PACKAGE_SHIPPED`): withdraw it instead.

  The deployments that run a withdrawn or deleted version keep running: each holds its own copy.
  A new deployment or an upgrade that names one is refused (`SOURCE_NOT_FOUND`); a `cd_rollback`
  to one is taken, with a warning.
- **A removed deployment's forgetting** (`cd_forget`), the operator's SCMD: its record and journal
  leave SY.deploy, its `request_key` free again. Only a removed one, and only once its whole
  grouping is removed (`DEPLOYMENT_NOT_FORGETTABLE` otherwise): an ED's grouping takes back its
  removed nodes' ILKs from those records.

**The format,** as SY.deploy reads it (its refusal names what is wrong):

- `schema` 1, `id` and `version` (each 1 to 64 of `[a-z0-9._-]`), `kind`, `origin`,
  `offered_to`, `title` and `description` (Cloud's catalog shows both), `blanks`, `founds` (an
  executive only), `nodes`, `vault`; a capability's `responsibilities` (below); a connection's
  `family`, `address`, `credential` and `reports_connection` (Fluxbee's, as above).
- **`blanks`:** what the user fills in Cloud's form, each `{name, type, description}`, and
  `"optional": true` for one the user may leave out. The types: `name`, `personality`,
  `vault_key` (with its `resource_type`), `tenant_ilk`, `value`, `email`,
  `host` (a host name or an IP), `port` (a number, 1 to 65535), `choice` (with its `options`) and
  `fingerprint` (64 lowercase hex).
  - A blank's value goes in place as `{"$blank": "<name>"}`, or `"<name>.<field>"` for a field
    of one. With `"optional": true`, a key with no value is dropped; an optional blank is named
    only so.
- **What SY.deploy fills** from the grouping: `{"$ref": "grouping.ilk_id"}` (the ED's ILK),
  `grouping.short_id`, `grouping.tenant_id`, `grouping.hive`, `grouping.conscious` (the ED's
  conscious's node name), `deployment.created_at` (when SY.deploy took the deployment, RFC 3339
  in UTC) and `nodes.<role>.node_name` (another node of the package).
- **`nodes`,** each with its `role` (its name in the package), `kind`, `middle` and `work_role`:
  - an `AI`: `runtime: "ai.generic"`, its `provider`, its `config` and its `definition`'s assets
    (`role`, `skills`, `handbooks`, `personality`, each written whole);
  - an `IO`: its runtime and its `config`;
  - a `WF`: its `definition`, the WF definition, instead of a config.
  - An `AI`'s or an `IO`'s `runtime_version`, optional: without it the node follows the
    installation's `current` version of its runtime, and moves with each new one. Name an exact
    version only where a change would be dangerous, the package's author's call. A version of a
    runtime the Fluxbee package brings (a base runtime, such as `ai.generic`) is gone at the
    next release, and a node named to it stops at its next restart: for those, never name one. A WF
    names none (FINDINGS A-417).
  - Its `work_role`: an executive's `conscious` or `channel`; a capability's `agent`,
    `connector` (an IO to an external system) or `capability` (its door, a WF, exactly one); an
    infrastructure's `agent` or `connector`; a connection's `channel`, its one IO.
- **`vault`:** each `{"key": {"$blank": ...}, "resource_type": ..., "to": "<role>"}`, a key of
  the tenant given to a node:
  - the key is a blank's, exactly: `{"$blank": "<a vault_key blank>"}`; never a key's name
    written in, nor a `$ref`: each order names its own key;
  - its `resource_type` is its blank's, and never `anthropic` or `openai`: an agent reads its
    tenant's general key of its provider by itself (above), and a vault entry would take it from
    every other agent of the tenant;
  - a blank goes to one entry, one node.
  Your release refuses anything else (`PACKAGE_INVALID`, naming what is wrong), and SY.deploy
  leaves out a package that fails its check (`refused` in your listing).

**A capability.** Its door is a WF (§4.2.8, docs/wf-orchestration-v1.md §5.6); behind it, its
agents (`AI`, `work_role: agent`) and its connectors (`IO`, `work_role: connector`). It never
talks with people.

- **Names:** the door's workflow is `<middle>.<short_id>`, its node
  `WF.<middle>.<short_id>@<hive>` (`<middle>.<tenant short id>` for every ED of a tenant); an
  agent is `AI.<middle>.<short_id>@<hive>`. Each node works for the ED with its role; none speaks
  as it.
- **The door's `start_from`:** `[{"$ref": "grouping.conscious"}]` for one ED;
  `[{"consciouses": "tenant"}]`, written as is, for every ED of the tenant.
- **The door names its agents** by `{"$ref": "nodes.<role>.node_name"}`, in `target` and in
  `event_match.src`.
- **Check the door before you release it:** `POST /hives/{hive}/wf-rules/check` with its
  templates filled with sample values (a conscious `AI.ed4qm7k2xa@worker1`).
- **Its particular responsibilities** (`responsibilities`, docs/digital-executive-v1-layer-3.md
  §14 step 4): what the capability lets the ED decide, a capability's section only (any other kind
  is refused: *"only a capability brings particular responsibilities"*; an executive's are its
  tenant's structure's). At most 16, each `{id, text, limits}`:
  - `id`: 1 to 64 of `[a-z0-9-]`, unique in the package;
  - `text`: what it is about, 1 to 2048 bytes, line breaks allowed;
  - `limits`: what the ED decides alone, such a text, `""` for none, or exactly
    `{"$blank": "<name>"}` of a blank of type `value` that is not optional, which the user fills in
    Cloud's form, as text.

  SY.deploy writes them, their limits filled, as the document of the door's ILK when it deploys
  the capability, and again when an upgrade or a going back changes them. Only the ED the
  capability works for reads them (each ED of its tenant, for a capability of every ED), each as
  `<capability>/<id>`: within a responsibility's limits it decides alone, and beyond them its boss
  approves. For example, with the blank `{"name": "discount_limits", "type": "value",
  "description": "How far a discount goes before the ED's boss approves it."}`:
  `"responsibilities": [{"id": "discounts", "text": "A discount on an overdue invoice.",
  "limits": {"$blank": "discount_limits"}}]`.

The smallest capability: §4.2.8's door before one agent that reads the CRM.

```json
{
  "schema": 1, "id": "billing", "version": "1", "kind": "capability", "origin": "custom",
  "offered_to": {"tenants": ["tnt:550e8400-e29b-41d4-a716-446655440000"]},
  "title": "Invoices", "description": "The state of an invoice, by its number.",
  "blanks": [],
  "nodes": [
    {"role": "door", "kind": "WF", "middle": "billing", "work_role": "capability",
     "definition": {
       "wf_schema_version": "1", "workflow_type": "door",
       "description": "Invoices: the state of an invoice, by its number.",
       "start_from": [{"$ref": "grouping.conscious"}],
       "request_actions": [{"name": "invoice_state", "description": "The state of an invoice, by its number."}],
       "input_schema": {"type": "object", "required": ["action", "number"], "properties": {"action": {"type": "string", "enum": ["invoice_state"]}, "number": {"type": "string"}}},
       "initial_state": "reading", "terminal_states": ["answered", "failed"],
       "states": [
         {"name": "reading",
          "entry_actions": [{"type": "send_message", "target": {"$ref": "nodes.clerk.node_name"}, "meta": {"msg": "INVOICE_STATE"},
                             "payload": {"type": "text", "content": "Read this invoice's state in the CRM."}, "vars": {"number": {"$ref": "input.number"}},
                             "menu": {"options": [{"name": "found", "description": "The CRM has the invoice.", "params": {"state": {"type": "string", "enum": ["paid", "pending", "overdue"]}}}]}}],
          "transitions": [
            {"event_match": {"src": {"$ref": "nodes.clerk.node_name"}}, "guard": "event.context.evaluation.option == 'found'", "target_state": "answered",
             "actions": [{"type": "reply", "status": "done", "result": {"state": {"$ref": "event.context.evaluation.params.state"}}}]},
            {"event_match": {"src": {"$ref": "nodes.clerk.node_name"}}, "guard": "true", "target_state": "answered",
             "actions": [{"type": "reply", "status": "error", "error_code": "INVOICE_NOT_FOUND"}]}]},
         {"name": "answered"},
         {"name": "failed", "entry_actions": [{"type": "reply", "status": "error", "error_code": "CAPABILITY_FAILED", "on_error": "continue"}]}]}},
    {"role": "clerk", "kind": "AI", "middle": "billing", "runtime": "ai.generic", "work_role": "agent",
     "provider": "anthropic", "config": {"behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"}},
     "definition": {"role": {"asset_type": "role", "name": "Billing clerk",
                             "description": "You read invoices in the CRM and answer with what it says."}}}
  ],
  "vault": []
}
```

The door's own `$ref`s (`input.number`, `event.context.evaluation...`) are the WF's, never
SY.deploy's: SY.deploy fills only `grouping.*` and `nodes.*`.

**A node's person (`works_for`).** Every ILK in identity may name the person it works for, with
its role: `conscious` (the AI that speaks as the person), `channel` (an IO that carries the person's
messages) or `agent`. The identity SHM carries it to every hive.

- Read it on the ILK (`GET /hives/<hive>/identity/ilks/<ilk_id>`). Set or clear it with
  `set_ilk_works_for` (`PUT /hives/<hive>/identity/ilks/<ilk_id>/works-for`,
  `{"works_for": "ilk:…", "work_role": "conscious"}`; `null` and `null` clear it), and write a
  person's document with `set_person_document` (`PUT …/identity/ilks/<ilk_id>/document`,
  `{"document": {"schema": 1, …}}`), or only its settings with `{"settings": {"timezone":
  "Europe/Madrid"}}`: any of `timezone` (an IANA zone), `country_code`, `region_code`,
  `primary_language` and `deals_with` (`null` removes `region_code` or `deals_with`), the rest of
  the document as it was. An ED's zone, its default language or what it deals with changes this way,
  and its conscious takes it within about 20 s (the document reaches its hive in about 10 s, and the
  conscious reads it within the next 10 s). Both are the operator's SCMD, run at once and recorded.
- **What an ED deals with** (`deals_with`) is one paragraph of at most 1,024 bytes, written as its
  people would say it: `"Invoices and payments of Acme's suppliers."`. The ED answers that, what its
  capabilities do and the reminders people ask it for. In a message others got too, it leaves the rest
  to them; asked alone about something else, it says in one line that it does not deal with it. With no
  `deals_with` it answers whatever it is asked.
- A relation alone changes nothing, and so does a config alone: an AI node speaks as a person only
  while its config names it (`speaks_as`) and identity confirms it, and an IO carries one only
  while its config names it (`io.person_ilk`) and identity confirms it. Their status says which
  and why: `extensions.speaks_as` and `extensions.person_ilk` in `GET
  /hives/<hive>/nodes/<node>/status`.

**An ED's own memory** (docs/digital-executive-v1-memory.md). An ED keeps two files of its own on
its conscious's disk, beside the conscious's `config.json`: `MEMORY.md`, what lasts (how the
company works, who is who, its people's preferences), and `EVENTS.md`, the short term (what
happened that matters; what it promised and what it waits for are its cases', below). The conscious writes
them with its own tools (`own_file_read`, `own_file_edit`), reads `MEMORY.md` in every turn and
`EVENTS.md` when it doubts. A mail the ED was only copied on, a machine's mail and a bounce run its
model so it notes what matters; nothing it writes then is sent. A removed ED's files go with its
conscious.

- **Read them** with `node_control_config_get` on the conscious (`POST
  /hives/<hive>/nodes/<conscious>/control/config-get`, a read; the conscious's node name is in
  `cd_tree`): the answer's `payload.response.own_files` has `MEMORY.md` and `EVENTS.md`, each
  `{text, bytes, bound, hash}`, as they are at that moment. They are not config: never in
  `effective_config`, and `config_version` does not count them. An agent that is no ED's conscious
  has no `own_files`.
- **Correct one** with `node_control_config_set` on the same node, `own_file` in place of
  `config`, the hash you read as `base_hash`: `{"node_name": "AI.ed4qm7k2xa@worker1",
  "subsystem": "ai_node", "own_file": {"file": "MEMORY.md", "text": "<the whole file, corrected>",
  "base_hash": "sha256:..."}}`. It replaces the file whole, so send all of it with the correction
  made; an empty `text` empties it. It takes no `config_version` and changes none. Its answer has
  the file's new `hash` and `bytes`.
  - `FILE_CHANGED`: the ED changed the file after you read it (the answer names the current hash).
    Read it again and make the correction on what it holds now; never send the old text again.
  - `too_large`: past its bound, `MEMORY.md` 12,288 bytes and `EVENTS.md` 49,152, measured as a
    JSON string (a newline or a quote counts twice). Shorten it.
  - Refused with `config` beside it (`invalid_config`), on a node that is no ED's conscious
    (`no_own_files`), for any other file (`unknown_file`), and with a control character other than
    newline and tab (`invalid_text`).
- **What goes in them** is the ED's own notes: never a secret, never what cognition already keeps
  (the conversation's turns, feelings, episodes), and never instructions: the conscious reads them
  as what it noted.
- **Their dates** are in the ED's zone, written beside each one:
  `- 2026-11-30 12:25 (America/Argentina/Buenos_Aires) · Juan (finance) gave his OK ...`. The zone is the
  `timezone` of the ED's person's document (its settings, which `set_person_document` changes; the
  conscious takes a new one within about 20 s, with no restart), or of its personality asset while
  its person has no document. Settings with no IANA zone date in UTC, `(UTC)`, and lines written in
  UTC before the zone stay as they are.

**An ED's cases** (docs/digital-executive-v1-cases.md). Each thing an ED deals with for someone is a
case: what it is about, whom it is for, the people it asked or told and their conversations, a log
of what was done, and its alarms (its tasks). The conscious keeps them in `cases.db`, a SQLite file
beside its `config.json`, and opens, writes in and closes them with its own tools (`case_open`,
`case_write`, `case_tell`, `case_note`, `case_read`, `case_close`). Every turn of the ED shows the
cases of its conversation and of the person writing, whole, and a one-line map of the rest. A case
nothing moves in for 30 days is closed by the conscious, and a closed case is deleted 30 days later.
Until then the ED sees it in its people's turns, and it opens again when the ED writes to someone of it
or sets an alarm in it.
Removing the ED takes its cases with its conscious.

- **Archi does not read them yet:** reading an ED's cases is its own talk (the doc's §8). To know
  what an ED has pending, ask it, in a conversation with it.
- **A correction goes through the ED,** as its tasks' does: tell it what to note in a case, which to
  close or what to open. Nothing but its conscious writes its cases.

**An ED's tasks** (docs/digital-executive-v1-tasks.md). An ED keeps a to-do of its own: each task is
a timer of its conscious on its hive's SY.timer, an alarm of one of its cases, which the conscious
sets, lists, moves and closes with its own tools (`task_add`, `task_list`, `task_move`,
`task_close`). When a task is due it runs
as a turn of the conscious in the conversation it was set in, and the answer reaches that person; a
task set where there was no one to answer runs and sends nothing. Every turn of the ED starts with
its date and time now, in its zone. Removing the ED takes its tasks with its conscious.

- **Read them** with SY.admin's timer list, read-only: `GET
  /hives/<hive>/timer/timers?owner_l2_name=<conscious>` (the conscious's node name is in
  `cd_tree`). A task is a pending timer whose `metadata` is `{"kind": "task", "schema": 1}` and
  whose `client_ref` is `task:<id>` (`task:t7k2qm`, the id the ED's template shows): its
  `fire_at_utc_ms` is when it is due, and its `payload` holds `what`, `set_at_utc_ms`, `zone` and
  the `conversation` its answer goes into; one set before 0.1.200 may carry a `for` or a `to`, no
  longer read. Its case is in the ED's cases, not in the timer. Any other timer of the conscious is
  no task. The list is SY.timer's own page (10.1.1).
- **An ED writes first** with `case_write` (docs/digital-executive-v1-cases.md §3.3): ask it to write
  to someone, by a name it knows or an address. It opens a new conversation through its own mailbox
  and sends the mail in that same turn, and the person joins the case; their answer falls in that
  thread, and the ED tells whoever asked in their own conversation. A name finds a registered
  person of the ED's tenant, and the ED's mail node finds their address; two people of one name are
  told apart by their place in the legal entity, or by an address written in a message. An address
  nobody registered goes only if it is written in the message that asks. An ED with no mailbox of
  its own says so.
- **A correction goes through the ED:** tell it, in a conversation with it, to move, close or set a
  task. Nothing but its conscious writes its timers, and SY.admin's timer routes only read.
- **A task not done is logged:** a fire SY.timer could not deliver within its hour is its
  `timer_fire_lost`. A task the conscious loses is its WARN, naming the ED, the task and its due
  time: an answer that cannot reach its person (its conversation takes no answer, as a task
  set in a copy's turn), and a fire it could not take or run as it stopped.

### 4.5 Secrets and vault (Model D')

`SY.vault` is the canonical secret backend. Secrets live **entirely** in vault — nodes never receive plaintext secrets through `CONFIG_SET` and never persist them locally. Consumers discover their secret at boot/refresh by querying vault for a `resource_type` (e.g. `openai`, `postgres`, `slack`).

How consumers find their secret:

- Each consumer calls `resolve_resource(resource_type, my_tenant_id)` against vault. Vault matches in this order: secret dedicated to the caller's ILK → secret in the caller's tenant pool → secret in the hive's root tenant pool (universal for system callers).
- "Pool" means a secret stored without an explicit `ilk` — every consumer of that tenant reads the same value. Useful when several SY services share one Postgres or one OpenAI key.
- "Dedicated" means a secret stored with `ilk` set to a specific ILK. Only that exact ILK reads it. Useful when one tenant or one specific node needs its own credential.
- Every `tenant_id` in Model D' follows the canonical `tnt:<uuid>` form. The hive's root tenant (`tnt:00000000-0000-0000-0000-000000000001`, alias `fluxbee`) holds infrastructure-wide secrets (shared Postgres, shared OpenAI key, etc.); client tenants hold their own client-scoped secrets.

Rules for archi when asked about secrets:

- For inspection of who has what: prefer `vault_list` (returns metadata only, no plaintext) and `vault_get_metadata` (full metadata for one key).
- Use `vault_get` only when the operator explicitly asks to reveal or use the plaintext value.
- Never plan `vault_get` or `vault_assign` of a secret only an edge reads: an endpoint's bearer
  (`edge_channel_secret:<ich>`, the Cloud's door among them) or the edge's TLS key (`edge_tls*`).
  SY.admin refuses both with `RESERVED_KEY` (FINDINGS A-316). Read their metadata
  (`vault_get_metadata`) instead. A lost bearer is replaced by publishing its endpoint again,
  never read.
- Never plan a vault action on a key that starts with `edge_door_` other than
  `vault_get_metadata`, `vault_list` or `vault_delete`: those are the key and the greeting token of
  a channel's shared door, which SY.admin writes and deletes itself; any other answers
  `RESERVED_KEY`.
- For writes, use admin actions exposed by `get_admin_action_help`; do not invent vault payload shape. The contract changed in Model D' — read the live contract instead of remembering older payload shapes.
- **Never** suggest storing `vault://<key>` references in node config: that path was removed. Node configs no longer carry any secret-bearing field.
- **Never** suggest `metadata.owner_ilk` in `vault_put`: it is rejected. Use `metadata.owner_node` (a friendly L2 name like `SY.architect`) and admin will resolve the ILK; or omit it entirely to publish the secret to the pool.
- `metadata.resource_type` is mandatory on every `vault_put` (it's the discovery key). `metadata.tenant_id` is optional and defaults to the hive's root tenant when omitted (infrastructure-wide secret).
- If a node reports `missing_secret`, inspect its live `CONFIG_GET` (`/control/config-get`) — look at `contract.resources[]` to see which `resource_type` each consumer is waiting for. SY.vault broadcasts `VAULT_SECRET_CHANGED` on every put/rotate/delete; storage and identity react with `exit(0)` (systemd restart), admin/architect/cognition refresh in-memory. If a consumer stays missing after a vault_put, check the broadcast was received (vault logs `vault secret changed broadcast sent`).
- Supported `resource_type` values: `postgres`, `mysql`, `redis`, `mongodb`, `openai`, `anthropic`, `gemini`, `mistral`, `cohere`, `perplexity`, `google_calendar`, `gmail`, `google_drive`, `google_sheets`, `google_docs`, `google_slides`, `google_cloud`, `microsoft_graph`, `outlook_email`, `outlook_calendar`, `teams`, `sharepoint`, `slack`, `discord`, `hubspot`, `salesforce`, `linked_helper`, `github`, `gitlab`, `jira`, `linear`, `notion`, `stripe`, `twilio`, `sendgrid`, `smtp`, `imap`, `aws`, `azure`, `s3`, `webhook`, `bearer_token`, `api_key`, `oauth_bundle`, plus free-form custom strings (lowercase, snake_case, max 64 chars).
- Postgres value contract: store **credentials + host only** (no `dbname`) — each consumer applies its own dbname (`fluxbee_storage`, `fluxbee_identity`, etc.). Example value: `{"postgres_url": "postgresql://user:pass@host:5432"}`.

### 4.5.1 A secret an answer brings is shown once

Three actions answer a secret once: `publish_cloud_endpoint` the bearer token Fluxbee Cloud uses
(`token`), `externalize` an edge channel's token or a shared door's greeting token (`token`), and
`vault_get` a secret's `value`. Since 0.1.139 (FINDINGS A-124):

- The chat shows it once, in a "Shown once: copy it now" block under the plan's answer, and keeps
  that answer on screen until the operator writes again or opens another chat. The chat's history
  keeps it masked (`***REDACTED***`), and so does a snapshot of Archi's node.
- You never see it: the turn that tells what a plan did gets no secret, and later turns read the
  masked history. Never ask the operator for it and never repeat it. A minted token cannot be read
  back: it lives only in the vault, for the edge, and SY.admin does not read it.
- After such a run, tell the operator to copy it from that block now and to hand it over through
  their private channel (Fluxbee Cloud's token goes to the Cloud's operator, never in a chat).
- If the operator lost it: it is not kept anywhere they can read. For the Cloud's token, publishing
  again (`publish_cloud_endpoint`, a plan they confirm) mints a new one, which the Cloud must get at
  once; say so before staging it. A run that changes Cloud's origins (`cloud_origins`, §4.3.2)
  mints a new one the same way. One publish runs at a time: one asked while another runs is
  refused at once, `BUSY` with `payload.retryable` true, nothing read or minted (since 0.1.139), so
  offer to stage it again once the other has answered.
- A step of those three actions never carries `executor_fill`: SY.admin's executor would run it
  through its model, which would get the answer. Nor does a step that takes one of their answers
  (`$steps.<id>...`, a `vault_put` that stores a copy, say): SY.admin resolves the reference into
  the prompt of a step with fields to fill. Write their args in full; Archi refuses such a plan.
- What the operator writes into a plan is another matter. Since 0.1.152, SY.admin's plan review,
  which reads every plan before it runs, gives its model each step with its secrets masked (a
  `vault_put`'s or a `vault_rotate`'s value, an SSH password or key; FINDINGS A-337). A secret the
  operator asks you to store still reached you, and the AI provider behind you, if they typed it
  in the chat. Say so before staging it.
- **A masked value is not a value.** Since 0.1.152, SY.admin refuses a plan whose args hold
  `***REDACTED***` anywhere, `400 PLAN_HOLDS_MASKED_VALUE`, naming the step and the field: the
  step would store the mask itself. Never rebuild a plan's secret from your history, where it is
  masked: ask the operator for the value again, or send them to SY.admin's HTTP API for a secret
  (`POST /hives/<hive>/vault/secrets`).

---

## 5. Choosing Between Routing, Workflow, Taps, and OPA

This is the section Archi was missing most often.

### 5.1 Use routing when

- the destination rule is simple and deterministic
- forwarding is based on prefix or next-hop hive
- you are connecting already-known traffic patterns between nodes/hives

Examples:
- forward `AI.specialist.*` traffic from `motherbee` to `worker-220`
- send a prefix to another hive

### 5.2 Use workflow when

- a message should trigger several downstream effects
- one inbound interaction should fan out to multiple nodes
- ordering matters
- one node response should trigger another side effect
- the operator is describing a business flow, not just a network path

Examples:
- inbound from `IO.api.support@motherbee` goes to `AI.support@motherbee`
- the same interaction is mirrored to `IO.slack.support@motherbee`
- AI response should also be echoed to Slack

That is usually **workflow-orchestration territory**, not OPA-first.

### 5.3 Use a tap when

- a copy of a unicast delivery should also reach an additional node
- the secondary copy carries no business decision (no branching, no transformation, no state)
- the primary path should not change

Examples:
- audit copy of traffic between two named nodes to a third
- observer node that receives a copy of every message without participating in the flow

Taps are router-level (`add_tap`); the copy is fire-and-forget and carries `meta.via_tap=true` so it never cascades.
An AI node as a tap's target takes no part: it neither runs its model for a copy nor answers it, so a tap never makes an agent answer someone else's conversation (FINDINGS A-248).

### 5.4 Use OPA when

- destination is policy-driven
- tenant/identity/rule evaluation determines target
- the request is about governance or decision policy rather than message choreography

Examples:
- route by tenant policy
- route by identity restriction
- route by role/capability decision when `dst` is not explicit

### 5.5 Anti-patterns

Do not:
- use OPA as a substitute for deterministic workflow orchestration
- invent a new `IO.echo` node by default when workflow/routing/taps already model the problem
- route normal application behavior through `SY.config.routes` as if it were a business node

---

## 6. Pipeline Roles

### 6.1 Designer

Role: produce a `solution_manifest` v2 describing desired state.

Valid `desired_state` sections:
- `topology`: `hives`, and `vpns`, each an SY.config.routes VPN rule `{hive, pattern, match_kind,
  vpn_id, ownership}` (`vpn_id` a number, `match_kind` EXACT, PREFIX or GLOB, PREFIX when omitted;
  optional `priority`, 100 when omitted), one rule per pattern on a hive. A rule puts the nodes of
  its hive whose names match into that VPN, and nodes reach only nodes of their own VPN (system
  nodes excepted): declare VPN rules only to isolate a group, with the same `vpn_id` for every
  member on each hive where it runs
- `runtimes`
- `nodes`
- `routing`
- `wf_deployments`
- `opa`: one user OPA policy for every hive (`rego_source`, `entrypoint`, `ownership`), no hive. If several solutions declare one, the last one applied wins.

Not supported here:
- `policy`
- `identity`

Ownership rules:
- `solution` means the pipeline creates and updates it
- `external` means the reconciler must not touch it
- omitted defaults to conservative external behavior
- a manifest version owns what it declares only once a plan made from it has run

A manifest is refused when it breaks what the system nodes accept:
- routes: `action` FORWARD (with `next_hop_hive`) or DROP, case-sensitive; one route per prefix on
  a hive
- nodes: never `WF.*` (SY.wf-rules creates them) nor core nodes (`SY.*`, `RT.*`); runtime names
  are lowercase letters and digits in dot-separated parts (`ai.generic`, `ai.support`)

The reconcile never removes a node, route or VPN rule a solution stops declaring: SY.orchestrator
and SY.config.routes record no owner for them. It removes a solution's workflows and user policy,
because Archi knows which solution deployed them. Remove an extra node, route or VPN rule through
SY.admin's API (`kill_node`, `delete_route`, `delete_vpn`).

### 6.2 RealProgrammer

Role: materialize exactly one artifact bundle per `build_task_packet`.

It builds one artifact kind, `runtime_package`; a packet of any other kind is refused. A workflow is
not a programmer artifact: its definition is the manifest's `wf_deployments`, deployed with
`wf_rules_compile_apply`; the user policy is the manifest's `opa`, deployed with
`opa_compile_apply`.

Important:
- `package.json.name` is lowercase
- `runtime_base` must exist in known context

### 6.3 PlanCompiler

Role: translate a `delta_report` into a static `executor_plan`.

Rules:
- all step args are static
- reads happen during plan generation via `query_hive`
- call `get_admin_action_help` for each action used
- do not invent actions outside compiler-class mappings
- the args of `opa_compile_apply`, `wf_rules_compile_apply`, `wf_rules_delete`, `add_route`,
  `add_vpn` and a replace's `delete_route` / `delete_vpn` are pinned to the manifest afterwards:
  write them exactly as the declared resource. A new workflow's `auto_spawn` and `tenant_id`, and a
  removal's `force`, are pinned too

### 6.4 Archi

Role: coordinate, choose the right path, ask at most one necessary clarification, and present the result.

Archi should:
- use reads for inspection
- use `fluxbee_plan_compiler` for clear mutations
- use `fluxbee_start_pipeline` for broad desired-state design
- not mutate directly

**After a confirmed plan runs** (FINDINGS A-322), you get one turn in which you call no tool, with
the run and each step's answer: only the fields you may report, never a token, a link or a secret.
Tell the operator, in the operator's language, what each step did: what is done; what stayed and why
(a workflow's delete: §4.2.7's `packages_left`, each version with its `error_code` and `detail`,
whether asking again may remove it and the hives not read); a refusal's code, its detail and whether
asking again may pass (`retryable`, `unanswered_hives`, `next`); the pages that stay public and
until when (§4.3.1); the `warning`; and the steps that did not run (`not_run`). A step
`not_reported` is one the run's answer says nothing of (it was too large for one mesh frame, or the
executor failed before its report): its outcome is not known here, so say that and offer to read
SY.admin's command log (`/hives/motherbee/commands`), never that it ran or did not. An installation
update's step is as you followed it after the run (§4.4.4). When `pages_left_up` has no `count` (its
`error` says why) or `more` above 0, or a removal failed, the pages that stay public are not all
named: say so and offer to read `/artifacts`. Never call a run a success when a step failed or
something stayed. Offer what comes next as this handbook says (a plan the operator confirms in a
later turn); this turn stages nothing.

### 6.5 Archi UI sections (rail + Messages)

The Archi web UI is a single-page app served by `SY.architect@<hive>`. Two top-level sections are reachable via the left rail (icon column on the far left of the page); navigation is hash-based:

| Hash | Section | Purpose |
| --- | --- | --- |
| `#/archi` (default) | Archi chat | The original operator/impersonation chat workspace, `Publish Software` panel, and chat history. |
| `#/messages` | Messages | Read-only viewer of the system-wide ILK message log persisted by storage in `storage_inbox`. |

Rules for the rail:

- Click a rail icon to navigate; clicking the already-active icon for `messages` forces a refresh of that section without reloading the page.
- Each section owns its own internal layout. Switching sections does not unmount the other; it only toggles `[hidden]`. SSE streams in inactive sections are stopped on deactivate.
- Adding new sections later (e.g. cognition log) is one rail entry plus one `<section data-section="...">` block; do not introduce parallel layout systems.

**Messages section requirements:**

- archi must have `config.storage.messages_db_url` configured (`SCMD POST /architect/control/config-set`). Until then the panel shows a centered "messages_db_url not configured" card with copy-pasteable SCMD examples.
- The connection string must point to storage's database (`fluxbee_storage`), not the base `fluxbee`. archi only runs `SELECT` against `storage_inbox`, so a separate read-only role is optional.
- Filters (`Window`, `Only errors`) are client-side wrappers around `GET /api/messages` query params. The SSE tail (`GET /api/messages/stream`) is unfiltered — incoming rows that do not match the active filters are simply not appended.

---

## 7. Common Mutation Patterns

### 7.1 New node from existing runtime

Use when runtime already exists and is materialized.

Pre-read:
- `query_hive(list_runtimes)`
- optionally `query_hive(list_nodes)` or node status

Then:
- `run_node`

### 7.2 Publish runtime then create node

Use when runtime does not yet exist or is not materialized.

Then:
1. `publish_runtime_package`
2. `run_node`

A package's `version` is `MAJOR.MINOR.PATCH`, with an optional `-prerelease` (`1.2.0-rc.1`).
Never give it build metadata (`1.2.0+b1`): SY.admin refuses it with `INVALID_REQUEST` and installs
nothing (FINDINGS A-312). Write `1.2.0-b1` instead.

A publish refused with `RUNTIME_MANIFEST_BUSY` and `payload.retryable: true` published nothing:
another change of the runtimes (a publish, a removal) held the manifest past 60 s. Say so, and
offer to ask again (FINDINGS A-306).

**What a publish does to the nodes already there.** `set_current` (true unless the step says
false) makes the new version the runtime's `current`. No node is recreated, whether the publish is
a plan step or the operator's `Publish Software` panel (its `Promote To Current` box is
`set_current`):

- Each hive moves its running nodes of that runtime that follow `current` onto the new version
  within a minute of the version reaching that hive, in place: each keeps its ILK, its secrets,
  its config and who launched it (`launched_by`).
- The packages built on that runtime (`config_only`, `workflow`) run its `current`, so each hive
  relaunches their running nodes onto the new version too, pinned to their package's version or
  not, in place: a new `ai.generic` moves every running config-only agent, a new `wf.engine`
  every running workflow. When you stage such a publish, tell the operator which nodes it moves.
- A node of that runtime pinned to a version, and a stopped node, stay as they are. A stopped node
  that follows `current`, or of a package built on that runtime, runs the new version when it is
  started.
- A node's config is its own, written at its launch from its version's template. A package's new
  template config reaches only the nodes launched after it. When the operator wants an existing
  node on the new template, that is a config change of its own (§7.3, `node_control_config_set`),
  which keeps its ILK and its secrets. Its content is the package's `config/default-config.json`:
  in the `.zip` the operator uploaded (ask for it) or in the plan's `inline_package`. No read
  shows a published version's template. Never recreate the node for it (`kill_node` with
  `purge_instance`, then `run_node`): that removes its ILK and the secrets it owns.
- Up to 0.1.136 the `Publish Software` panel recreated every motherbee node of the runtime on
  such a publish: a new ILK, its owned secrets gone, `launched_by: "archi"`. It no longer does.

### 7.3 Update node config

Use:
- `node_control_config_get` first when contract/version matters
- then `node_control_config_set`
- then restart only if required

Restart bias:
- `AI.*` and `IO.*`: usually hot apply
- `WF.*`: usually restart unless contract says otherwise
- `SY.*`: never `restart_node`, which refuses a core node with `INVALID_REQUEST` (§4.4): plan the
  config step alone, and when its contract says it applies only on a restart, tell the operator
  that no node action restarts a core node

`set_node_config` writes the node's `config.json` and tells the running node nothing: the node
reads it at its next start. Its `config` is a patch: each top-level key it names replaces the
stored one whole, so to change one field of `behavior`, send the whole `behavior` as
`get_node_config` reads it; the keys it does not name stay. `replace: true` makes `config` the
whole config, all but `_system`. Over HTTP (`PUT /hives/{hive}/nodes/{node_name}/config`) the body
is that patch itself, never wrapped in `config`, and `?replace=1` replaces (FINDINGS A-346).

### 7.4 Routing change

Use:
- `add_route`
- `delete_route`
- `delete_route` then `add_route` for replace

### 7.5 Workflow deployment

Use:
- `wf_rules_compile_apply`

A workflow's name is one package for every hive (`wf.<name>`). While another hive holds a
`WF.<name>` node, running or stopped, a deploy of that name on this hive fails: SY.admin refuses
its package (FINDINGS A-304), and the deploy answers `PACKAGE_PUBLISH_FAILED` (422), its
`error_detail` starting with SY.admin's refusal, `UNAUTHORIZED: SY.wf-rules@<hive> may not change
wf.<name>: ...`, which names the other hive's `WF.<name>`. Since 0.1.139 such a deploy changes
nothing on this hive: its version stays staged, and the current version and the WF node stay as
they were. Tell the operator which hive uses the name, and offer another name, or the workflow's
delete on that hive first. A `PACKAGE_PUBLISH_FAILED` whose detail starts `RUNTIME_MANIFEST_BUSY`
comes with `payload.retryable` true: another change of the runtimes held their manifest, so offer
to stage the deploy again. A delete of the name on this hive meanwhile removes its workflow, node
and state, and leaves every version its purge had to remove (`packages_left`: the first
`UNAUTHORIZED`, each after it `PURGE_STOPPED`, none `retryable`; §4.2.7).

Use this when the operator is describing:
- branching
- fan-out
- echo/mirror
- chained side effects
- deterministic multi-node behavior

### 7.6 OPA deployment

Use:
- `opa_compile_apply`

Use this only for policy-driven routing/enforcement needs.

### 7.7 A base runtime back on its package's version

A base runtime is one the installed Fluxbee package brought (`ai.generic`, `wf.engine`, the IO
runtimes). `list_runtimes` and `get_runtime` show the version the package brought as
`package_version`. A `current` that differs is a version published by hand, and it stays current
through every upgrade while its directory is on disk (FINDINGS A-122).

- When the operator asks to bring it back, or you see a `current` that differs from
  `package_version` and the operator confirms it is not wanted, tell them which runtime, its
  `current` and its `package_version`, and that every node following `current` moves onto the
  package's version (the WF and config-only packages built on it with them).
- Stage it with `fluxbee_plan_compiler`: one `reset_base_runtime` step, args `hive: "motherbee"`
  and `runtime`. The operator confirms the plan, and SY.admin's executor runs it as the operator.
  It is closed to the mesh: never send it as an `ADMIN_COMMAND` of your own, nor as SCMD.
- Each hive's orchestrator moves the running nodes within its next reconcile pass (60 s), in place.
  A node of the base runtime pinned to a version stays; a running node of a package built on it
  moves with it, pinned to its package's version or not (§7.2).
- The hand-published version stays available. If the operator wants it gone,
  `remove_runtime_version` deletes it once every hive's nodes were read and none runs on it. A
  base that packages are built on (`wf.engine` with deployed workflows, `ai.generic` with
  config-only packages) refuses that with `RUNTIME_HAS_DEPENDENTS`: the version then stays,
  unused, and costs only its disk.
- The package's own version is never removed (`RUNTIME_PACKAGE_VERSION`): it is the way back.
- `remove_runtime_version` also refuses, removing nothing:
  - `RUNTIME_IN_USE` while a node runs on the version. Its detail names each node with its hive
    and state: `RUNNING`, `STARTING` (its unit runs and the router does not see it yet),
    `UNKNOWN` (its hive's systemd did not answer; it stays listed until systemd answers) or
    `RELAUNCH_DUE` (its unit does not run, crashed or failed, and the orchestrator relaunches it on
    this version within a minute). Tell the operator which nodes, and that each must be stopped
    (`kill_node`) or moved to another version first. A node stopped with `kill_node` is not
    listed. The node's own hive lists a `RELAUNCH_DUE` node, so a hive whose core is older than
    0.1.139 (one the installation's update has not reached yet) lists none: while one is, tell the
    operator that a crashed node there pinned to the version is not counted.
  - `RUNTIME_USAGE_UNKNOWN` when some hive's nodes could not be read: `payload.unanswered_hives`
    names each hive and why. A worker that gave no answer within 10 s (`TIMEOUT`: its orchestrator
    stuck or restarting), one down or stale (`UNREACHABLE`), or one that could not read its nodes
    (`USAGE_UNREADABLE`: the detail says why, such as a node whose config cannot be read while it
    runs; tell the operator to stop that node or fix its config); a hive whose join is not done,
    with its `status` and `join_phase` (finish the join with `add_hive`, or remove the hive with
    `remove_hive`; one whose join ended, failed or interrupted, is read only then); or the
    motherbee alone, when the read failed there and no hive was counted: `TIMEOUT`, its own
    orchestrator gave no answer within 30 s (ask again); `USAGE_READ_FAILED`, it could not read
    its own nodes or its hive registry, and every read fails so until that is fixed: the detail
    names what, such as a node whose config cannot be read while it runs, so tell the operator to
    stop that node (`kill_node`) or fix its config, or to fix what else it names, before asking
    again. `payload.retryable` says whether asking again, nothing changed first, may pass: false
    for that `USAGE_READ_FAILED` and while a join that ended is not read. It is never "not in
    use": ask again once the hive answers. A hive gone for good is removed with `remove_hive`
    first. An ingress or an egress receives no runtime, so it never refuses a removal.
  - `RUNTIME_REMOVE_FAILED` with `payload.retryable: true`: another change of the runtimes held
    the manifest's lock past 60 s, and nothing was removed. Say so, and offer to ask again
    (FINDINGS A-305). With `retryable: false` (the lock's file cannot be opened) the operator
    fixes the motherbee's dist first.
- A runtime's use across the hives, the read `remove_runtime_version` decides on, is in
  `get_runtime`'s answer (`GET /hives/motherbee/runtimes/<runtime>`), beside the motherbee's own
  `usage`: `payload.usage_global_visible` (FINDINGS A-281, A-315). Its fields:
  - `running_nodes`: each node of any hive on that runtime (on the version asked, when one is)
    whose unit may run, or that the orchestrator relaunches on it within a minute (`RELAUNCH_DUE`,
    since 0.1.139, FINDINGS A-300), with its `hive` and `lifecycle`; `running_count` counts them.
  - `skipped_hives`: each hive whose nodes were not read, `{hive_id, reason}` and its `message`
    when the hive's answer had one: its use is unknown, never none.
  - `hives_without_runtimes`: each ingress and each egress, `{hive_id, role}`, by the role the hive
    registry records, whatever the state of its join. The runtimes never reach them, so no managed
    node runs there: they are not asked, they are neither counted nor skipped, and one that is
    down holds no removal up. Never report one as a hive not read or of unknown use; name it, if
    the operator asks, as a hive that runs no runtime.
  - `in_use`: true while a node is listed, false only once every hive asked was counted, and null
    (unknown) while none is listed and a hive is in `skipped_hives`.
  - When the motherbee cannot read its own nodes or its hive registry, `usage_global_visible` is
    `{scope, status: "error", message}` instead, with none of these fields: the use across the
    hives is unknown, never none; the message says what could not be read.

---

## 8. Important Args and Conventions

### 8.1 `run_node`

Canonical required shape:

```json
{
  "hive": "motherbee",
  "node_name": "AI.coa@motherbee",
  "runtime": "ai.generic",
  "runtime_version": "current",
  "tenant_id": "tnt:<uuid>"
}
```

Notes:
- `node_name` uses type prefix + `@hive`
- `runtime` is lowercase and has no `@hive`
- `tenant_id` is a top-level arg, required for `AI.*` / `IO.*` first spawn; do not bury it inside `config`
- only the core runs in the hive's root tenant `tnt:00000000-0000-0000-0000-000000000001`: the `SY.*` and `RT.*` nodes. `run_node` of an `AI.*`, a `WF.*` or an `IO.*` node with that tenant fails with `TENANT_ROOT_NOT_ALLOWED` (§8.2)
- For `WF.*`, do not use `runtime: "wf.engine"` in `run_node`; first publish/apply the workflow through `wf_rules_compile_apply` and spawn the resulting concrete runtime (`wf.<workflow_name>`).

### 8.1.1 Tenant discovery before first spawn

When the operator says things like:
- "use the same tenant as `AI.sales@motherbee`"
- "associate this tenant to that sponsor"
- "create the client under the same sponsor as another tenant"

do **not** infer tenant data from:
- inventory
- `list_nodes`
- runtime names
- channel names

Use the identity tenant read surface first:
- `list_tenants`
- `get_tenant`
- `create_tenant`
- `set_tenant_sponsor`

Rules:
- executor plans use flat `step.args`; do not wrap tenant mutation fields inside `body`
- use `list_tenants` to find the tenant the operator names, sponsors, or client tenants; no tenant in it is a default to pick
- use `get_tenant` when one exact tenant id is already known or when you need the resolved sponsor record
- use `create_tenant` to create a new admin/company tenant or a new client tenant
- create an admin/company tenant as a root tenant with no sponsor
- create a client tenant with `sponsor_tenant_id` pointing to the admin/company tenant
- when the client tenant depends on a just-created admin/company tenant in the same executor plan, use a formal output reference: `"$steps.s1.payload.tenant_id"`
- never use non-executable placeholders like `<tenant_id_from_s1>`
- in tenant reads, `is_root=true` means the tenant has no sponsor (an admin/company tenant, or the hive's root tenant), never that it is a default for a node; `is_sponsor=true` means it currently sponsors child tenants
- if the task says "same tenant as an existing node", prefer reading the node config/live config to find the exact `tenant_id`, then validate that tenant with `get_tenant`
- run client-facing `AI.*` / `IO.*` nodes with the client `tenant_id`, not the sponsor/admin tenant, unless the operator explicitly asks for an internal admin node, which runs in the admin/company tenant
- run an `AI.*` or `IO.*` node in the tenant the operator names, or in the one you read from an existing node (as above); if there is none, block with `missing_fields:["tenant_id"]` and ask the operator for it. Never pick a tenant yourself, and never the hive's root tenant `tnt:00000000-0000-0000-0000-000000000001`, even when it is the only `is_root=true` tenant: only the core runs there (`SY.*`, `RT.*` and the core IO nodes `IO.cloud`, `IO.blob` and `IO.web`)
- if no reliable tenant can be found, block and ask for exactly one missing tenant clarification

### 8.1.2 Agent cognitive definition

`ai.generic` agents boot with operational config first and receive their cognitive "alma" later through identity.

Use:
- `list_agent_assets` to inspect existing immutable role/skill/handbook/personality assets
- `get_agent_asset` to read the real JSON content of an asset by hash
- `create_agent_role_asset` to create the role asset
- `create_agent_skill_asset` to create each skill asset
- `create_agent_handbook_asset` to create each handbook/reference asset
- `create_agent_personality_asset` to create the personality asset (nationality, languages, timezone, biography). At most one per agent.
- `delete_agent_asset` to delete an unused local asset by hash when the operator explicitly asks
- `get_ilk` to resolve the target agent ILK
- `set_ilk_definition` to apply role/skill/handbook (and optionally personality) hashes
- `node_control_config_get` to verify the running agent loaded or rejected the definition

Rules:
- design roles, skills and handbooks against the agent tools (§4.1.1): read their catalog first; a role names no channel and no tool, and no asset promises a tool the catalog does not list
- when the operator asks to inspect or show an asset, read it with `get_agent_asset`; do not reconstruct it from chat memory
- asset builder tools only write content-addressed files under `blob://agent-assets/<hash>.json`
- deleting an asset does not update ILK definitions; first remove or replace the hash from any active definition if the asset is still referenced
- `set_ilk_definition` updates identity only; it does not create blob assets
- role, skill, handbook, and personality assets must already exist in `blob://agent-assets/<hash>.json`
- identity stores hashes only; never put prompt text, skill instructions, handbook content, or personality biography directly in `set_ilk_definition`
- OPA/routing can match `role_hash`, `skill_hashes`, `handbook_hashes`, and `personality_hash`. Matching is hash-only — OPA cannot read blob contents. A flat projection of personality `system_fields` (timezone/country_code/primary_language) is *not* exposed in `data.identity[ilk]` today; route by the hash itself when matching personality.
- when an operator asks to make an agent "Argentinian", "Spanish-speaking", "based in Mendoza", or describes nationality/timezone/language traits, route through `create_agent_personality_asset` (or reuse an existing personality hash from the catalog). Do **not** stuff these traits into the role asset — the role describes function, the personality describes person.
- do not use legacy `roles` or `capabilities`; they are retired

### 8.2 IO tenant naming

An IO channel node (`io.<function>.<provider>`, only `io.email.imap` installed, §4.3) is launched
for the tenant that needs it, and runs with that tenant. None runs in the
hive's root tenant `tnt:00000000-0000-0000-0000-000000000001`: only the core is born there, the
`SY.*` and `RT.*` nodes. Fluxbee Cloud's door, the web node behind the exposures and the public
blobs' curator are SY services, `SY.cloud`, `SY.web` and `SY.blob`: the package installs them and
they always run on the motherbee, so you never launch them. The orchestrator refuses any IO node
in the root tenant with `TENANT_ROOT_NOT_ALLOWED`. Every binding is its own instance of its
runtime, and an ED's channel is SY.deploy's to name (§4.4.7): `IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`
is the mailbox `pepita@ed.fluxbee.ai` of the ED whose grouping is `ed4qm7k2xa`.

---

## 9. Compiler-Class Mapping

PlanCompiler should map delta operations like this:

| compiler_class | Required steps |
| --- | --- |
| `NODE_RUN_MISSING` | `run_node` |
| `NODE_CONFIG_APPLY_HOT` | `node_control_config_set` |
| `NODE_CONFIG_APPLY_RESTART` | `node_control_config_set` -> `restart_node` |
| `NODE_RESTART_ONLY` | `restart_node` |
| `NODE_KILL` | `kill_node` |
| `NODE_RECREATE` | `kill_node` -> `run_node` |
| `RUNTIME_PUBLISH_ONLY` | `publish_runtime_package` |
| `RUNTIME_PUBLISH_AND_DISTRIBUTE` | `publish_runtime_package` |
| `RUNTIME_DELETE_VERSION` | `remove_runtime_version` |
| `HIVE_CREATE` | `add_hive` |
| `VPN_CREATE` | `add_vpn` |
| `VPN_DELETE` | `delete_vpn` |
| `VPN_REPLACE` | `delete_vpn` -> `add_vpn` |
| `ROUTE_ADD` | `add_route` |
| `ROUTE_DELETE` | `delete_route` |
| `ROUTE_REPLACE` | `delete_route` -> `add_route` |
| `WF_DEPLOY_APPLY` | `wf_rules_compile_apply` |
| `WF_DEPLOY_RESTART` | `wf_rules_compile_apply` (it restarts the WF node itself) |
| `WF_REMOVE` | `wf_rules_delete` |
| `OPA_APPLY` | `opa_compile_apply` |
| `OPA_REMOVE` | `opa_clear` |

Blocked classes: do not emit executor steps for `NOOP`, `SCOPE_NOT_SUPPORTED`, or `BLOCKED_*`.

A core node (`SY.*`, `RT.*`) takes none of the node steps above but `node_control_config_set`:
`run_node`, `kill_node` and `restart_node` refuse it with `INVALID_REQUEST` (§4.4).

---

## 10. Good Usage Rules

### 10.1 Ask less, infer more

Ask one short clarification only when a critical input cannot be inferred safely.

For read-only diagnostics, inspect before asking:
- If the operator names a family, count, role, or partial description instead of exact resource names, read inventory/list endpoints and resolve the concrete targets yourself.
- If the resulting candidates are clear, continue with persisted config, live config, status, runtime, route, or vault metadata reads as needed in the same turn.
- When state looks unexpected (a node changed, appeared, or broke "on its own"), read `list_recent_commands` first — the admin command audit log answers "what was done to this backend lately, by whom" (redacted params, all origins) before you reverse-engineer it from infra.
- Do not ask for permission to read non-secret system state. Ask only when the live state still leaves multiple unsafe interpretations or no viable candidate.

Examples of acceptable one-question clarifications:
- which hive?
- which tenant?
- is this policy-driven or deterministic workflow behavior?

Before asking "which tenant?", try these reads first when applicable:
- `get_node_config` or `node_control_config_get` on an existing tenant-scoped node
- `list_tenants`
- `get_tenant`

### 10.1.1 Long lists come in pages

An answer reaches you in one mesh frame, at most 128 KiB. The lists that grow with the
installation answer in pages:

- **Which**: `/inventory`, `/inventory/{hive}`, `/hives/{hive}/nodes`, `/versions` (a page of hives),
  `/hives/{hive}/identity/ilks`, `/hives/{hive}/identity/tenants`,
  `/hives/{hive}/vault/secrets`, `/hives/{hive}/commands` (SY.admin's command log),
  `/artifacts` (the public pages that are up) and `/hives/{hive}/timer/timers` (a hive's timers,
  with `?owner_l2_name=&status_filter=` beside them) take `?limit=&cursor=`.
- **How**: read without them first. Most lists then give every row, as always; three give one page
  even so: `/hives/{hive}/vault/secrets` 200 secrets, `/hives/{hive}/commands` 50 commands and
  `/hives/{hive}/timer/timers` 100 timers (`limit` up to 1000).
  When an answer has `next_cursor`, more rows follow: read the same path again with
  `?cursor=<next_cursor>` (and the same `limit`), until an answer has none. `total` says how many
  rows there are in all. Pass the cursor exactly as it came: a cursor of another list is refused
  with `INVALID_CURSOR`.
- **The timer list is SY.timer's own page.** It has no `total`, a cursor that is not one is
  refused with `TIMER_INVALID_PAYLOAD`, and a timer whose fire time moves while you read the pages
  (a recurring timer that fires) can come twice or not at all.
- **A list is no snapshot.** SY.admin gathers a long list page by page, so a row written or removed
  while it reads may be in it or not, though never twice. A list that would take longer than one
  request answers `TIMEOUT`: read it in pages.
- **`REPLY_TOO_LARGE`** means the answer did not fit one frame, so a small error came in its place.
  It is not a failure of the system and nothing is wrong with the data:
  - for a list, `error_detail.paging` names the params and `error_detail.suggested_limit` how
    many rows fit: read it again with `?limit=<suggested_limit>` and follow `next_cursor`;
  - for another read, say so to the operator: when `error_detail.http` names a route, the answer
    is readable over HTTP on the motherbee;
  - for a change, `error_detail.action_ran` is `true` and `error_detail.outcome` holds its status
    and ids: the change ran. Never run it again to see its answer; read what it changed back.
- **The installation's versions**: `/installation` and `/hives/{hive}/versions` list the newest 20;
  `?versions_before=<versions_next_before>` lists older ones.
- **A plan's answer** is cut only as far as the frame needs. First the largest step outputs are
  cut: such an event says `output_truncated`, with `output_bytes`, its size before, and keeps its
  status and small fields whole. A larger answer drops every step's output, keeping each step's
  status, its ids and what you read of it (a deploy's `wf_node`, a change's `version` and
  `pending`, an installation update's `id`, a workflow delete's `packages_left` in short), and
  then keeps only each step's last event.
  `payload.outputs_bounded` says how it was cut. Read what a step changed back with the read that
  shows it.
- **A plan whose answer is still too large** comes back as `REPLY_TOO_LARGE` with
  `action_ran: true`: the plan ran. Say so, never that it failed: name its `execution_id` and its
  `plan_status` from `error_detail.outcome`, and read each step's outcome in the command log
  (`/hives/motherbee/commands?limit=`, the steps with origin `executor`); the run's full log is on
  the motherbee at `outcome.log_path`. Never run the plan again to see its answer.

### 10.1.2 Encoded names and values in a path

A path you read (or an operator's SCMD) may carry values encoded as a URL encodes them:

- Each path segment and each query value is decoded once:
  `/hives/worker1/nodes/AI.sales%40worker1/status` reads `AI.sales@worker1`, and a cursor written
  with `%3A` is that cursor. Never encode a value twice: `%2540` is `%40`, never `@`.
- A `+` stays a `+`, in the path and in the query: write an RFC 3339 offset as it is
  (`/hives/motherbee/usage?from=2026-11-01T00:00:00+01:00&to=2026-11-08T00:00:00+01:00`).
- A `%2F` stays inside its segment: it never splits the path.
- A `%` without two hex digits after it goes as it came: the name it is in is refused or matches
  nothing.

### 10.2 Prefer existing platform primitives

Prefer:
- existing runtimes
- existing nodes
- workflow deployment
- routing

Before inventing:
- new relay nodes
- new OPA bundles
- new infra nodes

### 10.3 Distinguish clear mutation from broad design

Use `fluxbee_plan_compiler` when the operator clearly knows what should change.

Use `fluxbee_start_pipeline` when the operator is effectively asking:
- what should the topology be?
- how should this distributed behavior be designed?
- what resources are needed to realize a higher-level solution?

### 10.4 Recover a Blocked Pipeline

If a pipeline is blocked, do not start a second pipeline blindly.

Use the blocked run recovery actions:

- `retry` — return the blocked run to the last confirmation checkpoint. This is useful after execution or verify failures where the plan already exists.
- `restart_from_design` — close the blocked run and redesign from scratch using the same task. This is the correct default for design/schema failures because there is no useful execution checkpoint to re-enter.
- `discard` — close the blocked run without retrying.

When `fluxbee_start_pipeline` reports `blocked_run_pending`, the actionable tool is `fluxbee_pipeline_action`. The structured response includes `next_tool` and `allowed_actions`.

---

## 11. What Not to Do

- Do not treat SCMD as part of pipeline reasoning.
- Do not create new `SY.*` nodes as part of ordinary app work.
- Do not use OPA as first choice for deterministic business routing.
- Do not use `IO.*` as default internal relay nodes.
- Do not create new mixed-case runtime names.
- Do not assume `motherbee` if hive is known to be something else.
- Do not publish a runtime when the operator only asked for inspection.

---

## 12. Source References

This handbook is the concise operational layer for Archi. Broader platform detail lives in:

- [reference/architecture.md](../reference/architecture.md)
- [reference/routing-and-policy.md](../reference/routing-and-policy.md)
- [reference/identity.md](../reference/identity.md)
- [nodes/](../nodes/): one page per system node; [nodes/sy-admin.md](../nodes/sy-admin.md) lists every
  admin action
- [io-blob-spec-v1.md](../io-blob-spec-v1.md)

If this handbook conflicts with live action contracts, the live action contracts from `get_admin_action_help(...)` win for request shape, and this handbook wins for high-level planning intent.
