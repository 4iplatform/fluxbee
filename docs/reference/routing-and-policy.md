# Routing and policy: reference

**Status:** the code on 2026-10-17 (0.1.79).
**Audience:** whoever writes routes, VPN rules or the user policy, or has to explain why a message
went where it went.

This page describes how a router delivers a message and which policies decide on the way. Every
statement names the code that backs it. `docs/history/04-routing.md` and `docs/history/06-regiones.md` (Spanish)
are older and partly wrong; where they disagree with this page, the code and this page win.

Main sources: `src/router/mod.rs` (the router), `src/router/system_policy.rs` and
`policy/system.rego` (the system policy), `src/opa.rs` (the OPA evaluator), `go/sy-opa-rules/`
(compiles and installs the user policy), `src/bin/sy_config_routes.rs` (routes, VPNs, taps),
`src/bin/sy_admin.rs` (the HTTP API), `crates/fluxbee_sdk/src/protocol.rs` (message shapes). The
shared-memory regions named here are described in [shared-memory.md](shared-memory.md); the
envelope in [protocol.md](protocol.md).

---

## 1. Basics

- **Node name.** `role@hive`, for example `AI.support.l1@motherbee`. A HELLO name without `@` gets
  `@<hive>` appended (`normalize_name`). Routing compares names as exact strings.
- **Message.** `routing {src, src_l2_name, dst, ttl, trace_id}`, `meta`, `payload` (`Message`,
  `Routing`, `Meta`). `routing.src` is the sender's UUID. On the wire `dst` is `null` (Resolve),
  `"broadcast"` (Broadcast) or any other string (Unicast: a UUID or a name) (`deserialize_dst`).
- **Routers.** A router is `RT.<name>@<hive>`. Its name comes from `JSR_ROUTER_NAME`, by default
  `wan.gateway_name` of `hive.yaml`, itself `RT.gateway` by default (`RouterConfig::load_from_env`,
  `src/config/mod.rs`). The router whose name before `@` equals `wan.gateway_name` is the
  **gateway** (`is_gateway_name`): only it opens WAN links, writes the LSA region and advertises
  the hive to the other hives.
- **One router per hive** is the supported topology, and that router is the gateway: the package
  ships one `rt-gateway` unit, the orchestrator starts and watches only that one, and SY.admin
  refuses `add_router` and `delete_router` ([architecture.md](architecture.md) §4.2). The code
  still has a mode with several routers in a hive, which is not supported. What this page says
  about sibling routers and IRP describes that mode; §10 lists what has been fixed in it and its
  known limits.
- **Links.**
  - Nodes connect to `/var/run/fluxbee/routers/<uuid>.sock` (0600; the router UUID, no dashes).
    The router serves a connection only when the peer's uid (`SO_PEERCRED`) is its own, root in
    production; anyone else is refused with the warning `router refused a local connection`
    (`listen_local_socket`, `local_peer_admitted`). Every unit, managed node and Go node connects as
    root. The check also covers the moment between bind and chmod.
  - In the several-routers mode, the routers of one hive talk over IRP, `irp-<uuid>.sock` (0600,
    the same peer check) in the same directory. Every 5 s each router scans `/dev/shm` for router
    regions of its hive with a fresh heartbeat (`peer_discovery_loop`, `discover_peer_regions`); the
    router with the lower UUID dials the other (`should_initiate_peer`). A region counts only when
    the router's own user owns it and no group or world write bit is set, checked on the open
    descriptor (`open_read_only_owned_by`); another is skipped with the warning `router skipped a
    shared-memory region another user owns or may write`, since its nodes would enter the FIB.
  - Gateways talk over TCP (`wan.listen`, `wan.uplinks`). A gateway sends its LSA every 10 s and
    marks a hive stale after 40 s without one (`DEFAULT_HELLO_INTERVAL_MS`,
    `DEFAULT_DEAD_INTERVAL_MS`; fixed, not read from `hive.yaml`). A WAN session that hears no
    frame for 40 s, or for the longer dead interval its peer's `HELLO` declared, ends (A-207).
  - **Each link has a bounded queue** (`src/router/link.rs`, A-222, since 0.1.129): a node's, a
    WAN peer's, a sibling router's. Every frame the router hands a link waits there for the link's
    writer, which hands it to the socket. The queue holds at most 1,024 frames or 8 MiB
    (`LINK_QUEUE_MAX_FRAMES`, `LINK_QUEUE_MAX_BYTES`). A sender's message is refused once it holds
    960 frames or 7 MiB (`LINK_QUEUE_SENDERS_FRAMES`, `LINK_QUEUE_SENDERS_BYTES`), and its sender
    is answered `UNREACHABLE` `LINK_BUSY` (§3.6). The bytes are the heap each frame holds, its
    buffer's capacity, not its length: serialization can leave up to about twice the length
    allocated, and a frame counts what it holds from the moment it takes its place until its
    writer takes it. The rest is kept for the router's own frames (its answers, LSAs,
    handshakes), so senders that keep a link at their bound never crowd them out; on a full queue
    one of them is skipped and no one is answered (§3.7). A frame the queue took is never dropped
    to make room, and the link is never cut for being full: as its peer reads, the queue drains
    and takes messages again. The router logs `router did not queue frames for a link whose queue
    is full (LINK_BUSY)` with the link, its peer, its depth and how many messages it refused and
    own frames it skipped since the last line, at most once per link every 30 s. Until 0.1.129 the
    queue had no bound: a node that stopped reading without closing (hung, or stuck behind its own
    full queue) never made a write fail, and every frame for it stayed in the router's memory.

---

## 2. The sender's name is stamped by the router

Every decision below that depends on who sent a message uses `routing.src_l2_name` as the router
wrote it, never as the sender wrote it.

- **From a local node.**
  - The first frame must be a system `HELLO` whose `payload.uuid` equals `routing.src`.
  - Its name, with `@<hive>` added when it has none, must be an L2 name: ASCII letters, digits,
    `.`, `-` and `_` on each side of one `@`, at most 256 bytes (`is_l2_node_name`); any other is
    refused before a line prints it (A-269, since 0.1.140).
  - An `RT.*` name is accepted only from the router's own process (peer PID, `rt_name_allowed`).
  - One live connection per UUID: a HELLO for a UUID that is still connected waits up to 1 s
    (`DUPLICATE_HELLO_GRACE`) and is then refused (`claim_node_uuid`).
  - The router answers `ANNOUNCE {uuid, name, status: "registered", vpn_id, router_name}`.
  - From then on, a frame whose `routing.src` is not the connection's UUID is dropped
    (`frame_is_from_connection`), and `src_l2_name` is overwritten with the registered name
    (`handle_message`).
  - A node's message is never a tap copy: a `meta.via_tap` the node set is cleared before
    anything reads it, so the message is tapped, copied to cognition and answered as any other
    (`NodeViaTap`, A-209; only the router marks a copy, §8.3). The router logs `router cleared
    meta.via_tap on a node's own message: only the router marks a tap copy` with the node, at most
    once every 30 s per connection. A copy from another router, over IRP or the WAN, keeps it.
- **Over IRP.** The name comes from the sibling router's region (`peer_nodes`). A sibling that is
  the gateway may hand over a node of another hive: then the name comes from the LSA, made
  canonical as below (`remote_source_from_gateway`). An unknown sender is dropped.
