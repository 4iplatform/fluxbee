# Message protocol: reference

**Status:** the code on 2026-10-17 (0.1.79 and the cleanup that followed it).
**Audience:** developers of a node: in Rust with `crates/fluxbee_sdk`, in Go with
`go/fluxbee-go-sdk`, or in any language that speaks the router's socket.

This page describes the protocol between nodes and routers as the code implements it. Every
statement names the code that backs it. `docs/history/02-protocolo.md` (Spanish) is older and partly out of
date; where it disagrees with this page, the code and this page win.

Main sources: `crates/fluxbee_sdk/src/protocol.rs` (envelope and constants),
`crates/fluxbee_sdk/src/socket/connection.rs` (framing), `crates/fluxbee_sdk/src/node_client.rs`
and `split.rs` (the connection), `crates/fluxbee_sdk/src/rpc.rs` (request and response),
`src/router/mod.rs` (what the router does) and `go/fluxbee-go-sdk/` (the Go mirror). A function
named without a path in §2–§5 lives in `src/router/mod.rs`.

---

## 1. Transport

### 1.1 The socket

- Each router listens on a Unix stream socket in `/var/run/fluxbee/routers` (`ROUTER_SOCKET_DIR`,
  `src/paths.rs`) named `<router uuid without hyphens>.sock` (`node_socket_path`,
  `src/config/mod.rs`), mode `0600` (`listen_local_socket` in `src/router/mod.rs`). A node must
  run as the router's user, root: the router refuses a connection whose peer uid (`SO_PEERCRED`)
  is another (`local_peer_admitted`).
- The same directory holds `irp-<uuid>.sock` (mode `0600`, the same check): sibling routers of a
  hive talk over it. Nodes never use it.
- `NodeConfig.router_socket` names one socket or the directory. Given the directory, both SDKs list
  the `*.sock` files, skip `irp-*`, sort them and try them in turn, starting at
  `fnv1a64(<node name without @hive>) % count` (`router_socket_candidates` in `node_client.rs`;
  `routerSocketCandidates` in `client.go`). The router a node landed on is named in its ANNOUNCE.

### 1.2 Framing

One message is one frame: a 4-byte big-endian unsigned length, then that many bytes of UTF-8 JSON
holding one `Message`. The length does not count its own 4 bytes (`read_frame`, `write_frame` in
`socket/connection.rs`; `ReadFrame`, `WriteFrame` in `go/fluxbee-go-sdk/socket.go`). Every link
uses the same framing: node to router, router to sibling router, hive to hive.

### 1.3 Size limit: 128 KiB

`MAX_FRAME_SIZE = 128 * 1024` bytes of JSON (`socket/connection.rs`; `maxFrameSize` in
`socket.go`). Both sides check the length before reading or writing the body.

| Who has the big frame | What happens | Code |
| --- | --- | --- |
| A Rust node sending | `NodeSender::send` refuses it with `NodeError::MessageTooLarge` and logs `FRAME_TOO_LARGE`; nothing is queued. A `text` payload is offloaded to a blob before this check (§8). The AI runtime (ai.generic, SY.frontdesk.gov) fails that message alone: its sender gets the error `ai_runtime_reply_too_large` in its place; a `system` or `admin` request gets nothing, nor does any sender when the request's own `meta.context`, which the error carries too, is what is too large (since 0.1.142, FINDINGS A-294; before, the node's process stopped). | `split.rs` |
| A Go node sending | `NodeSender.Send` refuses it with `*MessageTooLargeError` and logs `FRAME_TOO_LARGE`; nothing is queued and the connection stays up. Since 0.1.141, when the payload is `text`, its text goes as a blob instead if that makes the frame fit: only a message over the limit is offloaded (§8). | `client.go` |
| The router, reading from a node | The read fails; the router logs `FRAME_TOO_LARGE — node sent oversized frame; disconnecting`, ends the connection and unregisters the node. | `handle_node` |
| The router, handing a link a sender's frame it enlarged on the way (the sender's name, the action class, a resolve's trace entry; an agent's memory package is trimmed to fit) | Not queued: the sender is answered `UNREACHABLE` `FRAME_TOO_LARGE` over the link the message came in on, a broadcast once, with at most one warning every 30 s (since 0.1.124, FINDINGS A-202). SY.admin, SY.identity, SY.vault and SY.orchestrator keep their replies 1 KiB under the frame for these additions (A-198). | `frame_over_limit` |
| The router, writing one of its own frames (an LSA, a HELLO) | The frame is skipped and counted, with at most one warning per link every 30 s; the link stays up. | `write_link_frames` |

---

## 2. Joining the router

### 2.1 Name and UUID

`NodeConfig` (`node_client.rs`; the Go `NodeConfig` in `client.go` has the same fields):

| Field | Meaning |
| --- | --- |
| `name` | The node's L2 name, `KIND.name` (`AI.sales`). The SDK appends `@<hive_id>` unless the name has an `@`. A node launched by the orchestrator gets it from `FLUXBEE_NODE_NAME` (`managed_node_name`, `crates/fluxbee_sdk/src/managed_node.rs`). |
| `config_dir` | Where `hive.yaml` is. The SDK reads `hive_id` from it and fails without it. |
| `uuid_mode` | `Persistent`: the UUID is read from, or created in, `<uuid_persistence_dir>/<name without @hive>.uuid`. `Ephemeral`: a new UUID per process, no file. |
| `uuid_persistence_dir` | The SY nodes pass `/var/lib/fluxbee/state/nodes` (for example `src/bin/sy_admin.rs`). |
| `router_socket` | A socket or the socket directory (§1.1). |
| `version` | Sent in HELLO. The router does not check it. |

### 2.2 HELLO and ANNOUNCE

The first frame on a connection must be a HELLO; the router answers with an ANNOUNCE.

```json
{"routing": {"src": "<node uuid>", "dst": null, "ttl": 1, "trace_id": "<new uuid>"},
 "meta": {"type": "system", "msg": "HELLO"},
 "payload": {"uuid": "<node uuid>", "name": "AI.sales@worker1", "version": "0.1.0"}}

{"routing": {"src": "<router uuid>", "dst": "<node uuid>", "ttl": 1, "trace_id": "<the HELLO's trace_id>"},
 "meta": {"type": "system", "msg": "ANNOUNCE"},
 "payload": {"uuid": "<node uuid>", "name": "AI.sales@worker1", "status": "registered",
             "vpn_id": 0, "router_name": "RT.gateway@worker1"}}
```

The payloads are `NodeHelloPayload {uuid, name, version}` and
`NodeAnnouncePayload {uuid, name, status, vpn_id, router_name}` (`protocol.rs`, built by
`build_hello` and `build_announce`; the same types in `protocol.go`).

`handle_node` checks, in this order. A failure closes the connection without an ANNOUNCE, and the
router logs `node connection error` with the failure's error quoted, escaped and cut at 128 bytes
(`log_connection_error`; since 0.1.140, A-269's review: a frame that does not parse is named by what
its sender wrote, serde's unknown variant for one, and until then a newline in it opened a line of
the sender's choosing in the router's journal).

1. The frame is a system message with `msg` `HELLO` (error `expected HELLO`).
2. `routing.src` and `payload.uuid` parse as UUIDs and are equal (`uuid mismatch`).
3. A name without `@` gets `@<router hive>` (`normalize_name`). The result must be an L2 name: a
   local part and a hive on each side of one `@`, each of ASCII letters, digits, `.`, `-` and
   `_`, at most 256 bytes in all, the name field of the router's node table (`is_l2_node_name`,
   `NODE_NAME_MAX_BYTES`). Any other name is refused before the router logs or registers it, with
   the warning `HELLO rejected: the node name is not an L2 name`, which shows the name as the
   router judged it (its `@<hive>` added) quoted, escaped and cut at 128 bytes with its full
   length, and the node's UUID and process id (A-269, since 0.1.140; until then the router took
   any name, and its lines printed it as it came, newlines included). A name starting with `RT.`
   is accepted only from the router's own process, checked by the socket's peer PID
   (`rt_name_allowed`).
4. One live connection per UUID (`claim_node_uuid`). If another connection holds the UUID, the
   router waits up to 1 s (`DUPLICATE_HELLO_GRACE`) for it to go, then refuses the new one and logs
   `HELLO rejected: this node UUID already has a live connection`. The old connection keeps its
   route.

Then the router assigns the VPN (`assign_vpn`: `SY.*` and `RT.*` names get 0; any other name takes
the first matching VPN rule of the hive config by priority, else 0), registers the node in its
shared memory and sends the ANNOUNCE. `name` is the name it registered, `router_name` the router's
own L2 name. Both SDKs take the name, VPN and router from it (`update_from_announce` in `split.rs`;
`SetAnnounce` in `client.go`).

### 2.3 A node speaks only as itself

