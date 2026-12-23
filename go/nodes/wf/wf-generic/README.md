# WF Generic

Base runtime for instanceable `WF.*` nodes.

This module holds the workflow engine in Go: it loads one workflow definition (validated by
`go/pkg/wfcel`), runs its instances, and keeps them in SQLite (`wf_instances.db`).

How it runs a workflow (0.1.90, 0.1.91, Case 3 and Case 4, docs/wf-orchestration-v1.md §5.1, §5.2.1,
§5.3.6 and §5.4.10):

- **One instance per conversation.** An instance lives on the thread of the message that started it
  (a message without one starts none: a WF never makes up a thread), and every message it sends
  carries that thread: the agents keep one memory per conversation, and their answers, and the
  person's next message, come back to it. A `send_message` to an agent (any node that is no `IO.*`
  node) carries the instance's person too, the `src_ilk` and `ich` of the message that started it,
  while the messages of the person's IO node share it: once one carries another person (a thread
  several people write on, as a Slack channel's top level), the instance has no person, and its
  sends carry none. To an `IO.*` node a `send_message` names no sender, no `src_ilk` (the router's
  stamp names the WF), and a `send_message` or a `forward` to the person's IO node, the one whose
  message started the instance (not any `IO.*` node of `start_from`), names the person: its
  `dst_ilk` is the person's `src_ilk` and its `ich` the person's (FINDINGS A-139); without a
  person, a `forward` there keeps the message's own. To another `IO.*` node (the team's, say)
  neither names anyone: no `dst_ilk` and no `ich`, a `forward` keeping only its `src_ilk`, who
  speaks (FINDINGS A-215). A definition names in `start_from` the nodes whose messages
  start an instance, and only the nodes it names (`start_from`, `event_match.src`, the targets of
  its sends) drive one; anyone else is dropped, never answered (FINDINGS A-123).
  `start_from` names IO nodes and WFs, never a `SY.*`/`RT.*` node; an agent's message starts
  nothing. `thread_id_ref` left the language.
- **A capability's door** (docs/wf-orchestration-v1.md §5.6). `start_from` names the ED's
  conscious (`AI.*`) or takes the consciouses of the tenant's EDs (`{"consciouses": "tenant"}`). A
  conscious's `CAPABILITY_REQUEST` starts an instance of its own (its thread its own id, the request
  kept, schema v8) once identity's SHM confirms the conscious (`capability.go`, `identity.go`);
  anything else is answered `status: error`. `reply` answers the request once, on its trace;
  `notify`, after a reply `pending`, gives the result to the conscious alone, on the person's
  conversation. Both carry `files`, at most 8 blob refs the WF passes on and never reads (a
  reply's `files`, a notify's `text/v1` attachments; docs/digital-executive-v1-layer-3.md §14,
  step 4). A door never sends the conscious a message, and answers `WF_HELP` to its consciouses,
  with its `request_actions`.
- **An action for a registered person only** (docs/registration-by-capability-v1.md §5.4;
  `capability.go`: `checkRegistration`, `askRegistration`). An action with
  `requires_registration: true` is admitted when the request's person is `complete` or `partial` in
  identity. Otherwise the door refuses, with no instance: `REGISTRATION_REQUIRED` after it sent a
  `registration_request` (no destination, the person as its writer) for the frontdesk, or
  `PERSON_REQUIRED` where there is nobody to ask. The name the medium showed (`sender_name`, beside
  the request's conversation) is kept for that request alone and goes only to the frontdesk.
- **A result not lost** (FINDINGS A-454, since 0.1.192; `results.go`, schema v9). The store keeps what
  a `notify` sent until it arrives. On the router's `UNREACHABLE`, or its conscious's `NOT_TAKEN`, it
  goes again on its trace after 5, 10, 20 and 40 s, then each minute, for an hour, across a restart;
  past that it is lost, and its instance's log says so. With no word in 15 minutes it arrived.
- **The upgrade to 0.1.91.** A definition written before it has no `start_from` and no longer
  loads: its node is `FAILED_CONFIG` (`invalid_definition`) until the workflow is redeployed with
  `start_from`, and its running instances fail at the next start (`definition_unavailable`).
- **Forwarding.** `forward` sends a message on as it was received, the event's or one `keep_message`
  kept: the payload byte for byte, every meta field but `memory_package`; the WF changes the
  destination, the thread, toward an `IO.*` node the `dst_ilk` and `ich` (above), the
  `meta.context` keys it writes, the trace and its block,
  `meta.context.wf` (the action's `vars`, its `menu`, and its `subject`, `new`, `same` or `end`, on
  a send or a forward to an `IO.*` node), on a message whose action has one of them. The trace,
  `meta.context.trace`, is the cycle's the instance is handling, and the Go SDK adds the WF's entry
  with the kinds of action of its step (docs/message-trace-v1.md). A transition matches by `msg`, by `src` or both; one without a `target_state` is
  internal (no exit or entry actions); a timer's `fire_in` or `fire_at` may be a `$ref`, checked
  when the action runs. The Go SDK writes frames without HTML escaping.
- **Asking an agent.** A `send_message` or a `forward` to an `AI.*` node may offer it a `menu`, the
  options it may choose from, and one to an `IO.*` node may offer it to its people; the engine
  writes it in the WF's block as written, each known option with the catalog's description and
  params (`wfcel.KnownOptions`), with each option's params in name order and no empty field. The
  agent answers `{reply, option, params}` in `meta.context.evaluation`, `none` with a
  `reason` when no option fits, and an error payload for an answer off the menu. A definition with
  `meta.context.response_envelope` is refused: a WF asks an agent with `menu`. What a guard, a
  value or a `$ref` reads of the evaluation is checked against the definition's menus at load.
- **The catch and the default.** When no transition of the current state takes an event, the
  definition's `catch` transitions are tried in order, in any state (an empty `event_match` matches
  every event); a chosen one runs as a state's. When the catch takes nothing either, the default:
  the instance's log gets `unhandled event ... in state ...`, the node's log a line naming the
  instance, the state and the event, and the instance stays where it was; an `IO.*` node's message
  gets `NOT_TAKEN` (`not_expected`).
