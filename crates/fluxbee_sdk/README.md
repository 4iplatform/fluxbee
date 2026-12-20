# fluxbee-sdk

The base SDK for writing a Fluxbee node in Rust. It covers:

- joining a router;
- the message protocol;
- requests to system nodes and to SY.admin;
- blobs;
- identity lookups;
- the contract between a node and the orchestrator that launches it.

AI nodes add [`fluxbee-ai-sdk`](../fluxbee_ai_sdk/README.md) on top. For the domain nodes that live in
this repo (`.gov`), see [`nodes/gov/README.md`](../../nodes/gov/README.md).

## A minimal node

`Cargo.toml`, with this crate by path:

```toml
[package]
name = "my-node"
version = "0.1.0"
edition = "2021"

[dependencies]
fluxbee-sdk = { path = "../fluxbee/crates/fluxbee_sdk" }
tokio = { version = "1.37", features = ["rt-multi-thread", "macros"] }
serde_json = "1.0"
```

`src/main.rs`: join the router, answer status queries, reply to user messages.

```rust
use std::time::Duration;

use fluxbee_sdk::protocol::{Destination, Message, Meta, Routing};
use fluxbee_sdk::{
    managed_node_name, try_handle_default_node_status, NodeConfig, NodeUuidMode,
    OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcher,
};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fluxbee_sdk::logging::fmt().init();

    let config = NodeConfig {
        // FLUXBEE_NODE_NAME when the orchestrator launched the node; the default otherwise.
        name: managed_node_name("WF.hello", &[]),
        router_socket: "/var/run/fluxbee/routers".into(),
        uuid_persistence_dir: "/var/lib/fluxbee/state/nodes".into(),
        uuid_mode: NodeUuidMode::Persistent,
        config_dir: "/etc/fluxbee".into(),
        version: "0.1.0".to_string(),
    };

    // Whatever is not an answer to this node's own requests goes to the "incoming" channel.
    let profile = OperationalRouteProfile::builder()
        .command_channel("incoming")
        .post_pending_rule(RouteMatch::Any, RouteTarget::Command("incoming"))
        .build()?;
    let dispatcher =
        RouterDispatcher::connect_with_retry(config, Duration::from_secs(1), profile).await?;
    let sender = dispatcher.sender_snapshot();
    let mut incoming = dispatcher.take_command_receiver("incoming").await?;

    while let Some(msg) = incoming.recv().await {
        if try_handle_default_node_status(&sender, &msg).await? {
            continue;
        }
        if msg.meta.msg_type != "user" {
            continue;
        }
        let reply = Message {
            routing: Routing {
                src: sender.uuid().to_string(),
                src_l2_name: None,
                dst: Destination::Unicast(msg.routing.src.clone()),
                ttl: 16,
                trace_id: msg.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                thread_id: msg.meta.thread_id.clone(),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "hello"}),
        };
        sender.send(reply).await?;
    }
    Ok(())
}
```

### `NodeConfig`

- **`name`:** the node's L2 name. Without `@<hive>`, the SDK appends the `hive_id` of
  `<config_dir>/hive.yaml`.
- **`router_socket`:** the router socket directory, or one socket file. With the directory, the SDK
  picks a router by a hash of the node's name, skipping the `irp-*` sockets.
- **`uuid_persistence_dir` and `uuid_mode`:** the node's L1 UUID, its connection identity
  (`HELLO.uuid`, `routing.src`).
  - `NodeUuidMode::Persistent`, the default, reuses `<dir>/<name>.uuid` and creates it the first
    time.
  - `NodeUuidMode::Ephemeral` draws a new UUID per process and writes no file: for short-lived
    diagnostic sessions.
- **`config_dir`:** where `hive.yaml` lives.
- **`version`:** sent in `HELLO`.

### Connecting: `RouterDispatcher`

- **The only way to connect** is `RouterDispatcher::connect_with_retry(config, delay, profile)`.
  `connect` is private to the SDK, and `scripts/router_dispatcher_guards/no_direct_connect.sh` keeps it
  that way.
- **The link recovers by itself.** `connect_with_retry` retries every `delay` until the router answers
  `HELLO` with `ANNOUNCE`. After that the SDK reconnects on its own whenever the link drops, with a
  backoff of up to 30 s.
