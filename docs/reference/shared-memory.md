# Shared memory: reference

**Status:** the code on 2026-10-17 (0.1.79).
**Audience:** router and node developers who read or write a region, or change a layout.

This page describes the shared-memory regions as the code builds them: names, writers, readers,
layouts, the seqlock, and what happens on restart. Every statement names the code that backs it.
`docs/history/03-shm.md` and `docs/history/06-regiones.md` (Spanish) are older and partly wrong (versions, sizes,
fields); where they disagree with this page, the code and this page win.

Main sources: `src/shm/mod.rs` (layouts, writers, readers), `src/router/mod.rs` (how the router
uses them), `go/sy-opa-rules/main.go` and `distribution.go` (the OPA writer),
`crates/fluxbee_sdk/src/identity.rs` and `go/fluxbee-go-sdk/identity_shm.go` (identity readers),
`src/bin/sy_identity.rs`, `src/bin/sy_cognition.rs`, `src/bin/sy_config_routes.rs` (writers). How
the router uses routes, VPNs and taps is in [routing-and-policy.md](routing-and-policy.md).

---

## 1. The regions

| Region | POSIX name | One per | Writer | Readers |
| --- | --- | --- | --- | --- |
| Router | `/jsr-<router uuid>` | router | that router | sibling routers; SY.orchestrator; SY.opa.rules |
| Config | `/jsr-config-<hive>` | hive | SY.config.routes | the hive's routers; SY.orchestrator |
| LSA | `/jsr-lsa-<hive>` | hive | the hive's gateway router | the hive's routers; SY.admin; SY.orchestrator |
| OPA | `/jsr-opa-<hive>` | hive | SY.opa.rules (Go) | the hive's routers |
| Identity | `/jsr-identity-<hive>` | hive with SY.identity | SY.identity | the router; nodes through the Rust and Go SDKs |
| Memory | `/jsr-memory-<hive>` | hive with SY.cognition | SY.cognition | the hive's routers; SY.cognition |

The release lists SY.identity and SY.cognition for the motherbee and worker roles only
(`src/release_settings.rs`), so ingress and egress hives have no identity and no memory region.

| Region | Magic | Version | Size |
| --- | --- | --- | --- |
| Router | `0x4A535352` "JSSR" (`SHM_MAGIC`) | `SHM_VERSION` 2 | 336,128 B |
| Config | `0x4A534343` "JSCC" (`CONFIG_MAGIC`) | `CONFIG_VERSION` 2 | 370,944 B |
| LSA | `0x4A534C41` "JSLA" (`LSA_MAGIC`) | `LSA_VERSION` 3 | 672,000 B |
| OPA | `0x4A534F50` "JSOP" (`OPA_MAGIC`) | `OPA_VERSION` 1 | 4,194,496 B (192 + 4 MiB) |
| Identity | `0x4A534944` "JSID" (`IDENTITY_MAGIC`) | `IDENTITY_VERSION` 10 | by limits; 35,750,080 B with SY.identity's defaults |
| Memory | `0x4A534D4D` "JSMM" (`MEMORY_MAGIC`) | `MEMORY_VERSION` 1 | 4,194,496 B (192 + 4 MiB) |

Sizes follow from the `#[repr(C)]` structs and the `layout_*` functions, which start every section
on a 64-byte boundary (`REGION_ALIGNMENT`). The identity struct sizes are asserted in code
(`const _: () = { assert!(size_of::<…>() == …) }`).

---

## 2. Mechanics common to every region

### 2.1 Names and permissions

- POSIX shared memory (`shm_open`), visible as `/dev/shm/jsr-…`.
- A name has at most 64 bytes (`SHM_NAME_LIMIT`, `validate_name`): `/jsr-identity-` leaves 50
  bytes for the hive id, `/jsr-config-` and `/jsr-memory-` 52.
- The router region's name is `/jsr-` plus the router UUID in simple form, 32 hex digits without
  dashes (`build_shm_name`). It would be cut to 16 digits only past 64 bytes, which this prefix
  never reaches. The name is kept in `/var/lib/fluxbee/state/<router L2 name>/identity.yaml`
  (`shm.name`), so it survives restarts, and travels in the IRP HELLO (`shm_name`).
- Regions are created with mode 0600 (`open_or_create_region`; Go `opaPrivateFileMode`): a reader
  must run as the writer's user. The Rust SDK logs once when the identity region exists but cannot
  be opened (`is_permission_lookup_unavailable`).

### 2.2 Create, reuse, validate

A Rust writer opens its region with `open_or_create_region(name, len, init)`:

- a region of at least `len` bytes with a known magic and that magic's current version is
  **reused as it is**: `init` does not run, so the header keeps the values written when the region
  was created (owner UUID and PID, hive);
- a smaller one, or one with a wrong magic or version, is unlinked and created again;
- a new one is sized with `ftruncate`, zeroed and given its header.

Then `normalize_seq_header` turns an odd `seq` left by a writer that died mid-write into the next
even value and logs `recovered stale odd seqlock state on open`. SY.opa.rules does the same in Go
(`openOrCreateOpaRegion`: reuse when magic and version match, `initHeader` only on creation).