- **The cap on agent calls.** At most 8 messages go to agents (`AI.*`) between two triggers, a
  trigger being a message from a node that is neither an agent nor the WF itself, or a timer's
  fire. Past it the send is not
  made, the instance's log says so and the transition goes on; the instance then gets one
  `AGENT_CALL_CAP` internal event per trigger (an error payload, `agent_call_cap`, with the agent as
  `target`), which its states, its catch or the default take. The instance never fails for it, and
  the count, in memory, starts again at a restart.
- **Every message a WF sends is a `user` message**, to a node name written in the definition, and
  every message it takes is a `user` message, but a `TIMER_FIRED`: any other `system` message is
  dropped, never answered. A definition with `meta.type`, `target_ref` or `event_match.type` is
  refused.
- **An instance finishes on the definition it was born with.** Each instance records its
  definition's hash; the store keeps every definition a running instance uses and drops it when the
  last one ends. A new instance takes the current definition.
- **At least once.** An inbound event is saved in the store before its transition runs, and the
  transition's commit deletes it, with any earlier event of the instance a failed commit left; a
  creation commits the instance, its internal events, the messages it kept and the event in one
  transaction (store schema v7: an instance's thread, its person and its person's IO node, its
  kept messages, and what SY.timer did not take of its timers; an instance's status is
  `running`, `completed`, `cancelled` or `failed`). After a crash the
  start runs again whatever was left, under the same instance id and trace_id, counting each
  event's attempts first: one already run at 3 starts is not run again, and its instance fails
  (`replay_exhausted`). The store commits with `synchronous=FULL`.
- **Timers.** A fired timer's key is `event.timer_key`. A `TIMER_FIRED` is taken only from SY.timer
  of the node's hive (`sy_timer_l2_name` must name it), only for a timer this node scheduled
  (`owner_l2_name`), by its `client_ref` alone, and only while the instance has that timer in the
  index at that time: a fire of a timer it cancelled is dropped, and so is one of a timer it moved
  (a `TIMER_CANCEL` or a `TIMER_RESCHEDULE` goes fire-and-forget), which is scheduled again at its
  `fire_at`. A fired timer's index row goes with it, so a restart does not fire it again. A
  restart fires the timers it missed in the order they fire. It reads the index once, and again
  only a row of an instance it gave a fire to, and makes what it writes of the rows it passed (a
  mark cleared, a timer SY.timer lacks marked) in one commit, before each fire and at its end
  (FINDINGS A-333; until 0.1.138 it read each row twice and wrote each in a commit of its own:
  3,000 timers took 3.6 s on a hive before the receive loop started). It reads every page of its
  pending timers in SY.timer, each from the `next_cursor` the page before gave (FINDINGS A-278;
  until 0.1.137 it read 1000, and took the ones of its index past them as missing, sent again
  while the node ran `DEGRADED`), 200 pages at the most; when the list stops before its end (that
  bound, or an answer it cannot go on from), the log says why, and the timers past the last one
  listed are never taken as missing: one past its time is fired now, and the one SY.timer may hold
  cancelled; one ahead of it is left as it is until the node's next start, the next reconcile (the
  node is not `DEGRADED` for it), the log the only sign. If SY.timer does not answer at start, or
  the timer index (or a row of it) cannot be read, or what the reconcile writes of it cannot be
  written, the node starts `DEGRADED` (`timers_not_reconciled`) and reconciles its timers on a
  later try, every 30 s; a timer SY.timer never got is scheduled again then, from the loop, 32 a
  second at most, and one scheduled, or moved, after the list was asked is left alone. A timer
  fires from 60 s to 366 days ahead, SY.timer's floor and ceiling (a definition that asks more does
  not load).
