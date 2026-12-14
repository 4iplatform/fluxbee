# SY.identity

SY.identity is the mesh's register of who exists. It keeps:

- **ILKs**, the identity keys of people (`human`), AI and other workload nodes (`agent`) and
  system nodes (`system`);
- **tenants**, the cost centers every ILK is charged to;
- **ICHs**, identity channels: an address on a channel type (a phone number, a Slack user, a
  Cloud account) bound to one ILK;
- **aliases**, left behind when two ILKs are merged.

The primary runs on the motherbee and stores everything in PostgreSQL. Each worker runs a
read-only replica that mirrors it over TCP port 9100. Every instance writes its hive's identity
shared-memory region, which the router, SY.vault and the nodes read.

Source: `src/bin/sy_identity.rs`. SHM layout: `IdentityRegionWriter` in `src/shm/mod.rs`. Sync
authentication: `src/mesh_hmac.rs`. Shared helpers and constants:
`crates/fluxbee_sdk/src/identity.rs`.

| | |
| --- | --- |
| Binary | `/usr/bin/sy-identity` (`packaging/build-deb.sh`, `RUST_BINS` entry `sy-identity:sy_identity`) |
| Node name | `SY.identity@<hive_id>` |
| Role | motherbee (primary), worker (replica) |
| systemd unit | `sy-identity.service`, `ExecCondition` on `role: motherbee\|worker` (`unit_role_gate`) |
| Listens on | the router socket; the primary also on TCP `0.0.0.0:9100` |
| Writes | POSIX shared memory `/jsr-identity-<hive_id>` |
| State | PostgreSQL database `fluxbee_identity` (primary only); `/var/lib/fluxbee/identity/keys/` |

## Where it runs

`main` in `src/bin/sy_identity.rs` decides from `/etc/fluxbee/hive.yaml`:

- `role: motherbee` is the primary. Its `hive_id` must be `motherbee`.
- `role: worker` is a replica. Its `hive_id` must not be `motherbee`.
- Any other role ends the process with `sy.identity supports only role=motherbee|worker`. The
  packaged unit's `ExecCondition` skips the start on other roles, and the release's lists for the
  ingress and the egress (`json_router::release_settings`) do not include SY.identity. Those
  hives have no identity SHM.

## How it starts

1. Exits on non-Linux targets; log level from `JSR_LOG_LEVEL` (default `info`).
2. Reads `hive.yaml`: `hive_id`, `role`, `government.identity_frontdesk`, `identity.*`
   (`merge_alias_ttl_secs`, `max_ilks`, `max_tenants`, `max_vocabulary`, `max_ilk_aliases`,
   `sync.port`, `sync.upstream`, `sync.auth`) and `blob.path`, the blob root under which the
   primary writes the people folder (`configured_blob_root`, `/var/lib/fluxbee/blob` when absent,
   as the orchestrator and SY.admin read it) (`HiveFile`). A `system_nodes` key still there is
   ignored: the SY nodes come from the release (step 6).
3. Connects to the router first, so it is registered before SY.vault sends its startup
   announcements (see [SY.vault](sy-vault.md)).
4. **Primary only: the database.** `resolve_database_url` asks SY.vault for the resource
   `postgres` in the root tenant with `resolve_resource_awaiting_vault` (5 s per attempt, up to
   `VAULT_BOOT_WAIT` = 60 s, retrying only when the vault does not answer). The value is a URL
   string or `{"postgres_url": ...}` without a database name; SY.identity creates the database
   `fluxbee_identity` if it is missing (`IDENTITY_DB_NAME`, `ensure_database_exists`) and applies
   its schema under a PostgreSQL advisory lock (`ensure_primary_schema`, migrations v1 to v8 in
   `identity_schema_migrations`). Without the secret, or if the database cannot be set up or its
   store cannot be loaded, the primary does not start: it logs why (`sy.identity primary cannot
   open its database`), writes it in its config state, and exits, and systemd starts it again
   every 5 s until the database answers (FINDINGS A-438, from 0.1.188). Before, it ran with an
   almost empty store, the root tenant and the system ILKs, and handed it to its SHM, to every
   replica that synced and to every read.
5. **Replica only:** loads its HMAC key (below) and pulls a full copy from the primary
   (`fetch_full_sync_from_primary`). If that fails it logs `identity full sync bootstrap FAILED;
   replica is DEGRADED` and starts with what it has.
6. Makes sure the root tenant `tnt:00000000-0000-0000-0000-000000000001` (name `fluxbee`)
   exists and is active (`ensure_default_root_tenant`), and seeds one `system` ILK for every SY
   node the release runs on the hive (`ensure_system_ilks_from_hive`, `system_nodes_for_hive`):
   the motherbee's list on the primary, the worker's on a replica, from
   `json_router::release_settings` (docs/hive-config-update-v1.md §3). These ILKs are
   deterministic: `deterministic_system_ilk_id` hashes `fluxbee:identity:system-ilk:v1:` plus the
   node name, so SY.vault and other nodes compute the same id without asking. Their
   `identification.source` is `hive.system_nodes` (`SYSTEM_ILK_SOURCE`), the name they were first
   written with; it marks them as seeded (`is_well_known_system_ilk`), wherever the list comes
   from. A marked one of a node the release runs comes back unmarked. **A node a release drops
   has its ILK retired** (FINDINGS A-191, `retire_dropped_system_ilks`): each system ILK seeded
   for this hive (`identification.hive_id` and the hive of its node name, its id the name's
   deterministic one, `seeded_system_node`) whose `system_node` the release's list for the hive no
   longer names is marked with the reason `retired: node`, as 0.1.79 dropped SY.policy. The mark is
   the delete model's: the ILK leaves the lookups and the SHM, its row stays, nothing purges it
   but the operator (below). Only this hive's ILKs, never another hive's; and nothing, with a
   warning, when the list is empty or lacks SY.identity. The list depends on the hive's role
   alone (motherbee or worker, from `hive.yaml`) and on the release's table, compiled into the
   binary: no configuration changes it. The primary writes the records it changed to its database;
   a replica publishes its hive's system ILKs to the primary every 30 s, the only ILKs it sends
   it (below).
7. Opens or creates the SHM region and rebuilds it from the store (next section). Limits in
   `hive.yaml` lowered below what the store holds stop the start here. If the region cannot be
   opened, it logs `identity shm unavailable` and goes on.
8. Runs its loops: the router message loop, the sync listener or the replica's sync tasks, the
   merge-alias GC every 30 s (`ALIAS_GC_INTERVAL_SECS`), and the SHM heartbeat every 5 s.

## Data model

- **ILK types:** `human`, `agent`, `system`. New ILKs are `temporary` until registered, then
  `complete` (`SHM_REG_STATUS_*`).