Two writers do more. SY.identity opens its region with `open_or_create_region_if`, which reuses it
only when the header records the limits SY.identity starts with, and otherwise unlinks it and
creates it again (§7). The router takes a reused region over: it empties the node table and writes
its own header values (§3).

Readers map read-only and refuse a region whose magic or version differs (`is_region_valid`,
`is_opa_region_valid`). A layout change therefore means a version bump: an old reader refuses the
new region and a new reader the old one (comment on `CONFIG_VERSION`).

### 2.3 The seqlock

Each region has one writing process and a `seq: AtomicU64` in its header; odd means a write is in
progress.

- **Writer.** `SeqlockWriteGuard` calls `seqlock_begin_write` (`fetch_add(1, Relaxed)`) when made
  and `seqlock_end_write` (`fence(Release)`, then `fetch_add(1, Relaxed)`) when dropped. Each writer
  method (`register_node`, `write_static_routes`, `update_heartbeat`, …) is one write. Go:
  `atomic.AddUint64(seq, 1)` before and after (`writeHeader`, `updateHeartbeat`, `writeStatus`).
- **Reader.** Load `seq` (Acquire); if odd, spin; `fence(Acquire)`; copy out what it needs;
  `fence(Acquire)`; load `seq` again; accept if unchanged, else retry (`read_router_snapshot` and
  the other `read_*` functions).
- **Timeout.** A reader gives up after `SEQLOCK_READ_TIMEOUT_MS` = 5 ms: the snapshot readers return
  `None` or `ShmError::SeqLockTimeout`. The Rust SDK identity reader also waits 5 ms; the Go one
  50 ms (`identitySeqlockTimeoutMs`); SY.opa.rules reads a router header with up to 100 tries 1 ms
  apart (`readRouterStatus`). So a write changes only what it must, and looks for it before it begins:
  up to 0.1.193 a whole rewrite of the identity region cleared its 52 MB under the lock, 16 ms to 0.8 s
  in which every reader failed (`write_snapshot_entries`, FINDINGS A-467).
- **`seq` is not a content counter.** Every heartbeat is a write, so `seq` moves at least every 5 s.
  For content use `config_version` (config region) or `policy_version` and `wasm_hash` (OPA
  region). SY.cognition keys its agent-ILK cache on the identity `seq` (`agent_identity_of`), so
  that cache lasts at most one heartbeat.

### 2.4 Heartbeat and staleness

- Every writer refreshes `heartbeat` (epoch ms) every 5 s: the router (`heartbeat_interval_ms`),
  SY.config.routes, SY.identity, SY.cognition and SY.opa.rules (`heartbeatLoop`). The gateway
  refreshes the LSA heartbeat with each full write, at least every 10 s (`lsa_broadcast_loop`).
- Stale means older than `HEARTBEAT_STALE_MS` = 30 s. What readers do with a stale region:
  - another router's region: ignored (`discover_peer_regions`);
  - config, LSA, OPA and memory regions, in the router: the reader opens the name again, to find a
    region recreated under it, and keeps using what it reads; a stale region is not discarded
    (`read_config_snapshot_for_routing`, `read_lsa_snapshot_for_routing`,
    `read_opa_header_for_reload`, `read_memory_snapshot_for_delivery`);
  - identity: no check; every read opens the region afresh (`open_read_only_auto`, SDK
    `open_identity_shm_reader`).
- So after a writer recreates a region, a router can go on reading the old, unlinked mapping until
  its heartbeat is 30 s old (tests `*_reader_reopens_after_shm_recreation_when_old_reader_is_stale`
  in `src/router/mod.rs`).

---

## 3. Router region `/jsr-<router uuid>`

`ShmHeader` (248 B) at 0; `NodeEntry[1024]` (328 B each) from 256 (`layout_router`).

| Header field | Meaning |
| --- | --- |
| `router_uuid`, `router_name`, `hive_id`, `is_gateway` | the router, set at creation and at every start |
| `owner_pid`, `owner_start_time` | the router process, set at creation and at every start |
| `created_at` | set at creation |
| `generation` | 1 at creation, plus 1 at every start that reuses the region |
| `seq`, `heartbeat`, `updated_at` | §2.3, §2.4 |
| `node_count`, `node_max` (1024) | active entries, capacity |
| `opa_policy_version`, `opa_load_status` | the user policy this router holds: 0 ok, 1 error, 2 loading (`update_opa_status`) |

`NodeEntry`: `uuid`, `name` (256 B) and `name_len`, `vpn_id`, `flags` (`FLAG_ACTIVE`, or
`FLAG_DELETED` once the node left), `connected_at`.

- **Writes.** `register_node` at HELLO reuses the active entry with the same UUID, else takes the
  first free slot. A full table (`SlotFull`) or a name over 256 bytes fails the HELLO.
  `unregister_node` when the connection ends leaves a `FLAG_DELETED` hole; readers skip holes and
  stop after `node_count` active entries. `update_node_vpn` when VPNs are reassigned;
  `update_opa_status` on every heartbeat and after every policy load, only when it changed.