- **A timer SY.timer does not take goes again** (FINDINGS A-254). A `schedule_timer` or a
  `reschedule_timer` records the timer in the index first (a `cancel_timer` drops it first, whatever
  becomes of its cancel, a fire of it then dropped as stale), then sends its request without waiting,
  and the node keeps the request by its trace_id until SY.timer's `TIMER_RESPONSE`, which the SDK
  hands it on a channel of its own (`wfRouteProfile`). A request the router answers `UNREACHABLE`
  (`NODE_NOT_FOUND` while SY.timer restarts, `LINK_BUSY`) or `TTL_EXCEEDED`, that SY.timer refuses
  (`ok: false`), that gets no answer in 30 s, or that does not go (the send queue full) marks its
  timer in the index, saying why, and the node's log names it. A marked timer goes again, a
  `TIMER_SCHEDULE` at its `fire_at`, after 5, 10, 20 and 40 s, then each minute, until SY.timer
  takes it; one less than 60 s from its time, SY.timer's floor, is not sent again (SY.timer would
  fire it up to 60 s late), and the node fires it itself at its time. Meanwhile `NODE_STATUS_GET` says
  `DEGRADED` (`timers_not_reconciled`), naming the next timer and why. What goes again is the index
  row: a timer the instance cancelled since does not go, one it moved goes at its new time, and a
  later request about the same timer supersedes an earlier one. A schedule SY.timer answers
  `already_existed` at a time later than the index's (a move it did not take of a timer it holds)
  is moved to its time, a `TIMER_RESCHEDULE` followed the same way (`timerHeld`, then
  `moveHeldTimer`), as is one the reconcile finds so, on the row it read (`heldLate`, then
  `moveHeldTimer`). The answers the SDK drops, the node's channel for them full, are named in the
  log on the loop's tick. Before, a schedule refused while SY.timer restarted was lost until the
  node's next start, and the SDK dropped SY.timer's refusals.
- **A store it cannot use stops the engine, never the node** (FINDINGS A-217). When the instance
  store does not open, or fails during recovery, the node stays up and connected: `NODE_STATUS_GET`
  says `DEGRADED` with `last_error` `store_unavailable` (a corrupt file, a full disk, a file system
  remounted read-only, a failed recovery), or, when the cause is the `db_path` itself (a directory,
  a place it cannot create or write, a `<db>-wal` or `<db>-shm` it cannot write), the config is
  `FAILED_CONFIG` (`invalid_config`, `last_error` naming the path). Meanwhile
  every event gets `NOT_TAKEN` `unavailable`, a `WF_*` request `STORE_ERROR` (`node_not_configured`
  in `FAILED_CONFIG`), and a `TIMER_FIRED` nothing: SY.timer does not send it again, and the timers'
  reconcile at the store's open gives it, the node `DEGRADED` until that reconcile is done. The node
  opens the store again every 30 s; once it opens, the engine recovers as at a start and the node is
  ready. A corrected `db_path` is a
  config change, applied at a restart. Before, the node exited, and its unit restarted it every 5 s
  with the reason only in its journal.