- **The `OperationalRouteProfile` routes what arrives:**
  - an answer to one of the node's own requests (`send_system_rpc`, `send_admin_rpc`,
    `send_with_matcher`) goes to its waiter, matched by `trace_id`;
  - everything else follows ordered rules over `(meta.type, meta.msg)`. A rule leads to a command
    channel (`take_command_receiver`, one consumer) or a broadcast channel (`subscribe`);
  - `pre_pending_rule`s are checked before the waiters and `post_pending_rule`s after them. Put a
    catch-all (`RouteMatch::Any`) in `post_pending_rule`, or it takes the answers to the node's own
    requests;
  - a message no rule matches is dropped and counted (`metric_route_unmatched`).
- **A command channel holds at most 1,024 messages or 8 MiB in each of its two lanes**
  (`RPC_COMMAND_CHANNEL_CAPACITY`, `RPC_COMMAND_CHANNEL_MAX_BYTES`, the bytes counted as the frames
  came off the socket; since 0.1.143; FINDINGS A-295). The Go SDK's channels take as many
  since 0.1.141 (A-329). Until 0.1.143 the Rust channels had no bound, only a warning at a depth of
  1,000.
  - The lanes: the `system` messages (`meta.type`, in any case), and every other kind. `recv` and
    `try_recv` hand over the `system` messages first, so they never wait behind the others, and
    each lane keeps its order. `command_depth(name)` is what both lanes hold.
  - A message that finds its lane full is refused. The node never sees it, `command_refused(name)`
    counts it, and the node logs a warning, `rpc command channel full`, naming the channel.
    - The first refusal gets its warning at once.
    - After that, at most one warning every 10 s gives the count since the last one: at the next
      refusal once the 10 s have passed, or at their end when no refusal comes. This is the Go
      SDK's rule.
    - Each warning names the last message refused, its lane and what the lane held.
  - Its sender is told `NOT_TAKEN`, reason `node_busy`, `retryable: true`: nothing of the message
    ran, and sending it again later may pass. The answer goes to `routing.src`, on the message's
    `trace_id` and `meta.thread_id`, `ttl` 16, with the payload
    `{"ok": false, "error": "not_taken", "reason": "node_busy", "retryable": true, "detail": "..."}`.
    Its `detail` is the Go SDK's words: *"IO.x@worker1 holds 1024 non-system messages, all it can
    take now; send it again later"*. A lane full by its bytes names fewer messages.
  - It goes for any message a node sent, named or not, except a notice (`HELLO`, `ANNOUNCE`,
    `WITHDRAW`, `UNREACHABLE`, `TTL_EXCEEDED`, a `system` message without a name, anything without
    a router-stamped `src_l2_name`) and a reply (`*_RESPONSE`, `NOT_TAKEN`, `<msg>.error`): the Go
    SDK's `IsNoticeOrReply`. So two nodes cannot bounce a `NOT_TAKEN`. The Rust SDK also leaves a
    kind ending in `_response`, a broadcast and a tap copy unanswered.
  - The receive loop never waits for the answer. When the link's outgoing queue is full or the link
    is down, the answer is dropped, and the warning counts it as `unsent`. While the link is down it
    is not queued at all, since the reconnect would drop it
    ([the protocol reference](../../docs/reference/protocol.md) §2.5).
  - A channel whose consumer dropped its receiver refuses nothing: no one reads it again, so its
    messages are dropped unread, as before the bound, and no sender is told `NOT_TAKEN`, which no
    retry could pass.
- **`sender_snapshot()`** gives the `NodeSender`: `send`, `uuid`, `full_name`, `is_connected`,
  `wait_connected`, and `close`, a node's goodbye: it returns once the router has read all the node
  sent, and the node does not connect again (since 0.1.192; FINDINGS A-454).

### Sending

- **`Destination::Unicast`** takes a node's L2 name (`SY.admin@motherbee`) or a UUID, such as the
  `routing.src` of the message being answered. A reply keeps the request's `trace_id`.
- **`Destination::Resolve`** lets the router's policy (OPA) choose the destination. When it names
  none, the sender gets `UNREACHABLE` (`OPA_NO_TARGET`). A message with no `meta.src_ilk`, or a
  temporary one, goes to the identity frontdesk instead.