- **Readers.**
  - Sibling routers, every 5 s: the nodes become `PeerNode` entries of their FIB, and
    `is_gateway` tells them which sibling is the gateway (`discover_peer_regions`). The router never
    reads its own region; it routes from its in-memory node table.
  - SY.orchestrator reads the gateway router's region (`load_router_snapshot`): boot readiness by
    heartbeat (≤ 30 s), whether the lifecycle nodes are connected, and the watchdog's list of
    connected `AI.*`, `WF.*` and `IO.*` nodes.
  - SY.opa.rules reads each header for `get_status` (`listRouterStatuses`, `readRouterStatus`),
    finding routers by their socket names in `/var/run/fluxbee/routers`. Its Go `RouterHeader`
    mirrors `ShmHeader`, with `routerVersion = 2`.
- **Restart.** A restarted router keeps its UUID, so it reuses its region (§2.2), and takes it
  over before it accepts a node, in one write (`RouterRegionWriter::open_or_create`, `take_over`):
  every node entry is emptied and `node_count` set to 0, as the router's in-memory table starts
  empty; the header gets the new process's PID and start time, the router's UUID, name, hive and
  `is_gateway`; `generation` goes up by 1. Nodes come back into the table as they reconnect; one
  that does not is gone for the readers above too.

---

## 4. Config region `/jsr-config-<hive>`

| Section | Entry | Offset | Count |
| --- | --- | --- | --- |
| header | `ConfigHeader` (200 B) | 0 | 1 |
| routes | `StaticRouteEntry` (320 B) | 256 | `MAX_STATIC_ROUTES` 256 |
| VPN rules | `VpnAssignment` (288 B) | 82,176 | `MAX_VPN_ASSIGNMENTS` 256 |
| taps | `TapEntry` (840 B) | 155,904 | `MAX_TAP_ENTRIES` 256 |