- **It names the engine it runs** (FINDINGS A-302, since 0.1.139). `NODE_STATUS_GET` answers
  `extensions.engine`: `runtime` and `version`, the runtime version whose directory holds its binary
  (`<dist>/runtimes/wf.engine/<version>/bin/wf-generic`, beside the start script its unit's
  ExecStart runs), and `executable`, the binary's path; `runtime` and `version` are null for a
  binary that is no runtime version's (one run by hand). The orchestrator's `get_node_status`
  shows it as `node_status.extensions.engine`, next to `runtime`, the workflow package
  (`wf.<name>`) on its own version; the node's journal says it at its start (`wf: engine
  wf.engine 0.1.139 (<path>)`). Before, only the unit's ExecStart said which engine a WF node ran,
  so a deploy read it on the hive.
- **Who may talk to it.** `WF_HELP`, `WF_GET_INSTANCE`, `WF_LIST_INSTANCES`, `WF_GET_CODE` and
  `WF_CANCEL_INSTANCE` answer only SY.admin@motherbee and SY.wf-rules of the node's hive, in
  snake_case keys. A router notice and a reply (`*_RESPONSE`, `NOT_TAKEN`, `<msg>.error`) are never
  answered, and a reply never starts an instance. Nor does an agent's late answer, which comes from
  no `start_from` node: it is dropped while no instance runs on its thread, and reaches the
  conversation's next instance once one runs there. A message that neither the current state nor
  the catch takes is logged and dropped, never queued.
- **Not taken.** A message the WF takes nowhere gets `NOT_TAKEN`, a system message with
  `{"ok": false, "error": "not_taken", "reason", "detail", "retryable"}` (the Go SDK's
  `BuildNotTaken`; `retryable` since 0.1.141, true only for `unavailable`), on its thread and trace: `no_thread`
  (it has none), `no_conversation` (no instance holds its thread, and it starts none),
  `invalid_input` (`input_schema` refuses it), `not_expected` (its instance took nothing) or
  `unavailable` (the engine waits for its store, above). An `IO.*` node gets it for any message,
  named or not; any other sender only for a named request, and only `no_thread`, `invalid_input`
  and `unavailable`; an agent sends again an answer given back `unavailable` (since 0.1.192), and
  acts on no other. A start that drops a creation a crash left, which starts nothing now, answers it
  the same way. The default's `not_expected` goes once its event is consumed. It took
  `INVALID_INPUT`'s place.
- **A burst over its pace** (FINDINGS A-329, since 0.1.141). The Go SDK queues what the node has
  not read yet, system messages apart, each 1,024 messages or 8 MiB: the node reads a system
  message (`NODE_STATUS_GET`, `CONFIG_*`, a `TIMER_FIRED`, a `WF_CANCEL_INSTANCE`) before any user
  one still queued, so under a backlog a timeout or a cancel can overtake a reply that came before
  it (the spec's §14.5). A message past that is answered `NOT_TAKEN` `node_busy`, retryable,
  before the engine sees it (a notice or a reply is never answered), and the node's log says how
  many, at most a line every 10 s. SY.timer sends a fire so answered again; an IO node's message
  waits for its sender to send it again. A `NOT_TAKEN` the node gets back is logged, but two it acts
  on: SY.timer's for one of its timer requests refuses the request, so the timer goes again after
  5 s, not after its 30 s without an answer (`takeNotTaken`, `node/timer_requests.go`), and a
  conscious's for a result sends the result again.
- **Robustness.** A `$ref` to a missing field fails the action unless it gives a default
  (`{"$ref": "event.context", "default": {}}`, taken for a missing or `null` field); a `$ref` holds
  only `$ref` and `default`, and its default is a literal. The state holds plain JSON, and a JSON
  integer is an int and any other number a double, live and after a restart, the definition's own
  literals included. CEL compares and equates an int with a double, but fails arithmetic that mixes
  them and `%` on a double: convert first (`double(x) * 1.1`, `int(x) % 2`). A guard is stopped at
  10 ms (false), and a `set_variable` at its cost limit (the action fails). A panic in a transition
  fails that instance (`transition_panic`); more than 100 internal events after one event fail it
  (`internal_event_cap`); an instance whose definition is gone, or lacks its state, fails at the
  start (`definition_unavailable`, `state_not_in_definition`).

## Minimal runbook

Local build:

```bash
cd ~/fluxbee/go/nodes/wf/wf-generic
go build -o wf-generic .
```

Example config using the canonical workflow:

```bash
cat >/tmp/wf.invoice.config.json <<'EOF'
{
  "workflow_definition_path": "/opt/fluxbee/go/nodes/wf/examples/packages/wf.invoice/flow/definition.json",
  "db_path": "/tmp/wf.invoice.db",
  "sy_timer_l2_name": "SY.timer@motherbee",
  "_system": {
    "node_name": "WF.invoice@motherbee"
  }
}
EOF
```

Direct run:

```bash
cd ~/fluxbee/go/nodes/wf/wf-generic
./wf-generic --config /tmp/wf.invoice.config.json
```

Managed-runtime-style run, with the binary built above (an installation has no
`/usr/bin/wf-generic`: it ships only as the `wf.engine` runtime):

```bash
sudo mkdir -p /var/lib/fluxbee/nodes/WF/WF.invoice@motherbee
sudo cp /tmp/wf.invoice.config.json /var/lib/fluxbee/nodes/WF/WF.invoice@motherbee/config.json
FLUXBEE_NODE_NAME=WF.invoice@motherbee ./wf-generic
```

Example client from the repo (it starts an instance; the instance verbs answer only SY.admin and
SY.wf-rules, see above):

```bash
cd ~/fluxbee
cargo run --example wf_client -- start WF.invoice@motherbee cust-001
```

## Runbook managed by the orchestrator

The correct platform model is:

- `wf.engine` as the base runtime
- `wf.invoice` as a `workflow` package with `runtime_base = wf.engine`
- `WF.invoice@motherbee` as a managed instance created by `SY.admin` / `SY.orchestrator`

`wf-generic` supports both paths:

- explicit config with `workflow_definition_path` for smoke/local dev
- package-native, using `_system.package_path/flow/definition.json` when it runs as a workflow package

For v1, `WF.*` exposes the standard `CONFIG_GET` / `CONFIG_SET` contract, but the config is still boot-time only:

- `CONFIG_GET` returns the persisted effective config and the node's contract
- `CONFIG_SET` persists the new config and answers `restart_required`
- `CONFIG_CHANGED` live/hot reload is not implemented in v1

### 1. The `wf.engine` base runtime

The package seeds `wf.engine` (`packaging/base-nodes.json`) at its own version. Install the package
built from this checkout (`VERSION` defaults to the installed one), and check the runtime:

```bash
cd ~/fluxbee
bash scripts/install.sh [VERSION]
curl -sS "http://127.0.0.1:8080/hives/motherbee/runtimes/wf.engine" | jq .payload
```

Do not publish `wf.engine` by hand on a packaged install: a base runtime published by hand keeps
`current` through every upgrade (FINDINGS A-122), so every WF node would stay on that build.
`scripts/publish-wf-runtime.sh` is for a dev checkout without the package only:

```bash
cd ~/fluxbee
# dev checkout only: makes this build the engine of every WF node (each restarts)
bash scripts/publish-wf-runtime.sh --version 0.1.0 --set-current --sudo
```

### 2. Publish the `wf.invoice` workflow package

The package directory is `go/nodes/wf/examples/packages/wf.invoice`. `fluxbee-publish` installs it
into the local `dist` and makes it `current` (the version comes from its `package.json`, or from
`--version <v>`); `--deploy <hive>` then asks that hive to sync and update
(`docs/reference/operations.md`, "Publish runtimes"). Run it on the motherbee:

```bash
cd ~/fluxbee
cargo build --release --bin fluxbee-publish
sudo ./target/release/fluxbee-publish go/nodes/wf/examples/packages/wf.invoice --deploy motherbee
```

### 3. Managed spawn through `SY.admin`/`SY.orchestrator`

```bash
curl -sS -X POST "http://127.0.0.1:8080/hives/motherbee/nodes" \
  -H "Content-Type: application/json" \
  -d '{
    "node_name": "WF.invoice@motherbee",
    "runtime": "wf.invoice",
    "runtime_version": "current",
    "tenant_id": "tnt:REPLACE_ME",
    "config": {
      "tenant_id": "tnt:REPLACE_ME"
    }
  }' | jq