- **`Destination::Broadcast`** reaches the router's own nodes (only those whose name matches
  `meta.target`, when it is set), its sibling routers when `ttl` ≥ 2, and other hives when `ttl` ≥ 3.
- **A frame is at most 128 KB.** `send` refuses a larger one with `NodeError::MessageTooLarge`.
- **Long text moves to a blob by itself.** When a `{"type": "text"}` payload would pass 64 KB, `send`
  moves its `content` to a blob and sends a `content_ref` instead.
- **`Ok` means queued for the router, not delivered.** The router keeps no message: when the node it goes
  to is down, the sender gets `UNREACHABLE` on the same trace. A sender that must not lose its message
  keeps it, reads that word with `delivery::Undelivered::of`, and sends it again after
  `delivery::retry_delay` while the word is of something that passes (since 0.1.192; FINDINGS A-454).

### Stop

`stop` is how a node ends what it has in hand before it stops (since 0.1.192, FINDINGS A-454): an IO on
the skeleton and an agent on the AI SDK stop so.

- **`stop::asked()`** ends when the node is told to stop: SIGTERM, as systemd tells it, or ctrl-c.
- **`Stop`**, one per node, cloned into its loops: `take()` gives something new in hand, and nothing once
  the node is stopping; `hold()` holds what follows from something in hand; both last until they are
  dropped. `begun()` and `over()` say that the stop began and that its time is over.
- **`Stop::run(STOP_LIMIT)`** stops the node's work: it returns once nothing is in hand, or after 20 s,
  when each loop gives back what it still has, with how many things were left.

### Status

`try_handle_default_node_status(&sender, &msg)` answers `NODE_STATUS_GET` and returns `true` when the
message was one.

- **Call it in every node's receive loop**, unless the node answers status itself with the same
  contract.
- **What it reports:** `health_state` is `HEALTHY` unless `NODE_STATUS_DEFAULT_HEALTH_STATE` says
  otherwise. `NODE_STATUS_DEFAULT_HANDLER_ENABLED=false` turns the handler off.
- **What the operator sees:** with it, `GET /hives/{hive}/nodes/{name}/status` reports
  `health_source=NODE_REPORTED`.
- **A managed node** answers instead with `build_node_status_response_payload(state, last_error)`
  (`managed_control_plane`): `HEALTHY` when CONFIGURED, `DEGRADED` (never `ERROR`) otherwise, with
  `lifecycle_state` and the reason in `last_error`. ai.generic and SY.frontdesk.gov use it.

## A node the orchestrator launches

`run_node` (through SY.admin) launches a managed node as a transient systemd unit and gives it:

- **its name:** `FLUXBEE_NODE_NAME=<name>@<hive>`, read by `managed_node_name(default, legacy_env_keys)`;
- **its identity:** `FLUXBEE_NODE_ILK_ID` and `FLUXBEE_NODE_TENANT_ID`, read by
  `read_self_ilk_from_env()` and `read_self_tenant_from_env()`. A node needs its ILK to call SY.vault;
- **its config:** `/var/lib/fluxbee/nodes/<KIND>/<name>@<hive>/config.json`
  (`managed_node_config_path(name)`). The orchestrator writes it on `run_node` and `set_node_config`,
  with its own `_system` block.

`fluxbee_sdk::managed_control_plane` implements the single-config model on top of that file:

- the node reads `config.json` at start, and a `CONFIG_SET` writes it back;
- the states are UNCONFIGURED, CONFIGURED and FAILED_CONFIG;
- a node plugs in only its contract, a `ManagedNodeConfigContract` that validates and materializes
  its config;
- `nodes/ai/ai-generic` and the IO skeleton use it (the SY services keep their own small store,
  `nodes/sy/common`); the contract is in
  [docs/node-config-control-plane-spec.md](../../docs/node-config-control-plane-spec.md).

## Requests to system nodes and to SY.admin

**A system request** is `dispatcher.send_system_rpc(SystemRpcRequest { target, request_msg,
response_msg, payload, timeout })`. It sends one `system` message and waits for its named answer.