- **Header.** `owner_uuid` (SY.config.routes' node UUID), `owner_pid`, `owner_start_time`,
  `heartbeat`, `seq`, `static_route_count`, `vpn_assignment_count`, `tap_count`, `config_version`
  (1 at creation), `hive_id`, `created_at`, `updated_at`.
- **`StaticRouteEntry`.** `prefix` (256 B) and `prefix_len`, `match_kind` (0 EXACT, 1 PREFIX,
  2 GLOB), `action` (0 FORWARD, 1 DROP), `next_hop_hive` (32 B) and `next_hop_hive_len`, `metric`,
  `priority`, `flags` (`FLAG_ACTIVE`; `FLAG_ACTIVE | FLAG_FROZEN` for the two system markers),
  `installed_at`.
- **`VpnAssignment`.** `pattern` (256 B) and `pattern_len`, `match_kind`, `vpn_id`, `priority`,
  `flags`.
- **`TapEntry`.** `match_src`, `match_dst` and `target` (256 B each, with lengths), `mode`
  (0 = best effort, the only mode), `enabled`, `flags`, `installed_at`.

- **Writes** (`apply_config` in `src/bin/sy_config_routes.rs`), at start and after every change:
  `write_static_routes(routes + 2 markers, false)`, `write_vpn_assignments(vpns, false)`,
  `write_taps(taps, true)`. Each replaces its whole section and zeroes the unused slots; only the
  last one adds 1 to `config_version`, so a reader that acts on the version sees all three. A list
  over its section's capacity fails the write (`ValueTooLong`).
- **Readers.**
  - The hive's routers, on every frame from one of their nodes and every 5 s: they act only when
    `config_version` differs from the last one they applied; they skip `FLAG_FROZEN` routes and
    take routes and VPN rules whose `flags` are 0 or carry `FLAG_ACTIVE` (`refresh_config`,
    `assign_vpn`).
  - SY.orchestrator: which routes, VPN rules and taps name a node (`enumerate_routing_references_to`).
- **Restart.** SY.config.routes rewrites the three sections from `/etc/fluxbee/sy-config-routes.yaml`
  at start (creating the file empty if it is missing) and bumps `config_version`. While it is down
  the routers keep using the region as it is. With no region at all, a router routes without
  routes, VPN rules or taps and puts every node in VPN 0.

---

## 5. LSA region `/jsr-lsa-<hive>`

| Section | Entry | Offset | Count |
| --- | --- | --- | --- |
| header | `LsaHeader` (200 B) | 0 | 1 |
| hives | `RemoteHiveEntry` (192 B) | 256 | `MAX_REMOTE_HIVES` 16 |
| nodes | `RemoteNodeEntry` (292 B) | 3,328 | `MAX_REMOTE_NODES` 1,024 |
| routes | `RemoteRouteEntry` (320 B) | 302,336 | `MAX_REMOTE_ROUTES` 256 |
| VPN rules | `RemoteVpnEntry` (288 B) | 384,256 | `MAX_REMOTE_VPNS` 256 |
| taps | `RemoteTapEntry` (836 B) | 457,984 | `MAX_REMOTE_TAPS` 256 |

- **Header.** `gateway_uuid`, `owner_pid`, `owner_start_time`, `heartbeat`, `seq`, `hive_count`,
  `total_node_count`, `total_route_count`, `total_vpn_count`, `total_tap_count`, `created_at`,
  `updated_at`, `local_hive_id`.
- **`RemoteHiveEntry`.** `hive_id`, `router_uuid` and `router_name` of the advertising router,
  `last_lsa_seq`, `last_updated`, `flags`, and the per-hive counts.
- **Node, route, VPN and tap entries** carry the fields of the config region (nodes: `uuid`,
  `name`, `vpn_id`) without `installed_at`, plus `hive_index`, the position of their hive in the
  hive section, and `flags` = `FLAG_ACTIVE`. Route and VPN `priority` is always 0: the LSA does not
  carry it.

- **Content** (`write_lsa_state`, which rewrites the whole region each time):
  - hive entry 0 is the gateway's own hive, flagged `FLAG_ACTIVE | HIVE_FLAG_SELF`, with the nodes of
    every router of the hive (its own and its siblings'), its routes, VPN rules and taps;
  - then every hive from which an LSA was accepted, sorted by hive id, flagged `FLAG_STALE` once no
    LSA came for 40 s (`dead_interval_ms`, checked every 20 s by `lsa_stale_loop`).
- **When it is written:** at gateway start, every 10 s (`lsa_broadcast_loop`), after each accepted
  LSA (`apply_lsa_payload`), and when a hive turns stale or fresh again.
- **Limits.** 16 hive entries including the gateway's own (15 others), 1,024 nodes across all of
  them, 256 routes, 256 VPN rules, 256 taps. A write over any limit fails as a whole (`ValueTooLong`,
  logged as `lsa snapshot write failed`) and the region keeps its previous content.
- **Readers.**
  - The hive's routers, every 5 s and on every frame from a node (`refresh_lsa`). The FIB and the
    UUID lookups skip `HIVE_FLAG_SELF` and `FLAG_STALE` hives (`rebuild_fib`, `find_remote_node`);
    the tap fan-out reads the taps of every hive; nobody routes with the VPN rules in this region.
  - SY.admin (`stream_nodes_from_lsa`, `topology_hives_from_lsa`) and SY.orchestrator
    (`load_lsa_snapshot`).
- **Restart.** The gateway's in-memory LSA table starts empty, so its first write leaves only its
  own hive. The other hives come back as their LSAs arrive: each side of a WAN link sends one right
  after the handshake (`handle_wan_connection` → `broadcast_lsa`).

---

## 6. OPA region `/jsr-opa-<hive>`

`OpaHeader` (192 B) at 0; the policy wasm from 192, up to `OPA_MAX_WASM_SIZE` = 4 MiB. The Go writer
addresses fields by offset, so they are listed:

| Offset | Field | Meaning |
| --- | --- | --- |
| 0, 4 | `magic`, `version` | §1 |
| 8 | `seq` | §2.3 |
| 16 | `policy_version` | 0 = no user policy |
| 24 | `wasm_size` | bytes of wasm after the header |
| 32 | `wasm_hash` | sha256 of the wasm; all zeros when there is none |
| 64, 72 | `updated_at`, `heartbeat` | epoch ms |
| 80 | `status` | 0 ok, 1 error, 2 loading (`OPA_STATUS_*`) |
| 82, 146 | `entrypoint` (64 B), `entrypoint_len` | for example `router/target` |
| 148, 164 | `owner_uuid`, `owner_pid` | SY.opa.rules |

- **Writer:** SY.opa.rules (`writeHeader`, `writePolicy`, `go/sy-opa-rules/main.go`; the Rust
  `OpaRegionWriter` is used only by tests).
  - `writePolicy` is two writes: status loading, then header and wasm with status ok, or with no
    wasm and status error when the wasm is over 4 MiB.
  - A cleared policy is version 0, no wasm, zero hash (`clearPolicy`).
  - After writing, SY.opa.rules broadcasts `OPA_RELOAD {version, hash}` with `ttl: 2`
    (`broadcastOpaReload`).
- **Readers:** the hive's routers.
  - On `OPA_RELOAD`: they load the region's wasm if its hash equals the notice's (`apply_opa_reload`).
  - Every heartbeat: they load when `policy_version` differs from theirs and `status` is ok; unload
    on version 0, size 0, status ok; wait while loading or in error (`maybe_refresh_opa_from_shm`).
  - Each router reports what it holds in its own region (§3).
- **Restart.** SY.opa.rules writes the region from `/var/lib/fluxbee/opa/current/` at start
  (`loadCurrentPolicy`), and its sync loop rewrites it whenever the region's hash differs from the
  installed policy (`ensureRegionMatchesCurrent`, every 5 s). Routers keep the policy they loaded
  while SY.opa.rules is down; a restarted router loads it from the region on its first heartbeat.

---

## 7. Identity region `/jsr-identity-<hive>`

Sections follow the header in this order, each on a 64-byte boundary (`layout_identity`):

| Section | Entry | Count | Offset with the defaults |
| --- | --- | --- | --- |
| header | `IdentityHeader` (176 B) | 1 | 0 |
| tenants | `TenantEntry` (320 B) | `max_tenants` | 192 |
| ILKs | `IlkEntry` (1,184 B) | `max_ilks` | 327,872 |
| channels (ICH) | `IchEntry` (208 B) | `max_ichs` = `max_ilks` | 10,027,200 |
| identifiers | `IdentifierEntry` (344 B) | `identifier_slots` = 8 × `max_ilks` | 11,731,136 |
| aliases | `IlkAliasEntry` (64 B) | `max_ilk_aliases` | 34,275,520 |
| vocabulary | `VocabularyEntry` (232 B) | `max_vocabulary` | 34,799,808 |

The region is version 10 (`IDENTITY_VERSION`). Since version 8 a channel holds no address, and a
person's identifiers have their own table ([ich-and-identifiers-v1](../ich-and-identifiers-v1.md)
§11.1); since version 9 an alias has no end, and its entry holds when its ILK merged (§11.2);
since version 10 a channel has no `enabled` (§11.2.1).

- **Limits.** SY.identity reads them from `hive.yaml` (`identity.max_ilks`, `max_tenants`,
  `max_vocabulary`, `max_ilk_aliases`); defaults 8,192, 1,024, 4,096 and `max_ilks`
  (`identity_region_limits`, `DEFAULT_IDENTITY_SHM_MAX_*` in `src/bin/sy_identity.rs`). The
  `DEFAULT_IDENTITY_MAX_*` constants in `src/shm/mod.rs` (1,000,000 ILKs, …) only feed
  `IdentityRegionLimits::default()`, which no production code uses.
- **The room for channels and identifiers follows from `max_ilks`** (`IdentityRegionLimits`):
  one channel per ILK (`max_ichs`), four identifiers per ILK (`max_identifiers`), and twice that
  many slots in the identifiers' table (`identifier_slots`), so a lookup finds its slot in a few
  steps. With the defaults: 8,192 channels, and 32,768 identifiers in 65,536 slots. A whole
  rewrite with more channels or identifiers than that is refused (`ShmError::ValueTooLong`); an
  incremental write is refused when the channels' table is full, or when no identifier slot is
  left (`ShmError::SlotFull`).
- **The header records the limits** (`max_*`), and readers build the layout from them
  (`open_read_only_auto`; SDK `open_identity_shm_reader`; Go reads `max_*` at fixed offsets).
  Only creation writes them, so SY.identity reuses an existing region only when its header records
  the limits SY.identity starts with (`identity_region_limits`); otherwise it logs both sets
  (`identity shm region was laid out for other limits`), unlinks the region and creates it again
  (§2.2). A change of the limits in `hive.yaml`, up or down, takes effect when SY.identity next
  starts. New limits below what its store holds stop SY.identity's start instead and leave the
  region as it is (`refuse_identity_limits_below_the_store`).
- **Header counts:** `tenant_count`, `ilk_count`, `ich_count`, `identifier_count`,
  `vocabulary_count`, `ilk_alias_count`; then the limits `max_ilks`, `max_tenants`, `max_ichs`,
  `identifier_slots`, `max_vocabulary`, `max_ilk_aliases`; also `updated_at`, `heartbeat`,
  `owner_uuid`, `owner_pid`, `is_primary`, `hive_id`.

**Entries** (UUIDs as 16 raw bytes; enum codes as SY.identity writes them, `src/bin/sy_identity.rs`):

- `TenantEntry`: `tenant_id`, `name`, `domain` (128 B each), `status` (0 pending, 1 active,
  2 suspended), `flags`, `max_ilks`, `sponsor_tenant_id`, `created_at`, `updated_at`. Tenants
  marked deleted are left out.
  [A-569](../tenant-ai-credit-v1.md#4-publishing-access) uses three flag bits for AI access
  (`0x0100` known, `0x0200` limited, `0x0400` blocked). The six reserved bytes at the end of
  the header hold Storage's issue time in little-endian epoch milliseconds. Zero means no
  decision yet. The local writer's heartbeat cannot refresh this timestamp. Layout stays v10.
- `IlkEntry`: `ilk_id`; `ilk_type` (0 human, 1 agent, 2 system, 3 legal entity); `registration_status`
  (0 temporary, 1 partial, 2 complete, 3 registering); `flags`; `tenant_id`, the tenant the ILK is charged to;
  `display_name`; `handler_node`, the serving node's L2 name (the ILK's `node_name`);
  `first_identifier` (offset 292), the first of its identifiers in the identifiers' table, as the
  slot plus one, 0 for none, and `identifier_count` (offset 296), how many it has; `role_hash`,
  `skill_hashes[16]` and `skill_count`, `handbook_hashes[8]` and `handbook_count`,
  `personality_hash` (sha256; all zeros = none); `created_at`, `updated_at`; since version 7,
  `works_for`, the 16 bytes of the person's ILK the ILK works for (all zeros = nobody), and
  `work_role`, its role to that person (`ILK_WORK_ROLE_*`: 0 none, 1 conscious, 2 channel,
  3 agent, 4 connector, 5 capability), written together or not at all
  ([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md) §1.1), but for a capability
  of every ED of its tenant: 5 and all zeros
  ([digital-executive-v1-stage-3](../digital-executive-v1-stage-3.md) §2); last,
  `document_hash`, a person's document, a capability's door's (`capability-<uuid>_<hash16>.json`,
  [layer 3](../digital-executive-v1-layer-3.md) §14 step 4), or a legal entity's structure
  (`legal-<uuid>_<hash16>.json`, §14): the first 8 bytes of its SHA-256, its 16-hex
  prefix, which names its file in the people folder (all zeros = none; §1.2), written by SY.identity from
  the Digital Executive's release 2C and all zeros until then; the Rust SDK reads it as
  `IdentityIlkOption.document_hash`. `flags` carries `FLAG_ACTIVE` and, for a virtual person, `ILK_FLAG_VIRTUAL` (0x0100).