- **Tenants** are `pending`, `active` or `suspended`; one may sponsor others. The root tenant is
  protected: it cannot be deleted (`TENANT_ROOT_PROTECTED`) and holds the system.
- **ICH:** `(ich_id, channel_type, address, scope, owner, enabled)`. The lookup key is
  `(channel_type, address, scope)`, lowercased (`canonical_ich_key`). The scope is normally the
  tenant; only `SY.cloud@motherbee` (`CLOUD_DOOR_NODE`) may name the installation-wide scope, and
  only for the `cloud` channel type (`resolve_channel_scope`). A Digital Executive's addresses live
  there too, of any type: its identifying email, and what the IOs that work for it add (below). A
  key names one ILK and nothing takes it over:
  `ILK_UPDATE` and `ILK_ADD_CHANNEL` answer `ICH_CONFLICT` for a key another
  ILK holds and `ILK_DELETED` for one a marked ILK keeps reserved (`check_channel_free`); the
  temporary an `ILK_ADD_CHANNEL` merges may hold it, and provisioning answers its holder.
- **Ids** (`ilk:`, `tnt:`, `ich:`) have one spelling: the uuid lowercase and hyphenated, nothing
  around it (`parse_prefixed_uuid`). Any other answers `INVALID_REQUEST`: the store keys records
  by the string and the database by the uuid, so another spelling would name a second record in
  memory and overwrite an existing row.
- **Aliases:** when a registration merges a temporary ILK into an existing one, an alias points
  from the old id to the kept one for `merge_alias_ttl_secs` (default 3600 s). When it expires,
  the GC marks the temporary ILK deleted (`gc_expired_aliases`). Meanwhile the merged ILK is no
  identity of its own: `ILK_GET` of its id answers the kept one, and `ILK_LIST` leaves it out, the
  marked ones asked for too, as a tenant's people and its legal entity's members leave it out
  (FINDINGS A-507). The SHM carries the alias region, which the SDK reads
  (`list_ilk_aliases_from_hive_id`), so SY.cloud's `list_ilks` leaves it out as well.

### Provision, then register

Identity is created in two steps:

1. An IO node that sees a new address sends `ILK_PROVISION {ich_id, channel_type, address,
   tenant_id?, ilk_type?, scope?}` (`provision_temporary_ilk`). SY.identity looks the sender up in
   order ([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.3): an ED's
   address of any type, in the installation-wide scope; for an `email`, a Fluxbee Cloud login;
   the key in the request's scope; for an `email`, the person of the request's tenant whose vouched
   email it is. It answers the first it finds as it is, writing nothing, or creates a `temporary`
   one (charged to the root tenant when no tenant is given) with the channel disabled. A marked
   ED or Cloud login answers `ILK_DELETED`. The Cloud relay's provision of an account (its `cloud`
   channel in the installation-wide scope) keeps its own path, which recharges an abandoned
   signup, and first refuses an ED's email, its `email` channel or its vouched email, in any
   letter case (`check_email_not_an_eds`, FINDINGS A-378): `ADDRESS_TAKEN`, naming the form,
   never the address, or `ILK_DELETED` for a marked ED, with nothing made. SY.cloud passes the
   code to Cloud. Cloud sends its proof code before this provision, so it asks first: SY.cloud's
   `get_ilk` by email finds an ED's email and marks it `virtual` (FINDINGS A-394), and Cloud sends
   no code to it.
2. The router sends any message without an ILK, or with a `temporary` one, to the identity
   frontdesk (`frontdesk_route` in `policy/system.rego`, `apply_identity_pre_resolve` in
   `src/router/mod.rs`). The frontdesk, or the orchestrator for the nodes it launches, sends
   `ILK_REGISTER {ilk_id, ilk_type, tenant_id, identification}`, which makes the ILK `complete`
   (`register_ilk`). A registration whose `identification.email` another person of the same
   tenant already holds merges into that person. One that an ED holds answers `ADDRESS_TAKEN` in
   any tenant, the ED's own included (`ILK_DELETED` for a marked ED, FINDINGS A-376), and nothing
   merges into the ED. That key carries only an email the channel vouches for. An email the
   person only typed travels as `identification.claimed_email`: it is stored and returned with
   the ILK, but never indexed, looked up or merged on, so the registration completes whether or
   not someone holds that email ([control-path hardening](../control-path-hardening-v1.md) §7).

## The identity SHM region

- Name `/jsr-identity-<hive_id>` (`identity_shm_name`); each instance writes its own hive's
  region, with an `is_primary` flag in the header (`IdentityRegionWriter::open_or_create`).
- Writes are seqlock-guarded; the heartbeat is refreshed every 5 s.
- **A whole rewrite is one write** (since 0.1.194, FINDINGS A-467): at the start, on a replica for
  everything the primary sends it, and on a delete, restore or purge. It writes every table at once,
  the lookup mappings included, and clears only the slots in use, which it finds before it keeps the
  readers out: `write_snapshot_entries` in `src/shm/mod.rs`. Up to 0.1.193 it cleared every slot of a
  region sized for its limits, 52 MB by default. That kept the readers out for 16 ms, and from 0.2 to
  0.8 s at a start, longer than the 5 ms they wait. Measured on 8.x since: 0.12 ms at most.
- Contents: tenants, ILKs (with `handler_node`, the node an ILK belongs to; since the region's
  version 7, `works_for` and `work_role`, whom it works for and its role, which only
  `ILK_SET_WORKS_FOR` sets; and `document_hash`, a person's or a legal entity's document's hash
  prefix, the first 8 bytes of its SHA-256, which only `ILK_SET_DOCUMENT` and the legal entity's
  writes set, all zeros for none), ICHs and their
  lookup mappings, and unexpired aliases (`sync_identity_shm_mappings`). Marked (deleted)
  tenants and ILKs are left out. The vocabulary region is part of the layout and always empty:
  nothing fills it.
- Default limits: 8192 ILKs, 1024 tenants, 4096 vocabulary entries, aliases = the ILK limit
  (`DEFAULT_IDENTITY_SHM_MAX_*`, `identity_region_limits`); raise them with `identity.max_*`.
  A write over a limit fails and is logged, and the region keeps its previous content. Started
  with limits other than those in the region's header, SY.identity creates the region again,
  empty until the start-up rebuild, and logs both sets of limits
  (`identity shm region was laid out for other limits`;
  [shared-memory.md](../reference/shared-memory.md) §7). New limits below what the store holds
  stop the start instead, with the counts in the error, and leave the region as it is
  (`refuse_identity_limits_below_the_store`). The region is opened once the store is complete,
  after a replica's full sync.
- Readers include the router (frontdesk pre-resolve and policy data), SY.vault (caller binding
  and tenant status, `src/bin/sy_vault.rs`), SY.timer and SY.wf-rules at startup (their own
  ILK, `go/fluxbee-go-sdk/identity_shm.go`) and IO nodes resolving a channel to an ILK
  (`fluxbee_sdk::resolve_ilk_from_hive_id`, called from `nodes/io/skeleton/src/inbound.rs`).