- **Transport errors are errors:** `UNREACHABLE` and `TTL_EXCEEDED` become `RpcError::Unreachable`
  and `RpcError::TtlExceeded`.
- **A request its destination did not take** ends at once with `RpcError::NotTaken { trace_id,
  target, request_msg, reason, detail, retryable }` (since 0.1.143; FINDINGS A-295): the
  destination answered `NOT_TAKEN` on its `trace_id`.
  - `node_busy`, from a node whose channel was full (a Rust or a Go node), is `retryable`: nothing
    ran, and asking again later may pass.
  - A WF's own reasons say whether they are retryable (`unavailable` is, since 0.1.141). One
    without `retryable`, from a node before 0.1.141, reads as `false`.
  - This holds for every request, whatever its matcher (`send_with_matcher` too). Before, it was
    `RpcError::InvalidResponse` for a system request, and an admin request waited for its timeout.
  - It names its request as `RpcError::Timeout` does, and its text is the Go SDK's
    `RpcErrNotTaken` text, which calls `request_msg` the verb: *"rpc not taken: trace_id=...
    target=IO.x@worker1 verb=ILK_PROVISION: NOT_TAKEN reason=node_busy retryable=true: ..."*, the
    last `": ..."` only when the `NOT_TAKEN` has a detail.
- **No answer in time** is `RpcError::Timeout`. A zero timeout means 5 s.
- **A link that is down** fails at once with `RpcError::Disconnected`.
- **A call its caller drops leaves nothing behind** (since 0.1.143; FINDINGS A-309). This
  covers a call wrapped in an outer `timeout` or lost in a `select!`:
  - its pending entry goes, so its `trace_id` is free again;
  - an answer that comes later is dropped as stale and counted (`metric_stale_responses`), never
    handed to the node as a command;
  - a message that had not gone out yet is never sent;
  - `metric_abandoned_requests` counts such calls.

  Before, each such call left its entry for the life of the process.

**The admin gateway** is `dispatcher.send_admin_rpc(AdminCommandRequest)`. It sends `ADMIN_COMMAND`
to SY.admin over the mesh, from any hive, for the same actions as its HTTP API:

```rust
use std::time::Duration;

use fluxbee_sdk::AdminCommandRequest;
use serde_json::json;

let out = dispatcher
    .send_admin_rpc(AdminCommandRequest {
        admin_target: "SY.admin@motherbee",
        action: "list_admin_actions",
        target: None, // Some("worker1") for an action on one hive, as /hives/{hive} in HTTP
        params: json!({}),
        request_id: None,
        timeout: Duration::from_secs(10),
    })
    .await?;
assert_eq!(out.status, "ok");
```

- **`params`** must be a JSON object or null. The answer is an `AdminCommandResult`: `status`,
  `action`, `payload`, `error_code`, `error_detail`, `request_id`, `trace_id`.
- **SY.admin checks the caller of some actions** by its router-stamped name. For example,
  `externalize` is only for the node that operates the channel, and SY.cloud may relay only its
  Cloud actions.
- **Actions on other nodes go through SY.admin.** A node does not command another node's control
  plane: `CONFIG_SET`, `SPAWN_NODE` and `SYSTEM_SYNC_HINT` are protected system actions, and the router
  delivers them only from an authorized origin.

## Blobs

Files travel as blobs under `/var/lib/fluxbee/blob/` (`BlobConfig::default()`); a message carries
only their `BlobRef`. A blob is written to `staging/` and becomes visible in `active/` when promoted.
Writing needs root, which is how managed nodes run: `staging/` is root's.

The producer writes the file, promotes it, then attaches it:

```rust
use fluxbee_sdk::blob::{BlobConfig, BlobToolkit};
use fluxbee_sdk::payload::TextV1Payload;

let blob = BlobToolkit::new(BlobConfig::default())?;
let blob_ref = blob.put_bytes(b"hello", "note.txt", "text/plain")?; // into staging/
blob.promote(&blob_ref)?; // into active/
let payload = TextV1Payload::new("See the attached note.", vec![blob_ref]).to_value()?;
```

The consumer reads it, waiting for it if needed:

```rust
use fluxbee_sdk::blob::{BlobConfig, BlobToolkit, ResolveRetryConfig};
use fluxbee_sdk::payload::TextV1Payload;

let blob = BlobToolkit::new(BlobConfig::default())?;
let text = TextV1Payload::from_value(&msg.payload)?;
for attachment in &text.attachments {
    let bytes = blob
        .read_blob_with_retry(attachment, ResolveRetryConfig::default())
        .await?;
    // ...
}
```

- **Promote before sending the `BlobRef`.** A consumer only reads `active/`.
- **The message can arrive before the blob.** Syncthing replicates `active/` to the other hives (the
  ingress gets only `public/`).
  - `read_blob_with_retry` waits with backoff, 5 s by default (`ResolveRetryConfig`), and retries only
    a missing blob.
  - There is no "confirmed publish". `SYSTEM_SYNC_HINT` is SY.admin's alone, so the consumer waits
    instead.
- **Read blobs only through the toolkit:** `read_blob`, `read_blob_async`, `read_blob_with_retry`, or
  `open_blob` to stream.
  - They open the path without following links and check the size. `read_blob*` also checks the
    SHA-256 in the blob's name; `open_blob` leaves that to the caller.
  - Never read the path `resolve` returns: `active/` belongs to the Syncthing user, and a name there
    can be a link (FINDINGS A-56).
- **Long text:** `build_text_v1_payload(content, attachments)` moves a long `content` to a blob.
- **Housekeeping:** `run_gc(BlobGcOptions)` cleans up, and `BlobToolkit::metrics_snapshot()` gives
  the counters.

More in [docs/blob-annex-spec.md](../../docs/blob-annex-spec.md) (its §6.6 predates the removal of the
confirmed publish).

## Cognition: what a node receives

Cognition belongs to the communication: the thread between an interlocutor and the agent (`AI.*`
node) that serves it, `(thread_id, agent ILK)` ([docs/router-stream-v1.md §6](../../docs/router-stream-v1.md)).

On the message:

- **`meta.thread_id`:** the conversation's thread. The node that starts a conversation sets it; IO
  nodes compute it with `compute_thread_id` from a `ThreadIdInput` (`thread:sha256:<hex>`).
- **`meta.memory_package`:** only on a message the router delivers to an `AI.*` node, with a
  `thread_id`, once SY.cognition has built the memory of that communication.
  - The router takes it from its hive's memory region, for each destination.
  - A package the sender put in is dropped.
- **No sequence number:** SY.cognition orders a communication by its own turn count.

What happens without any node's help:

- the router where a message enters copies it to its stream as `storage.turns`, and SY.storage keeps
  it in the table `turns`, the message log;
- the router of an agent copies both directions of each turn with a `thread_id` as `cognition.turns`,
  for the SY.cognition of its hive, and the router where a WF's message to an IO node enters copies
  it too: a turn a WF relays between people;
- SY.cognition derives contexts, reasons, scopes, memories, feelings and episodes, keeps them in its
  own file on its hive, sends each episode to every hive's SY.cognition, and refreshes the memory
  region.

What a node must not do:

- read `turns`, or SY.cognition's file, which only SY.cognition reads;
- read the memory region (`jsr-memory-<hive>`), which belongs to the router and SY.cognition;
- use PostgreSQL as its integration surface.

## The router stream

`fluxbee_sdk::stream::append(&sender, subject, payload)` sends `STREAM_APPEND` to the node's own
router. The router keeps a short, best-effort log and delivers it in batches to fixed sinks
([docs/router-stream-v1.md §2](../../docs/router-stream-v1.md)).

- **Fire and forget:** the router sends no reply. The call waits while the node's link is down,
  because the SDK drops what was queued for a link it is reconnecting.
- **Only some subjects are allowed per producer.** The router refuses the rest, and counts and logs
  them; the caller is not told.

  | Subject | Who may append it |
  | --- | --- |
  | `storage.usage` | any node; SY.storage checks each record. SY.cognition only on the motherbee or a worker; SY.frontdesk.gov, SY.architect and SY.admin only on the motherbee |
  | `storage.turns`, `cognition.turns` | no node: only the router makes them |