- `IchEntry` (208 B), a channel, what a node connects: `ich_id` (offset 0); `ilk_id` (16), the
  ILK that speaks through it; `channel_type` (32, 32 B); `node` (64, 128 B), the full name of the
  node that operates it; `flags` (192); `added_at` (200). It holds no address and no switch: the
  byte at 194, which held `enabled` up to version 9, is reserved and zero.
  The section is a list: the first `ich_count` entries are in use, and an ILK's channels are the
  ones that name it. A channel is in it while its node connects it.
- `IdentifierEntry` (344 B), an identifier of a person, one slot of a hash table: `hash` (offset
  0); `id_type` (8, 32 B), in lower case; `identifier` (40, 256 B), as it was written;
  `tenant_id` (296), the tenant of a tenant's scope, all zeros in the installation's; `ilk_id`
  (312), the ILK it names; `written_at` (328, epoch ms); `flags` (336); `scope` (338,
  `IDENTIFIER_SCOPE_*`: 0 installation, 1 tenant); `source` (339, `IDENTIFIER_SOURCE_*`: 0 io,
  1 edit, 2 registration); `next` (340), the ILK's next identifier, as the slot plus one, 0 for
  the last.
  - Key: the type, the identifier and the scope. Two keys are the same whatever the case of
    their ASCII letters (`same_identifier_key`).
  - Hash: FNV-1a 64 over the type in lower case, byte `0xff`, the identifier in lower case, byte
    `0xfe`, the scope's byte and the 16 tenant bytes (`compute_identifier_hash`, mirrored by the
    Rust SDK).
  - Open addressing: start at `hash % identifier_slots`, probe linearly (`find_identifier_slot`).
    `flags` is `IDENTIFIER_FLAG_OCCUPIED` (0x1), `IDENTIFIER_FLAG_TOMBSTONE` (0x2) for a slot
    taken out, or 0 for a free one. A free slot ends a lookup; an insert reuses the first
    taken-out slot it passed.
  - The chain: an ILK's entry names its first identifier and each identifier the next, so a
    reader gets an ILK's identifiers in SY.identity's order without a scan (`identifier_chain`).
    One key is in one slot, so it names one ILK.
