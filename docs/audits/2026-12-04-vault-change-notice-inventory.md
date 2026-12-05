# SY.vault's change notice: who takes part, and what to review (FINDINGS A-437)

**Date:** 2026-12-04. **State:** input for a review at the root, not done yet.

**Why this exists.** On 2026-12-04 the operator approved a patch for A-420: SY.identity and
SY.storage restarted on SY.vault's boot re-announcement, a second time in every release. The patch
went in with this call: *"es un parche que va a mejorar el problema pero no resolverlo ... este
problema es de fondo del mecanismo"* (it is a patch that eases the problem without solving it; the
problem is in the mechanism itself), to be reviewed properly later, with every party involved.
This document is that list, checked in the code at `d1393df3` plus the A-420 patch. Line numbers
are given where the file did not change with the patch; otherwise the function is named.

## 1. The mechanism

SY.vault runs on the motherbee only. When a secret changes (put, rotate, delete, rollback,
assign), it first answers the caller. Then it broadcasts one `VAULT_SECRET_CHANGED` with scope
`global`, carrying metadata only: resource type, tenant, owner, assigned nodes, version and key.
If an edge owns the secret, that edge also gets a copy addressed to it. At its own boot, SY.vault
re-announces every secret it holds, once, marked `meta.action = "bootstrap"`. Each consumer
filters the notice and reacts on its own. Nothing acknowledges, queues or replays a notice.

## 2. Who takes part

### Producer

- **SY.vault** (src/bin/sy_vault.rs):
  - Runs on the motherbee only (src/release_settings.rs:123, 603-606).
  - Builds the notices in `secret_changed_notices`: the broadcast, plus the copy to an owning
    edge. Each notice gets a new trace_id.
  - Put and assign notify only when something changed. A delete notifies with version 0.
  - Re-announces every secret at its boot in `emit_bootstrap_secret_broadcasts`.
  - A failed send is only logged. Any reply or UNREACHABLE that comes back is dropped by its
    receive loop.
  - The router stamps `src_l2_name` = `SY.vault@<hive>` (src/router/mod.rs:1170).

### Carriers

- **The SDK's sender** (crates/fluxbee_sdk/src/node_client.rs:150-156, 361-364): the outgoing
  queue is emptied at each reconnect. A notice queued while SY.vault's router link is down is lost,
  and `send` still returns Ok.
- **The router** (src/router/mod.rs):
  - Delivery:
    - A broadcast reaches only the nodes registered at that moment (1384-1416), plus sibling
      routers and the WAN hives (1426-1442).
    - A full link answers `LINK_BUSY`, which SY.vault drops. A closed link is skipped silently for
      a broadcast (7975-7997).
    - Nothing acks, queues or replays a notice. The only filter is the trace_id duplicate cache.
  - Security:
    - `vpn_allows_broadcast_between` keeps the broadcast out of the DMZ, because it names every
      key, its tenant and its owners (A-78, 7392-7447). The same check runs on the local, WAN and
      peer paths.
    - The notice is not a protected action, so the router does not check who sends one
      (8112-8140).
- **The SDK's dispatcher** (crates/fluxbee_sdk/src/rpc.rs:27-32, 96-102):
  - Each lane is bounded at 1,024 messages and 8 MiB. A broadcast that finds its lane full is
    refused, and nobody is told.
  - The notice lands in the `system` channel in SY.storage, SY.identity, SY.cognition and SY.edge.
    A pre-pending rule routes it to `system_command` in SY.admin and to `system` in SY.architect.

### Consumers