- **In practice a node does not call it.** The AI SDK's usage recorder appends the `storage.usage`
  records ([`fluxbee-ai-sdk`](../fluxbee_ai_sdk/README.md#usage-records-who-pays-for-each-call)).

## Other tools

| Tool | Path | Purpose |
| --- | --- | --- |
| Protocol | `fluxbee_sdk::protocol` | `Message`, `Routing`, `Destination`, `Meta`, `MemoryPackage`, the message-name constants |
| Text payload | `fluxbee_sdk::payload::TextV1Payload` | `text/v1`: `content` or `content_ref`, plus `attachments` |
| Identity lookup | `fluxbee_sdk::{who_writes_from_hive_id, who_writes_from_shm_name}`; also `identifier_holder_from_*`, `identifiers_of_from_*`, `read_identity_directory_from_*` | who writes from an identifier: `(type, identifier, tenant_id)` to the ILK the installation answers for, else the one that tenant knows, from the hive's identity SHM (`/jsr-identity-<hive>`). Also the ILK that holds an identifier in one scope, an ILK's identifiers, and the ILKs with the channels and the identifiers in one read |
| Thread id | `fluxbee_sdk::{compute_thread_id, ThreadIdInput}` | the canonical `thread_id` of a conversation |
| Vault | `fluxbee_sdk::VaultClient` | `VaultClient::for_primary(dispatcher, VaultCallerOwned::new(ilk, node_name))`; `resolve_resource(resource_type, tenant, timeout)` returns the node's own key, else one assigned to it, else its tenant's general key |
| Timer | `fluxbee_sdk::TimerClient` | SY.timer: `TimerClient::new_with_dispatcher(dispatcher, TimerClientConfig::default())`; see `examples/timer_client.rs`. `list` follows SY.timer's pages up to its limit and hands back `next_cursor` while timers follow; `list_page` is one page; give the cursor back as the filter's `cursor` for the next ([SY.timer §7.6](../../docs/sy-timer.md#76-timer_list), FINDINGS A-278) |
| Logging | `fluxbee_sdk::logging::fmt()`; `logging::layer()` for a subscriber built of layers (SY.edge's) | the `tracing` subscriber every binary uses: colour only on a terminal (FINDINGS A-31), and each record one line of at most 16 KiB (`RECORD_MAX_BYTES`; since 0.1.143; FINDINGS A-269). Its control characters are escaped as `Debug` shows them (`\n`, `\r`, `\t`, `\0`, `\u{1b}`), so a field with a newline stays inside its record's line and can open no line of its own in the journal; a record's message comes with its ESC, BEL, BS, FF and DEL already escaped in tracing-subscriber's own form (`\x1b`, `\x07`, `\x08`, `\x0c`, `\x7f`), so a message's ESC shows as `\x1b` and a field's as `\u{1b}`. On a terminal every colour code stays, a field's too (it can recolour or hide the rest of its line there), and no other escape. A record longer than 16 KiB is cut and ends with `... (cut: N bytes)`, N the bytes it had. A record with neither is written as before. Never build a `fmt::layer()` of your own: its records would skip this |
| Prelude | `fluxbee_sdk::prelude::*` | common symbols. `RouteMatch`, `RouteTarget` and `RpcCommandReceiver` come from the crate root |
| Mesh (feature `mesh-tls`) | `fluxbee_sdk::mesh` | the mesh TLS material (`MeshCa`, `MeshTlsMaterial`: the WAN's configs, the client that verifies SY.web by name, the server that admits only some roles) and the motherbee's hive registry (`HiveRegistry`: `lists`, the strict `role`, `entries`, `until_not`); `IO_WEB_PORT`, `IO_WEB_SERVER_NAME`. Only a node that speaks mesh TLS enables it |

A channel IO provisions the ILK of whoever writes to it (`ILK_PROVISION` to SY.identity) through the
IO skeleton (`nodes/io/skeleton`), and SY.cloud a signup's through `nodes/sy/common`
(`provision_ilk`). The request names who wrote by the medium's type and the identifier the medium
gives, never by a channel. The SDK holds the message names and types and the rules both sides
share: how an identifier is written (`canonical_identifier`, `phone_key`), which of a person's
identifiers to write to (`identifier_to_write_to`), and the id of a channel a node connects
(`stable_ich_id`). The caller declares the `ilk_type`, `human` or `agent`, because only it knows;
SY.identity refuses `system`.