## Sync between hives (TCP 9100)

- Only the primary listens, on `0.0.0.0:<identity.sync.port>` (default 9100,
  `DEFAULT_IDENTITY_SYNC_PORT`). A replica connects to `identity.sync.upstream`, which `add_hive`
  writes into the worker's hive.yaml together with `auth: required` (`src/bin/sy_orchestrator.rs`).
- Framing: one JSON object per line over plain TCP, at most 16 MiB per line
  (`MAX_SYNC_LINE_BYTES`). There is no TLS and no HTTP.
- **Authentication** (`identity.sync.auth`): missing, empty or unknown means required
  (`auth_mode_required`); only `disabled`, `off` or `none` turn it off, with a warning. Each
  connection starts with a mutual challenge-response: `IDENTITY_AUTH_HELLO {hive, nonce}`,
  `IDENTITY_AUTH_CHALLENGE`, `IDENTITY_AUTH_RESPONSE`, `IDENTITY_AUTH_OK`
  (`server_auth_handshake`, `client_auth_handshake`). Each side proves it holds the hive's key by
  an HMAC-SHA256 of the other side's nonce (`src/mesh_hmac.rs`). Keys are
  `/var/lib/fluxbee/identity/keys/<hive>.key` (`KEYS_DIR`): the motherbee holds one per worker,
  each worker its own. `add_hive` creates the key and copies it over SSH
  (`ensure_local_identity_key`, `distribute_hive_identity_key_inner`). A replica with auth
  required and no key file does not start.