After the handshake every frame must carry the node's UUID in `routing.src`. A frame with any
other `src` is dropped with the warning `router dropped a message whose routing.src is not the
sending node` (`frame_is_from_connection`); the sender is not told. A frame that does not parse as
a `Message` is logged (`received invalid message frame`) and skipped; the connection stays up.

### 2.4 WITHDRAW and the end of a connection

`NodeSender::close` (Rust), `NodeSender.Close` and `RouterDispatcher.Close` (Go) send WITHDRAW
(`build_withdraw`: `dst` null, `ttl` 1, payload `WithdrawPayload {uuid}`). The router handles
WITHDRAW, end of file and a read error alike: it unregisters the node and closes its side.

Send WITHDRAW right before the process exits.

- **Rust** (since 0.1.192, FINDINGS A-454): `close` returns once the router has ended the connection, or
  fails with `Timeout` after 2 s. By then the router has read every frame sent before it, where a process
  that ends at once can take the last ones with it. The node does not connect again. Without a `close`,
  the connection manager stops only when every `NodeSender` clone is dropped (`tx_queue_closed`, and the
  dispatcher holds one).
- **Go:** `Close` returns once WITHDRAW is queued, and the connection manager goes on reconnecting.

### 2.5 Reconnection

Both SDKs reconnect by themselves and redo HELLO and ANNOUNCE with the same UUID. They differ:

| | Rust (`connection_manager_loop`, `node_client.rs`) | Go (`connectionManager`, `client.go`) |
| --- | --- | --- |
| Delay | After a connection that worked, the first attempt is immediate; failed attempts wait 100 ms, doubling up to 30 s | 500 ms before every attempt |
| Frames sent while the link is down | **Dropped**: the send queue (256) is emptied before every connection attempt (`drain_tx_queue`), yet `send` returned `Ok` | Kept in the 256-slot queue and written after the reconnect; `Send` fails with `sender queue full` when the queue is full |
| Link state | `NodeSender::is_connected()`, `wait_connected()` | `RouterDispatcher.IsConnected()` |
| Requests in flight | Failed with `RpcError::Disconnected` (`drain_pending_waiters`) | Failed with `RpcErrDisconnected` (`failAllPending`) |
| First connection | `RouterDispatcher::connect_with_retry` retries every `delay`, forever; a HELLO not answered within 10 s fails the handshake, which is retried, at the first connection and every reconnect (`HANDSHAKE_TIMEOUT`, FINDINGS A-182). A refused HELLO later in life is logged as `router handshake failed; retrying` | `ConnectWithRetry` retries every `delay` (returns the error when `delay <= 0`); a 5 s deadline bounds the handshake at the first connection and at every reconnect (`handshakeWithin`, FINDINGS A-183). The connection of the first handshake is the one the manager serves: one HELLO at start |

So: a request is refused at once while the link is down (`send_with_matcher` checks the link
first), but a plain `send` during an outage is lost in Rust. That is why
`fluxbee_sdk::stream::append` waits for the link before sending (§6.6).

---

## 3. The envelope

### 3.1 Message

```json
{"routing": {...}, "meta": {...}, "payload": <any JSON>}
```

`Message {routing: Routing, meta: Meta, payload: Value}` (`protocol.rs`). The router's parser
requires `routing.src`, `routing.dst` (present, possibly `null`), `routing.ttl`,
`routing.trace_id` and `meta.type`; a frame without one is skipped (§2.3). `payload` becomes `null`
when absent.

Unknown keys are ignored when parsing (`protocol.rs` has no `deny_unknown_fields`, and Go's
`encoding/json` ignores them). The router parses every frame into `Message` and serializes it again
to forward and to deliver, so **a key that is not a field of `Routing` or `Meta` never reaches the
destination**. Put your own data in `payload` or `meta.context`.

### 3.2 routing

| Field | Type | Meaning |
| --- | --- | --- |
| `src` | string | The sender's UUID; must be the UUID of the connection (§2.3). Unchanged end to end, so a reply goes to it. |
| `src_l2_name` | string, optional | The sender's L2 name, **set by the router** on delivery (§5.1). Senders leave it out; what they put is overwritten. Read it with `Message::source_l2_name()` (Go `SourceL2Name()`). Absent on messages the router itself generates: ANNOUNCE, UNREACHABLE, TTL_EXCEEDED. |
| `dst` | string or null | Where to (§3.3). |
| `ttl` | integer 0–255 (`u8`) | Router-to-router hops left (§3.4). |
| `trace_id` | string | Correlation id; a reply copies the request's. A broadcast needs a UUID here. |

### 3.3 dst