- **Over the WAN (EDGE-01).**
  - The sender is bound to the session. Its UUID is looked up only in the LSA bucket of the peer
    that sent the frame, then, for a frame the hub relays, among the nodes the hub vouches for, and
    only when that peer is the vouching hub (`wan_frame_source`; such a sender is `via_hub`).
    Anything else, a node of another hive sent by its UUID included, is dropped, counted as
    `foreign_source` and logged, at most every 30 s, as `router dropped a WAN frame: its sender is
    neither a node of the peer that sent it nor one that peer relays as the hub`. Until 0.1.83 the
    UUID was looked up in every bucket, so a spoke could send as another spoke's node. Until 0.1.135
    most of these drops were echoes: every router sent a broadcast that came over the WAN back to
    the peer it came from (§4, A-272).
  - So a frame must not arrive before what names its sender (A-195, since 0.1.132). A router's
    first frames on a new link, after the handshake, are its LSA and, on the hub, its reachability
    advertisement, queued before the link takes anything else; and the hub advertises a hive's
    nodes to every other spoke as soon as an LSA adds to them, ahead of any frame it relays from a
    node that LSA added, not only with its beacon every 10 s (`bring_wan_peer_up`,
    `broadcast_reachability`). Until then a frame the hub relayed from a node that had just
    connected on another spoke, or any for up to 10 s after a spoke's link came up, was dropped
    this way, with no answer to its sender. A node gone waits for the hub's next advertisement, the
    beacon's at the latest, which goes with no node too (`apply_lsa_payload`,
    `reachability_frame`).
  - The name becomes `<role>@<that bucket's hive>` (`canonical_wan_src_name`), so a peer can only
    speak as `role@<itself>`, or, as the hub, as the nodes it relays (data only, §6.3).
  - A peer fills only its own LSA bucket: `apply_lsa_payload` rejects an LSA whose `hive` is not the
    hive of the peer's WAN HELLO (`hive_mismatch`). With mTLS (`wan.mtls: required`, or
    `permissive` with a TLS peer) that HELLO hive must equal the hive in the peer's certificate
    (`handle_wan_connection`). The loader's default for `wan.mtls` is `required` (FINDINGS A-178);
    with an explicit `disabled` the bucket rests on the HELLO alone.
  - A peer advertises only its own nodes: from hive P's LSA the router installs only the nodes
    named `<role>@P`, split at the first `@`. Any other name is dropped, counted under
    `foreign_node` and logged as `lsa nodes dropped` (`apply_lsa_payload`, `node_is_on_hive`); the
    rest of the LSA applies. What P's routes and taps may reach is in §3.2 and §8.3.
  - Nor may a peer take a UUID that is already a node's: what is addressed to a UUID, replies above
    all, would go to it. A node listed under the UUID of one of this hive's nodes is dropped. One
    listed under a UUID another hive lists is kept, and that UUID then resolves to neither hive
    (§3.1), whichever LSA came first: a duplicate claim can make a UUID unreachable, never
    redirect it. Both count as `duplicate_uuid` and are logged as `lsa nodes with a UUID already
    taken`. The hub vouches for no UUID that two hives list (`broadcast_reachability`), and a spoke
    drops a vouched UUID that is already taken, by one of its nodes or a node of an LSA, or that
    the hub lists twice (`apply_wan_reachability`, counted the same way).
  - The motherbee admits a hive that connects to it only while its hive registry lists it, the
    directory `/var/lib/fluxbee/hives/<hive>/` that `add_hive` creates and `remove_hive` deletes
    (FINDINGS A-48). Any other hive gets `WAN_REJECT` with `HIVE_NOT_REGISTERED`, and an admitted
    session closes within 10 s of its directory going away (`wan_peer_admission`,
    `hive_unregistered`). The other hives keep no registry, so this check does not apply to them.

Tests: `router_overwrites_spoofed_src_l2_name`,
`edge01_wan_canonicalization_defeats_cross_hive_name_forgery`,
`the_motherbee_drops_a_spokes_frame_sent_as_another_spokes_node`,
`a_hive_cannot_take_another_nodes_uuid_whichever_lsa_comes_first`,
`a_spoke_delivers_the_first_frame_the_hub_relays_from_a_node_that_just_connected`.

---

## 3. Unicast

### 3.1 To a UUID

When `dst` parses as a UUID the router looks it up directly, in this order: a node on this router,
a node on a sibling router, a node in the LSA (another hive), a hub-vouched node. Nothing found:
`UNREACHABLE NODE_NOT_FOUND` (`handle_message`). Routes are not consulted. A UUID that two hives
of the LSA list, this one or a stale one included, resolves to neither (`find_remote_node`, the
warning `router refused a UUID that several hives list`, at most every 30 s).

### 3.2 To a name: the FIB

Names resolve through the FIB, a sorted list the router rebuilds whenever its nodes, its siblings,
the config region or the LSA change (`rebuild_fib`). The gateway rebuilds it as it applies another
hive's LSA, and as it marks a hive stale (since 0.1.132, A-265): until then a frame relayed by name
to a node an LSA had just added got `NODE_NOT_FOUND` from the hub until its next rebuild, up to
5 s later, and one to a node of a hive just marked stale went on toward that hive.

A build runs at a node's connect, its disconnect and each of its messages, at a sibling's frame,
in the 5 s loops, at the heartbeat that finds a new config, as a gateway applies an LSA or, on a
spoke, the hub's reachability advertisement, and at the stale check, so builds run at once. Each
takes a generation before it reads the tables, and stores its FIB only if no build with a newer
generation stored one first (`build_fib`, `store_fib`; A-268, since 0.1.135): so once the rebuild
that follows a change returns, the FIB has seen that change, whichever rebuild it is. Until 0.1.135
the last build to store won, and one that read the tables before a change could undo the change's
rebuild until the next build, up to 5 s: the rebuilds above among them, and a spoke's as it
applies the hub's reachability advertisement.