- `IlkAliasEntry`: `old_ilk_id` → `canonical_ilk_id`, the ILK that stays, with `merged_at` (epoch
  ms) and `flags`. An ILK merged into another has no `IlkEntry`: its alias is what is left of it,
  with no end, and it points at an ILK that stays, so a reader follows it in one step. A reader
  finds it by a scan of the entries in use.
- `VocabularyEntry`: `tag`, `category`, `flags`, `description`, `created_at`, `deprecated_at`.
  SY.identity writes this section empty (`sync_identity_shm_mappings`).

**Writes** (SY.identity):

- **Full rebuild** (`sync_identity_shm_mappings`), at start, on a replica for whatever the primary
  sends, and for delete, restore and purge (`is_lifecycle_action`, and any change that removes an
  ILK or a tenant or carries a marked one). `write_snapshot_entries` replaces tenants, ILKs,
  channels, identifiers, aliases and vocabulary in one write, and clears only the slots in use.
  Each identifier goes in the first free slot from its hash's and into its ILK's chain, in the
  order SY.identity holds them, in that same write: a reader finds the region as it was or as it
  is now. The rebuild leaves no taken-out slot. An identifier whose ILK is not in the region, or
  whose key an earlier one brought, is left out, and a warning says how many were.
- **Incremental** (`apply_identity_shm_deltas`, on the primary): the upsert of one tenant, ILK or
  alias, and an alias's removal. An ILK's upsert is three writes: its entry (`upsert_ilk_entry`),
  its channels (`replace_ich_entries_for_ilk`) and its identifiers
  (`replace_identifiers_for_ilk`). The identifiers it had are taken out, each slot left as a
  taken-out one, and the new ones put in; a key another ILK held passes to this one, out of the
  other's chain. A failed incremental apply falls back to the full rebuild.
- **Provisioning** (`apply_identity_shm_provision_fast`, `provision_temporary_ilk`): a new
  temporary ILK and its identifiers in one write.