| Node | Where | Matches by | Origin checked | Reads `bootstrap` | Reaction | Other way to learn of a change after boot |
|---|---|---|---|---|---|---|
| SY.identity (primary only) | `handle_vault_secret_changed`, src/bin/sy_identity.rs | interest: postgres, root tenant, own ILK | yes | yes, since A-420 | exits for a systemd restart; on `bootstrap`, only if the vault answers another secret | none |
| SY.storage | `handle_vault_secret_changed`, src/bin/sy_storage.rs | the same | yes | yes, since A-420 | the same | none ("no polling loop") |
| SY.edge | src/bin/sy_edge.rs:544-640, 3438-3490 | exact key (its TLS); any notice re-resolves channel secrets | yes (`SY.vault@<vault_hive>`) | yes (PB-9) | TLS reloaded in place; a delete keeps serving; an assign is ignored | retries while it waits for TLS (3-300 s) or for a missing channel secret (30 s). A rotated channel token it already holds is not re-read (3500; src/bin/sy_admin.rs:9697) |
| SY.admin | src/bin/sy_admin.rs:4873-4948 | interest: the AI provider's key | no (its comment, 4762, says the notice has no `src_l2_name`, which is out of date) | no | refreshes its executor in place | its next use after the vault gave no answer (2116-2121) |
| SY.architect | src/bin/sy_architect.rs:7787-7870 | interest: AI key and postgres | no | no | refreshes both in place; postgres is swapped live (7865) | none (6732-6733) |
| SY.cognition | src/bin/sy_cognition.rs:4423-4493 | interest: AI key | no | no | updates the secret source it reports | reads the key on every turn (2906) |
| SY.frontdesk.gov | nodes/gov/ai-frontdesk-gov/src/bin/ai_node_runner.rs:1179, 2350-2431 | interest: AI key | no | no | a delete sets it Unconfigured; anything else re-reads the key and resets its LLM gate | reads the key per call once Configured (1409); its gate has none (1230) |
| IO skeleton | nodes/io/skeleton/src/runtime.rs:310-315; control.rs:522-538 | exact key from its config | no | no | re-reads and swaps in place | on reconnect and every 15 min (runtime.rs:386-418). No IO node runs it yet |

**Nodes that ignore the notice:**
- ai.generic (nodes/ai/ai-generic/src/bin/ai_node_runner.rs:1689-1697), which reads its key on
  every call (1223).
- SY.timer (go/sy-timer/main.go:388-402).
- wf-generic (go/nodes/wf/wf-generic/node/dispatch.go:234-237).

**Outside the mechanism:** SY.web reads its keys when SY.admin pushes them, at boot and on retry
(nodes/sy/web/src/exposures.rs:96-125).

### Affected by SY.identity's and SY.storage's restarts

The units have `Restart=always` and `RestartSec=5` (packaging/build-deb.sh:213).

- **SY.orchestrator** (src/bin/sy_orchestrator.rs:2551-2566, 2873-2924): `finish_bootstrap` waits
  up to 30 s for sy-storage to be active, then up to 30 s for its database. Admin commands get
  `ORCHESTRATOR_BOOTING` meanwhile (1479). A timeout makes `main` exit (1382), and systemd restarts
  it. In 0.1.187's deploy the readiness probe retried 19 times in 10.6 s.
- **SY.cloud** (nodes/sy/cloud/src/main.rs:193-212): `ensure_own_ich` asks SY.identity up to 30
  times, 2 s apart, then exits for a restart. In 0.1.183's deploy it failed 4 times during
  identity's second restart; in 0.1.182's, its first attempt timed out.
- **The identity replicas on the spokes** (src/bin/sy_identity.rs, the replica sync): they
  reconnect every second and take the primary's snapshot whole. In 0.1.183, worker1's delta stream
  was refused for about 8 s. Until 0.1.188, a primary that ran without its database served its
  near-empty store to them (A-438); from 0.1.188 it does not start without it.
- **Node spawns and identity writes:** a spawn calls `ILK_REGISTER` (src/bin/sy_orchestrator.rs:
  28630-28637). Identity writes get `DB_NOT_READY` while it has no database.
- **The router's streams to SY.storage:** records wait for it, up to 120 s (src/router/stream.rs:34).
- **firstboot** does not rely on the notice: it restarts vault, then storage and identity, then the
  orchestrator, up to 6 times (packaging/fluxbee-firstboot:61-79).
- **The start order** exists for the boot re-announcement: every vault consumer starts before
  SY.vault, so it is on the router when the announcement goes out (src/release_settings.rs:225-265).

## 3. What the A-420 patch changed (for 0.1.188)

- **What SY.identity and SY.storage keep:** the SHA-256 of the postgres secret their pool runs
  with (`SecretInUse`). They keep it only while their database is ready.