```

Notes:

- `workflow_definition_path` is no longer needed; the runtime resolves it from `_system.package_path/flow/definition.json`
- `db_path` defaults to the instance dir: `wf_instances.db`
- `sy_timer_l2_name` is derived by default as `SY.timer@<hive>`, and any other value is refused:
  the node takes a `TIMER_FIRED` only from SY.timer of its hive

### 4. Check the state

```bash
curl -sS "http://127.0.0.1:8080/hives/motherbee/nodes/WF.invoice@motherbee/status" | jq
curl -sS "http://127.0.0.1:8080/hives/motherbee/nodes/WF.invoice@motherbee/config" | jq
```

### 5. Test the flow with the example client

```bash
cd ~/fluxbee
cargo run --example wf_client -- start WF.invoice@motherbee cust-001
journalctl -u fluxbee-node-WF.invoice-motherbee | grep 'wf: create'
```

The journal shows the instance the message started (`wf: create accepted instance_id=wfi:...
thread_id=...`, then `wf: create committed ... state=... status=...`). The example client connects
as `WF.client.example@motherbee`, which `wf.invoice` names in its `start_from`. A node spawned by hand, as in step 3, is unknown to
SY.wf-rules: its `GET /hives/motherbee/wf-rules/status?workflow_name=invoice` answers
`WORKFLOW_NOT_FOUND`. A workflow deployed through SY.wf-rules (`docs/wf-rules-quickstart.md`) has a
status there, with its node's running instances (`jq .payload.wf_node`).