**Readers:**

- The router reads a full snapshot on every Resolve that carries an `src_ilk` and on every
  user-policy load (`read_identity_snapshot`): registration status, aliases, `data.identity`.
- The Rust SDK (`crates/fluxbee_sdk/src/identity.rs`):
  - who writes from an identifier (`who_writes_from_*`: the installation's scope, then the
    tenant's; the type in lower case, the identifier by its type's rule, `canonical_identifier`);
  - the ILK that holds an identifier in one scope (`identifier_holder_from_*`);
  - an ILK's identifiers, in SY.identity's order (`identifiers_of_from_*`);
  - the ILKs, the channels and every ILK's identifiers in one read
    (`read_identity_directory_from_*`);
  - ILK and tenant existence and status, ILK by handler node or by id, the aliases, the region's
    `seq`;
  - who is who among the ILKs somebody kept: the ILK an id answers (`canonical_ilk_from_*`),
    whether two are one person (`same_person_from_*`), a person's names (`person_names_from_*`),
    and every alias in one read (`read_ilk_aliases_from_*`, `IlkAliases`). The reads by ILK
    (`find_ilk_by_id_from_*`, `identifiers_of_from_*`, `ilk_exists_in_*`, the directory's) follow
    the alias.

  Its users include the IO nodes, the AI node runners, SY.admin, SY.cloud, SY.cognition,
  SY.orchestrator, SY.storage and SY.vault. It refuses a region of another version. A region that
  exists but cannot be opened (EACCES, EPERM) reads as "not found" in `who_writes_from_*` and in
  the existence checks (`tenant_exists_in_*`, `ilk_exists_in_*`); the other reads give the error.
- The Go SDK (`go/fluxbee-go-sdk/identity_shm.go`): `LookupIlkByHandlerNode`, `LookupIlkByNode`,
  `LookupIlk`, `IsConsciousOf`, `WaitForSelfSystemIlkID`. It reads the header and the ILK entries
  alone, neither the channels nor the identifiers, and hard-codes the struct sizes and field
  offsets. A region of another version reads as "not found".

**Restart.** SY.identity rebuilds the whole region at start from its store: the database on the
primary, the full sync on a replica. Without them (a primary that started without its database, a
replica whose full sync failed) the store is the bootstrap one, the root tenant and the system ILKs,
and the rebuild leaves the region with no person in it, the previous content gone. Until then
readers read what the region holds: the previous content, or nothing when the region was created
again for other limits. Every read opens the region afresh (§2.4), so readers find a region created
again from their next read on. A region SY.identity wrote always holds its own system ILK, seeded
before its first write: SY.frontdesk.gov takes a region without it for one not written yet, and
reads it again, as it does a read that failed (FINDINGS A-303;
[sy-frontdesk-gov](../nodes/sy-frontdesk-gov.md#case-tenant-rules)). A region rebuilt from the
bootstrap store holds that ILK all the same: there SY.frontdesk.gov reads a person as one
SY.identity does not hold (not told apart).

---

## 8. Memory region `/jsr-memory-<hive>`

`MemoryHeader` (160 B) at 0: `seq`, `data_size`, `thread_count`, `updated_at`, `heartbeat`,
`owner_uuid`, `owner_pid`, `hive_id`. From offset 192, `data_size` bytes of JSON, up to
`MEMORY_MAX_DATA_SIZE` = 4 MiB; the rest is zeroed on each write (`MemoryRegionWriter::write_snapshot`).

```json
{
  "schema_version": 2,
  "updated_at": 1760000000000,
  "threads": [
    {
      "thread_id": "…",
      "agent_ilk": "ilk:<uuid>",
      "agent_node": "AI.sales@worker1",
      "package": { "package_version": 6, "thread_id": "…" }
    }
  ]
}
```

- **Key.** One entry per communication `(thread_id, agent_ilk)` (`MemoryShmThreadEntry`;
  `CommunicationKey` in SY.cognition). `agent_node` is where that agent's router delivers.
- **Lookup.** Delivering a turn with `meta.thread_id` to an `AI.*` node, the router takes the first
  entry whose `thread_id` equals it and whose `agent_node` equals the destination node's name
  (`package_for`, `src/router/mod.rs`).
- **Two versions.** `MEMORY_VERSION` (1) is the header layout; `schema_version` (2, written by
  SY.cognition) is inside the JSON and nobody checks it.
- **Writer.** SY.cognition (`sync_memory_shm`), after each live turn and after its start-up reload.
  It ranks the communications it holds (the one this turn updated first, then recency, an active
  scope, live entities, turn count, key), keeps those whose JSON still fits in 4 MiB, then carries
  over the entries of communications it has not loaded yet (`build_memory_hot_set_snapshot`). A
  JSON over 4 MiB is refused (`ValueTooLong`).
- **Readers.**
  - The hive's routers at delivery: the whole JSON is read and parsed once per delivery that needs
    it (`read_memory_snapshot_for_delivery`). Without a readable region they deliver with no
    package.
  - SY.cognition itself (carried entries, start-up reload).
- **Restart.** SY.cognition reuses the region, reloads from SY.storage the communications listed in
  it, and keeps the entries it has not reloaded (`reload_communications_from_shared_memory`).

---

## 9. Taps in shared memory

- The hive's own taps are `TapEntry` rows in the config region (§4).
- Every hive's taps, the gateway's own hive included, are `RemoteTapEntry` rows in the LSA region,
  each with its `hive_index` (§5).
- The router reads both when a unicast message enters from one of its nodes, matches
  `(match_src, match_dst)` by exact name, skips disabled rows (and LSA rows without `FLAG_ACTIVE`)
  and deduplicates the targets (`fanout_taps_for_unicast`). Semantics:
  [routing-and-policy.md](routing-and-policy.md) §8.3.

---

## 10. What survives what

| Region | Writer restarts | Writer down |
| --- | --- | --- |
| Router | region reused; the node table emptied and the header rewritten at start (§3) | the router is gone too; siblings drop the region after 30 s |
| Config | rewritten from the YAML, `config_version` bumped | routers keep the last content |
| LSA | rewritten with the own hive only; others return with their LSAs | non-gateway routers keep the last content |
| OPA | rewritten from `opa/current/`; repaired every 5 s | routers keep the loaded policy |
| Identity | rebuilt from the store, in a region created again when the limits changed (§7) | readers keep the last content |
| Memory | reused; reloaded entries refreshed, the rest kept | routers keep attaching the last packages |

No service removes a region for good; a writer unlinks one only to create it again (§2.2).
`scripts/fluxbee_cleanall.sh` deletes every `jsr-*` region, the router ones through their
`identity.yaml`; `packaging/fluxbee-factory-reset` deletes the motherbee's memory region, and has
every other hive's SY.cognition write its own empty (`cognition_clear`).

---

## 11. Changing a layout

- Bump the region's version constant (§2.2).
- Identity: update the `const _` size asserts in `src/shm/mod.rs`, the mirror structs and constants
  in `crates/fluxbee_sdk/src/identity.rs` (`IDENTITY_VERSION`, layout), and the sizes and offsets in
  `go/fluxbee-go-sdk/identity_shm.go`, in step. The `IlkEntry` layout is also in
  `go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json`, which the tests of all three copies
  read. The channels' and the identifiers' tables (sizes, offsets, flags, scopes, sources, the room
  per ILK and hash values) are in `identifier_entry.json` beside it, which the tests of the two
  Rust copies read: the Go SDK reads neither table, and holds their sizes to find the aliases'
  table after them. The aliases' table (its size and offsets, where the header keeps its count and
  its room, and one region's offsets) is in `alias_entry.json`, which the tests of all three
  copies read.
- OPA and router header: `go/sy-opa-rules/main.go` hard-codes `opaHeaderSize = 192`, the offsets in
  `writeHeader`, the `RouterHeader` struct and `routerVersion = 2`.
- Keep `compute_identifier_hash` identical in `src/shm/mod.rs` and in the Rust SDK.

---

## 12. Constants (`src/shm/mod.rs`)

| Constant | Value |
| --- | --- |
| `MAX_NODES` | 1,024 |
| `MAX_STATIC_ROUTES`, `MAX_VPN_ASSIGNMENTS`, `MAX_TAP_ENTRIES` | 256 each |
| `MAX_REMOTE_HIVES` | 16 |
| `MAX_REMOTE_NODES` | 1,024 |
| `MAX_REMOTE_ROUTES`, `MAX_REMOTE_VPNS`, `MAX_REMOTE_TAPS` | 256 each |
| `OPA_MAX_WASM_SIZE`, `MEMORY_MAX_DATA_SIZE` | 4 MiB each |
| `IDENTITY_DEFINITION_MAX_SKILLS`, `IDENTITY_DEFINITION_MAX_HANDBOOKS` | 16, 8 |
| `ICH_CHANNEL_TYPE_MAX_LEN`, `ICH_NODE_MAX_LEN` | 32, 128 |
| `IDENTIFIER_TYPE_MAX_LEN`, `IDENTIFIER_MAX_LEN` | 32, 256 |
| `MATCH_EXACT`, `MATCH_PREFIX`, `MATCH_GLOB` | 0, 1, 2 |
| `ACTION_FORWARD`, `ACTION_DROP` | 0, 1 |
| `FLAG_ACTIVE`, `FLAG_DELETED`, `FLAG_STALE`, `FLAG_FROZEN`, `HIVE_FLAG_SELF` | 0x1, 0x2, 0x4, 0x8, 0x10 |
| `IDENTIFIER_FLAG_OCCUPIED`, `IDENTIFIER_FLAG_TOMBSTONE` | 0x1, 0x2 |
| `OPA_STATUS_OK`, `OPA_STATUS_ERROR`, `OPA_STATUS_LOADING` | 0, 1, 2 |
| `HEARTBEAT_STALE_MS` | 30,000 |
| `SHM_NAME_MAX_LEN` (`SHM_NAME_LIMIT`) | 64 |
| `SEQLOCK_READ_TIMEOUT_MS` (private) | 5 |
