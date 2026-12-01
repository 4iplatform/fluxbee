# The IO skeleton (v1)

**Status: design, 2026-12-01.** The build design of the operator's decision of 2026-12-01
([io-family-v1](io-family-v1.md) §10): one skeleton every IO node is built on. It solves what every IO
must do, and the node writes only its channel. FINDINGS A-149 (the IO family has no standard) is its
item. Today's code was read on 2026-12-01; references are `file:line` at that date.

## 1. What was decided (the operator, 2026-12-01)

- **io-common and the SDK stay toolboxes.** What was missing is a skeleton that solves what every IO
  must have: *"algo como un skeleton que resuelva todo lo que tiene que sí o sí estar, ej, el CONFIG
  set/get, el tema del ICH"*. Nothing of a node moves into io-common: *"no quiero llevar el quilombo
  a common"*.
- **R1. Every IO node is the skeleton plus its channel.** *"Tiene que quedar claro para cualquier dev
  de ir por ahí, si no se vuelve una locura que alguien se ponga a usar la caja de herramientas sin
  usar el skeleton."* §7 makes it hold.
- **R2. Old and new never mix.** *"Primero armá la infraestructura pero evitá mezclar lo viejo y lo
  nuevo porque vamos a terminar migrando todo a este modelo."*
  - Today's nodes stay as they are, but for what breaks operation, until a replacement built on the
    skeleton lands.
  - A replacement is written from zero. It may copy channel code that works, nothing else.
  - The toolboxes only grow by addition: nothing today's nodes use changes for the skeleton.
  - A replacement lands in one release, which deletes the old node's code; its live instances are
    created again with the new config.
  - No node is half old and half new (§7's guard checks both ways).
- **R3. IOs are our own development,** in Rust, one binary and one process each. No bridge, no
  program in another language, no IO module uploaded to a hive by someone else.
- **R4. The first node is io.slack,** fully tested: *"el de slack probado todo"*. It is io.slack's
  revamp (FINDINGS A-148).

**Withdrawn** (the proposal of [io-family-v1](io-family-v1.md) §9, 2026-11-30): `io-kit` inside
io-common owning the main; `io.bridge` and its JSON protocol; an outside developer's IO as a
`config_only` package; the names `io.<vendor>.<name>`.

## 2. Where it lives

The layers of [io-node-scheme-v1](io-node-scheme-v1.md) §3, with the skeleton added:

| Layer | Crate | It holds | A node may depend on it |
| --- | --- | --- | --- |
| 0 | `fluxbee-sdk` | the runtime, the router, messages | no |
| 1 | `io-common` (`nodes/io/common`) | the IO toolbox: identity, inbound, the control plane's pieces, blobs | no |
| 2 | `io-skeleton` (`nodes/io/skeleton`) | the main every IO runs, built from layers 0 and 1 | **yes, and it must** |
| 2a, 2b | family and provider crates (`io-mail`, later `io-google`) | what a kind of channel or a provider shares | yes |
| 3 | a node (`nodes/io/io-<name>`) | its channel | — |

- A node depends on `io-skeleton` and its family or provider crates, never on `io-common` or
  `fluxbee-sdk` directly. Without them in its `Cargo.toml` it cannot call them.
- `io-skeleton` re-exports only what a node needs (§3). It never re-exports io-common or the SDK
  whole.
- `io-mail` depends on `io-common` and the SDK today (`nodes/io/mail/Cargo.toml`). It is looked at
  again when io.imap moves to the skeleton, not before (R2).

## 3. What a node writes

One trait. Everything else is the skeleton's (§4).

```rust
#[async_trait]
pub trait Channel: Sized + Send + Sync + 'static {
    /// The channel's name, its config's own key, its fields and credentials, and whether it calls in.
    fn contract() -> Contract;
    /// The channel, from a valid config whose credentials the skeleton has already read from
    /// SY.vault. Called again with the new value after each config or credential change.
    fn start(config: &Config) -> anyhow::Result<Self>;
    /// The node's own address in its channel: a Slack channel, a phone number, a mailbox.
    fn address(&self) -> String;
    /// Runs while the node is CONFIGURED. Hands each arrival to the skeleton; a channel that calls in
    /// takes its requests here too. Returning ends it: the skeleton starts it again, with a backoff
    /// after an error.
    async fn listen(&self, io: Listen) -> anyhow::Result<()>;
    /// One message out: an answer, or a notice. The skeleton calls it once at a time.
    async fn send(&self, out: Outbound) -> Sent;
}
```

An example: io.wapp on the skeleton, a channel that calls in. It keeps its webhook's parsing and its
Graph API send; the rest of today's node goes.

```rust
struct Wapp { graph: Graph, phone_number_id: String }

#[async_trait]
impl Channel for Wapp {
    fn contract() -> Contract {
        Contract::new("whatsapp", "wapp")             // the channel's name; its config's key
            .field("phone_number_id")                 // wapp.phone_number_id, required
            .optional("graph_api_version")
            .secret("auth", "whatsapp_credentials")   // wapp.auth: a vault_ref of that resource type
            .calls_in(CallsIn::Fanout)                // Meta's one webhook, shared by the family
    }
    fn start(config: &Config) -> anyhow::Result<Self> {
        Ok(Wapp {
            graph: Graph::new(config.secret("auth")?, config.text_or("graph_api_version", "v21.0")),
            phone_number_id: config.text("phone_number_id")?.to_owned(),
        })
    }
    fn address(&self) -> String { self.phone_number_id.clone() }
    async fn listen(&self, io: Listen) -> anyhow::Result<()> {
        while let Some(request) = io.request().await {        // Meta called, through SY.edge
            for arrival in webhook::parse(&request, &self.phone_number_id)? {
                io.arrived(arrival).await;                    // back once the router took it
            }
        }
        Ok(())
    }
    async fn send(&self, out: Outbound) -> Sent { self.graph.send(&out).await }
}

fn main() { io_skeleton::run::<Wapp>() }
```

A channel that dials out (Slack's socket, IMAP) keeps its own connection inside `listen`:

```rust
async fn listen(&self, io: Listen) -> anyhow::Result<()> {
    let mut connection = self.client.connect().await?;
    io.connected();                                           // the status reads it
    while let Some(event) = connection.next().await? {
        if let Some(arrival) = to_arrival(event) { io.arrived(arrival).await; }
    }
    Ok(())                                                    // the skeleton starts it again
}
```

**The types** (all in `io-skeleton`):

- `Arrival`:
  - `from`: who wrote, in the channel's terms. Its `address`, a `name` when the channel gives one,
    and whether it is a person or an agent.
  - `conversation`: one of the SDK's three kinds (`crates/fluxbee_sdk/src/thread.rs`): a native
    thread (a conversation and its thread), a persistent channel (a conversation), or a direct pair.
  - `id`: the message's id in the channel, for duplicates. `at`: its time, when the channel gives one.
  - `text` and `files` (name, type, bytes).
  - `reply`: how to answer it, the channel's own data. The skeleton carries it and gives it back in
    `Outbound`.
  - `kind`: a message or a click; the trace entry notes it.
- `Outbound`: the text and files of a message for the channel (blobs already read), its `reply`, its
  conversation, and whether it is an answer or a notice (§4, row 9).
- `Sent`: `Done` (with the channel's id when there is one), `Retry` (with the wait the channel asked
  for, if any), or `Failed` (with the reason).
- `Listen`: `arrived(arrival)` answers `Taken` once the router took the message, or why not, so a node
  acks or marks it only then. `request()` gives the next call from SY.edge to a channel that calls in;
  `request.reply(body)` answers it. `connected()` and `disconnected(reason)` feed the status.
- `Config`: the channel's fields (`text`, `text_or`, `number`...) and its credentials (`secret`).
  The skeleton's own keys never reach the node.

**Rules for a node:**

- `from.address` names who, never where: one person writing in two conversations of a channel has
  one address (A-136 is a node that broke this).
- The node's config lives under its own key (`slack.*`, `wapp.*`). `io.*` and `identity.*` are the
  skeleton's.
- `listen` returns only to be started again. It never ends the process.

## 4. What the skeleton does, row by row

The rows of [io-family-v1](io-family-v1.md) §7. For each: who does it today, then the skeleton.

### Rows 1 and 2: started, connected, its log

- **Today:** each main reads its environment and connects: io.imap `nodes/io/io-imap/src/main.rs:1159-1292`,
  io.api `nodes/io/io-api/src/main.rs:205-355`. Both through `RouterDispatcher::connect_with_retry`
  (`crates/fluxbee_sdk/src/rpc.rs:1207`) and `fluxbee_sdk::logging::fmt()`. io.api writes one log line
  before its log is set up (`nodes/io/io-api/src/config.rs:19`).
- **The skeleton:**
  - its log first; then the node's name (`FLUXBEE_NODE_NAME`), its ILK and its tenant
    (`crates/fluxbee_sdk/src/identity.rs:968, 978`). Without its ILK or tenant the node runs in
    `FAILED_CONFIG` with `managed_identity_missing`, io.api's rule (`main.rs:232-243`);
  - its config at boot through `bootstrap_io_control_plane_state`
    (`nodes/io/common/src/io_control_plane_bootstrap.rs:90`). An error leaves it in `FAILED_CONFIG`
    with `config_bootstrap_failed`, as io.api does (io.imap boots `UNCONFIGURED` with a warning);
  - the router, retried until it answers;
  - on `SIGTERM`: `listen` stopped, the send in flight finished within 5 s, `NodeSender::close`
    (`crates/fluxbee_sdk/src/split.rs:197`; no IO calls it today).

### Row 3: its config

- **Today:** io-common has the pieces and no handler: the request's checks
  (`io_control_plane.rs:130-157`), the answers (`159-217`), the file (`io_control_plane_store.rs:23-46`).
  io.imap (`control.rs:66-236`) and io.api (`main.rs:429-645`) each write a handler, and they differ
  (§5).
- **The skeleton:** one handler.
  - `CONFIG_GET` and `CONFIG_SET` are taken only from SY.admin@motherbee, the AI nodes' rule
    (`crates/fluxbee_ai_sdk/src/control_plane.rs:99-115`).
  - `CONFIG_GET` answers the state, the config with its credentials redacted, and the contract
    (`build_io_adapter_contract_payload`, `io_adapter_config.rs:59-72`) made from the node's
    `Contract`.
  - `CONFIG_SET`: schema, mode `replace`, a version that advances; the skeleton checks its own keys
    and the node's fields. It writes the file, then swaps the config, then starts the channel again
    with it.
  - A config it refuses leaves the running one in place; the answer names the error.
  - Its keys keep the family's names of today: `io.dst_node`, `io.person_ilk`,
    `io.frontdesk.{enabled,target}`, `identity.{target,timeout_ms}`. Today some channel fields also
    live under `io.*` (`io.workspace_id`, `io.phone_number_id`, `io.address`); on the skeleton they
    move under the channel's key.

### Row 4: its status

- **Today:**
  - The SDK's `build_node_status_response_payload` (`crates/fluxbee_sdk/src/managed_control_plane.rs:354-367`)
    says `HEALTHY` only when `CONFIGURED`. io.imap uses it (`status.rs:180-196`). Its health never
    looks at the channel: a mailbox whose IMAP login fails reports `HEALTHY`.
  - `try_handle_default_node_status` (`crates/fluxbee_sdk/src/status.rs:31-76`) always says `HEALTHY`.
    io.api, io.wapp and io.linkedhelper use it. io.slack does not answer at all.
- **The skeleton:**
  - `NODE_STATUS_GET`, taken from its hive's orchestrator, is answered on the control lane (row 12),
    so it never waits behind a send.
  - The answer is the SDK's payload with these extensions:
    - `connection`, from `listen` (`connection_status.rs`);
    - `person`, for an IO with a person (`person_assignment.rs:145-175`);
    - `sends`, the last send that failed.
  - `HEALTHY` means `CONFIGURED`, `listen` connected and its credentials read.
  - Otherwise `DEGRADED`, with `last_error` naming why: no valid config, credentials missing, or
    `listen` failing or not connected for 60 s.
  - `PING` and `STATUS` answer as io.imap's do (`control.rs:79-106`).

### Row 5: its credentials

- **Today:** io-common checks only a `vault_ref`'s shape. Each node reads its secret its own way.
  - io.imap's `refresh_password` (`main.rs:328-372`) reads by key and checks the resource type. A
    vault that does not answer keeps the value; `KEY_NOT_FOUND` clears it.
  - It reads every 60 s and on `VAULT_SECRET_CHANGED`, filtered by resource type only
    (`main.rs:1093-1110`).
- **The skeleton**, for each secret the contract names:
  - reads it through `VaultClient::for_primary` (`crates/fluxbee_sdk/src/vault.rs:805`) and checks its
    resource type. A vault that does not answer keeps the value. `KEY_NOT_FOUND` leaves the node
    `DEGRADED` with `missing_secret`;
  - reads it again every 60 s, and on a `VAULT_SECRET_CHANGED` for that key and type;
  - a new value starts the channel again. The node sees a secret only through `Config::secret`.

### Rows 6 and 7: the writer, and what comes in made a message

- **Today:** `InboundProcessor` (`nodes/io/common/src/inbound.rs:118-445`) holds the inward half. In
  order:
  1. The person check.
  2. Duplicates, in memory for 10 minutes (`reliability.rs`).
  3. The tenant.
  4. The writer's ILK, by a lookup in identity's shared memory (`identity.rs:157-249`), or
     `ILK_PROVISION` on a miss (`provision.rs:81-151`). A failed provision still sends the message,
     with no `src_ilk`.
  5. The message, through `build_user_message` (`router_message.rs:17-76`).

  Each node builds its context its own way (the `io_context.rs` builders for Slack and WhatsApp;
  io.imap its own, through `process_inbound_with_context`, `inbound.rs:278`). The SDK's send moves a
  long text to a blob (`split.rs:181`) and writes the IO's trace entry (`message_trace.rs:42-61`).
- **The skeleton:**
  - Builds the context from the arrival (`IoContext`, `io_context.rs:13`):
    - `channel`: the contract's name. `entrypoint`: the node's address.
    - `sender`: `from.address`.
    - The conversation, with its thread id from `compute_thread_id` (`thread.rs:32`).
    - The message's id, and `reply_target` from the arrival's `reply`.
  - Turns the files into blobs and the message into `text/v1` (`text_v1_blob.rs`).
  - Runs `InboundProcessor`. The destination is `io.dst_node`, or the router resolves it.
  - The frontdesk gate (`frontdesk_gate.rs`) runs on every arrival when `io.frontdesk.enabled`. Today
    io.slack's usual path skips it.
  - `arrived` comes back once the router took the message, io.imap's rule (`main.rs:630-636, 713-726`).
  - The trace entry notes the arrival's kind. Today an IO's entry carries no `act`, although
    [message-trace-v1](../message-trace-v1.md) promises it.

### Row 8: a message to it, sent out

- **Today:**
  - An answer comes back to the IO with `meta.thread_id` and `meta.context.io.reply_target`
    (`crates/fluxbee_ai_sdk/src/message.rs:17-125`).
  - io.slack retries Slack's 429 only, five times. It logs a failure, or posts it into Slack, and
    tells the mesh nothing.
  - io.wapp sends text only, retries 429 five times, and logs a failure.
  - io.imap tries three times, 5 s apart and more each time. A recipient the server refuses becomes a
    `bounce` notice to `io.dst_node` (`main.rs:935-1009`).
  - io.api sends nothing out (A-114).
- **The skeleton:**
  - A message for the channel becomes an `Outbound`; the blobs it names are read.
  - One at a time, in the order they came, as every node does today.
  - `Retry` is tried again, five attempts at most. The wait is the one the channel asked for (between
    1 and 30 s), or 5 s per attempt.
  - `Failed` is told to the message's sender as a `NOT_TAKEN` with reason `not_sent`, on its trace
    (`crates/fluxbee_sdk/src/protocol.rs:630-640`), and logged.
  - A message with no `reply_target`, one written first, is answered `NOT_TAKEN`
    `no_reply_target` until A-114 designs writing first.

### Row 9: a message nothing took, told to the writer

- **Today:**
  - `NOT_TAKEN` is a `system` message to the sender, with `{ok, error, reason, detail, retryable}`
    (`protocol.rs:630-640`). The WF engine sends it with its reasons, and the SDK sends it with
    `node_busy` when a lane is full (`rpc.rs`, `refuse`).
  - Only io.slack shows it to the writer. It remembers each message it sent by trace id for
    15 minutes, 2,000 at most (`nodes/io/io-slack/src/not_taken.rs:28-174`), and posts a notice only
    that user sees (`not_taken.rs:180-289`). It only logs the router's `UNREACHABLE`.
- **The skeleton:**
  - It remembers each arrival it sent, the same way.
  - A `NOT_TAKEN` on that trace:
    - when retryable (`node_busy`), it sends the message again after 5 s, twice at most;
    - otherwise, it calls `send` with a notice: a fixed English text for the reason, io.slack's set.
  - The router's `UNREACHABLE` or `TTL_EXCEEDED` on that trace is told the same way, as
    `unavailable`.
  - The node shows a notice as its channel allows (Slack: to that user only).

### Row 10: an IO that works for an ED

- **Today:**
  - `io.person_ilk` feeds `InboundProcessor` (`inbound.rs:24-41`).
  - The person is confirmed when the IO's own ILK works for that person as a channel, in the IO's
    tenant. The check runs again every 10 s (`person_assignment.rs:68-130, 233-247`).
  - io.imap takes nothing until the person is confirmed, and registers the ED's address on the person
    (`register_own_address`, `provision.rs:262-432`).
  - io.wapp carries the person without waiting for it, and never registers its address.
- **The skeleton:**
  - With `io.person_ilk`: the 10 s check runs, nothing is taken until the person is confirmed
    (io.imap's rule), and the node's address is registered on the person: at start, every 10 s until
    it holds, and after a config change.
  - Without a person, the address is registered on the IO's own ILK (`ensure_own_ich`,
    `provision.rs:201-246`), as io.slack and io.api do today.

### Row 11: an endpoint, when the channel calls in

- **Today:**
  - **io.api, `Own` in the contract:** it publishes its own ICH through SY.admin's `externalize` and
    keeps it published (`main.rs:678-1165`; `src/bin/sy_admin.rs:10725-11022`).
    - SY.edge sends each request as a message of the row's family, and answers HTTP 200 with the
      reply's payload (502 or 504 when nobody answers; `src/bin/sy_edge.rs:5771-6061`). A node cannot
      choose the HTTP status.
  - **io.wapp, `Fanout` in the contract:** the operator makes a `fanout_family` row
    (`sy_admin.rs:10761-10869`).
    - SY.edge answers Meta's `GET` handshake itself, answers each `POST` with an empty 200, and
      broadcasts `{raw_body_base64, signature}` to the family (`sy_edge.rs:5811-5957`).
  - **io.linkedhelper:** it opens its own HTTP listener on `127.0.0.1:19091`, outside SY.edge.
- **The skeleton:**
  - The contract says `None`, `Own` or `Fanout`.
  - **`Fanout`:** nothing to publish; each request goes to `listen`.
  - **`Own`:** each request goes to `listen`, and `reply` answers it.
    - The publishing (io.api's, made general) is built with the first node that needs it. Stage 1 does
      not need it (§9).
  - A node never opens a listener of its own.

### Row 12: the main loop

- **Today:**
  - io.imap has two lanes, `system` and `outbound`. Its control loop runs on the main task, and it
    has no shutdown.
  - io.api has one lane and serves each edge request inside it, so its status and config wait behind
    that request (`main.rs:380-411`).
  - The AI SDK's runtime gives `system` and `admin` a lane of their own, so its status never waits
    (`crates/fluxbee_ai_sdk/src/runtime.rs:740-748`).
- **The skeleton:**
  - **Three lanes:**
    - `control`: the control plane, `VAULT_SECRET_CHANGED`, `NOT_TAKEN`, `UNREACHABLE`;
    - `requests`: the family of calls in;
    - `outbound`: the rest.

    `control` never waits behind the others.
  - **Its tasks:**
    - the control loop;
    - `listen`'s supervisor (backoff from 5 to 60 s; it waits while the node is not `CONFIGURED`);
    - the send worker;
    - the secret watcher;
    - the person check;
    - the memory of what it sent (row 9).
  - **Notices and replies are never answered.** These are the router's own messages, `NOT_TAKEN`, and
    any `*_RESPONSE`. It is the AI SDK's rule (`is_infrastructure_message`, `control_plane.rs:128-142`)
    after FINDINGS A-112, A-218 and A-339.

## 5. Where today's nodes disagree, and what the skeleton takes

| Point | io.imap | io.api | ai.generic, the AI SDK | The skeleton |
| --- | --- | --- | --- | --- |
| Who may send `CONFIG_*` | anyone | SY.admin, or its own hive's orchestrator (`main.rs:423-427`) | SY.admin only (`control_plane.rs:99-115`) | SY.admin only |
| A refused `CONFIG_SET` | the node goes `FAILED_CONFIG` (`control.rs:181-185`) | the running config stays | — | the running config stays |
| Write and swap | swap, then write: a write that fails leaves it applied (`control.rs:205-224`) | write, then swap (`main.rs:561-575`) | write, then swap | write, then swap |
| Error codes | `stale_config`, `persist_failed` | `stale_config_version`, `config_persist_error` | the same as io.api (`ai_node_runner.rs:1878, 1931`) | io.api's and ai.generic's |
| `CONFIG_GET` redacts | yes | no | — | yes |
| Status | config state | always `HEALTHY` | config state, plus load | config state, plus the channel |
| `PING`, `STATUS` | yes | no | yes | yes |
| Status behind data | no | yes | no | no |

## 6. Every leg

- **Packaging:** `io-skeleton` is a library. The .deb builds only the crates
  `packaging/base-nodes.json` names (`packaging/build-deb.sh:66-69`), and `scripts/publish-io-runtime.sh`
  does not change. Nothing new ships.
- **Orchestrator:** no change. A node on the skeleton is spawned, configured and asked for its status
  like any IO.
- **SY.admin and `mesh_access`:** no new action.
- **Router and policy:** no change. The node repeats the system policy's checks for its control plane
  (`policy/system.rego:61, 95`), as the AI nodes do.
- **Identity:** the same messages as today (`ILK_PROVISION`, `ILK_ADD_CHANNEL`, `ICH_SET_ENABLED`),
  through io-common.
- **Vault:** `VAULT_GET` as today. No new resource type.
- **Cloud:** `CONFIG_GET`'s contract carries the node's fields and credentials, as today. A connection
  package (the ED's stage 4) changes when its node moves.
- **Archi:** no change. It reads the config and the status as today.
- **Observability:** one log vocabulary (`io_control_plane_logging.rs`), the status's extensions, and
  trace entries that say what arrived.
- **Posture:** managed nodes still run as root (A-60, parked). Nothing new listens.
- **Shared code:** the control plane's caller checks and the rule on notices exist only in the AI SDK.
  They go to `fluxbee-sdk` by addition, and the skeleton uses them there. The AI SDK keeps its copy
  until it is touched (R2).

## 7. Keeping every developer on it (R1)

1. **Written:**
   - [README](README.md)'s canonical rules open with it;
   - [io-nodes-spec](io-nodes-spec.md) §6 says it in place of its adoption rule;
   - `nodes/io/README.md` (stale today) becomes the guide to write an IO, with §3's example;
   - [io-common](io-common.md) says it is the skeleton's toolbox.
2. **The compiler:** a node's `Cargo.toml` names `io-skeleton`, and not `io-common` or `fluxbee-sdk`
   (§2).
3. **A guard in CI,** `scripts/check_io_skeleton.sh`, in `posture-guards.yml`, which runs on every
   push. The directories `nodes/io/io-*` are nodes; any other directory there is a library. For each
   node:
   - **In `OLD_NODES`,** today's nodes waiting for their move: it must not depend on `io-skeleton`, so
     none is half old and half new.
   - **In `NOT_CHANNELS`:** io.cloud, io.blob and io.web, which become SY nodes (io-family-v1 point 3).
   - **Any other node** must depend on `io-skeleton` and not on `io-common` or `fluxbee-sdk`, and its
     `main` must call `io_skeleton::run`.
   - **Every name on both lists must exist,** so a deleted node leaves its list. The lists only shrink;
     their comment says so, and a review that sees one grow stops it.
   - **The workspace's members** must match the directories.
   - **Mutation-tested:** the guard runs against copies broken on purpose, one rule each, and must fail
     on every one.

## 8. Tests (stage 1)

A router of the test's own on a Unix socket, as `crates/fluxbee_ai_sdk/tests/runtime_lanes.rs` does,
and a fake channel. It covers:

- **Boot and config:**
  - no config: `UNCONFIGURED` and `DEGRADED`;
  - a `CONFIG_SET` from anyone but SY.admin is refused;
  - a valid one: `CONFIGURED`, and `listen` starts;
  - a refused one keeps the config running;
  - a stale version is refused.
- **Arrivals:**
  - an arrival becomes `text/v1` with its context, thread id and writer (identity answered by the test's
    router);
  - a duplicate is dropped;
  - a file becomes a blob;
  - the frontdesk gate runs when on.
- **Sending:**
  - an answer reaches `send` with its `reply`;
  - `Retry` is tried again;
  - `Failed` comes back as `NOT_TAKEN` `not_sent`.
- **Not taken:**
  - `NOT_TAKEN` and `UNREACHABLE` on a sent trace become a notice;
  - `node_busy` is sent again.
- **Status:**
  - a `listen` that fails reports `DEGRADED` and is started again;
  - a changed secret starts the channel again;
  - status is answered while a send is slow.
- **Shutdown:** `SIGTERM` closes the sender.

## 9. Stages

1. **Stage 1, `coa/a149-io-skeleton`:**
   - the crate and its tests;
   - the shared additions to `fluxbee-sdk` (§6);
   - the guard and the written rule.

   CI proves it. Nothing is deployed and no version is cut: no binary that ships changes.
2. **Stage 2, io.slack:**
   - **Its design first,** with the operator's decision of 2026-11-02 (A-148): one Slack channel = one
     ICH = one node, over Slack's HTTP events through SY.edge's fan-out; or one node per workspace,
     sharing out its channels. Known for the fan-out:
     - SY.edge answers Meta's handshake today, not Slack's, which sends its `url_verification` as a
       `POST` and expects the challenge back in the body;
     - SY.edge carries Meta's signature, not Slack's signature and timestamp headers.
   - **Then:** built from zero, its full gate on 8.x, and a release that deletes the old io.slack.
     Today's `IO.slack` instances are created again, and the gate tools that use io.slack are updated.
3. **After:** each old node moves when its turn comes (io-family-v1 point 4):
   - **io.imap:** keeping its thread ids, or the live ED loses its threads;
   - **io.wapp:** after the talk on Meta's library;
   - **io.api:** it brings the `Own` publishing;
   - **io.linkedhelper.**

   Also:
   - **io.cloud, io.blob and io.web** become SY nodes (point 3);
   - **io.sim** is either built again on the skeleton, as its test channel, or removed.

## 10. Gaps seen in today's nodes while reading them

Recorded in FINDINGS A-149 and A-148. Each is fixed by its node's move, not in place (R2), unless it
breaks operation.

- **io.api:**
  - its status and config wait behind each edge request;
  - its status says `HEALTHY` in any state;
  - it answers no `PING` or `STATUS`;
  - it answers `accepted` even when the send to the router failed (`main.rs:1675-1692`).
- **io.imap:**
  - its health ignores a failing IMAP login;
  - a config it could not write stays applied;
  - its error codes are its own.
- **io.wapp:** it never registers its own address.
- **io.slack:**
  - the frontdesk gate never runs on its usual path (`nodes/io/common/src/relay.rs:330-337`;
    `main.rs:2096-2113`);
  - its `CONFIG_SET` never clears an `io.dst_node` that was removed (`main.rs:3514-3520`).
- **Drift:**
  - the SDK's comment still calls its Rust `node_busy` planned (`protocol.rs:630-640`), and `refuse`
    sends it;
  - io.wapp's module doc says its webhook and outbound come later, and both exist;
  - [message-trace-v1](../message-trace-v1.md) promises an IO's `act`.

## 11. Open points (a default is chosen; the panel and the operator review them)

1. **A send that failed:** it is told as `NOT_TAKEN` `not_sent`, and an AI node only logs it.
   - Whether an ED must learn of it, as io.imap's bounces tell it, is an ED detail for later
     (io-family-v1 §8).
2. **An IO with a person:** it takes nothing until identity confirms the person (io.imap's rule).
   io.wapp does not wait today.
3. **Sending:** one at a time, as today. The timing of the messages inside is a later talk
   (io-family-v1 §8).
4. **Not in v1, until a node needs them:**
   - the relay that joins fragments (io.slack's window is 0 by default, and io.api's relay is its own);
   - `NODE_HELP`;
   - writing first (A-114).