- **What they do with a notice:**
  - A `bootstrap` notice makes them ask the vault once, in a task of their own:
    `VaultClient::still_resolves_to` in crates/fluxbee_sdk/src/vault.rs, called from
    `confirm_postgres_secret_or_restart`. They restart only if the vault now answers another
    secret, none, or nothing.
  - A notice that is not `bootstrap`, or any notice while they run without a database, restarts
    them as before.
- **Peer precedent:** SY.edge already handles its TLS key this way (PB-9).
- **What it leaves:** everything in section 4.

## 4. Weaknesses at the root

1. **A restart to take a secret.** SY.identity and SY.storage exit on any matching change, assign
   and delete included. SY.architect swaps the same postgres secret live, so a live swap is
   possible. SY.storage's own comment puts the cost at moving its tasks to a shared, swappable
   backend.
2. **Fire-and-forget delivery.** There is no ack, queue or replay. A notice is lost when:
   - SY.vault's link is down, since the SDK empties its send queue on reconnect;
   - the consumer is not registered;
   - a lane or link is full.

   For five consumers (identity, storage, architect, the frontdesk's gate, and admin once the vault
   answered), the notice is the only way to learn of a change after boot.
3. **A one-shot boot re-announcement to everyone.** It mixes two needs. One is waking a consumer
   that gave up waiting for the vault. The other is resyncing a consumer that missed a notice.
   Neither is served well: a consumer that is not listening at that moment misses it, and the
   consumers already in sync are disturbed. The start-order rule exists only so it lands.
4. **No identity of a value in the notice.** A rollback restores the old version number
   (`rollback` in src/bin/sy_vault.rs; its test asserts it), and the next rotate gives that number
   to another value. So a consumer cannot tell a change without reading the secret. SY.edge
   identifies its certificate by fingerprint for this reason (src/bin/sy_edge.rs:3409-3411).
5. **Eight handlers, written apart.**
   - Only three of the eight check the origin.
   - They use two matching models (interest, exact key).
   - The same predicate is written twice (crates/fluxbee_sdk/src/control_rules.rs:123,
     crates/fluxbee_ai_sdk/src/control_plane.rs:151).
   - Four nodes each define their own `VaultWait` enum (src/bin/sy_admin.rs:1947,
     src/bin/sy_architect.rs:6786, src/bin/sy_cognition.rs:4231, the frontdesk's runner:168).
6. **Stale descriptions.** SY.admin's comment says the notice has no `src_l2_name`. The comment in
   SY.vault's send path said "consumers will retry on next poll/refresh", which holds only for the
   consumers named in the last column of the table.

## 5. Questions for the review

1. **Restarts:** should any node restart to take a secret, or should every consumer swap it live,
   as SY.architect does?
2. **Push or pull:**
   - Should every consumer resync on its own, on reconnect and periodically, as the IO skeleton
     does?
   - If so, is the boot re-announcement still needed, and is the start-order rule?
3. **Identity of a value:** should a notice carry an identity of the value that never repeats (a
   generation number, or a keyed fingerprint), so a consumer can tell a change without reading?
4. **Delivery:** does a change need an ack and a replay, or is a resync on reconnect enough?
5. **One shared consumer:** should a single piece in the SDK own the origin check, the matching,
   the `bootstrap` handling and the reaction, replacing eight handlers?
6. **Origin checks:** should the five handlers without one get it (SY.admin, SY.architect,
   SY.cognition, SY.frontdesk.gov, the IO skeleton)?
7. **The edge's channel secrets:** should a rotated token the edge already holds be re-read?
8. **A database created on any start:** SY.identity and SY.storage create their database whenever
   it is missing. A postgres secret rotated to another server makes identity start with an empty
   store (A-439, parked by the operator: no new duty for the installer).

## 6. Related findings

- **A-420:** the double restart, patched.
- **A-438:** a primary without its database served an empty store to the replicas; from 0.1.188
  it does not start.
- **A-439:** the databases created on any start (parked).
- **A-17:** a replica without a primary.
- **A-78:** the broadcast kept out of the DMZ.
- **A-200:** one read for the re-announcement.
- **PB-9:** SY.edge and the `bootstrap` mark.