| `dst` | Resolution |
| --- | --- |
| `"<uuid>"` | A node of this router, then of a sibling router, then of another hive the router knows (its LSA, then the hub's reachability advertisement); else UNREACHABLE `NODE_NOT_FOUND` (`handle_message`). |
| `"KIND.name@hive"` | Exact match on the full names the router knows (its nodes, its siblings' nodes, other hives' nodes), plus the hive's static routes, which forward a pattern to a hive or drop it silently (`resolve_by_name`; node entries are `MATCH_EXACT` in `rebuild_fib`). Always write the `@hive`. |
| `"KIND.name@*"` | The sender's own hive first, then the first match on any hive (`resolve_by_name`). |
| `"broadcast"` | Every node of this router except the sender, filtered by VPN and by `meta.target` when set (a pattern where `*` matches anything, else an exact name; `pattern_match`). With `ttl` ≥ 2 it also goes to the sibling routers, with `ttl` ≥ 3 to other hives through the gateway. A `trace_id` that is not a UUID drops it; a router takes a given broadcast `trace_id` once per 30 s (`BroadcastCache`). |
| `null` | The policy chooses (below). |

Only the lowercase string `broadcast` means broadcast; any other string is a unicast label
(`deserialize_dst`; Go `Destination.UnmarshalJSON`).

**`dst: null`** (`resolve_target_with_identity`):

1. No `meta.src_ilk` (absent or blank): the system policy (`frontdesk_route`,
   `policy/system.rego`) sends the message to the identity frontdesk, `SY.frontdesk.gov@<hive>`
   unless `hive.yaml` `government.identity_frontdesk` names another (`src/config/mod.rs`).
2. A `src_ilk` whose registration status in the identity shared memory (`/jsr-identity-<hive>`) is
   `temporary` or `registering`: the frontdesk too.
3. Otherwise the operator's OPA policy picks the target. Its input is
   `{meta, routing: {src, src_l2_name}, action}`, where `action` is `meta.msg` (`build_opa_input`,
   `src/opa.rs`), with identity data from the shared memory. No policy loaded or an evaluation
   error gives UNREACHABLE `OPA_ERROR`; no target gives `OPA_NO_TARGET`.

The chosen name is then routed like a named unicast.

### 3.4 ttl

- A message that arrives with `ttl` 0 is answered with TTL_EXCEEDED.
- Every hop to another router (a sibling or another hive) subtracts 1, and a router forwards only
  when `ttl` ≥ 2, else it answers TTL_EXCEEDED. Delivery to a node of the same router costs nothing.
- The SDK uses 16 for requests and replies (`send_system_rpc`, `send_admin_rpc`, the status reply)
  and 1 for HELLO, ANNOUNCE, WITHDRAW and STREAM_APPEND, which never leave the router. Go's
  `SendSystemRPC` uses 16 too unless `Options.TTL` sets another; `BuildSystemRequest` alone turns a
  0 `ttl` into 1.

### 3.5 meta

`Meta` (`protocol.rs`; Go `Meta` in `protocol.go`). Every field but `type` is optional and left
out when empty.

| Field | Set by | Meaning |
| --- | --- | --- |
| `type` | sender | The message kind (§4). |
| `msg` | sender | The verb or message name: `HELLO`, `CONFIG_SET`, `ADMIN_COMMAND`... On system messages the router acts on it (§5, §7). |
| `src_ilk` | sender | ILK (`ilk:<uuid>`) of the interlocutor who speaks (§9.3). The router reads it only for `dst: null`. |
| `dst_ilk` | sender | ILK of the interlocutor spoken to. |
| `ich` | sender | The channel of the communication (§9.2). |
| `thread_id` | sender | The communication, `thread:sha256:<hex>` (§9.1). The router keys memory packages and cognition copies on it. |
| `memory_package` | **router only** | Memory of the communication for an `AI.*` destination (§5.3). Removed from anything a sender sets. |
| `scope` | sender | `vpn` or `global` (`SCOPE_VPN`, `SCOPE_GLOBAL`). `global` on a system message lifts the VPN check (`vpn_allows_between`). |
| `target` | sender | The broadcast filter (§3.3), also visible to the OPA policy. By convention the destination's name on vault and admin requests and `node_config_control` on CONFIG_* messages. Never used to route a unicast. |
| `action` | sender | A verb beside `msg`, by convention: the action of an ADMIN_COMMAND, the verb of `command` and `query` kinds, `bootstrap` on the vault's startup broadcasts (`VAULT_BOOTSTRAP_ACTION`). The router does not read it. |
| `action_class` | SDK helpers; the router when absent | `send_message`, `read`, `write`, `system_config`, `topology_change`, `external_action`, `identity_change`, `workflow_step` or `node_lifecycle` (`ActionClass`, `crates/fluxbee_sdk/src/policy.rs`). On delivery the router sets `send_message` on every kind except `system`, `admin` and `query_response` (`classify_routed_message`). |
| `action_result` | responder | `applied`, `accepted`, `blocked` or `failed` (`ActionResult`). SY.admin and SY.orchestrator set it on their responses (`derive_action_outcome`), by the answer's `status`: `applied` for `ok`; `accepted` for `accepted` and for an answer in the middle of an action, `pending_confirm` or `sync_pending` (FINDINGS A-237); `blocked` for `blocked` or the error code `FORBIDDEN`; `failed` for any other status. A read and a sent message get none. A new value would break the readers built before it, which refuse the whole message. |
| `result_origin` | responder | `node` when the action was blocked (`derive_action_outcome`). |
| `result_detail_code` | — | Defined in both SDKs; nothing sets it. |
| `priority` | sender | A free hint, visible to the OPA policy; the router does not act on it. |
| `context` | sender | Free JSON for the receiver and the OPA policy. IO nodes put the channel facts in `context.io`; the AI SDK reads `response_envelope` and `final_response_contract` from it (`crates/fluxbee_ai_sdk/src/message.rs`). A WF puts its block in `context.wf`, which ai.generic shows its model; the block's `menu` asks the agent to choose among options. An agent's answer to a menu, or to a contract with a `text_field`, carries the checked object in `context.evaluation` (`nodes/ai/ai-generic/README.md`). |
| `via_tap` | **router only** | `true` on a tap copy, the copy a router sends to a monitoring target; such a copy is never tapped again, and no router answers it `UNREACHABLE` or `TTL_EXCEEDED` (FINDINGS A-209, [routing-and-policy.md](routing-and-policy.md) §8.3). The router clears it on a message a node sends, which is never a copy: kept, it would take the message past every tap, its cognition copy and every answer; a copy that comes from another router, over IRP or the WAN, keeps it. Serialized only when true. Missing from the Go `Meta`. An AI node never answers a tap copy, and its replies never carry `via_tap` (the AI SDK's runtime, FINDINGS A-248). |

### 3.6 Removed fields

- `meta.thread_seq` left the protocol in 0.1.78 (commit `104fa65`, Rust and Go): the order of a
  communication is the turn number SY.cognition assigns.
- `meta.ctx`, `meta.ctx_seq`, `meta.ctx_window` and their `CtxTurn` type left both SDKs in the
  latest cleanup (commit `41decbd`).

Do not send them. No code reads them, and by §3.1 the router drops them on the way.

### 3.7 payload

Any JSON, agreed between sender and receiver. The router reads it only on the system messages it
consumes itself (HELLO, STREAM_APPEND, OPA_RELOAD). Conversational text uses `text/v1` (§8).

---

## 4. Message kinds (`meta.type`)

| Kind | Used for | Router treatment |
| --- | --- | --- |
| `system` | The control plane: handshake, errors, config, status, vault, identity, SY services. `meta.msg` is the verb. | Compared case-insensitively (`is_system_kind`). Protected verbs are gated (§7). Not copied to the stream, no memory package. |
| `admin` | `ADMIN_COMMAND` and `ADMIN_COMMAND_RESPONSE` with SY.admin (§6.5). | Not copied to the stream, no memory package, no `action_class` stamp. |
| `user` | Conversation turns: what IO nodes deliver (`Inbound::message`, `nodes/io/skeleton/src/inbound.rs`) and what agents answer. | A turn (§5.2). |
| `command`, `command_response`, `query`, `query_response` | A verb in `meta.action`. SY.admin uses them toward SY.wf-rules (`send_l2_action_request`, `src/bin/sy_admin.rs`); Go has `BuildCommandResponse` and `BuildQueryResponse`. | `query_response` is treated like `admin`; the other three are turns. |

Any other string is accepted and treated as a turn. Send `system` in lowercase: the router
compares it case-insensitively, but the SDK reply matchers (`RouteMatch`, §10) compare it exactly.

---

## 5. What the router does on the way

### 5.1 Stamps

- `routing.src_l2_name`: from a local node, the name its connection registered
  (`handle_message`); from a sibling router, the name in that router's node table
  (`handle_peer_message`); from another hive, `<role>@<the peer hive authenticated by mTLS>`,
  whatever name the frame carried (`canonical_wan_src_name`). This is the field to authorize on.
- `meta.action_class` when absent (§3.5).
- `meta.memory_package` (§5.3).

### 5.2 Copies to the router stream

Each router keeps a short, best-effort log, its stream (`docs/router-stream-v1.md`). The router a
message enters by copies it there when its kind is not `system`, `admin` or `query_response`
and it is not on Fluxbee Cloud's channel, sent by SY.cloud or addressed to it by name (FINDINGS
A-349) (`should_publish_turn`; subject `storage.turns`, delivered to `SY.storage@motherbee`). When an
`AI.*` node sends or receives a turn that has a `thread_id` and is neither a broadcast nor a tap
copy, the agent's router also copies it for the hive's SY.cognition (`is_communication_turn`,
subject `cognition.turns`). Nodes never see these copies.

### 5.3 Memory package

When the router delivers to a node whose name starts with `AI.` (any case) a message whose kind is
a turn and that has a `thread_id`, it attaches the package it finds for `(thread_id, that node)` in
`/jsr-memory-<hive>`, which SY.cognition writes (`deliver_locally`, `package_for`). A package the
sender put is removed for every destination (`prepare_local_delivery`). The fields are
`MemoryPackage {package_version, thread_id, dominant_context, dominant_reason, contexts, reasons,
memories, feelings, news, turns, truncated}` (`protocol.rs`), version 5; see [the cognition
reference](cognition.md). The `news` are the episodes about the communication's people, which
every hive's cognition gets as a system broadcast, `COGNITION_EPISODE` to `SY.cognition@*`, from
the cognition that made each (cognition reference §4.1).

### 5.4 VPN and edge gates

`vpn_allows_between` decides every delivery:

- When either side is `SY.edge`: EDGE_* commands only from `SY.admin@motherbee` and their
  responses only back to it; between SY.edge and an `IO.*` node only non-system kinds; between
  SY.edge and SY.vault only `VAULT_GET` and `VAULT_GET_RESPONSE`. Anything else is `VPN_BLOCKED`.
- A system message with `scope: global` passes.
- A message to or from a `SY.*` or `RT.*` node passes.
- Otherwise both nodes need the same `vpn_id`, else UNREACHABLE `VPN_BLOCKED`.

### 5.5 Messages the router keeps

Never delivered to a node: the handshake HELLO, WITHDRAW, STREAM_APPEND (§6.6) and OPA_RELOAD,
with which SY.opa.rules tells the routers to load a new operator policy (the router passes it to
its siblings when `ttl` ≥ 2).

---

## 6. System messages a node meets

### 6.1 UNREACHABLE and TTL_EXCEEDED

A router sends them back to the sender of a message it cannot deliver; a router of another hive
sends them back over the same links, through the hub when the sender is on another spoke (since
0.1.132, FINDINGS A-245). Envelope: `src` the router's UUID, `dst` the sender's UUID, `ttl` 16 (one
less once the hub has handed it on), the failed message's `trace_id`, kind `system`
(`build_unreachable`, `build_ttl_exceeded`, `protocol.rs`).

| `msg` | Payload | Values |
| --- | --- | --- |
| `UNREACHABLE` | `UnreachablePayload {original_dst, reason}` | `original_dst`: the failed `dst` as a string (`broadcast`, or `null` for `dst: null`). `reason`: `NODE_NOT_FOUND`, `VPN_BLOCKED`, `PEER_UNAVAILABLE` (the sibling router is gone), `GATEWAY_UNAVAILABLE`, `WAN_UNAVAILABLE`, `OPA_ERROR`, `OPA_NO_TARGET`, `FRAME_TOO_LARGE` (the router's additions took the frame over the limit, §1.3), `LINK_BUSY` (the link the message would take, a node's, a sibling router's or a WAN peer's, has its queue at the senders' bound: its peer reads slower than frames come, or not at all; the link stays, and takes messages again as it drains; since 0.1.129, FINDINGS A-222). |
| `TTL_EXCEEDED` | `TtlExceededPayload {original_dst, last_hop}` | `last_hop`: `router:<router uuid>`. |

**A sender that must not lose its message keeps it and sends it again** (since 0.1.192, FINDINGS A-454):
the router keeps none. `fluxbee_sdk::delivery` reads the word (`Undelivered::of`: these two, a node's
`NOT_TAKEN`, and an agent's `ai_runtime_busy`, its answer to a turn it did not run), says whether it
passes, and gives the waits (`retry_delay`: 5, 10, 20 and 40 s, then a minute). `NODE_NOT_FOUND`,
`PEER_UNAVAILABLE`, `WAN_UNAVAILABLE`, `GATEWAY_UNAVAILABLE`, `LINK_BUSY`, a retryable `NOT_TAKEN` and
`ai_runtime_busy` pass; the others do not pass by themselves. In Go: `UndeliveredOf`, which leaves
`ai_runtime_busy` out (to a WF it is the agent's answer), `UnreachablePasses` and `RetryDelay`
(`go/fluxbee-go-sdk/delivery.go`).

The RPC helpers turn them into `RpcError::Unreachable` and `RpcError::TtlExceeded`, and Go's into
an `*RpcError` of kind `RpcErrTerminalTransport` with the same fields (§10.4); in Go the payloads
are `UnreachablePayload` and `TTLExceededPayload` (`protocol.go`). Some drops answer nothing, and a
request then times out: a foreign `src` (§2.3), a protected verb from an unauthorized sender (§7),
a broadcast with a non-UUID `trace_id`, a drop route. A frame the router enlarged past the limit is
answered `FRAME_TOO_LARGE` since 0.1.124 (§1.3), and a message for a link whose queue is full
`LINK_BUSY` since 0.1.129 (a broadcast once, by the router it entered;
[routing-and-policy.md](routing-and-policy.md) §1, §4).

### 6.2 NODE_STATUS_GET and NODE_HELP

When SY.orchestrator reports the status of a RUNNING node (`get_node_status_flow`,
`src/bin/sy_orchestrator.rs`), it asks the node with `NODE_STATUS_GET` and waits 2 s
(`NODE_STATUS_FORWARD_TIMEOUT_SECS`); it reads `health_state`, `last_error` and `extensions` from
the payload of the answer. It is a protected verb (§7).

- Rust default handler: `try_handle_default_node_status(sender, incoming)`
  (`crates/fluxbee_sdk/src/status.rs`) answers `NODE_STATUS_GET_RESPONSE` to `routing.src` with the
  same `trace_id`, `ttl` 16 and payload `{"status": "ok", "health_state": "HEALTHY"}`.
  `NODE_STATUS_DEFAULT_HEALTH_STATE` may say `DEGRADED`, `ERROR` or `UNKNOWN`;
  `NODE_STATUS_DEFAULT_HANDLER_ENABLED=false` turns the handler off. It returns `true` when it
  answered.
- Go: `BuildDefaultNodeStatusResponse`, and `BuildManagedNodeStatusResponse`, which takes the
  health from the config state (`CONFIGURED` is `HEALTHY`, anything else `DEGRADED`) and adds
  `last_error` (`go/fluxbee-go-sdk/status.go`).
- The AI nodes (ai.generic, SY.frontdesk.gov) add their AI runtime's load to the managed answer
  (since 0.1.142, FINDINGS A-290; `RuntimeLoad::add_to_status`, `crates/fluxbee_ai_sdk`):
  `extensions.ai_runtime`, and `DEGRADED` with `last_error` `ai_runtime_saturated` while the
  runtime turned work away in its last 30 s. SY.web adds `extensions.web` the same way.

`NODE_HELP` (`MSG_NODE_HELP`, `crates/fluxbee_sdk/src/protocol.rs`) asks a node to describe itself
([agent-tools-v1](../agent-tools-v1.md) §3.3). It travels as `NODE_STATUS_GET` does: SY.admin's
`node_help` reaches the orchestrator of the node's hive (`node_help_flow`), which sends it to the
node and waits 3 s (`NODE_HELP_PROBE_TIMEOUT_SECS`). It is a protected verb (§7).

- A node with a self-description answers `NODE_HELP_RESPONSE` to `routing.src` with the same
  `trace_id` and payload `{status: "ok", node_name, runtime, runtime_version, tools: [card, ...]}`;
  a card is `{name, summary, when_to_use, limits, present_when, input, output, errors}`. ai.generic
  answers with its tool catalog.
- A node without one need not answer: its silence reads as `help: null` in `node_help`, not as an
  error.

### 6.3 CONFIG_GET, CONFIG_SET, CONFIG_RESPONSE

A node's live config: the AI, IO and WF nodes the orchestrator manages, and SY nodes such as
SY.storage, SY.cognition and SY.identity. Only `SY.admin@motherbee` can send CONFIG_GET and
CONFIG_SET (§7); its actions `node_control_config_get` and `node_control_config_set` send them and
return the node's CONFIG_RESPONSE.

Request (`build_node_config_get_message`, `build_node_config_set_message`,
`crates/fluxbee_sdk/src/node_config.rs`): kind `system`, `msg` `CONFIG_GET` or `CONFIG_SET`,
`meta.target` `node_config_control`, `meta.action` the same verb, `dst` the node's name. The
builders take `ttl` from `NodeConfigEnvelopeOptions` and raise 0 to 1.

| Payload | Fields |
| --- | --- |
| `NodeConfigGetPayload` | `node_name`; optional `request_id`, `contract_version`, `requested_by`; extra keys are kept |
| `NodeConfigSetPayload` | `node_name`, `schema_version`, `config_version`, `apply_mode`, `config` (an object); optional `request_id`, `contract_version`, `requested_by`; extra keys are kept |

The answer (`build_node_config_response_message`) goes to the request's `src` with its
`trace_id`: `msg` and `meta.action` `CONFIG_RESPONSE`, `meta.target` `node_config_control`. A
managed node's payload (`config_get_payload` and `config_set` in `nodes/io/skeleton/src/control.rs`
for the IO nodes; `nodes/ai/ai-generic/src/bin/ai_node_runner.rs` for ai-generic; and, for
SY.cloud, SY.web and SY.blob, `ConfigStore::get_answer` and `set_answer` in
`nodes/sy/common/src/config.rs`): `ok`,
`node_name`, `state` (`UNCONFIGURED`, `CONFIGURED` or `FAILED_CONFIG`), `schema_version`,
`config_version`, `effective_config` (secrets redacted; null unless configured), `error`
(`{code, message}` or null) and, on CONFIG_GET, `contract`: `required_fields`, `optional_fields`,
`secrets`, `notes`.

- Every node in the repo that handles CONFIG_SET accepts only `apply_mode` `replace`.
- A node writes an accepted config to its `config.json` and keeps the orchestrator's `_system`
  block (`persist_effective_config_with_root`; Go `PersistManagedConfig`).
- The version rule still differs by family, with code `stale_config_version`: the IO and WF nodes
  require a `config_version` greater than the current one (`nodes/io/skeleton/src/control.rs`,
  and SY.cloud, SY.web and SY.blob in `nodes/sy/common/src/config.rs`;
  `go/nodes/wf/wf-generic/node/config_control.go`);
  ai-generic refuses a lower one and answers an equal one already in effect with `ok`
  (`apply_config_set`, `nodes/ai/ai-generic/src/bin/ai_node_runner.rs`).

See also `docs/node-config-control-plane-spec.md`.

### 6.4 PING and STATUS

A convention, not an SDK feature: ai-generic, io-slack, io-wapp, io-linkedhelper, SY.identity,
SY.storage and SY.cognition answer `PING` with `PONG`; ai-generic and io-slack answer `STATUS` with
`STATUS_RESPONSE`. Neither verb is protected.

### 6.5 ADMIN_COMMAND and ADMIN_COMMAND_RESPONSE

How a node asks SY.admin to act; SY.admin is the node that acts on other nodes for a user
(`policy/system.rego`, rule (4)). There is one, on the motherbee: `SY.admin@motherbee`
(`PRIMARY_HIVE_ID`, `protocol.rs`; Go `PrimaryAdminNode`).

- Request (`send_admin_rpc`, `rpc.rs`; Go `SendAdminRPC`): kind `admin`, `msg` `ADMIN_COMMAND`,
  `dst` and `meta.target` the admin, `meta.action` the action, `ttl` 16. Payload
  `{"action", "params", "request_id", "target"}`: `params` an object or null (Rust refuses anything
  else, Go sends `{}` for nil), `request_id` generated when not given, `target` (optional) the hive
  or node the action is about.
- Response (`send_admin_command_response`, `src/bin/sy_admin.rs`): kind `admin`, `msg`
  `ADMIN_COMMAND_RESPONSE`, the same `trace_id`, with `meta.action`, `action_class`,
  `action_result` and `result_origin`. Payload
  `{"status", "action", "payload", "error_code", "error_detail", "request_id"}`.
- Rust `send_admin_rpc` returns it as `AdminCommandResult` and fails only when `status` is missing
  (`parse_admin_response`): check `status == "ok"` yourself. Go returns the `Message`.
- SY.admin authorizes on the router-stamped `src_l2_name`, never on the payload
  (`handle_internal_admin_command`). Its actions: [SY.admin](../nodes/sy-admin.md).

### 6.6 STREAM_APPEND

A node appends a record to its router's stream with `fluxbee_sdk::stream::append(sender, subject,
payload)` (`crates/fluxbee_sdk/src/stream.rs`): kind `system`, `msg` `STREAM_APPEND`, `dst` null,
`ttl` 1, payload `StreamAppend {subject, payload}`. Fire and forget: there is no reply, and the
router takes it before routing whatever the `dst`. `append` waits for the link first, since a frame
sent during an outage is dropped (§2.5). The Go SDK has no helper.

The router appends it only when this producer, the name the node registered, may append this
subject (`subject_allowed`, `src/router/stream.rs`):

| Subject | Who may append |
| --- | --- |
| `storage.turns`, `cognition.turns` | Nobody: the router makes these copies itself |
| `storage.usage` | Any node, except that SY.cognition may only on a `motherbee` or `worker` hive, and SY.frontdesk.gov, SY.architect and SY.admin only on the motherbee |
| Anything else | Nobody |

A refused append is counted and logged at most every 30 s (`router refused a STREAM_APPEND: not a
subject this node may append`). The stream is best effort: a record that waits more than 120 s is
skipped (`STREAM_MAX_AGE_SECS`), and node appends get 25% of the 32 MiB on disk
(`STREAM_NODE_APPENDS_SHARE_PERCENT`, `STREAM_MAX_BYTES`).

### 6.7 Vault

SY.vault runs only on the motherbee (`VaultClient::for_primary`,
`crates/fluxbee_sdk/src/vault.rs`). A request is a system message to `SY.vault@motherbee` with `msg`
`VAULT_PUT`, `VAULT_GET`, `VAULT_GET_METADATA`, `VAULT_LIST`, `VAULT_DELETE`, `VAULT_ROTATE`,
`VAULT_ROLLBACK` or `VAULT_ASSIGN`, the caller's ILK in `meta.src_ilk` and the vault's name in
`meta.target`; the answer is `<msg>_RESPONSE`.

After each change SY.vault broadcasts `VAULT_SECRET_CHANGED` (`scope: global`, `ttl` 16) with
metadata only, never the value: `VaultSecretChangedPayload {op, resource_type, tenant_id, ilk,
assigned_ilks, general, version, key, hive_id, at_ms}` (`protocol.rs`). A consumer filters it with
`matches_interest` and reads the secret itself. When the secret's owner is an `SY.edge`, SY.vault
also sends the notice to that edge as a unicast: the router lets only that unicast into the DMZ
edge, never the broadcast (FINDINGS A-78). When SY.vault starts it broadcasts one for every
secret with `meta.action` `bootstrap`: nothing changed, so a consumer whose reaction is costly (a
restart) skips those. SY.vault reads no answer to the notice, so a node leaves it unanswered,
whether it acts on it or not. Since 0.1.141 SY.timer does, and so does the Go SDK when a node's
command channel cannot hold it (no `NOT_TAKEN`, §6.10); ai.generic still answers it with an error
(FINDINGS A-325).
The Go SDK has no vault client; it names the notice (`MSGVaultSecretChanged`, since 0.1.141).
Details: [SY.vault](../nodes/sy-vault.md) and `docs/history/sy-vault-spec.md`.

### 6.8 Identity

`SY.identity@<hive>` keeps ILKs (interlocutors), tenants, ICHs (the channels nodes connect) and
people's identifiers (how a medium names a person). The verbs in
`crates/fluxbee_sdk/src/identity.rs`: `ILK_PROVISION` (an IO node names who wrote by an
identifier, and gets a temporary ILK when nobody holds it), `ILK_REGISTER`, `ILK_ADD_CHANNEL`
(a node writes the channel it connects), `ILK_SET_DEFINITION`,
`TNT_CREATE`, `TNT_UPDATE`, `TNT_SET_SPONSOR`, `IDENTITY_METRICS`;
`src/bin/sy_identity.rs` also answers list, get, delete, restore and purge verbs.
These verbs are not in the router's protected list: SY.identity checks each one against its own
allowlist of senders by the router-stamped `src_l2_name` (`is_authorized`; `ILK_PROVISION` is open
to `IO.*` and `SY.cloud@motherbee`). Reading identity needs no message: a node reads
`/jsr-identity-<hive>` (`who_writes_from_shm_name`, `find_ilk_by_id_from_shm_name`). Details:
[SY.identity](../nodes/sy-identity.md) and [the identity reference](identity.md).

### 6.9 Defined, but not for nodes

- `LSA`, `WAN_REACHABILITY`, `WAN_ACCEPT`, `WAN_REJECT` and the WAN HELLO: between routers.
- `CONFIG_CHANGED`: from `SY.admin@motherbee` to SY.opa.rules, carrying the operator's OPA policy
  (`docs/opa-distribution.md`); protected.
- `IO_WEB_EXPOSURES` and `IO_WEB_ACCESS_LINK`, each answered `<msg>_RESPONSE`: from
  `SY.admin@motherbee` to `SY.web@motherbee`, the set of exposures and a one-time link
  ([SY.web](../nodes/sy-web.md); [io.web stage 2.1](../io-web-v2-stage-2-1.md) §5.5). The
  messages keep their protocol names. `protocol.rs` holds their names, their payloads
  (`IoWebExposuresPayload`, `IoWebAccessLinkRequest`) and their answers; SY.web answers them, and
  the router protects them (§7).

### 6.10 NOT_TAKEN

A node's answer to the sender of a message it took nowhere: a `system` message, `msg` `NOT_TAKEN`,
to the sender's uuid (`routing.src`), on the message's `trace_id` and `thread_id`, `ttl` 16, with
`NotTakenPayload {ok: false, error: "not_taken", reason, detail, retryable}`
(`go/fluxbee-go-sdk/not_taken.go`, `BuildNotTaken`, `ParseNotTaken`). `retryable` says whether the
same message sent again may be taken; one without it (a WF engine before 0.1.141) is not. Who sends
it:

- **The Go SDK, for a message its command channel cannot hold** (since 0.1.141, planned; FINDINGS
  A-329; §10.2): `reason` `node_busy`, `retryable` true, `detail` naming the node and the lane
  (*"WF.x@worker1 holds 1024 non-system messages, all it can take now; send it again later"*).
  Every message gets one but a notice or a reply (`IsNoticeOrReply`, §10.5): a person's text, a
  `user` message without a name, gets one.
- **The WF engine, for a message its workflow takes nowhere**
  ([the WF spec](../spec-systemnode-wf-v1_1.md) §14.5): `no_thread`, `no_conversation`,
  `invalid_input` and `not_expected`, not retryable, and `unavailable` (the engine waits for its
  store), retryable.
- **An agent (the AI SDK), for what it does not run now:** a task's fire, to SY.timer, and a
  capability's result, to its WF (since 0.1.192, FINDINGS A-454), with its queue full, its ED not
  confirmed yet or the agent stopping. `node_busy`, retryable. Any other turn it does not run is answered
  `ai_runtime_busy`.
- **An IO node, for an answer its channel does not take**
  ([the IO skeleton](../io/io-skeleton-v1.md) §4, row 8). Its `not_sent` is retryable when the channel's
  server did not take it for the moment (since 0.1.195, FINDINGS A-459).

A `NOT_TAKEN` is a reply: no one answers it, so two nodes never bounce one. The router treats it as
any system message (not protected, not copied to the stream). What its receiver does with it:

| Receiver | What it does |
| --- | --- |
| SY.timer, for a fire it sent (0.1.141) | Sends the fire again, retryable and from the fire's target, after 5, 10, 20 and 40 s, then each minute, while it is on time ([SY.timer](../sy-timer.md) §7.8). Before 0.1.141 it answered `TIMER_UNKNOWN_VERB`. |
| A WF (0.1.141) | SY.timer's for a timer request refuses the request, and the timer goes again (FINDINGS A-254's schedule). A conscious's for a capability's later result (`notify`), retryable, sends the result again for an hour (since 0.1.192, FINDINGS A-454; [the WF spec](../spec-systemnode-wf-v1_1.md) §10.12). Any other is logged. Before 0.1.141 it was dropped as a system message, and a timer request was taken as refused only after 30 s. |
| A Go request helper (0.1.141) | `SendSystemRPC`, `SendAdminRPC` and the timer client end at once with `RpcErrNotTaken`, its `Reason` and `Retryable` (§10.4). Before, a system request ended as `RpcErrInvalidResponse`, an admin request at its timeout. |
| The Rust SDK's `send_system_rpc` | Ends as `RpcError::InvalidResponse` (any `system` message on its trace); `send_admin_rpc` waits for its timeout. |
| io.slack | Shows the WF's to whoever wrote, by its `reason`; a reason it does not know (`node_busy` among them, until the IO track) as *"Not taken."*, with a warning line. Other IO nodes drop it. |
| An IO node on the skeleton (0.1.192) | Sends its message again, retryable and from the node it went to, for 15 minutes, then tells its writer ([the IO skeleton](../io/io-skeleton-v1.md) §4, row 9). |
| An agent (the AI SDK), for an answer it sent (0.1.192) | Sends the answer again, retryable and from the node it went to, after 5, 10, 20 and 40 s, then each minute, for an hour. Any other is logged (since 0.1.142; before, it was answered `unknown_system_msg`, FINDINGS A-325). |

---

## 7. Protected system actions

Some system verbs act on nodes or on the hive. The router checks their sender when it delivers
them (`prepare_local_delivery`): the list is `PROTECTED_SYSTEM_ACTIONS`
(`src/router/system_policy.rs`), the decision is the baked policy `policy/system.rego`, compiled to
`policy/system.wasm`; a router whose policy does not load refuses to start
(`ensure_system_policy_loaded`). The input is the verb (`meta.msg`), the router-stamped
`src_l2_name` and the hive of the delivering router.

| Verbs | Allowed senders | Rule |
| --- | --- | --- |
| `EDGE_OPEN_URL`, `EDGE_CLOSE_URL`, `EDGE_LIST_URLS`, `EDGE_PUBLISH_BLOB`, `EDGE_UNPUBLISH_BLOB`, `EDGE_TLS_STATUS`, `EDGE_TLS_RELOAD`, `EDGE_ACME_CHALLENGE`, `EDGE_WEB_ROUTES` | `SY.admin@motherbee` | (1) |
| `CONFIG_GET`, `CONFIG_SET`, `CONFIG_CHANGED`, `SYSTEM_UPDATE`, `SYSTEM_SYNC_HINT` | `SY.admin@motherbee` | (2) |
| `SPAWN_NODE`, `KILL_NODE`, `START_NODE`, `RESTART_NODE`, `REMOVE_NODE_INSTANCE`, `NODE_CONFIG_SET`, `SYSTEM_CORE_ROLLBACK` | `SY.orchestrator@motherbee`; `SY.admin@<the same hive>` | (3), (4) |
| `ADD_HIVE_FINALIZE`, `REMOVE_HIVE_CLEANUP`, `SYSTEM_EGRESS_ROUTE` | `SY.orchestrator@motherbee`, to another hive only; `SY.admin@<the same hive>`, never on the motherbee | (3), (4) |
| `NODE_CONFIG_GET`, `NODE_STATE_GET`, `NODE_STATUS_GET`, `NODE_HELP`, `LIST_NODES`, `GET_VERSIONS`, `GET_RUNTIMES`, `GET_RUNTIME` | `SY.orchestrator@motherbee`; `SY.orchestrator@<the same hive>`; `SY.admin@<the same hive>` | (3), (4) |
| `INVENTORY_REQUEST` | `SY.admin@<the same hive>` | (4) |
| `NODE_STATUS_GET` (in addition) | `SY.vault@<the same hive>` | (5) |

- A sender this router knows only from the hub's reachability advertisement (a spoke reached
  through the hub) never passes, whatever its name.
- An unauthorized one is dropped with the warning `router dropped protected SYSTEM action from
  unauthorized origin`. The sender gets nothing back; its request times out.
- Any other system verb passes this gate. A node that must restrict one checks `src_l2_name`
  itself, as SY.identity and SY.admin do.

For a node author: a CONFIG_SET, a NODE_STATUS_GET or a NODE_HELP that reaches your node has passed
this check.

---

## 8. Payloads: text/v1 and blobs

Conversational text is `TextV1Payload` (`crates/fluxbee_sdk/src/payload.rs`):

```json
{"type": "text", "content": "Hello", "attachments": []}

{"type": "text",
 "content_ref": {"type": "blob_ref", "blob_name": "content_0123456789abcdef.txt", "size": 150000,
                 "mime": "text/plain", "filename_original": "content.txt", "spool_day": "2026-10-17"},
 "attachments": []}
```

- `type` is `text`; exactly one of `content` and `content_ref`; `attachments` is a list of
  `BlobRef`, empty by default (`TextV1Payload::validate`).
- `BlobRef {type: "blob_ref", blob_name, size, mime, filename_original, spool_day}`
  (`crates/fluxbee_sdk/src/blob/mod.rs`): `blob_name` is `<name>_<hash>.<ext>`, where `name` is at
  most 128 characters from `[A-Za-z0-9._-]`, `hash` the first 16 hex digits of the SHA-256 of the
  bytes and `ext` 1 to 10 lowercase letters or digits (`validate_blob_name`); `spool_day` is
  `YYYY-MM-DD`. Under the default blob root the file is
  `/var/lib/fluxbee/blob/active/<first 2 hash digits>/<blob_name>`.
- The bytes never travel in a frame, only the ref. Between hives the blob directory is synchronized
  as files (`blob.sync` in `config/hive.yaml`, tool `syncthing`), so the file may arrive after the
  message: read it with `BlobToolkit::read_blob_with_retry`, which waits for a missing blob (5 s
  with the default `ResolveRetryConfig`) and checks the size and the hash in the name.
- **The Rust SDK's automatic offload.** `NodeSender::send` normalizes every payload whose `type` is
  `text` (`crates/fluxbee_sdk/src/send_normalization.rs`): when the inline payload, serialized, plus
  2,048 bytes (`TEXT_V1_DEFAULT_OVERHEAD_BYTES`) exceeds 64 KiB
  (`TEXT_V1_DEFAULT_MESSAGE_MAX_BYTES`), the text becomes a blob (`content.txt`, `text/plain`)
  referenced by `content_ref`. If that fails, the payload goes unchanged, with a warning.
- **The Go SDK offloads only past the frame** (since 0.1.141, `NodeSender.SendTraced`,
  `go/fluxbee-go-sdk/text_offload.go`, FINDINGS A-264): a message whose frame is over 128 KiB goes
  with its `text` payload's text as a blob and `content_ref` in its place, when that makes it fit,
  with the same blob layout, promote and checks (staging, then `active/`, given to its owner, no
  link followed). A message that fits a frame goes byte for byte, its text inline however long.
  The payload keeps its other fields. A message over the frame with the ref too (a large
  `meta.context`) writes no blob, and is refused as before, as is one whose blob cannot be written.
  Before 0.1.141 a WF's text over the frame was refused (`MessageTooLargeError`). The threshold is
  the operator's call of 2026-11-12, option (b), for the readers below: what went inline before
  still does, the same frame. The SDK measures the frame as it sends it; the router's additions
  (the sender's name and the action class, §1.3) can still take a message that close to the limit
  over it, which the router refuses `FRAME_TOO_LARGE`, as before (FINDINGS A-202). To an agent, the
  router cuts the memory package it adds to fit the frame ([cognition](cognition.md) §7), so a
  WF's long inline text costs the package its oldest turns, or all of it.
- **A reader on another hive** gets an offloaded text's blob through Syncthing, whose watcher scans
  a change 10 s after it (`fsWatcherDelayS`), so the message comes first: 11 to 14 s measured on
  8.x ([digital-executive-v1-files](../digital-executive-v1-files.md) §6). Since 0.1.216 ai.generic
  waits for a message's blobs, its text's and its files', 20 s at most in all, looking every half
  second (`ModelInputOptions::blob_wait`, FINDINGS A-500); SY.frontdesk.gov reads a `content_ref`
  at once (`ModelInputOptions::default()`), io.slack and io.wapp wait 5 s
  (`resolve_text_v1_text_only_for_outbound`), and a WF, io.api and io.linkedhelper read none: such
  a text fails at those readers on another hive.
  That holds for an agent's long answer (the Rust SDK, over about 62 KiB) and, since 0.1.141, for a
  WF's text over the frame (the Go SDK), which could not be sent at all before. Getting the blob to
  the reader's hive in time is a topic of its own (FINDINGS A-338).
- Limits: 128 KiB per frame (§1.3); with the Rust SDK, 64 KiB for an inline text payload, and with
  the Go SDK the frame. Other payloads are not offloaded: over the frame limit, `send` fails.

---

## 9. Threads and interlocutors

### 9.1 thread_id

`compute_thread_id(ThreadIdInput)` (`crates/fluxbee_sdk/src/thread.rs`) returns
`thread:sha256:<hex>`, the SHA-256 of one of these texts:

```text
NativeThread       v2|kind=native_thread|channel_type=C|entrypoint_id=E|conversation_id=V|native_thread_id=N
PersistentChannel  v2|kind=persistent_channel|channel_type=C|entrypoint_id=E|conversation_id=V
DirectPair         v2|kind=direct_pair|channel_type=C|entrypoint_id=E|party_a=LOW|party_b=HIGH
```

Every value is trimmed and `channel_type` lowercased; a missing `entrypoint_id` is `-`; the two
parties of `DirectPair` are sorted, so their order does not matter; an empty required value is
`ThreadIdError::MissingField`. The node that knows the medium computes it: an IO on the skeleton
uses `NativeThread` inside a native thread, `PersistentChannel` in a channel and `DirectPair` for
two parties (`Inbound::message`, `nodes/io/skeleton/src/inbound.rs`). The Go SDK has no equivalent.

### 9.2 ich

`meta.ich` names the channel: the connection a message came by, and the one a message to send goes
by. An IO node sets its own ICH, `ich:<uuid>`, on every message it brings (`Inbound::message`,
`nodes/io/skeleton/src/inbound.rs`), and takes a message to send only when its `meta.ich` is that
one (docs/ich-and-identifiers-v1.md §6.1, §11.3); SY.edge stamps the
ICH of its public URL on every request it forwards (`src/bin/sy_edge.rs`). The identity layer's
ICH ids are `ich:<uuid v5>` of `<channel type>:<outside name>`, the channel's type and what names
the channel outside, both trimmed and in lower case (`stable_ich_id`). The router does not read
`ich`.

### 9.3 src_ilk and dst_ilk, and replies

- `src_ilk` is who speaks; `dst_ilk` who is spoken to.
- A node launched by the orchestrator finds its own ILK in `FLUXBEE_NODE_ILK_ID` and its tenant in
  `FLUXBEE_NODE_TENANT_ID` (`read_self_ilk_from_env`, `read_self_tenant_from_env`,
  `crates/fluxbee_sdk/src/identity.rs`).
- An agent's reply speaks as the agent, to whoever spoke. `build_reply_meta`
  (`crates/fluxbee_ai_sdk/src/message.rs`) copies the incoming `meta`, sets `dst_ilk` to the
  incoming `src_ilk`, clears `src_ilk` and `memory_package`, and drops `thread_id`, `src_ilk`,
  `response_envelope`, `wf`, `evaluation` and, unless told to keep it, `final_response_contract`
  from `context`. The runtime then stamps the agent's ILK (`RuntimeConfig.self_ilk_id`,
  `crates/fluxbee_ai_sdk/src/runtime.rs`), or, on a solution reply, the person the agent's config
  says it speaks as (`RuntimeConfig.speaks_as`, a Digital Executive's conscious) while identity
  confirms it: the agent's own ILK works for that person, as its `conscious`
  ([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md) §6.1). It never copies an
  ILK from the request, so a reply never carries the human's ILK as its own; the writer
  (`meta.context.writer`) stays the agent; `thread_id` and `ich` stay.
- An IO whose config assigns it a person (`io.person_ilk`) names that person as the `dst_ilk` of
  each inbound message, while identity confirms it: the IO's own ILK works for the person, as its
  `channel`, and the person is of the IO's tenant.
- Reply routing (`build_reply_routing`): `dst` the incoming `src`, the same `trace_id`, `ttl` the
  incoming one (at least 1). A reply whose payload has `type: "error"` gets `.error` appended to
  `meta.msg`, when there is one (`apply_error_reply_msg_suffix`).

---

## 10. Request and response: RouterDispatcher

`RouterDispatcher` (`crates/fluxbee_sdk/src/rpc.rs`; Go `go/fluxbee-go-sdk/dispatcher.go`) is the
supported way to use the connection: the raw `connect` is crate-private, and a CI guard
(`scripts/router_dispatcher_guards/no_direct_connect.sh`) keeps nodes off it. It owns the receiver,
matches replies to requests by `trace_id`, and sends everything else to channels the node
declares. A minimal node is in `crates/fluxbee_sdk/README.md`; `RouterDispatcherTestHarness` runs a
dispatcher over in-process channels for tests.

### 10.1 The profile

`OperationalRouteProfile::builder()` declares `command_channel(name)` (one consumer:
`take_command_receiver`), `broadcast_channel(name)` (any number: `subscribe`), and two ordered
rule lists over `(meta.type, meta.msg)`: `pre_pending_rule` and `post_pending_rule`, each a
`RouteMatch` and a `RouteTarget` (`Command`, `Broadcast` or `Drop`). `RouteMatch` is
`Exact {msg_type, msg}`, `OneOf {msg_type, msgs}`, `AnyMsgOfType(msg_type)` or `Any`; the first
match wins. `build()` refuses empty, duplicate or undeclared channels and a broad rule that hides a
later one.

### 10.2 Where an incoming message goes

`classify`, in this order:

1. A `pre_pending_rule` matches: its target. For commands that must never be taken for a reply.
2. A request is pending on this `trace_id` and its `PendingMatcher` matches: the request completes.
   A `NOT_TAKEN` on its `trace_id` ends it whatever its matcher (§10.4; since 0.1.143).
3. A request on this `trace_id` ended in the last 30 s and the message matches its matcher, or is
   a `NOT_TAKEN`: dropped as stale (`RECENT_STALE_TTL`, at most 1,024 kept).
4. The message has the exact shape of a reply this node has awaited before
   (`register_response_only`): dropped as orphaned. A shape that a `post_pending_rule` sends to a
   broadcast channel is exempt (a catch-all `Any` rule does not count), and `AnyMsgOfType` and `Any`
   success matchers are never registered.
5. A `post_pending_rule` matches: its target.
6. Otherwise dropped and counted (`metric_route_unmatched`).

A Rust command channel holds at most 1,024 messages or 8 MiB in each of its two lanes
(`RPC_COMMAND_CHANNEL_CAPACITY`, `RPC_COMMAND_CHANNEL_MAX_BYTES`, the bytes counted as the frames
came off the socket; since 0.1.143; FINDINGS A-295). These are the Go SDK's numbers
(A-329, since 0.1.141). Until 0.1.143 the Rust channels had no bound.

- **The lanes.** One holds the channel's `system` messages, the other every other kind. Its
  consumer gets the `system` ones first (`RpcCommandReceiver::recv`, `try_recv`), so they never wait
  behind the others, and each lane keeps its order.
- **A message that finds its lane full is refused.** The node never sees it, and
  `command_refused(name)` counts it.
- **The warning, `rpc command channel full`,** names the channel. It is written at the first
  refusal. After that, at most one comes every 10 s with the count since the last: at the next
  refusal once the 10 s have passed, or at their end when none comes, as the Go SDK's line. Each
  names the last message refused, its lane and what the lane held.
- **Its sender is told `NOT_TAKEN`**, reason `node_busy`, `retryable` true, as the Go SDK does. It
  is a `system` message to its `routing.src`, on its `trace_id` and `meta.thread_id`, `ttl` 16, with
  the payload
  `{"ok": false, "error": "not_taken", "reason": "node_busy", "retryable": true, "detail": "..."}`.
  The `detail` is the Go SDK's words (*"IO.x@worker1 holds 1024 non-system messages, all it can
  take now; send it again later"*); a lane full by its bytes names fewer messages.
  - It goes for any message a node sent, named or not, from any node.
  - It never goes for a notice: `HELLO`, `ANNOUNCE`, `WITHDRAW`, `UNREACHABLE`, `TTL_EXCEEDED`, a
    `system` message without a name, or one with no router-stamped `src_l2_name`.
  - It never goes for a reply: `*_RESPONSE`, `NOT_TAKEN` or `<msg>.error`, the Go SDK's
    `IsNoticeOrReply`. So two nodes cannot bounce one.
  - The Rust SDK also never answers a kind ending in `_response`, a broadcast, which named no one,
    or a tap copy, whose sender sent it to another node (A-209).
  - The receive loop queues the answer without waiting. When the link's outgoing queue is full or
    the link is down, the answer is dropped and counted in the warning (`unsent`). While the link is
    down it is not queued at all: the reconnect would drop it (§2.5).
- **A channel whose consumer dropped its receiver refuses nothing.** No one reads it again, so its
  messages are dropped unread, as before the bound, and no sender is told `NOT_TAKEN`, which no
  retry could pass.
- **The same message from the WF engine.** It answers `NOT_TAKEN` with its own reasons (§14.5 of the
  WF spec). `node_busy` is the SDKs'.

A Go command channel is a queue of two lanes
(`go/fluxbee-go-sdk/command_queue.go`, since 0.1.141, FINDINGS A-329): `system` messages and every
other kind, each at most 1,024 messages or 8 MiB (the router's bound for a node's link,
`LINK_QUEUE_MAX_FRAMES` and `LINK_QUEUE_MAX_BYTES`); its consumer gets the oldest system message
first, then the oldest of the rest, so a system message never waits behind user ones. A message
that does not fit its lane is answered `NOT_TAKEN` `node_busy`, retryable (§6.10), unless it is a
notice or a reply; either way it is counted (`CommandChannelDrops`, `NotTakenSent`), and the node's
log says so, the first at once, then a line at most every 10 s that counts what came since. Before
0.1.141 a Go command channel held 64 messages and dropped the rest, telling no one.

### 10.3 Sending a request

A `PendingMatcher` holds three `RouteMatch` lists, tried in order: `success` delivers the message,
`terminal_error` fails with the transport error, `invalid_response` fails with
`InvalidResponse`. Anything else leaves the request pending.

| Call | success | terminal_error | invalid_response |
| --- | --- | --- | --- |
| `send_system_rpc(SystemRpcRequest {target, request_msg, response_msg, payload, timeout})` | `system` + `response_msg` | `system` + `UNREACHABLE` or `TTL_EXCEEDED` | any `system` |
| `send_admin_rpc(AdminCommandRequest {admin_target, action, target, params, request_id, timeout})` | `admin` + `ADMIN_COMMAND_RESPONSE` | the same | any `admin` |
| `send_with_matcher(message, matcher, labels, timeout)` | yours | yours | yours |

In Go, `SendSystemRPC`, `SendAdminRPC` and the timer client's requests take the target's
`NOT_TAKEN` as a terminal error too (`requestTerminalErrors`, since 0.1.141, FINDINGS A-329).

`send_with_matcher` fails at once with `RpcError::Disconnected` when the link is down, fills an
empty `trace_id` (a new UUID) and `src`, and refuses a `trace_id` already pending
(`InvalidRequest`). A request over the frame limit fails at once with
`RpcError::Node(NodeError::MessageTooLarge)` (Go `RpcErrMessageTooLarge`) and leaves nothing
pending. `send_system_rpc` sends `ttl` 16 to the unicast `target`, with `action_class` from
`classify_system_message`.

A call its caller drops leaves nothing pending (since 0.1.143; FINDINGS A-309). That is a
call wrapped in an outer `timeout`, or the losing branch of a `select!`.

- Its entry goes, and its `trace_id` is free again.
- An answer that comes later is dropped as stale (step 3 of §10.2).
- A message whose send had not gone out is never sent.
- `metric_abandoned_requests` counts such calls.

Before, such a call left its entry for the life of the process.

### 10.4 Timeouts and errors

A zero timeout means 5 s (`default_rpc_timeout`; Go `SendWithMatcher`).
`RpcError::Timeout {trace_id, target, request_msg, response_msg, timeout_ms}` means the outcome is
unknown, not failed: the peer may have done the work (`RpcError::is_timeout`). Transport errors are
`RpcError::Unreachable {reason, original_dst}` and `RpcError::TtlExceeded {original_dst,
last_hop}`.

`RpcError::NotTaken {trace_id, target, request_msg, reason, detail, retryable}` means the
destination answered `NOT_TAKEN` on the request's `trace_id`: it took the request nowhere, and
nothing of it ran (since 0.1.143; FINDINGS A-295).

- `node_busy` comes from a node whose channel had no room (§10.2), a Rust or a Go node, and is
  retryable: asking again later may pass.
- A WF's own reasons say whether they are retryable (`unavailable` is, since 0.1.141). One without
  `retryable`, from a node before 0.1.141, reads as `false`.
- Every request ends so at once, whatever its matcher. Before, a system request got
  `InvalidResponse`, an admin request waited for its timeout, and a `send_with_matcher` call whose
  success matched any message got the `NOT_TAKEN` as its answer.
- It names its request as `Timeout` does. Its text is the Go SDK's `RpcErrNotTaken` text, which
  calls `request_msg` the verb: *"rpc not taken: trace_id=... target=IO.x@worker1
  verb=ILK_PROVISION: NOT_TAKEN reason=node_busy retryable=true: ..."*, the last `": ..."` only when
  the `NOT_TAKEN` has a detail.

Go returns `*RpcError` with `Kind` `RpcErrTimeout`, `RpcErrTerminalTransport`,
`RpcErrInvalidResponse`, `RpcErrDisconnected`, `RpcErrInvalidRequest`, `RpcErrMessageTooLarge` or
`RpcErrNotTaken` (the target answered `NOT_TAKEN`, with its `Reason` and `Retryable`, since
0.1.141; its text *"rpc not taken: ... NOT_TAKEN reason=node_busy retryable=true: ..."*).
Go's `RpcErrTerminalTransport` carries the notice as Rust's do (since 0.1.130, FINDINGS A-228):
`Notice` (`UNREACHABLE` or `TTL_EXCEEDED`), `Reason`, `OriginalDst` and `LastHop`, a field the
notice lacks empty, and its text names them (`rpc terminal transport error: UNREACHABLE
reason=LINK_BUSY original_dst=SY.timer@motherbee`). Before, it named only the notice, and a Go
caller could not tell `FRAME_TOO_LARGE` or `LINK_BUSY` from `NODE_NOT_FOUND`.

### 10.5 Answering a request

Answer to the request's `routing.src` (a UUID) with its `trace_id`, from your own UUID: the
requester's dispatcher matches on that. Builders: `try_handle_default_node_status`,
`build_node_config_response_message`, `fluxbee_ai_sdk::message::build_reply_message`; in Go
`BuildSystemResponse`, `BuildCommandResponse`, `BuildQueryResponse`. Send through
`RouterDispatcher::sender_snapshot()` (Go `SenderSnapshot()`). Do not reuse a response name as a
command name: once a node has awaited `X_RESPONSE` with an exact matcher, an unsolicited
`X_RESPONSE` is dropped (step 4 of §10.2). Answer requests only, never a reply (any `*_RESPONSE`,
a `NOT_TAKEN`, an agent's `<msg>.error`) or a notice (HELLO, ANNOUNCE, WITHDRAW, UNREACHABLE,
TTL_EXCEEDED, SY.vault's `VAULT_SECRET_CHANGED` (§6.7), a system message without a name); Go's
`IsNoticeOrReply` is that rule. A message without `routing.src_l2_name` was made by the router
(UNREACHABLE, TTL_EXCEEDED); its `routing.src` is the router's UUID, which no node has, so an
answer comes back as another UNREACHABLE, and a node that answers every message bounces it
forever.

---

## 11. Rust and Go SDKs side by side

| Topic | Rust `crates/fluxbee_sdk` | Go `go/fluxbee-go-sdk` |
| --- | --- | --- |
| Reconnection | §2.5 | §2.5 |
| A frame over 128 KiB | Refused before sending (`NodeError::MessageTooLarge`) | Refused before sending (`*MessageTooLargeError`); the connection stays up |
| Inbound queue full (256) | Backpressure on the socket | Backpressure on the socket since 0.1.141 (FINDINGS A-329): the reader waits for room, and the frames wait in the router's queue for the link. Before, the frame was dropped, and the dispatcher failed every pending request on the error |
| Command channels | Since 0.1.143 (FINDINGS A-295) two lanes, system first, each 1,024 messages or 8 MiB; a message that does not fit is refused, counted (`command_refused`), logged and answered `NOT_TAKEN` `node_busy`, retryable (§10.2), but a notice, a reply, a broadcast or a tap copy. Before, unbounded, with a warning at depth 1,000 | Since 0.1.141 (FINDINGS A-329) two lanes, system first, each 1,024 messages or 8 MiB; a message that does not fit is answered `NOT_TAKEN` `node_busy` (§6.10), counted (`CommandChannelDrops`, `NotTakenSent`) and logged. Before, 64 messages, the rest dropped and counted |
| A `NOT_TAKEN` on a pending request | Ends it with `RpcError::NotTaken`, whatever its matcher (since 0.1.143) | `RpcErrNotTaken`, with `Reason` and `Retryable` (since 0.1.141) |
| A call its caller gives up | Dropped: its pending entry goes, and a late answer is stale (since 0.1.143) | Its `ctx` done: the same (`SendWithMatcher`) |
| `AnyMsgOfType` success matcher | Never registered as a reply shape | The same (`registerResponseOnly`) |
| System request `ttl` | `send_system_rpc`: 16 | `SendSystemRPC`: 16 unless `Options.TTL` sets another; `BuildSystemRequest` alone turns 0 into 1. It also sets `meta.action` to the verb |
| Admin request result | `AdminCommandResult` | The raw `Message` |
| text/v1 blob offload | Automatic, a text over about 62 KiB (§8) | Since 0.1.141 only past the frame, 128 KiB (§8, FINDINGS A-264); before, none |
| `compute_thread_id`, `stream::append`, vault client | Yes | No |
| `meta.via_tap` | In `Meta` | Not in `Meta` |
| `ECHO`, `ECHO_REPLY`, `TIME_SYNC` | Gone (FINDINGS A-218) | `MSGEcho` and `MSGEchoReply` gone since 0.1.130; `TIME_SYNC` never there |

---

## 12. Related pages

- [Architecture reference](architecture.md): hives, routers and nodes before the wire details.
- [Router stream](../router-stream-v1.md): the log, the cognition copies, usage records.
- [Cognition reference](cognition.md) and [identity reference](identity.md).
- Node pages: [the router](../nodes/rt-gateway.md), [SY.admin](../nodes/sy-admin.md),
  [SY.orchestrator](../nodes/sy-orchestrator.md), [SY.vault](../nodes/sy-vault.md),
  [SY.identity](../nodes/sy-identity.md), [SY.edge](../nodes/sy-edge.md).
- [Operator OPA policy distribution](../opa-distribution.md) and
  [managed node config](../node-config-control-plane-spec.md).
- [Rust SDK](../../crates/fluxbee_sdk/README.md), [Go SDK](../../go/fluxbee-go-sdk/README.md),
  [AI SDK](../../crates/fluxbee_ai_sdk/README.md).