| Source (`FibSource`) | Comes from | Match | Next hop | Admin distance |
| --- | --- | --- | --- | --- |
| `LocalNode` | nodes connected to this router | EXACT name | this router | 0 |
| `PeerNode` | the sibling routers' regions | EXACT name | that router, over IRP | 0 |
| `StaticRoute` | this hive's `/jsr-config-<hive>` | the route's kind | `next_hop_hive`, or none | 1 |
| `LsaNode` | the LSA region: other hives' nodes, each named `<role>@<its hive>` (§2) | EXACT name | that hive | 2 |
| `LsaRoute` | the LSA region: other hives' routes, for the advertising hive's names and `name@*` only | the route's kind | `next_hop_hive`, else the hive that advertised it | 2 |
| `ReachableNode` | nodes the hub vouches for (on a spoke's gateway) | EXACT name | the hub | 3 |

**Order.** Most specific first; then admin distance, `priority`, `metric` and `installed_at`, all
ascending. Specificity is `(literal length, kind)` (`fib_specificity`): EXACT counts the whole
pattern, PREFIX the pattern without a trailing `.*`, GLOB the characters that are not `*`. At equal
length EXACT beats PREFIX beats GLOB.

**Match kinds** (`pattern_match_kind`):

- EXACT: string equality.
- PREFIX: strips a trailing `.*` and tests `starts_with`. There is no dot boundary: `AI.sales.*`
  also matches `AI.salesforce@motherbee`.
- GLOB: `*` matches any run of characters, `.` and `@` included (`wildcard_match`).

**Lookup.** The first entry that matches decides (`resolve_by_name_inner`):

- a node entry: the VPN check (§8.2); allowed, deliver here, hand to the sibling or forward to the
  hive; denied, `UNREACHABLE VPN_BLOCKED`, and the search stops;
- a route of another hive for a destination it does not apply to (below): skipped, the search
  goes on;
- a route with `DROP`: the message is discarded and the sender is not told;
- a route with `FORWARD` and a next-hop hive: forward to that hive;
- a route with `FORWARD` and no next hop: skipped, the search goes on;
- no entry: `UNREACHABLE NODE_NOT_FOUND`.

**What this means for routes.**

- A route never wins over a node of this hive that the FIB knows by name. The node's exact entry is
  at least as long as anything a route can match, and at equal specificity distance 0 beats 1. A
  `DROP` on `AI.internal.*` does not stop messages to a connected `AI.internal.db@motherbee`; it
  drops names that nobody serves, which would otherwise get `NODE_NOT_FOUND`.
- For a node of another hive, only an EXACT route on its full name wins (static 1 beats LSA 2).
- This hive's static routes apply to any name.
- Routes of another hive apply here only to that hive's names, `<role>@<that hive>`, and to a
  `name@*` destination (§3.3) (`LsaRoute` carries the advertising hive; `lsa_route_applies`). So a
  hive can neither redirect nor drop the traffic of another hive's nodes: a spoke's `DROP` on
  `SY.` or its `FORWARD` on `*` does nothing to `SY.admin@motherbee`. There an empty
  `next_hop_hive` means "to the hive that advertised it", while on its own hive a `FORWARD` without
  next hop does nothing.
- Routes never apply to a destination given as a UUID (§3.1).

### 3.3 Any hive: `name@*`

A destination ending in `@*` is tried first as `name@<sender's hive>`; any result other than
`NODE_NOT_FOUND` is final, a `VPN_BLOCKED` included. Otherwise the router takes the first FIB entry
whose node name before `@` equals `name` (a `*` inside `name` works as a wildcard), or whose route
pattern matches the literal string `name@*` (`resolve_by_name`, `resolve_by_name_any_hive`). The
pick follows FIB order: the longer full name first, then admin distance; not the nearest hive. In
the first step another hive's routes count only for a name of their own hive (§3.2); in the second
they count like this hive's.

### 3.4 Handing a message to another router

- **Sibling (IRP):** `send_to_peer_router`. No link to it: `PEER_UNAVAILABLE`.
- **Another hive** (`forward_to_hive`): on the gateway, the WAN link to that hive (`wan_peers`,
  keyed by hive), else `WAN_UNAVAILABLE`; on any other router, the sibling that is the gateway, over
  IRP, else `GATEWAY_UNAVAILABLE`.
- A link whose writer has stopped counts as no link. A link leaves its table however it ends, a
  read error included, and a WAN session also ends after its dead interval without a frame
  (A-203, A-207, since 0.1.124). A local node whose writer has stopped is disconnected, and a
  message for it but a broadcast (a unicast, a resolved message) is answered `NODE_NOT_FOUND`.
- A link whose queue is at the senders' bound (§1) takes nothing more from a sender: the message
  is answered `LINK_BUSY`, for a local node, a sibling router and a WAN peer alike, and the link
  stays (A-222, since 0.1.129).
- The message travels unchanged and the next router decides again with its own tables. A Resolve
  keeps `dst: null` (§5).
- A gateway that receives from the WAN a message for a node of a third hive forwards it again
  (`handle_wan_message`): that is how a hub relays between spokes.

### 3.5 TTL

- A message that arrives with `ttl == 0` gets `TTL_EXCEEDED` back.
- Local delivery does not touch the TTL. Every hand-over to another router, IRP or WAN, unicast or
  broadcast, takes one off (`send_to_peer_router`, `send_to_wan_peer`, `broadcast_to_peers`,
  `broadcast_to_wan`).
- Before handing a unicast to another router: `ttl <= 1` gives `TTL_EXCEEDED`, since it would
  arrive with 0. A message needs `ttl >= 2` to reach a sibling's node, and one more per extra hop.
- The SDK builds requests with `ttl: 16` (for example `crates/fluxbee_sdk/src/rpc.rs`); HELLO,
  ANNOUNCE and LSA carry 1 (`protocol.rs`).

### 3.6 UNREACHABLE and TTL_EXCEEDED

Both are system messages from the router's UUID to the sender's UUID, with the original `trace_id`
and `ttl: 16`, one less once a hub has handed them on (below) (`build_unreachable`,
`build_ttl_exceeded`). Payloads:
`UNREACHABLE {original_dst, reason}` and `TTL_EXCEEDED {original_dst, last_hop: "router:<uuid>"}`.
`original_dst` is the destination as sent: a name or UUID, `"broadcast"`, or `"null"` for a Resolve.

| `reason` | Meaning |
| --- | --- |
| `NODE_NOT_FOUND` | no FIB entry for the name; the UUID is unknown everywhere; or the node left between the FIB rebuild and the delivery, its link's writer stopped included |
| `VPN_BLOCKED` | the VPN rules, or the edge rules, forbid the pair (§8.2) |
| `PEER_UNAVAILABLE` | the destination is on a sibling router with no IRP link |
| `GATEWAY_UNAVAILABLE` | the destination is in another hive and no gateway sibling is linked; also a broadcast with `ttl >= 3` that entered at such a router, answered once by it whatever else was full (§4; A-246, since 0.1.132) |
| `WAN_UNAVAILABLE` | this router is the gateway and has no live WAN link to the next-hop hive |
| `OPA_ERROR` | Resolve: no user policy loaded, or its evaluation failed (§5, §7) |
| `OPA_NO_TARGET` | Resolve: the user policy gave no target |
| `FRAME_TOO_LARGE` | the message's frame, as the router hands it to a link, is over 128 KiB: the sender's SDK let it through, and the router's additions (the sender's name, the action class, a resolve's trace entry) took it over; never queued. A broadcast goes everywhere or nowhere, and is answered once, by the router it entered (§4) (A-202, since 0.1.124) |
| `LINK_BUSY` | the link the message would take, a local node's, a sibling router's or a WAN peer's, has its queue at the senders' bound (§1): its peer reads slower than frames come for it, or has stopped reading without closing. Never queued, and the link stays: the same message may go once the link drains. A broadcast goes to every other link, and its sender is answered once, by the router it entered (§4) (A-222, since 0.1.129) |

A message that came from another router gets its error over the link it came in on; that router
hands it to the node when the node is its own (`handle_peer_message`, `handle_wan_message`). Spokes
are linked only to the hub, so a message between two spokes passes the hub both ways: the hub hands
the far router's error on toward the spoke whose LSA lists the sender, one hop of TTL less, and that
spoke's router gives it to its node (`relay_far_answer`, A-245, since 0.1.132). It does so only for
an error the adjacent router made itself (its `src` is the router of the link it came in on), so an
error crosses the hub at most once, and never goes back to the hive it came from. Until 0.1.132 the
hub gave such an error only to its own nodes: a sender on another spoke heard nothing and waited out
its own timeout. A tap copy gets none, on any router (§8.3).

### 3.7 Dropped without an answer

- a route with `DROP` (§3.2);
- a protected system action from an origin the system policy does not allow (§6.3);
- a frame whose `routing.src` is not the sending connection's UUID (§2);
- a broadcast whose `trace_id` is not a UUID or was seen in the last 30 s (§4);
- one of the router's own frames (an LSA, a HELLO) over 128 KiB (`MAX_FRAME_SIZE`) on its way out:
  the link's writer skips it, counts it and logs `router skipped a frame over the size limit; the
  link goes on` (`write_link_frames`). A sender's message over the limit is not queued and is
  answered `FRAME_TOO_LARGE` (§3.6), and a node that sends a frame over it is disconnected;
- one of the router's own frames (an answer, an LSA, another router's answer relayed to its node or,
  from the hub, toward its node's spoke) for a link whose queue is full, the router's share included
  (§1): skipped, and counted in the link's `LINK_BUSY` line (A-222);
- an `UNREACHABLE` or `TTL_EXCEEDED` from the WAN for a node that is not this router's, which the
  hub does not hand on (§3.6): its `src` is not the router of the link it came in on; it has no
  hop of TTL left (`ttl <= 1`); no hive's LSA lists its destination, or a stale hive's does, or two
  hives do, or the hive that answered does; or the hub has no link to that hive. On a spoke every
  such error is dropped: its one link is the hub's. Each is counted and logged, at most every 30 s,
  as `router dropped another router's answer from the WAN: it is for none of its nodes, and it
  does not hand it on`, with its trace_id and the reason (`far_answer_dropped`, A-245's review);
- a tap copy that cannot be delivered (§8.3);
- `STREAM_APPEND`, `OPA_RELOAD` and `WITHDRAW`, which the router consumes; `WITHDRAW` also closes the
  node's connection.

---

## 4. Broadcast (`dst: "broadcast"`)

At the router where it enters from a node (`handle_message`):

1. `trace_id` must be a UUID. A `trace_id` seen in the last 30 s is dropped (`BroadcastCache`).
   Then its largest frame, as a local node would get it, is measured: over 128 KiB it goes
   nowhere, and its sender is answered `FRAME_TOO_LARGE` once (`broadcast_over_limit`, A-202).
2. Every local node except the sender gets it, when it passes the VPN check for a broadcast
   (§8.2, `vpn_allows_broadcast_between`) and, if `meta.target` is set, its name matches it
   (`pattern_match`: exact, or `*` wildcards).
3. `ttl >= 2`: a copy to every sibling router (`broadcast_to_peers`).
4. `ttl >= 3`: toward the WAN. The gateway sends it to every WAN peer; another router sends it to
   the gateway sibling (`forward_broadcast_to_wan`), a hop that takes one off, and the gateway
   sends a sibling's copy on to the WAN only with `ttl >= 3` left. So from a router that is not
   the gateway a broadcast needs `ttl >= 4` to cross the WAN; with 3 it reaches its hive's nodes
   and no other hive, and its sender is not told (§10).

A sibling delivers it to its own nodes and, with `ttl >= 3`, sends it toward the WAN as in step 4,
unless the gateway sibling handed it over: the gateway sent it toward the WAN itself, so it goes
back to no router. Every router checks a copy that comes over IRP against the same cache, so one it
has seen in the last 30 s, from one of its own nodes, from another sibling or from the WAN, goes no
further there (`handle_peer_message`, since 0.1.132, A-208). A gateway that receives it from the
WAN checks the same cache, delivers it to its nodes, and passes it to its siblings (`ttl >= 2`) and
to every WAN peer but the one it came from (`ttl >= 3`). `meta.target` is matched by every router
against its own nodes.

**Over the WAN, never back where it came from** (split horizon, A-272, since 0.1.135). The peer a
broadcast came from has it already, so the hub hands a spoke's broadcast to every other spoke, and
a spoke, whose one WAN peer is the hub, hands a broadcast from the hub to no hive
(`broadcast_to_wan`). A spoke's node's broadcast thus crosses its spoke's link once, then each other
spoke's link once; the hub's node's crosses each spoke's link once. Until 0.1.135 every router sent
it to every WAN peer: each spoke sent each broadcast of the hub back to it, and the hub sent a
spoke's back to that spoke, where the source check dropped it as `foreign_source` (§2): a frame
wasted per spoke and per broadcast. Most of what that counter and its line showed on 8.x were these
echoes, which hid a real drop. Over IRP, likewise, a router that is not the gateway no longer hands
a copy the gateway handed it back to the gateway (§10).

A link whose queue is at the senders' bound (§1) skips the broadcast, and every other link gets it.
The router it entered answers its sender `LINK_BUSY` once when any link it handed it to was full, a
local node's, a sibling router's or a WAN peer's; a router it reached over IRP or the WAN skips its
own full links and answers nothing (`answer_where_it_arrived`, A-222, since 0.1.129). On a router
that is not the gateway, a broadcast with `ttl >= 3` that cannot leave for the WAN at all, with no
gateway sibling or no link to it, is answered `GATEWAY_UNAVAILABLE` instead, once, by the router it
entered (`forward_broadcast_to_wan` gives its reason to `handle_message`); a sibling it reached
answers nothing for it either (A-246, since 0.1.132).

---

## 5. Resolve (`dst: null`)

The system step comes first; when it names a target, the user policy is not consulted
(`resolve_target_with_identity`).

1. **No `meta.src_ilk`** (absent or blank): the target is the hive's identity frontdesk. This is
   decided before anything is read (`route_to_frontdesk(None, false)`).
2. **Otherwise** the router reads `/jsr-identity-<hive>`. When it can:
   - an `src_ilk` with an alias (an ILK merged into another; an alias has no end) is replaced by
     its canonical ILK in the copy the
     policy sees (`canonicalize_src_ilk_and_status`); the delivered message keeps the original;
   - an ILK whose `registration_status` is `temporary` or `registering` goes to the frontdesk
     (`apply_identity_pre_resolve`).

   An `src_ilk` that is not `ilk:<uuid>`, or that the region does not list as active, is not sent to
   the frontdesk: it goes to the user policy. When the region cannot be read, the user policy runs
   without the identity data (§7.3).
3. **The user policy** (§7) gives the target. No user policy loaded, or an evaluation error:
   `UNREACHABLE OPA_ERROR`. No target: `UNREACHABLE OPA_NO_TARGET`.
4. The target is resolved like a unicast name, `@*` included (§3.2, §3.3), and checked against the
   sender's VPN.

- The frontdesk name is `government.identity_frontdesk` of `hive.yaml`, with `@<hive>` appended when
  missing; default `SY.frontdesk.gov@<hive>` (`RouterConfig::load_from_env`). The decision to send
  there is system policy (§6.1); the name is router configuration.
- When the target is on another router or hive, the message is forwarded with `dst` still `null`.
  The next router runs steps 1–4 again with its own identity region, policy and frontdesk name
  (`handle_peer_message`, `handle_wan_message`).

**One message that names its node goes to the frontdesk too:** what a person the frontdesk is
registering writes by their channel
([registration-by-capability-v1](../registration-by-capability-v1.md) §3).

- **Which:** a unicast message to a name, that an IO node sends (its router-stamped `src_l2_name`,
  §2, is an `IO.` name), with a `meta.src_ilk`, that is no notice of its channel
  (`meta.context.io.notice` with a `kind`), and whose writer's status is `registering`
  (`frontdesk_for_a_registering_writer`). The decision is the system policy's (§6.1); the router
  gathers its facts.
- **Asked once,** by the router that takes the message from its node (`handle_message`), with its own
  hive's identity region. It writes the frontdesk's name as the message's `dst`, notes
  `act: ["registering"]` in the trace, and logs `router sent a registering person's message to the
  frontdesk`. From there the message travels as any unicast: no other router asks again.
- **The read is of one ILK** (`read_registration_status`, `IdentityRegionReader::registration_status_of`):
  the entry, an alias followed, read in place under the region's seqlock, with no copy of the region
  and no line for each message. Every ten minutes, while there are reads, one line says how many and
  their mean and longest time in microseconds (`router read the registration status of who writes by
  a channel`). Identity is read for no other message that names its node.
- **When the region cannot be read,** or lists no such active ILK, the message is delivered as
  addressed; a warning says so at most every ten minutes.
- A message any other node sends with a person's ILK on it (an AI node's request, SY.cognition's or
  SY.storage's answer) is never taken: the rule holds only for what a channel's node delivers.

---

## 6. The system policy

### 6.1 What it is

`policy/system.rego` (package `fluxbee.system`) has two entry points. Each is compiled to its own
wasm and baked into the router binary with `include_bytes!` (`src/router/system_policy.rs`):

| Entry point | Wasm | Input | Answers |
| --- | --- | --- | --- |
| `fluxbee/system/allow` | `policy/system.wasm` | `{action, src_l2_name, hive_id}` | may this origin perform this protected action here |
| `fluxbee/system/frontdesk_route` | `policy/system_route.wasm` | `{src_ilk_present, registration_status, dst_present, from_channel, notice}` (`RouteFacts`) | send this message to the frontdesk (§5) |

- **Not editable at run time.** No region and no endpoint reaches it. It changes only by editing the
  Rego, compiling both wasms (`UPDATE_SYSTEM_WASM=1 go test -run
  TestTheBakedSystemPolicyIsTheRegoCompiled .` in `go/sy-opa-rules`, or `sy-opa-rules
  compile-file` on Linux), committing the three files and shipping a new router. CI compiles the
  Rego again and compares both wasms byte for byte (FINDINGS A-179).
- **Fail closed.** `Router::run` calls `ensure_system_policy_loaded()`, which evaluates a probe on
  both wasms; if either fails, the router does not start. There is no Rust fallback table. At run
  time a lock or evaluation error denies (`authorize_system`) or does not force the frontdesk
  (`route_to_frontdesk`).

### 6.2 Protected actions and who may send them

The gate covers system messages (`meta.type` compared without case, `is_system_kind`) whose
`meta.msg` is one of the 35 `PROTECTED_SYSTEM_ACTIONS`. The input is that verb, the router-stamped
`src_l2_name` (§2) and the hive of the router doing the delivery.

| Rule in `system.rego` | Actions | Allowed origin |
| --- | --- | --- |
| (1) | `EDGE_OPEN_URL`, `EDGE_CLOSE_URL`, `EDGE_LIST_URLS`, `EDGE_PUBLISH_BLOB`, `EDGE_UNPUBLISH_BLOB`, `EDGE_TLS_STATUS`, `EDGE_TLS_RELOAD`, `EDGE_ACME_CHALLENGE`, `EDGE_WEB_ROUTES` | `SY.admin@motherbee` |
| (1), SY.web | `IO_WEB_EXPOSURES`, `IO_WEB_ACCESS_LINK` (`web_service_actions`, [io-web-v2-stage-2-1](../io-web-v2-stage-2-1.md) §5.8; the messages keep their protocol names) | `SY.admin@motherbee` |
| (2) | `CONFIG_GET`, `CONFIG_SET`, `SYSTEM_UPDATE`, `SYSTEM_SYNC_HINT`, `CONFIG_CHANGED` | `SY.admin@motherbee` |
| (3) mutations | `SPAWN_NODE`, `KILL_NODE`, `START_NODE`, `RESTART_NODE`, `REMOVE_NODE_INSTANCE`, `NODE_CONFIG_SET`, `SYSTEM_CORE_ROLLBACK`, `ADD_HIVE_FINALIZE`, `REMOVE_HIVE_CLEANUP`, `SYSTEM_EGRESS_ROUTE` | `SY.orchestrator@motherbee`; `ADD_HIVE_FINALIZE`, `REMOVE_HIVE_CLEANUP` and `SYSTEM_EGRESS_ROUTE` never on the motherbee itself |
| (3) reads | `NODE_CONFIG_GET`, `NODE_STATE_GET`, `NODE_STATUS_GET`, `NODE_HELP` (a node's self-description, [agent-tools-v1](../agent-tools-v1.md) §3.3), `LIST_NODES`, `GET_VERSIONS`, `GET_RUNTIMES`, `GET_RUNTIME` | `SY.orchestrator@motherbee`, `SY.orchestrator@<this hive>` |
| (4) | every protected action outside (1) and (2): the (3) lists and `INVENTORY_REQUEST`; never `ADD_HIVE_FINALIZE`, `REMOVE_HIVE_CLEANUP` or `SYSTEM_EGRESS_ROUTE` on the motherbee | `SY.admin@<this hive>` |
| (5) | `NODE_STATUS_GET` | `SY.vault@<this hive>` |
| (6) | `WAN_REACHABILITY_VOUCH`: not a message, the router asks it before it accepts a hub's reachability advertisement | `RT.gateway@motherbee` |

- In short: node lifecycle verbs (SPAWN, KILL, …) come from the motherbee's orchestrator or from the
  admin of the same hive, and the node reads also from the same hive's orchestrator;
  `SYSTEM_UPDATE`, `SYSTEM_SYNC_HINT`, `CONFIG_*`, the edge commands and SY.web's come only from
  `SY.admin@motherbee`.
- Rule (3) has a direction (FINDINGS A-20, [control-path-hardening-v1.md](../control-path-hardening-v1.md)
  §3). Every orchestrator message that crosses hives goes from the motherbee to a spoke, and the
  watchdog acts locally, so a spoke's orchestrator, the DMZ ingress's included, commands no hive,
  not even its own. `ADD_HIVE_FINALIZE` and `REMOVE_HIVE_CLEANUP` run only on the hive being added
  or removed: on the motherbee they would restart or stop the core. `SYSTEM_EGRESS_ROUTE` puts a
  worker behind the egress, or takes it back ([edge-egress-nat-spec](../edge-egress-nat-spec.md)
  §15), and Fluxbee never rewrites the motherbee's route (PB-8). So neither rule (3) nor rule (4)
  admits these there, from anyone, and its orchestrator refuses them too
  (`SPOKE_ONLY_SYSTEM_ACTIONS` in `src/bin/sy_orchestrator.rs`); a spoke that is no worker refuses
  `SYSTEM_EGRESS_ROUTE` itself (`NOT_A_WORKER`).
- The origin is split at the first `@` after trimming. The role must match exactly, so
  `SY.orchestrator.relay@h` is not `SY.orchestrator`; an empty name, or one without `@`, matches
  nothing.
- Nobody else is allowed. Since A-68, SY.wf-rules and the test name `WF.orch.diag` have no grant of
  their own; WF nodes are launched through SY.admin (rule (4) comment in `system.rego`). The tests
  in `src/router/system_policy.rs` load the baked wasm and pin this table.

### 6.3 Where the gate runs

- At the final local delivery, on the destination's router, on every path: from a local node, over
  IRP, over the WAN, and for tap copies (`prepare_local_delivery`, called by `deliver_locally` and
  `serialize_for_local_delivery`). A forbidden message crosses routers and hives and is dropped at
  the end.
- A denied message is dropped with the warning `router dropped protected SYSTEM action from
  unauthorized origin`. The sender gets nothing back.
- A sender known only through a hub's reachability advertisement (`via_hub`) is denied every
  protected action without evaluating the policy. So is a tap copy (`meta.via_tap`, §8.3): it
  keeps the original sender's name, but goes to the tap's target, which that sender never
  addressed.
- Other system verbs and every other kind pass the gate.
- Nodes add their own checks: SY.config.routes takes route, VPN and tap changes only from
  `SY.admin@motherbee` (`is_primary_admin_origin`); SY.opa.rules takes `CONFIG_CHANGED` only from
  `SY.admin@motherbee` (`handleMessage`).

### 6.4 Frozen markers in the route table

SY.config.routes appends two entries to the routes it writes: `SY.orchestrator@*` (GLOB) and
`SY.admin@<hive>` (EXACT), flagged `FLAG_ACTIVE | FLAG_FROZEN` (`frozen_system_authority_routes`).
The router drops `FLAG_FROZEN` entries when it loads routes (`refresh_config`), so they never route;
they only show part of the rule set in the region. They take 2 of the 256 route slots.

---

## 7. The user policy

### 7.1 Model

- **One policy for every hive.** The motherbee's SY.opa.rules compiles it and publishes the wasm;
  every hive's SY.opa.rules installs it into its own `/jsr-opa-<hive>`, where that hive's routers
  load it. The transport is described in [opa-distribution.md](../opa-distribution.md).
- **Package `router`, entry point `router/target`.** It is the default of SY.admin's `entrypoint`
  field (`handle_opa_http`) and of SY.opa.rules (`defaultEntrypoint`); the region records the one in
  use.
- **Selection only.** It runs only for Resolve, after the system step (§5). It cannot grant a
  protected action.
- **Build.** The OPA Go compiler v0.68.0 turns the rego into wasm (`compileRego`,
  `go/sy-opa-rules/main.go`), at most 4 MiB. The router runs it with wasmtime (`OpaResolver`,
  `src/opa.rs`). Builtins that the wasm leaves to the host are implemented in `eval_builtin`; any
  other one records `builtin not implemented: <name>`.

### 7.2 Input

`build_opa_input` (`src/opa.rs`):

```json
{
  "routing": { "src": "<sender uuid>", "src_l2_name": "IO.wapp.main@worker1" },
  "action": "<meta.msg, or empty>",
  "meta": { "type": "user", "src_ilk": "ilk:<uuid>", "thread_id": "…", "context": { } }
}
```

- `meta` is the message's whole `meta` as serialized; fields not set are absent. The payload is
  never included.
- `routing.src_l2_name` is the stamped name (§2). On a router that got the message from another hive
  it is the canonical `role@<that hive>`.
- `meta.src_ilk` is the canonical, lowercase `ilk:<uuid>` when the identity region was read and the
  value parses as `ilk:<uuid>` (§5); otherwise it is what the sender wrote.

### 7.3 Data

Each Resolve reads the identity region and passes it as `data` (`build_dynamic_identity_opa_data`,
`inject_identity_data` in `src/router/mod.rs`):

```json
{
  "identity": {
    "ilk:<uuid>": {
      "tenant_id": "tnt:<uuid>",
      "ilk_type": "human | agent | system | legal_entity | unknown",
      "registration_status": "temporary | registering | partial | complete",
      "handler_node": "AI.sales@worker1",
      "role_hash": "<64 hex> or null",
      "skill_hashes": ["<64 hex>"],
      "handbook_hashes": ["<64 hex>"],
      "personality_hash": "<64 hex> or null"
    }
  },
  "identity_aliases": { "ilk:<old>": "ilk:<canonical>" }
}
```

- Only active ILKs are listed, and every alias: an alias has no end.
- `handler_node` is the node that serves the ILK (its `node_name`), `""` when none.
- An `ilk_type` byte out of range reads `"unknown"`, never `system`.
- **`tenant_id` is the tenant the ILK is charged to: a cost center, not a permission.** Do not allow
  or deny anything by it ([ilk-tenant-model-v1.md](../ilk-tenant-model-v1.md) §2.3 and its OPA
  note).
- There is no `tenant_ilk`, `type`, `human_subtype` or `capabilities` field.
- The router also loads `/var/lib/fluxbee/opa/current/data.json` as static data when it exists
  (`opa_data_bundle_path`); the identity data is merged over it. Nothing in the repository writes
  that file. When the identity region cannot be read, only that static data remains.

### 7.4 Output

The first string in the result is the target (`extract_target`). `null`, undefined or a non-string
means no target. A target can be any name the FIB understands, `name@*` included.

### 7.5 Example

```rego
package router

import rego.v1

default target := null

# The sender as this hive's SY.identity knows it. Undefined when the ILK is not in the
# region, and then the rules that use it do not match.
sender := data.identity[input.meta.src_ilk]

# One rule; the alternatives are tried top to bottom through `else`.
target := "AI.support.vip@motherbee" if {
    sender.ilk_type == "human"
    input.meta.context.tier == "vip"
} else := "AI.sales@worker1" if {
    startswith(input.routing.src_l2_name, "IO.wapp.")
} else := "AI.support@*" if {
    sender.registration_status == "complete"
}
```

- The same wasm runs on every hive. To branch by hive, use `input.routing.src_l2_name`.
- A message with no `src_ilk`, or a `temporary` or `registering` one, never reaches this policy (§5).
- Two rules for `target` that give different values are a conflict: the compiled wasm stops with a
  runtime error (`var assignment conflict`, OPA v0.68 `internal/compiler/wasm`) and the sender gets
  `UNREACHABLE OPA_ERROR`. Keep the alternatives in one `else` chain.

### 7.6 Writing and reading it: SY.admin

| HTTP | What it does |
| --- | --- |
| `POST /opa/policy` `{rego, entrypoint?, version?}` | compile on the motherbee, apply there, publish, tell every hive |
| `POST /opa/policy/compile` | compile and stage on the motherbee; nothing runs it yet |
| `POST /opa/policy/check` | compile only, to validate: no version, SY.opa.rules stages nothing and applies nothing |
| `POST /opa/policy/apply` `{version}` | apply the staged policy; `version` is required and must be the staged one |
| `POST /opa/policy/rollback` | make the backup current again and publish it |
| `POST /opa/policy/clear` | remove current, staged and backup on every hive; the routers unload it; there is no rollback of a clear |
| `GET /opa/policy?hive=…`, `GET /hives/{hive}/opa/policy` | version, hash, entrypoint; the rego only on the motherbee |
| `GET /opa/status?hive=…`, `GET /hives/{hive}/opa/status` | what the hive runs, what was published to it, each router's loaded version and status, `in_sync` |

- `src/bin/sy_admin.rs`: `handle_opa_http`, `handle_opa_query`; SY.opa.rules: `handleOpaAction`,
  `statusView`. The internal actions are `opa_compile_apply`, `opa_compile`, `opa_check`,
  `opa_apply`, `opa_rollback`, `opa_clear`, `opa_get_policy`, `opa_get_status`.
- A write that names a hive other than `motherbee` gets 400 `INVALID_REQUEST`. Without `hive`, the
  GETs ask every hive.
- Compile and compile + apply take the next number from `/var/lib/fluxbee/opa-version.txt`, or a
  `version` you pass, which must be greater (`next_opa_version`). A check takes none: its answer
  is matched on a `check_id` it echoes (`send_opa_check`).
- A write that changed the policy reports the hives that run it and the ones still pending
  (`build_opa_rollout_response`).

### 7.7 How a router picks it up

- **OPA_RELOAD.** After writing the region, SY.opa.rules broadcasts `OPA_RELOAD {version, hash}`
  with `ttl: 2`. The router loads from the region only if `hash` equals the region's wasm hash; a
  missing or different hash is refused (`apply_opa_reload`). It passes the notice to its siblings.
- **Heartbeat.** Every 5 s the router compares the region's `policy_version` with the one it holds:
  different, with status ok, it loads; version 0 with no wasm, it unloads; loading or error, it
  waits (`maybe_refresh_opa_from_shm`).
- A load that fails keeps the previous policy and sets the status to error (`OpaResolver::reload`).
- Each router writes `opa_policy_version` and `opa_load_status` into its own region;
  `GET /hives/{hive}/opa/status` lists them under `routers` (`listRouterStatuses`).

---

## 8. SY.config.routes: routes, VPNs and taps

### 8.1 Where they live and how they reach the router

- **One per hive.** `SY.config.routes@<hive>` runs on every role (`config/hive.yaml`). It keeps the
  hive's rules in `/etc/fluxbee/sy-config-routes.yaml` (`{version, updated_at, routes, vpns, taps}`)
  and writes them into `/jsr-config-<hive>` at start and after each change (`apply_config`).
- **One change, one version.** It writes the routes plus the two frozen markers, then the VPN rules,
  then the taps. Only the tap write bumps the region's `config_version`, so a router sees the three
  together.
- **The routers of the hive** re-read the region on every frame from one of their nodes and on
  their 5 s heartbeat. When `config_version` changed, they replace routes, VPN rules and taps,
  reassign the VPN of their connected nodes and rebuild the FIB (`refresh_config`).
- **Other hives** get them in the gateway's LSA: every 10 s (`lsa_broadcast_loop`) and when a node of
  the gateway router connects or leaves (`broadcast_lsa_direct`).
- **Who changes them.**
  - SY.admin, with `meta.type: "admin"` and the action in `meta.action`. Changes are accepted only
    from `SY.admin@motherbee`, others get `FORBIDDEN` (`is_primary_admin_origin`); the lists are open.
  - `CONFIG_SET` (schema `sy_config_routes_v2`, `apply_mode: replace`, sections `routes`, `vpns`,
    `taps`), a protected action: `SY.admin@motherbee` only.
  - SY.config.routes no longer acts on `CONFIG_CHANGED`.

All endpoints are per hive. The top-level `/routes` and `/vpns` are gone (commit `aa206ac`, shipped
as 0.1.50 per `lab/DEPLOYMENTS.md`).

| Action | HTTP | Body or parameters |
| --- | --- | --- |
| `list_routes` | `GET /hives/{hive}/routes` | |
| `add_route` | `POST /hives/{hive}/routes` | `{prefix, action, match_kind?, next_hop_hive?, metric?, priority?}` |
| `delete_route` | `DELETE /hives/{hive}/routes/{prefix}` | the prefix, percent-decoded |
| `list_vpns` | `GET /hives/{hive}/vpns` | |
| `add_vpn` | `POST /hives/{hive}/vpns` | `{pattern, vpn_id, match_kind?, priority?}` |
| `delete_vpn` | `DELETE /hives/{hive}/vpns/{pattern}` | |
| `list_taps` | `GET /hives/{hive}/taps` | |
| `add_tap` | `POST /hives/{hive}/taps` | `{match_src, match_dst, target, mode?, enabled?}` |
| `delete_tap` | `DELETE /hives/{hive}/taps?match_src=…&match_dst=…&target=…` | |

**Defaults and checks** (`src/bin/sy_config_routes.rs`):

- `match_kind` `PREFIX`, `priority` 100, `metric` 0; tap `mode` `best_effort` (the only one) and
  `enabled` true.
- `match_kind` must be exactly `EXACT`, `PREFIX` or `GLOB`, and `action` exactly `FORWARD` or
  `DROP` (case matters).
- Errors: `DUPLICATE_PREFIX`, `DUPLICATE_PATTERN`, `DUPLICATE_TAP`, `NOT_FOUND`, `FORBIDDEN`,
  `UNKNOWN_ACTION`.
- An entry with another `match_kind`, `action` or `mode`, or one that goes past the slots, gets no
  answer: SY.config.routes adds it to its in-memory list, the region write fails, and every later
  change fails too until that entry is deleted or the node restarts. The YAML and the region keep
  the last good state.
- Limits: 256 routes in the region, the 2 markers included; 256 VPN rules; 256 taps. In the region,
  prefixes, patterns and tap names keep their first 256 bytes, `next_hop_hive` its first 32.

### 8.2 VPNs

**Assignment** (`assign_vpn`), when a node connects and whenever `config_version` changes
(`reassign_vpns`):

- names starting with `SY.` or `RT.` are in VPN 0, always;
- any other name takes the `vpn_id` of the first matching rule, rules sorted by `priority`
  ascending (equal priorities keep their order in the file), matched by their `match_kind` (§3.2);
- no match, or no config region: VPN 0.

Only the hive's own rules count. Rules of other hives travel in the LSA, but no router uses them to
assign. A node of another hive carries the `vpn_id` its own hive gave it, read from the LSA. To put
nodes of two hives in one VPN, load the same rule on both. A changed VPN is written to the router
region (`update_node_vpn`); the node is not told, ANNOUNCE carries it only at HELLO.

**The check** (`vpn_allows_between`), at every delivery decision: UUID or name, local, sibling or
remote, tap copies. A broadcast fan-out asks `vpn_allows_broadcast_between`, the same check
without the vault notice of rule 1.

1. If either end is `SY.edge`, only the edge rules apply: the edge commands of §6.2 rule (1) from
   `SY.admin@motherbee` and their `*_RESPONSE` back to it (`EDGE_SERVICE_COMMANDS`,
   `EDGE_SERVICE_RESPONSES`); non-system traffic between the edge and `IO.*` nodes or SY.cloud,
   Fluxbee Cloud's door, no other SY node (`edge_data_path_allowed`); `VAULT_GET`
   and `VAULT_GET_RESPONSE` with `SY.vault`; and `VAULT_SECRET_CHANGED` from
   `SY.vault@motherbee` to the edge, addressed to it, never as a broadcast (A-78,
   `edge_vault_notice_allowed`). SY.vault's broadcast names every stored key, its tenant and its
   owners, so it stays out of the DMZ; SY.vault sends the edge the notices about its own secrets
   instead ([SY.vault](../nodes/sy-vault.md#vault_secret_changed)). Nothing else.
2. A system message with `meta.scope: "global"` passes, whoever sends it.
3. If either end's name starts with `SY.` or `RT.`, it passes.
4. Otherwise the two `vpn_id`s must be equal. VPN 0 is an ordinary VPN here: a node in VPN 0 and one
   in VPN 10 do not reach each other.

### 8.3 Taps

A tap copies traffic: a unicast message from `match_src` to `match_dst` (exact names, no wildcards)
also goes, as a copy, to `target` (`fanout_taps_for_unicast`).

- Taps are evaluated only by the router where the message enters from its node (`handle_message`),
  after the primary delivery.
- `match_src` is compared with the stamped sender name. `match_dst` is compared with the name the
  router knows for a UUID destination (local, sibling or LSA), or with the name as written: a tap on
  `AI.x@motherbee` does not see a message sent to `AI.x@*`. Resolve and broadcast messages are never
  tapped.
- This hive's taps (config region) apply to any message. Another hive's, from its LSA, apply only
  to a message that hive is a party to, its sender or its destination being `<role>@<that hive>`,
  and only with a target on that hive (`lsa_tap_applies`). So a hive cannot copy traffic it does
  not already see, nor hand a copy to another hive's node: a spoke's tap on `SY.admin@motherbee` to
  `SY.vault@motherbee` copies nothing, and one on a message to its own orchestrator cannot copy it
  to another spoke's. Targets are deduplicated.
- The router evaluates taps, this hive's and the LSA's, only while this hive's config region holds
  at least one tap (`handle_message`).
- The copy is the same message with `meta.via_tap: true`, a new `trace_id` and `dst` = `target`,
  resolved like any unicast name. It keeps the original `src` and `src_l2_name`, and never triggers
  taps itself. Only the router sets the flag: on a node's own message it is cleared as the router
  takes it (§2).
- The target must pass the VPN check against the original sender (§8.2). A copy never carries a
  protected system action, whoever sent the original: the gate drops it at delivery, like a
  hub-relayed sender's (§6.3).
- Best effort: a copy that cannot go (unknown target, VPN, TTL, link down) is logged as
  `router tap copy: …` and dropped. The primary delivery does not wait for it.
- Never answered, by any router: the original's sender did not send the copy, and no request of
  its waits on the copy's `trace_id`, though the copy keeps its `src`.
  - At the router the original entered, a copy that a local node's, a sibling router's or a WAN
    peer's link does not take (no link, a full one, the copy over the frame, no TTL left) is
    logged as `router tap copy: not handed on, dropped` with the reason a message of its own would
    have got.
  - A router the copy reaches, a sibling over IRP or another hive's over the WAN (a hub that
    relays it included), answers it for no reason either: its target's link full or gone, its
    target unknown, no TTL left, no link on (`tap_copy_not_answered`, in `send_unreachable_to` and
    `send_ttl_exceeded_to`). It logs `router tap copy: not handed on here, dropped without an
    answer` with the reason the answer would have had, the copy's `trace_id` and the count since
    start (`unanswered_total`), at most once every 30 s.
  - Until 0.1.129 a copy that could not go was answered under its `trace_id`: by the router the
    original entered for a copy for another hive, and by any router the copy reached, whose answer
    the original's router relayed to its sender (A-209). With the link bound (§1), a hung tap
    target on another router would have had every tapped message's sender hear `LINK_BUSY`.
- A target observes; it does not take part. An AI node that gets a copy runs no handler for it
  and answers nothing, which would go to the original sender (the AI SDK's `run_handler`, FINDINGS
  A-248). Its journal counts the copies in `tap_copies_ignored`, in the `ai runtime metrics` line;
  each copy's own line is at debug.

---

## 9. What the router adds at delivery

- **Memory package.** To a message delivered to an `AI.*` node, with a `meta.thread_id` and a kind
  other than `system`, `admin` or `query_response`, the router attaches the package that
  `/jsr-memory-<hive>` holds for that thread and that node, if any (`package_for`). A package the
  sender set is removed on every delivery (`prepare_local_delivery`). See
  [router-stream-v1.md](../router-stream-v1.md) §6.2 and [cognition.md](cognition.md).
- **Stream copies.** The router a message enters by copies it, without waiting, to its stream
  `RT.<router>.stream@<hive>`: every kind except `system`, `admin` and `query_response` as
  `storage.turns` (`turn_copy`); a turn with a `thread_id` that a local `AI.*` node sends or
  receives, other than a tap copy or a broadcast, as `cognition.turns` (`cognition_copy`); one it
  receives only once its link has taken it (A-221, since 0.1.129). Nodes add records with
  `STREAM_APPEND`, which the router consumes. See
  [router-stream-v1.md](../router-stream-v1.md) §2 and §7.

---

## 10. Known limits

The several-routers mode is not supported (§1): nothing starts a second router in a hive, and no
gate runs one. With one router per hive nothing in this section applies. The defects listed first
were fixed in 0.1.132 on the operator's call (2026-11-10); the rest are known limits, not
scheduled to be fixed.

Fixed in 0.1.132:

- **A router that is not the gateway no longer wedges** when it hands a sibling's frame on toward
  another hive, or a broadcast toward the WAN (A-208). `handle_peer_message` held the sibling
  table while `send_to_peer_router` locked it again, through `forward_to_hive` or
  `forward_broadcast_to_wan`: the task waited for itself for good, with the router's nodes held
  too, and the router stopped routing at the first broadcast with a `ttl` of 3 or more a sibling
  handed it. It now takes the link of the sibling the frame came from once, and holds no guard of
  the table while it hands the frame on.
- **A frame a sibling hands over for a node of a third sibling is answered back to that sibling**
  (A-247): its `TTL_EXCEEDED`, and the `UNREACHABLE` of a hand-over that did not go
  (`PEER_UNAVAILABLE`, `LINK_BUSY`), by name or resolved. Until then they went to the third
  sibling, which dropped them, or, with no link to it, nowhere: the sender waited out its own
  timeout.
- **A broadcast is answered once, by the router it entered** (A-246): `GATEWAY_UNAVAILABLE` when
  it cannot leave for the WAN at all, else `LINK_BUSY` when a link was full (§4). Until then
  `forward_broadcast_to_wan` answered `GATEWAY_UNAVAILABLE` itself: a sender whose broadcast also
  met a full link heard twice, every sibling the broadcast reached with no gateway sibling of its
  own answered it too, and one whose gateway sibling had no link went unanswered.
- **A broadcast reaches each router's nodes once** (A-208): a copy that comes over IRP is checked
  against the broadcast cache, as one from a node or from the WAN is (§4). Until then a router
  delivered every copy that reached it, and the gateway, which gets a broadcast from the router it
  entered and again from each sibling that sends it on toward the WAN, delivered it and sent it to
  the WAN once per copy. Those copies still travel to the gateway, which drops them (Known limits,
  below); since 0.1.135 a sibling no longer sends one the gateway handed it back to the gateway
  (A-272, §4).
- **Two links from one sibling at once register it once** (A-208): the check and the entry take
  one guard, as on the side that dials.

Known limits:

- **Errors from the WAN never reach a sibling router's node.** An `UNREACHABLE` or `TTL_EXCEEDED`
  that comes back over the WAN goes to a node of the gateway router, or, from the hub, on toward
  another spoke (§3.6): `handle_wan_message` never looks among its siblings' nodes, so an error for
  a node of a sibling router is dropped.
- **Hub-vouched nodes need the gateway.** Only the gateway holds the reachability table, so a node
  vouched for by the hub cannot reach a node on a sibling router (`remote_source_from_gateway`
  comment), nor can a sibling resolve it.
- **A broadcast that enters a router that is not the gateway needs `ttl >= 4` to cross the WAN,
  and reaches the gateway more than once.** Its hand-over to the gateway sibling takes a hop, and
  the gateway sends a sibling's copy on to the WAN only with `ttl >= 3` left (§4): with `ttl` 3 it
  reaches the nodes of its hive's routers and no other hive, and its sender is not told, since its
  router handed it to the gateway, and the gateway answers nothing for a copy a sibling hands it
  (A-246). The gateway gets it twice from the router it entered (as a sibling, step 3, and toward
  the WAN, step 4), and once more from each other sibling, which sends its own copy on toward the
  WAN; it takes the first, and its cache drops the others. Another sibling's copy is one hop
  shorter, so when it comes first the broadcast leaves for the WAN with one hop less, and with
  `ttl` 4 not at all. The SDKs send 16.

---

## 11. Where to look

| Symptom | Look at |
| --- | --- |
| `NODE_NOT_FOUND` for a name | the full `role@hive`; the node connected (`GET /hives/{hive}/nodes`); its hive in the LSA and not stale; a `@*` destination |
| `VPN_BLOCKED` | `GET /hives/{hive}/vpns` on both hives; the `vpn_id` in the node's ANNOUNCE; the edge rules |
| A message vanished | a `DROP` route on a hive the message passed, or on its destination's hive (`GET /hives/{hive}/routes`; another hive's routes apply to its own names and to `name@*`, §3.2); the router log lines in §3.7 and §6.3 |
| `dst: null` lands on the frontdesk | `meta.src_ilk` absent, or the ILK `temporary` or `registering` (§5) |
| A person's message lands on the frontdesk, not on the node their IO names | the person is `registering` (§5); the message's trace has the router's entry with `registering` |
| `OPA_ERROR` | `GET /hives/{hive}/opa/status` (no policy, or a router in error); the router log `opa resolve failed` |
| `OPA_NO_TARGET` | the policy gave no string; `data.identity` lacks the sender (§7.3) |
| `LINK_BUSY` | the router's line `router did not queue frames for a link whose queue is full (LINK_BUSY)`: which link (`link`, `peer`), its depth, how often; then that node or hive: is it alive and reading (§1) |
| A protected verb did nothing | the sender's stamped name against §6.2 |
| No tap copy | exact names, the destination as written, the VPN, the log `router tap copy:`; another hive's tap copies only messages to or from that hive, to its own nodes; a protected system action is never copied (§8.3) |
| A node of another hive is unknown here | its name must be `<role>@<its hive>`; the log `lsa nodes dropped` (§2) |
| A message from another hive vanished | its sender must be a node of the peer it came from, or one the hub relays; the log `router dropped a WAN frame` (§2) |
| `NODE_NOT_FOUND` for a node's UUID | two hives list that UUID: the logs `router refused a UUID that several hives list` and `lsa nodes with a UUID already taken` (§2, §3.1) |