- **Only a hive the registry lists** (FINDINGS A-277, `SyncAdmission`, since 0.1.137): the
  primary's handshake refuses a hive the motherbee's registry does not list (`HiveRegistry::lists`,
  `/var/lib/fluxbee/hives/<hive>/`, the authority on which hives exist) before it looks for the
  hive's key, with the `IDENTITY_AUTH_ERROR` "authentication failed" that every refusal gets; only
  its log says why: `auth: hive '<hive>' is not in the hive registry (removed or never joined)`.
  It checks again when the request arrives: a hive removed since its handshake gets no snapshot,
  no subscription and no publish stream, and its connection closes unanswered. A hive's open
  delta subscription and publish stream end when its hive leaves the registry, within one recheck
  (10 s, `IDENTITY_REGISTRY_RECHECK_SECS`, the router's for a WAN link), with the warning
  `identity sync session closed: the hive is no longer in the registry (removed)`, and its
  reconnects are refused (see "A removed hive still connected" under Failure behavior for when a
  restart ends them first). Until 0.1.137 the key alone was enough: a removed hive whose key
  the removal could not delete (`identity_key_cleanup: delete_failed`) kept its subscription and
  could take a new full sync until the orchestrator's next start swept the key. A join is listed
  before its first handshake: the orchestrator creates the hive's directory when it accepts the
  join, before the bootstrap creates the key and starts the worker's SY.identity, and keeps it
  while the join runs, fails or is resumed; only the removal deletes it for good. With
  `identity.sync.auth` off there is no hive to check, and only the publish drop below applies.
- **Primary to replica:** `IDENTITY_FULL_SYNC_REQUEST` returns the whole store in chunks of 256
  items per kind, an ILK chunk closing earlier at 4 MiB of records
  (`IDENTITY_FULL_SYNC_CHUNK_BYTES`). `IDENTITY_DELTA_SUBSCRIBE` starts a stream of `IDENTITY_DELTA` frames
  (tenant, ILK and alias upserts and deletes), each acknowledged with `IDENTITY_DELTA_ACK`
  (2 s, 3 tries); the primary sends `IDENTITY_SYNC_HEARTBEAT` every 20 s and a replica that hears
  nothing for 60 s subscribes again from a full snapshot. A replica takes the snapshot as its whole
  store and seeds its hive's system ILKs on top, so what the primary purged while the replica was
  cut off is gone after it. After each delta it seeds them again (`apply_primary_delta`): a mark
  the primary puts on a node this release runs here (a hive's retirement that crossed a join
  again under its name) comes off at once and goes to the primary with its next frame. A delta's
  `IlkDelete` never removes a well-known system ILK, but one this replica holds retired: that is
  the operator's purge.
- **Replica to primary: its hive's system ILKs alone** (FINDINGS A-385, since 0.1.171). A
  replica writes no other ILK: every write answers `NOT_PRIMARY` there, so the rest of its store
  is the primary's, and its echo of it could only be as new or older. It opens a publish stream
  with `IDENTITY_DELTA_PUBLISH {hive_id}` (answered `IDENTITY_DELTA_PUBLISH_OK`) and sends one
  `IDENTITY_PUBLISH_SYSTEM_ILKS {seq, ilks}` frame every 30 s (`IDENTITY_PUBLISH_SYSTEM_ILKS_SECS`),
  each acknowledged with `IDENTITY_DELTA_ACK` (2 s, 3 tries), and only once it holds a baseline
  from the primary. The frame holds its hive's SY nodes' system ILKs, active and retired, exactly
  as its seed writes them (`seeded_system_ilks`, `is_seed_record`); one of them in another shape
  (a channel another node gave it on the primary) stays out, as the primary holds it. The publish
  task keeps the latest set only, so a stream that was down sends the newest set, never a backlog.
  The replica's alias GC stays local: the primary runs its own on the same expiry.
- **What the primary takes** (`replica_system_ilks_to_take`), on a stream of the authenticated
  hive only. It refuses a frame whole, with the warning `refused a replica's system-ILK frame
  whole`, when any record in it is not one of that hive's SY nodes' system ILKs exactly as the
  seed writes it: type `system`, `complete`, the root tenant, the seed's identification
  (`node_name` `<SY node>@<hive>`, `system_node`, `service`, `hive_id`, `source:
  hive.system_nodes`), its id the node name's deterministic one, no definition, channel,
  `virtual` flag, relation or document, and no mark or a retirement (`retired: node`, `retired:
  hive`). So no node's ILK comes from a replica, nor one under the seed's source (FINDINGS A-386).
  Of a frame it keeps, it takes each record that differs from the one it holds, but one whose id
  it holds as anything other than that hive's system ILK, and a retired one it does not hold: a
  purge the replica missed, which its next full snapshot drops (FINDINGS A-191). It removes
  nothing because of a frame. It writes what it takes to its database first (a failure takes
  none, and the next frame offers them again), then rebuilds the SHM and passes them on to every
  replica as `IlkUpsert` deltas. So a worker's first frame brings its system ILKs, a release that
  runs a node there no more retires that node's ILK, and a release that runs it again, or the hive
  joined again under its name, takes the mark off.
- **Until 0.1.171** a replica pushed every ILK of its hive (`node_name` ending in `@<its hive>`)
  every 30 s, and its local deltas, and the primary reconciled the hive to the snapshot: it took
  each record and removed the hive's ILKs the snapshot lacked. A stale snapshot removed a node's
  ILK registered after it was taken, brought back one the primary had purged, and undid the
  primary's writes (FINDINGS A-385; A-384 was its mark). The stream keeps its name and the frame
  has a new one, so mixed versions apply nothing: a primary of 0.1.171 ends the stream at a
  0.1.170 replica's frames (`IDENTITY_PUBLISH_SNAPSHOT`, `IDENTITY_DELTA`) before its main loop
  sees them (`identity publish reader ended`, `unsupported publish frame operation`), and a
  primary of 0.1.170 (a motherbee rolled back alone) ends it at a 0.1.171 replica's frame the
  same way, so it removes none of that worker's node ILKs. Either way the replica dials again a
  second later and is refused at its next frame, once every 30 s, until both run the same release.
- **A removed hive publishes nothing** (FINDINGS A-191, `replica_system_ilks_to_take`): the primary
  drops whole, before anything else, each frame of a hive the motherbee's registry no longer lists
  (`HiveRegistry::lists`, `/var/lib/fluxbee/hives/<hive>`, the authority on which hives exist), with
  the warning `dropped an identity publish of a hive the registry no longer lists (removed)`. A
  removed hive's SY.identity can outlive its removal: for the moment before the hive's cleanup
  stops it, or, when the cleanup did not reach it, until its sessions end, at once when the
  removal deleted its key and within a recheck when it could not (FINDINGS A-277, under Failure
  behavior); with `identity.sync.auth` off, for good. Until then the primary's deltas still reach
  it, and it seeds its ILKs again after each one, so its next frame would take the removal's
  retire marks off them. The registry drops the hive before the removal answers, so before
  SY.admin retires its ILKs, and lists a hive joined again from the moment its join is accepted,
  before its SY.identity starts.
- Limits: 64 concurrent sync connections, 256 delta subscribers, 1024 queued frames per
  subscriber (a slow one is dropped and resyncs).

## Messages and who may send them

Requests are `SYSTEM` messages; answers are `<MSG>_RESPONSE` (`response_name`). The check is
`IdentityRuntime::is_authorized` on the router-stamped `routing.src_l2_name`. Prefixes
`SY.admin@`, `SY.architect@` and `SY.frontdesk.gov@` count only from the same hive
(`prefix_allowed_same_hive_scoped`); `IO.` and `SY.orchestrator@` count from any hive, and an
orchestrator then acts only on its own hive's nodes (`authorize_orchestrator_ilk_scope`). A refused
request gets `UNAUTHORIZED_REGISTRAR`.

| Message | Allowed senders | Primary only |
| --- | --- | --- |
| `ILK_PROVISION` | `IO.*`; `SY.cloud@motherbee`, for `register_human` | yes |
| `ILK_REGISTER` | `SY.frontdesk.gov@`, `SY.orchestrator@` (its own hive's nodes), the configured `government.identity_frontdesk`, `SY.identity@<hive>` | yes |
| `ILK_ADD_CHANNEL` | `IO.*`, `SY.frontdesk.gov@`, the configured frontdesk; `SY.cloud@motherbee`, its own door channel on its own system ILK alone | yes |
| `ILK_UPDATE` | `SY.orchestrator@` (its own hive's nodes), `SY.identity@<hive>` | yes |
| `ILK_SET_DEFINITION` | `SY.admin@`, `SY.architect@`, `SY.identity@<hive>` | yes |
| `ILK_SET_TENANT` | `SY.admin@`, `SY.architect@` | yes |
| `ILK_DELETE` | `SY.admin@`, `SY.orchestrator@` (its own hive's nodes), `SY.identity@<hive>` | yes |
| `ILK_RESTORE` | `SY.admin@` | yes |
| `ILK_PURGE` | `SY.admin@`, `SY.orchestrator@` (its own hive's nodes; never a system ILK) | yes |
| `ILK_RETIRE_HIVE` | `SY.admin@motherbee` only | yes |
| `ILK_CREATE_VIRTUAL` | `SY.admin@motherbee` only | yes |
| `ILK_SET_WORKS_FOR` | `SY.admin@motherbee` only | yes |
| `ILK_SET_DOCUMENT` | `SY.admin@motherbee` only | yes |
| `LEGAL_ENTITY_SET`, `LEGAL_ENTITY_SET_POSITION`, `LEGAL_ENTITY_REMOVE_POSITION`, `ILK_UPDATE_PERSON` | `SY.admin@motherbee` only, for Fluxbee Cloud | yes |
| `ICH_SET_ENABLED` | `IO.*` and `SY.cloud@motherbee` (only for an ICH it owns), `SY.admin@`, `SY.architect@`, `SY.frontdesk.gov@`, the configured frontdesk | yes |
| `TNT_CREATE`, `TNT_UPDATE`, `TNT_SET_SPONSOR` | `SY.admin@`, `SY.architect@` | yes |
| `TNT_DELETE`, `TNT_RESTORE`, `TNT_PURGE` | `SY.admin@` | yes |
| `ILK_LIST`, `ILK_GET`, `TNT_LIST`, `TNT_GET`, `LEGAL_ENTITY_GET` | `SY.admin@` | no |
| `CONFIG_GET`, `CONFIG_SET` | `SY.admin@` (the router also allows only `SY.admin@motherbee`) | no |
| `IDENTITY_METRICS`, `PING`, `STATUS` | anyone | no |

- **An orchestrator acts only on its own hive's nodes** (`authorize_orchestrator_ilk_scope`,
  [control-path hardening](../control-path-hardening-v1.md) §4). From `SY.orchestrator@H`:
  - `ILK_REGISTER` only for a node of `H`: `identification.node_name` ends in `@H`, the type is
    not `human`, and the ILK it lands on (the node name's holder, else the requested `ilk_id`),
    if it exists, is a node of `H` too, so it can take no person's ILK and no other hive's;
  - `ILK_UPDATE`, `ILK_DELETE` and `ILK_PURGE` only on an ILK whose `node_name` ends in `@H`.

  Anything else answers `UNAUTHORIZED` and logs `identity refused an orchestrator outside its own
  hive's nodes`. An ILK that does not exist answers as before (`ILK_NOT_FOUND`). The orchestrator
  registers a node only on the node's own hive (a launch elsewhere is forwarded to that hive's
  orchestrator), so its launches and their rollbacks pass.
- **Only a person's registration carries an email:** a non-`human` `ILK_REGISTER` with `email`
  or `claimed_email` answers `INVALID_IDENTIFICATION`, so a node can neither hold an address nor
  learn which are taken.
- **Nothing but the seed names the seed's source** (FINDINGS A-386, since 0.1.171): an
  `ILK_REGISTER` whose `identification.source` is `hive.system_nodes`, padded or not, answers
  `INVALID_REQUEST`, naming the field and not the value, before anything changes, a merge's
  included. A record under that source reads as a seeded system ILK (`is_well_known_system_ilk`),
  which a delete, a restore, a purge and its tenant's purge refuse.
- A replica answers every primary-only message with `NOT_PRIMARY`; it does not forward it
  (`action_requires_primary`). A primary does not run without its database (FINDINGS A-438).
- Because `SY.admin@` counts only from the same hive, a worker's replica refuses SY.admin's
  queries. So SY.admin sends every identity action to the primary, whatever hive its path names
  (`identity_command_hive`).
- `VAULT_SECRET_CHANGED` is handled before the table (see Failure behavior). `NODE_STATUS_GET` is
  answered by the SDK default handler.
- **`ILK_LIST` and `TNT_LIST` answer in pages** (FINDINGS A-198). Asked with `limit` or `cursor`,
  they answer the ILKs (tenants) after `cursor` in the order of their ids, at most `limit` and at
  most half a mesh frame of rows (`mesh_reply::LIST_PAGE_MAX_BYTES`, 64 KiB), with `next_cursor`,
  the id of the page's last row, while rows follow, and `total`, how many match in all. Asked with
  neither, they answer every row, as before (`list_ilks_payload`, `list_tenants_payload`). A
  limit that is not a whole number from 1, or a cursor that is not a string, answers
  `INVALID_REQUEST`; a cursor that is not the listing's own, `ilk:<uuid>` for `ILK_LIST` and
  `tnt:<uuid>` for `TNT_LIST`, answers `INVALID_CURSOR`, never an empty page (`list_page_ask`).
  Each refusal names the field and what it takes, never the value sent (FINDINGS A-232).
  Each page rebuilds the listing from the registry and sorts it before it cuts the page, a cost
  that grows with the registry and is paid once a page. SY.admin always asks in pages and
  assembles them ([SY.admin](sy-admin.md#pages)).
- **An answer too large for one frame** goes as `REPLY_TOO_LARGE` in its place, with the answer's
  `size`, `max` (the frame less the router's 1 KiB reserve, against which each answer is measured
  serialized), its `outcome` (status, error code, ids) and, for a listing, its `rows`, so the
  caller learns why at once and a write's deltas still go out (`send_system_response`).

The callers in the code: IO nodes provision against `SY.identity@motherbee`
(`nodes/io/skeleton/src/inbound.rs`), and so does SY.cloud (`nodes/sy/common/src/provision.rs`);
the orchestrator registers the ILK of each node it
launches as type `agent`, and marks and purges it when the launch fails; on teardown it asks
SY.admin's `teardown_node`, which deletes the node's secrets, then marks and purges the ILK
(`src/bin/sy_orchestrator.rs`);
SY.admin sends the operator's and Fluxbee Cloud's tenant and ILK operations
(`handle_identity_command` in `src/bin/sy_admin.rs`), `ILK_RETIRE_HIVE` for its
`retire_hive_ilks` and after each `remove_hive` (`handle_retire_hive_ilks`), and the Digital
Executive's three (below) for its `create_virtual_person`, `set_ilk_works_for` and
`set_person_document`, which SY.deploy, the operator and Archi call, and Fluxbee Cloud for its
EDs' settings alone (SY.cloud's `set_ed_settings`, checked by SY.admin).

## The Digital Executive's identity

A Digital Executive (ED) is a virtual person, and the nodes that make it up name it
([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md) §1). Each of the three is
taken from exactly `SY.admin@motherbee`, on the primary; each refusal is `INVALID_REQUEST` or a
code of its own, with a detail that names what the request takes, never a value it sent
(FINDINGS A-232). Each write is persisted in one transaction, sent to the replicas as an
`IlkUpsert` delta and applied to the SHM at once; the same request again changes nothing and
sends no delta.

- **`ILK_CREATE_VIRTUAL {tenant_id, display_name, company_name?, ilk_id?, email?}`**
  (`create_virtual_person`): a `human`, `complete` ILK with the `virtual` flag, charged to an
  active tenant that is not the root one, with its names and no channel but its email; answers
  `{ilk_id, tenant_id, virtual, email?}`. With `ilk_id` (`ilk:<uuid>`, canonical) it is born with
  that id, and the call is idempotent: an active virtual person with that id, of the same tenant
  and with the same names (trimmed, a blank company being none) and email (none being the same as
  none), answers the same; any other holder of the id (another tenant's, other names or another
  email, a person who is not virtual, a node, a system ILK, a marked ILK, or an id an alias of a
  merge still names) answers `ILK_ID_TAKEN`.
  - **`email`**, the email that identifies the ED
    ([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.1): trimmed and
    lowercased, one address of at most 256 bytes (`identifying_email`, `INVALID_REQUEST`
    otherwise), and the ED's alone in the installation (`check_address_free`): `ADDRESS_TAKEN`
    when another ILK holds it as an ED's address, a Fluxbee Cloud login, a vouched email of any
    tenant or an email channel of any tenant's scope, `ILK_DELETED` while a marked one keeps it.
    It is kept as the ED's `identification.email` and as its `email` channel in the
    installation-wide scope, enabled, with no owner, its id `stable_ich_id("email", email,
    <the root tenant's id>)`, the one its IO derives. It stays the ED's alone: no Fluxbee Cloud
    signup and no registration in any tenant takes it (`ADDRESS_TAKEN`, above), and the ED is
    restored only while its addresses are its alone (below).
- **`ILK_SET_WORKS_FOR {ilk_id, works_for, work_role, change_reason?}`** (`set_ilk_works_for`):
  whom a node's ILK works for. `works_for` and `work_role` are always named: an `ilk:<uuid>` and
  `conscious`, `channel`, `agent`, `connector` or `capability` set the relation, two nulls clear
  it, `null` and `capability` make the ILK a capability of every ED of its tenant
  (docs/digital-executive-v1-stage-3.md §2), and a request that leaves either out is refused, so
  nothing clears a relation by omission. The ILK is an active `agent` (a node's; `ILK_NOT_FOUND`,
  `INVALID_ILK_TYPE`); the person an active `human`, real or virtual, of the ILK's own tenant
  (`PERSON_NOT_FOUND`, `INVALID_ILK_TYPE`, `TENANT_MISMATCH`); a person without a role, any other
  role without a person or an unknown role is `INVALID_REQUEST`.
  `change_reason` goes to the log (`identity set whom an ILK works for`). Answers `{ilk_id,
  works_for, work_role}`. No replica changes it: a replica publishes its hive's system ILKs alone
  (FINDINGS A-385).
- **`ILK_SET_DOCUMENT {ilk_id, document}`, `{ilk_id, settings}` or `{ilk_id, capability}`**
  (`prepare_person_document`, `commit_person_document`): a person's document, layer 2 now, whole or
  only its settings, or a capability's door's (below); exactly one of the three (a `null` one is
  absent), anything else `INVALID_REQUEST`. A person's two modes take an active `human`, real or
  virtual (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`). The document is a JSON object with
  `"schema": 1`, top-level keys from `schema`, `display_name`, `company_name`, `short_id`,
  `personality`, `position`, `reports_to`, `responsibilities` and `public` only, its
  `personality.timezone`, when it names one, a zone as the IANA database spells it
  (`EdZone::is_iana_name`: `Europe/Madrid`, `UTC`, an old name kept as a link such as
  `America/Buenos_Aires`; its case, no white space around it), and at
  most 64 KiB in its canonical bytes (`check_person_document`): serde_json's compact serialization
  of the document with every object's keys sorted, at every depth (`canonical_json`). Its
  `document_hash` is the SHA-256 of those bytes, 64 hex. The record keeps the document and the
  hash (`identity_ilks.document`, `document_hash`); the SHM entry the hash's first 8 bytes
  (`apply_document_hash_to_ilk_entry`).
  - **The file:** the primary writes exactly those bytes to
    `<blob_root>/people/person-<uuid>_<hash16>.json` (the uuid without `ilk:`, the hash's 16-hex
    prefix), creating `people/` when it is missing: a temp file in the blob root, synced, mode
    0644, renamed in whole into the folder (`write_person_document_file`), as SY.architect writes
    the agent assets. The file is written before the record changes, so the record never names a
    missing file: one that cannot be written answers `DOCUMENT_WRITE_FAILED` and changes nothing.
    Each person keeps its newest three files, by modification time, the current one always
    (`prune_person_documents`); nothing else in the folder is touched. A purge removes every file
    of the people it purged (below). A replica never writes
    there: the orchestrator's Syncthing folder `fluxbee-dist-people` brings it to the workers.
  - **The settings** (`document_with_settings`,
    [digital-executive-v1-cloud-asks](../digital-executive-v1-cloud-asks.md) §1.4): an object of
    at least one of `timezone`, `country_code`, `region_code`, `primary_language` (each at most 64
    bytes) and `deals_with` (at most 1,024), nothing else, each text, not empty, with no control
    character, as the plain ED's blank takes it (`PERSON_SETTINGS`); a `null` removes `region_code`
    and `deals_with`. They are written into the `personality` of the
    document the person holds, every other field as it was, and the result is checked as a whole
    document, its zone with it. A person with no document yet, or whose document has no
    `personality`, has none to change (`INVALID_REQUEST`). The change is one step on the primary:
    identity takes one message at a time, so two edits never lose each other.
  - **A capability's door's document** (`capability`,
    [digital-executive-v1-layer-3](../digital-executive-v1-layer-3.md) §14 step 4), which SY.admin
    sends for SY.deploy alone (`set_capability_document`): the ILK is an active `agent` whose
    `work_role` is `capability` (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`). The document has exactly the
    keys `schema` (1), `capability` and `version` (its package's id and version, each 1 to 64 of
    `[a-z0-9._-]`) and `responsibilities`: at most 16, each exactly `{id, text, limits}`, checked as
    a position's responsibility (its id of the structure's form and unique in the document, its
    text at most 2048 bytes, its limits at most 2048 or `""`, each kept trimmed), at most 64 KiB in
    its canonical bytes (`check_capability_document`). Its file is
    `<blob_root>/people/capability-<uuid>_<hash16>.json`, written, kept and purged as a person's;
    the record, the SHM entry and the replicas take it as a person's. Only the ED the capability
    works for reads it, from its file by the SHM's hash: `ILK_GET` names its hash alone (below).
  - The same document again (the same hash, whatever its keys' order) is no new version; it
    writes its file again only when the file is missing. Answers `{ilk_id, document_hash, file}`.
    The log line `identity received an ILK's document` names the mode.
  - `ILK_GET` returns a person's document and its hash with the record. Of an `agent` ILK, whose
    only document is a capability's door's, it returns the hash alone, the door marked or its
    relation cleared too, as of a legal entity. An `ILK_LIST` row carries only `document_hash`,
    and only for an ILK that has one. No replica changes a document.

**An ED's channels come from the IOs that work for it**
([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.2). `ILK_ADD_CHANNEL` to a
virtual person, with no merge (a merge stays `ILK_VIRTUAL`), is `add_virtual_channel`:

- only from an IO whose own ILK, found by its node name, works for the ED as its `channel`:
  `NOT_ITS_CHANNEL` for anyone else, the frontdesk included (SY.cloud, the Cloud relay, is refused
  before, `UNAUTHORIZED`: it adds a channel to its own ILK alone);
- always in the installation-wide scope (`INVALID_SCOPE` for another), never a `cloud` channel
  (`CLOUD_CHANNEL_RESERVED`), and the address unique as the email is (`ADDRESS_TAKEN`);
- the key the ED already holds, its identifying email, is taken over: its owner becomes the IO and
  its id the request's, and no second record is made, so the IO then switches it with
  `ICH_SET_ENABLED`. Another address is a new channel of the IO's, disabled until it enables it;
- `ILK_UPDATE` adds no channel to a virtual person (`ILK_VIRTUAL`).

## A tenant's legal entity

The company a tenant is, its operational part: its name and its structure of positions and general
responsibilities ([digital-executive-v1-layer-3](../digital-executive-v1-layer-3.md) §3, §4, §14
step 1; the reference's [§2.11](../reference/identity.md)). Fluxbee Cloud writes it through
SY.admin, which stamps the tenant Cloud claims; the operator and Archi read it.

- An ILK of type `legal_entity` (the SHM's `ilk_type` 3), one per tenant, its id fixed by the
  tenant (`fluxbee_sdk::legal_entity_ilk_id`). It goes only with its tenant's purge.
- `LEGAL_ENTITY_SET {tenant_id, name}` creates it, or renames it.
- `LEGAL_ENTITY_SET_POSITION {tenant_id, position}` writes one position whole, and
  `LEGAL_ENTITY_REMOVE_POSITION {tenant_id, id}` removes one. Identity applies each change to the
  whole and checks the whole: each refusal names every rule the change breaks.
- `LEGAL_ENTITY_GET {tenant_id, limit?, cursor?}` reads it in pages; a holder who is gone reads as
  nobody (`holder_gone`).
- The structure is the ILK's document, at most 1 MiB, written as `legal-<uuid>_<hash16>.json` in
  the people folder like a person's; `ILK_GET` leaves it out and names its hash.
- `ILK_UPDATE_PERSON {tenant_id, ilk_id, display_name?, phones?, emails?}` changes a registered
  person's name, phones and other emails, each list whole; a contact who wrote first from one of the
  emails merges into the person (FINDINGS A-503). Never the account's email, the key of the
  person's account, and never an ED's data.

## Delete marks, purge removes

Deleting is reversible; purging is physical and final (`delete_ilk`, `restore_ilk`, `purge_ilk`,
`delete_tenant`, `restore_tenant`, `purge_tenant`):

- `ILK_DELETE` marks the ILK (`deleted_at_ms`) and removes it from lookups and from the SHM. Its
  reason is `direct`, or `node_retired` when an orchestrator sends `reason: "node_retired"`: its
  retire mode marks the ILK of a node it took down ([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md)
  §9). Only a `SY.orchestrator@<hive>` may name `reason`, and only with that value; anything else
  answers `INVALID_REQUEST` (`authorize_delete_reason`, `delete_ilk`). It is a mark like any other.
  Its rows stay, so its channel keys, node name and email stay reserved (`ILK_DELETED` for anyone
  who tries to take them). A second delete answers `already_deleted: true`. System ILKs are
  refused (`SYSTEM_ILK_PROTECTED`). No replica changes a node's mark: it publishes its hive's
  system ILKs alone (FINDINGS A-384, A-385).
- `ILK_RESTORE` un-marks it (`ILK_NOT_DELETED` if it was not marked). A person comes back even
  while its tenant is marked; any other ILK waits for its tenant (`TENANT_DELETED`). System ILKs
  are refused (`SYSTEM_ILK_PROTECTED`). An ED's email and channels are checked first, as at its
  birth and its IOs' adds (`check_address_free`, FINDINGS A-377): one that another ILK of any
  tenant holds answers `ADDRESS_TAKEN`, naming the form, never the address, and one another
  marked ILK keeps, `ILK_DELETED`; the ED stays marked. A key an active ILK holds otherwise
  answers `ILK_KEY_CONFLICT`, a person's email only within its tenant.
- `ILK_PURGE` removes a marked ILK and its aliases (`ILK_NOT_DELETED` if it is not marked).
- A purge, an ILK's or a tenant's (which takes the people marked in it), removes the purged
  people's documents (and a capability's door's) from the people folder too, on the primary once the database holds it
  (`run_lifecycle_op`, `remove_people_documents`; FINDINGS A-425, from 0.1.184): their files
  alone, never what a link names, and Syncthing removes them from the workers. A file that cannot
  be removed leaves the purge as it is, and a WARN names the folder for the operator. Up to
  0.1.183 the files stayed on every hive.
- **A system ILK is never deleted: it is retired** (FINDINGS A-191). Only two paths mark one, both
  with a reason that starts with `retired:` (`RETIRED_REASON_PREFIX`): the seed, for a node the
  release no longer runs on the hive (`retired: node`, above), and `ILK_RETIRE_HIVE {hive_id}` for
  a hive SY.admin removed (`retired: hive`, `retire_hive_system_ilks`), which marks each
  well-known system ILK whose `identification.hive_id` and node name are that hive's, answers
  `{hive_id, count, ilk_ids, already_retired}`, and refuses the primary's own hive
  (`HIVE_NOT_REMOVED`). It is SY.admin's alone (`SY.admin@motherbee`), on the primary; like a
  delete, it is written in one transaction, sent to the replicas as `IlkUpsert` deltas, and the
  SHM is rebuilt. Only the seed un-marks one: a release that runs the node again, or the hive
  joined again under the same name, whose replica seeds its ILKs at its start.
- `ILK_PURGE` of a system ILK is taken only for a retired one (`check_ilk_purgeable`), and only from
  SY.admin (`refuse_system_ilk_purge`): the operator purges one that made no history, and an
  orchestrator never purges one. Any other system ILK, one marked for another reason included,
  answers `SYSTEM_ILK_PROTECTED`. The purge reaches every replica: its `IlkDelete` removes a
  replica's retired copy, and a replica that missed it drops it at its next full snapshot.
- `TNT_DELETE` marks the tenant only and never marks an ILK. It is refused while the tenant
  sponsors active tenants (`TENANT_HAS_CHILDREN`) or still has node identities
  (`TENANT_HAS_NODES`: kill and purge them first); the answer reports `people_charged`. Before
  0.1.67 a tenant delete also marked its ILKs; schema migration v4 un-marks those
  (`tenant_marks_no_ilk`).
- `TNT_RESTORE` un-marks the tenant, unless its sponsor is marked.
- `TNT_PURGE` needs a marked tenant and refuses while it sponsors any tenant, has node identities
  or has people charged to it (`TENANT_HAS_PEOPLE`: move them with `ILK_SET_TENANT` first). It
  removes the tenant, its ILKs and the channels in its scope. SY.admin first checks that the
  tenant has no vault secrets (`purge_tenant_vault_block`: `TENANT_HAS_SECRETS`, HTTP 409); its
  public pages refuse nothing, and SY.admin's answer names those still up (`pages_left_up`,
  FINDINGS A-242).

Every write runs on a snapshot of the store, commits in one database transaction and only then
sends its deltas; any error rolls the store back (`run_lifecycle_op`).

## Config

- `hive.yaml` keys listed under "How it starts".
- `CONFIG_GET`/`CONFIG_SET` describe and version the node's control state; `CONFIG_SET` takes no
  secret-bearing field (Model D'). The state is persisted in
  `/var/lib/fluxbee/nodes/SY/SY.identity@<hive>/config.json`.

## State on disk

- PostgreSQL `fluxbee_identity` (primary): `identity_tenants`, `identity_ilks`,
  `identity_ilk_aliases`, `identity_ichs`, `identity_ilk_tenant_history`,
  `identity_schema_migrations`. Migration v5 drops `identity_vocabulary` and
  `identity_tenants.approved_by`, which nothing used (FINDINGS A-218); v6 adds
  `identity_ilks.is_virtual`, v7 `identity_ilks.works_for` and `work_role`, and v8
  `identity_ilks.document` (JSONB) and `document_hash`.
- The people folder (primary): `<blob_root>/people/person-<uuid>_<hash16>.json`, each person's
  newest three documents, and `capability-<uuid>_<hash16>.json`, each capability's door's (above).
- A replica has no database: its state is in memory and in its SHM region, rebuilt from the
  primary at every start.
- `/var/lib/fluxbee/identity/keys/<hive>.key`: sync HMAC keys (0600, directory 0700).
- It reads, never writes, the motherbee's hive registry, `/var/lib/fluxbee/hives/<hive>/`, which
  SY.orchestrator keeps: the primary admits a hive on :9100 only while it is listed there
  (`SyncAdmission`, FINDINGS A-277), and takes a replica's publish only while its hive is listed
  (`replica_system_ilks_to_take`, FINDINGS A-191).

## Failure behavior

- **Postgres secret changes:** on the primary, a `VAULT_SECRET_CHANGED` for `postgres` that
  comes from `SY.vault@<own hive>` makes the process exit with status 0; systemd restarts it with
  the new value (`handle_vault_secret_changed`). Any other origin is refused and logged. A replica
  ignores it. SY.vault's boot re-announcement (`meta.action = "bootstrap"`) restarts it only when
  the vault now answers another secret than the one the pool runs with, asked once in a task of
  its own (FINDINGS A-420, from 0.1.188).
- **Postgres down later:** a write fails with `DB_WRITE_FAILED` (or a `DUPLICATE_*` code for a
  constraint) and the in-memory store is rolled back; reads keep working.
- **Replica cut off:** the sync tasks retry every second; a replica without a baseline does not
  publish its system ILKs: its store is its own seed alone until it holds the primary's.
- **HMAC failure:** the primary logs `identity sync request failed`; the replica logs the failure
  and reconnects.
- **A removed hive still connected:** for a moment after a removal it is the hive's SY.identity
  before its cleanup stops it; otherwise one the cleanup did not reach. For that one, when the
  removal deleted its key, the orchestrator restarts `sy-identity` (`identity_restart:
  restarted`), which ends every session at once (the other replicas reconnect and subscribe
  again); otherwise (`identity_key_cleanup: delete_failed` or `no_key`, or `identity_restart:
  failed`) the primary ends the hive's sessions within one recheck, 10 s (`identity sync session
  closed: the hive is no longer in the registry (removed)`, FINDINGS A-277), and until then logs
  `dropped an identity publish of a hive the registry no longer lists (removed)` for each frame
  it publishes and applies none. From then on, for as long as it runs, each of its reconnects is
  refused: `identity sync request failed` with `auth: hive '<hive>' is not in the hive registry
  (removed or never joined)`, whether or not the removal deleted its key. That is about one a
  second from the cut (its subscription's), and two once its next frame, within 30 s
  (`IDENTITY_PUBLISH_SYSTEM_ILKS_SECS`), finds its publish stream closed: its publish loop reads
  nothing between frames. A request that arrives after the removal on a connection authenticated
  before it is refused too: `auth: hive '<hive>' is no longer in the hive registry (removed after
  its handshake): its <full sync|delta subscription|publish> is refused`. The restart stays
  needed: the recheck reads the registry, not the key, so without it a session opened with a key
  the removal deleted would go on if the hive were joined again within one recheck, since the
  new join's accept lists the hive at once.
- **A hive joined again under a removed hive's name:** since 0.1.139 a fresh join's accept
  deletes a key that survived the removal (its cleanup not reached, `identity_key_cleanup:
  delete_failed`) before it writes anything, and the join's bootstrap generates a new one, so a
  removed box that still runs with the old key is never admitted again; an accept that cannot
  delete the key refuses the join, `IO_ERROR` naming the file (FINDINGS A-301). Before, the new
  join kept the key (`ensure_local_identity_key` keeps a key it finds), and that box was admitted
  again from the accept, its publishes applied again. What stays: a session that box opened with
  the old key before the accept is not closed by the key's deletion, and the recheck finds the
  hive listed again, so after a removal whose key could not be deleted, wait one recheck (10 s)
  before adding the hive again under its name.
- Startup errors (wrong role, bad `hive.yaml`, missing HMAC key on a replica) end the process;
  systemd restarts it every 5 s.

## Health

- `systemctl status sy-identity`; log lines: `identity sync listener ready`,
  `identity sync auth: required (per-hive HMAC)`, `seeded deterministic system ILKs for the
  release's SY nodes of this hive`, `retired the system ILKs of the SY nodes this release no longer
  runs on this hive` (with the nodes), `identity full sync bootstrap applied`, `identity delta
  subscriber registered`.
- `PING` → `PONG {state, database{source, configured, ready}}` and `STATUS` →
  `{role: primary|replica, state, schema_version, config_version, database{..., last_error}}`.
  `state` is `configured`, `missing_secret`, `db_not_ready` or `replica_non_primary`
  (`identity_state_label`).
- `IDENTITY_METRICS` → counts of tenants, ILKs, ICHs, aliases and deleted ILKs.
- `NODE_STATUS_GET` always answers `HEALTHY`; it does not reflect the database.

## SY.admin HTTP routes

On the motherbee (`127.0.0.1:8080`), sent to `SY.identity@<hive in the URL>`:

| Route | Message |
| --- | --- |
| `GET /hives/{hive}/identity/ilks?include_deleted=&pending_signup=&limit=&cursor=` | `ILK_LIST`, in pages |
| `GET /hives/{hive}/identity/ilks/{ilk_id}` | `ILK_GET` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/definition` | `ILK_SET_DEFINITION` |
| `DELETE /hives/{hive}/identity/ilks/{ilk_id}` | `ILK_DELETE` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/restore` | `ILK_RESTORE` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/purge` | `ILK_PURGE` |
| `PUT /hives/{hive}/identity/ilks/{ilk_id}/tenant` | `ILK_SET_TENANT` |
| `GET /hives/{hive}/identity/tenants?include_deleted=&limit=&cursor=` | `TNT_LIST`, in pages |
| `POST /hives/{hive}/identity/tenants` | `TNT_CREATE` |
| `GET` / `PUT /hives/{hive}/identity/tenants/{tenant_id}` | `TNT_GET` / `TNT_UPDATE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/sponsor` | `TNT_SET_SPONSOR` |
| `GET /hives/{hive}/identity/tenants/{tenant_id}/legal-entity?limit=&cursor=` | `LEGAL_ENTITY_GET`, always in pages; its writes have no route: they are Fluxbee Cloud's alone |
| `DELETE /hives/{hive}/identity/tenants/{tenant_id}` | `TNT_DELETE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/restore` | `TNT_RESTORE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/purge` | `TNT_PURGE` |
| `GET /hives/{hive}/identity/tenants/{tenant_id}/nodes` | admin query `list_tenant_nodes` |
| `POST /hives/{hive_id}/system-ilks/retire` (the removed hive; `retire_hive_ilks`, and `DELETE /hives/{hive_id}` once the hive is gone) | `ILK_RETIRE_HIVE` |

`fluxbee-factory-reset` uses the delete and purge routes for every non-system ILK and every
tenant but the root (`purge_identity` in `packaging/fluxbee-factory-reset`); it leaves the system
ILKs, retired ones included.

## Links

- [SY.vault](sy-vault.md): reads the SHM to bind callers and check tenants.
- [rt-gateway](rt-gateway.md): the frontdesk pre-resolve.
- [Operations](../reference/operations.md): `add_hive`, which provisions the sync key.
- `docs/ilk-tenant-model-v1.md`: the tenant model the code cites.
