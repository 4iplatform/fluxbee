# SY.edge / INGRESS — Specification v6 (canonical)

**Status:** design-complete for alpha, grounded in code. Supersedes `edge-ingress-spec-v5.md`.

**The shared door (agreed 2026-12-30):** one address for a channel's provider, handed to every node
of that channel ([§18](#18-the-shared-door)). It takes the place of the fan-out built in July.
Its part in SY.edge and SY.admin is live since 0.1.240 and gated on 8.x (§18.9, §18.11); the IO
side is not yet.

**What changed from v5 (the model was corrected against the code):**
- The public URL **is an `ICH`** — the channel identity that already exists in `SY.identity`
  (`IchEntry`, deterministic `ich:uuid` from the channel's type and what names it outside, with the
  node that operates it stored in it). Not a bespoke minted "hash". The `ICH` is the channel and
  the discriminator; `url ↔ ICH`.
- Publication is renamed **externalize** and is **self-service by the OWNING IO node, sent DIRECTLY
  to `SY.admin`** (not via archi/operator, not to the edge). This mirrors how `orchestrator`/
  `frontdesk` go directly to `SY.identity` for `ILK_REGISTER`. Authorized by an `IO.`-prefix grant
  + `requester == the ICH's owner` — one-to-one, never anyone-to-anyone.
- The two planes are kept strictly apart: **identity holds the ilk and its ICH** (`ILK_ADD_CHANNEL`,
  node→`SY.identity`); **admin externalizes** (node→`SY.admin`). v5's confusion came from mixing them.
- The entry **token** is minted by **`SY.admin` during externalize** (vault writes are admin-only),
  stored in `SY.vault` owned by the node's ilk, placed in the edge row and returned to the node.
- The edge **carries** the `ICH` (an opaque tag it stamps into `meta.ich`) but never resolves it —
  correcting v5's over-strong "no ICH at the edge."

---

## 1. Goal

Expose selected internal **IO-node channels** at public HTTPS URLs, on a **disposable** DMZ box,
where each URL is a channel `ICH`, the exposure is **self-requested by the owning IO node** through
the normal admin command plane, with **no inbound path into the mesh control plane** and the edge
**holding nothing about identity and nothing irreplaceable**.

---

## 2. Invariants (load-bearing)

- **I1 — The edge only forwards to IO nodes.** Enforced at externalize by the `IO.`-prefix grant
  (§7). Everything to expose is modeled as an IO node (I7).
- **I2 — No path from the public internet to the admin plane.** Internet inbound terminates at an
  IO node; `SY.admin` is reachable only from inside the mesh.
- **I3 — The DMZ box holds nothing irreplaceable.** The edge may be reimaged at any time and must
  converge from an authority **inside** the mesh. It persists only its own TLS material and a
  rebuildable cache. **This is why externalize goes through admin, not to the edge** (§7.1).
- **I4 — One authority per fact.** The externalized-channel binding has exactly one authoritative
  holder inside the mesh; the *originator* of a change (the IO node, later archi) does not change
  who is authoritative.
- **I5 — The router stays dumb.** L2 routing knows `name → reachability`, nothing about auth/
  tenants/channels. The router is untouched by ingress.
- **I6 — The edge is outside the identity frontier.** It holds no `ilk`, no identity SHM, and never
  resolves `ilk`/`ICH`. It routes on `ICH → owner_l2_name` (a value handed to it) and stamps the
  `ICH` verbatim.
- *(2026-10-23) The edge gets a third surface, a reverse proxy to one fixed internal upstream
  (io.web) over mutual TLS: [io-web-v2](io-web-v2.md). I1 holds (io.web is an IO node); I7 now
  counts three behaviors: channels, static artifacts, the proxy.*
- **I7 — Special cases live on the IO side, never on the edge.** The edge has one behavior and
  never grows; new capabilities are absorbed by IO nodes.
- *(2026-12-30) The fan-out built in July put one provider's words in the edge's code (Meta's
  greeting, Meta's signature header). The shared door (§18) takes them out: a provider's
  particulars are data its IO node declares, and the edge reads them (built: §18.11).*
- **I8 — Externalize is self-service by the owning IO node.** The node that owns a channel `ICH`
  requests its own exposure, directly to `SY.admin`, gated by `IO.`-prefix + `requester ==
  owner_l2_name`. One-to-one. A node can only externalize a channel it owns; it can never repoint
  or expose another node.
- *(2026-12-30) A shared door (§18) has no owning node, so I8 cannot authorize it: it is the
  operator's act, asked once for a channel. I8 holds unchanged for a row with one owner.*
- *(2026-12-31) A channel's node asks for its own channel's door, and SY.admin admits it for
  that channel alone (§18.12, built in 0.1.241). Closing a door stays the operator's.*

---

## 3. The identity frontier

`SY.identity` owns the entity registry: `ilk ↔ { type, node_name (L2), tenant, ICH…, definition }`,
in PostgreSQL (primary) + `jsr-identity` SHM (every hive **except ingress/egress**). Any in-mesh
node resolves `ilk`/`ICH` locally from SHM; the edge cannot (no SHM there).

- **Inside the frontier:** `ilk`/`ICH` exist and resolve.
- **Outside (the edge):** only `ICH → owner_l2_name`, handed down pre-resolved.

The `ilk` is used **once, inside, at externalize-time** to authorize + resolve; it **never crosses
to the edge**.

---

## 4. `ICH` — the channel identity (the central concept)

Grounded in `crates/fluxbee_sdk/src/identity.rs`:

- **An `ICH` is a unique channel:** what a node connects, of the ILK that speaks through it
  ([the ICH and a person's identifiers](ich-and-identifiers-v1.md) §5). `stable_ich_id(channel_type,
  outside_name) = ich:uuid5(type:outside name)`, both in lower case (`identity.rs`) — deterministic,
  unique system-wide, opaque (a UUID; leaks no type or name). The node that connects the channel
  computes it and writes the channel in identity (`ILK_ADD_CHANNEL`).
- **The node that operates it is stored in the ICH.** `IchEntry { ich_id, ilk_id, channel_type,
  node, … }` (`identity.rs`), with no address and no switch: a channel exists while its node
  connects it. So `ICH → node` is a **direct read** in
  identity SHM — no `ilk → L2` hop. That node is the `owner_l2_name` of this page.
- **`ICH` already flows on messages:** `Meta.ich: Option<String>` (`protocol.rs:57`); io-nodes route
  channels by it (e.g. io-slack `meta.ich = "slack://T123"`).

**`url ↔ ICH`.** The public URL is `/e/<ICH>`. The edge maps `ICH → owner_l2_name`, forwards to that
node, and stamps `meta.ich = <ICH>` so the node knows exactly which channel the request is for. The
`ICH` is the **discriminator**: one IO node can own many channels (many ICHs), each a distinct URL,
all disambiguated by `meta.ich` — with **zero** extra edge state.

---

## 5. Two planes (never mix them — the v5 poison)

| Plane | Action | Authority | Who initiates | Authz |
|---|---|---|---|---|
| **Identity** | write the node's channel, its `ICH`, on the `ilk` that speaks through it | `SY.identity` | the node | `is_authorized` prefix/exact (`ILK_ADD_CHANNEL → ["IO."]`, and SY.cloud by its exact name) |
| **Command** | **externalize** an `ICH`; **config** the edge | `SY.admin` (the one command runner) | the node (externalize) / operator (config) | admin per-action grant (§7.2) |

The `ICH` already exists (identity plane) when the node externalizes it (command plane). Admin does
not create the channel; it exposes it.

---

## 6. The SY.edge node (aseptic)

- **Role/placement:** `role: Ingress`, dedicated DMZ hive, two NICs (public `:443`, internal WAN).
  The single public door. **No `SY.identity`, no vault beyond its own TLS material.**
- **Self label a fuego:** `self_ilk = deterministic_system_ilk_id("SY.edge@<hive>")` — a fixed
  self-label to sign its own frames; **not** a registry lookup (it can't reach identity). It is
  **untrusted at core** (the trust boundary is the router-stamped `src_l2_name`); may be dropped.
- **Born with ZERO endpoints.** No seed. The cache converges purely from admin pushes (I3).
- **Holds:** its own TLS cert/key; a live routing cache `ICH → { owner_l2_name, inbound_family,
  auth_mode, secret?, methods? }` (SHM, `Arc<RwLock<HashMap>>`, whole-map replace, monotonic
  version); its own node config (§9). **No `ilk`, no identity SHM, no authoritative set.**
- **Reachability constrained (M3 — partial, code-verified):** blanket DMZ→system reachability is
  denied, but NOT via `sy-config-routes` (the ingress's is generated empty). The actual gate is the
  router's `vpn_allows_between` edge rule (`src/router/mod.rs`): it short-circuits on any edge src/dst
  and today permits the edge to reach any `IO.`-node (data) + `SY.admin@motherbee` (control) +
  `SY.vault` (VAULT_GET only), rejecting all other system nodes. Per-handler owner-scoping (edge
  reaches ONLY the owners of its currently-externalized channels) is **deferred to EDGE-05 Phase 2** —
  it needs a durable `SY.identity` "externalized" attribute first, else the check is self-certifying.

---

## 7. `externalize` — the operation (self-service, IO → admin)

### 7.1 Why direct to admin, never to the edge
By **I3** the edge holds nothing rebuildable-only-from-itself. If a node registered directly on the
edge, the edge would **become the authority** — a reimage would lose the bindings. And the edge is
dumb: no identity to resolve `ICH → owner`, nothing to authorize. So the durable authority lives
**inside** (`SY.admin`, which runs commands and has identity SHM); the node sends `externalize`
directly to admin; admin pushes the resolved cache to the edge; the edge converges.

This mirrors the existing pattern: `orchestrator`/`frontdesk` send `ILK_REGISTER` **directly to
`SY.identity`** (`allowed_exacts`, `identity.rs:1798`). Here IO nodes send `externalize` **directly
to `SY.admin`**.

### 7.2 Authz — an `IO.`-prefix grant + ownership
`SY.admin` today gates protected actions to `SY.admin` origin (`admin_origin_authorized`,
`sy_admin.rs:2583/2637`). `externalize` needs a **per-action grant** mirroring identity's
`allowed_prefixes` (`identity.rs:1762`):
- the router-stamped `src_l2_name` must start with `IO.` (I1: IO-only), **and**
- `resolve(ICH).owner_l2_name == src_l2_name` (I8: one-to-one — you externalize only your own
  channel; `src_l2_name` is un-forgeable, router-stamped at `mod.rs:975`).

**Extensibility:** later, to let archi externalize on behalf of something, add `SY.architect@` to the
grant's `allowed_exacts` — one line, no redesign.

### 7.3 Command shapes
```
externalize      { ich, inbound_family, auth_mode, methods? }
                 → { url:"/e/<ich>", owner_l2_name, token?, version }
unexternalize    { ich } → { removed, version }
list_externalized { }    → { channels:[ {ich, url, inbound_family, auth_mode, methods} ], version }
```
The caller passes only its **own** `ICH`. It never passes `owner_l2_name` (admin reads it),
never a hash (the ICH *is* the url), never an ilk (frontier).

### 7.4 Full flow
```
IO node (e.g. IO.cloud) ── externalize {ich, inbound_family, auth_mode} ──► SY.admin   (direct, in-mesh)
   router stamps src_l2_name = "IO.cloud@<hive>"                    ◄── un-forgeable (mod.rs:975)
   admin:
     ├─ grant check: src_l2_name starts with "IO."                 ◄── I1
     ├─ resolve ICH → owner_l2_name (identity SHM) ; owner == src_l2_name?   ◄── I8, one-to-one
     ├─ if auth_mode=shared-secret: mint token → vault_put owned by target Edge (§8)
     ├─ record durable binding (inside the mesh, §12)
     └─ EDGE_OPEN_URL {row} ──► SY.edge@<ingress-hive>    # addressed service command (§7.6)
          admin BLOCKS on EDGE_OPEN_URL_RESPONSE           # the URL is "published" only once the edge acks
   edge: upsert the row by ich  →  EDGE_OPEN_URL_RESPONSE { ok, url }
   response to the node: { url:"/e/<ich>", token? }        # whole chain synchronous: IO ◄ admin ◄ edge
```
The externalize request travels the **internal mesh** (IO.cloud → SY.admin), never through the edge
— so there is no bootstrap chicken-and-egg (§10).

### 7.6 The admin→edge leg is a COMMAND, not a config push (lab-corrected)
Opening/closing a URL is a **verified service directive**, not the edge's config. It is delivered as
an **addressed request/response**: `EDGE_OPEN_URL` / `EDGE_CLOSE_URL` (Unicast to the edge, acked with
`*_RESPONSE`). Consequences:
- **Cross-hive works with zero router changes.** An addressed command routes like any node RPC
  (`ForwardHive`); it is NOT a `CONFIG_CHANGED` broadcast, which the peer router used to swallow
  — that silently dropped the endpoint push to a remote edge (the bug the ingress lab surfaced).
  (Since 0.1.44 the router gives CONFIG_CHANGED no special treatment, and it carries only the user
  OPA policy.)
- **Synchronous confirmation.** Admin blocks on the ack, so the IO node is told `ok` only after the
  edge actually holds the row. No fire-and-forget.
- **Per-URL, not whole-table-replace.** Each `EDGE_OPEN_URL` upserts one `ich`; `EDGE_CLOSE_URL`
  removes one. (The old whole-map replace wiped every other URL on each externalize — gone.)
- **Distinct from `node_config` (§9).** `set/get_node_config` is the edge's OWN config; it never
  carried endpoints. The prior `CONFIG_CHANGED subsystem=endpoints`/`node_config` overload was the
  "under-the-table" muddle and is removed from the edge.

### 7.5 Request path (runtime)
Per external request to `/e/<ich>`:
```
meta.msg_type       = inbound_family                 # Option A — the target's own family
meta.ich            = <ich>                           # the channel discriminator (stamped verbatim)
routing.dst         = Unicast(owner_l2_name)          # Option Z — pre-resolved L2 name
routing.src_l2_name = SY.edge@<hive>                  # so the reply routes back by name
context             = { method, path, query, headers* }   # *allowlist (M2)
payload             = body passthrough (JSON / utf8 / base64)
```
**No `dst_ilk`, no `ilk`.** Envelope cap 64 KiB. Reply correlated purely by `trace_id`
(`send_with_matcher` + `RouteMatch::Any` + anti-shadowing guard for `UNREACHABLE`/`TTL`; return-leg
`UNREACHABLE` surfaced as a fast 502, not a blocked `HANDLER_TIMEOUT` — M4).

**Since 0.1.84** ([io.web v2](io-web-v2.md) §11.1; [SY.edge](nodes/sy-edge.md)): the edge picks
each request's host before its path. Only the main name its certificate tells, an IP literal, or
no host reach `/e/`; a web host that SY.admin declared (`EDGE_WEB_ROUTES`), and any other host,
get 404. An `/e/` error answers a fixed body per code; the error's detail (trace, target, family)
stays in the edge's log (A-88). A request body slower than the door's pace, or not whole in 30 s,
ends its connection (A-86).

---

## 8. The entry token — in vault, fetched by the edge (secret_ref)

If `auth_mode = shared-secret`, the channel needs an entry credential. Because **vault writes are
admin-only** (`handle_put` requires `is_well_known_admin`), the flow routes through admin.

**Implemented (`secret_ref`, lab-validated 2026-07-05):** on `externalize` of a shared-secret channel,
admin `vault_put`s the secret **owned by the EDGE's ilk** (`owner_node = SY.edge@<hive>`, so the edge —
which has no identity SHM — reads it back by its deterministic-owner match, like the TLS cert), under a
stable key `edge_channel_secret:<ich>`. The `EDGE_OPEN_URL` ships only the **`secret_ref`** (the vault
key), NEVER the value. The edge fetches the secret from vault by ref (`resolve_secrets`) on open AND at
boot — so shared-secret channels **warm-start** and the value **never touches the DMZ disk** (only the
ref is persisted). The edge checks `Authorization: Bearer <secret>` locally against the fetched value.
Lab: `curl` no-auth/wrong → 401, correct → 200; kill+restart edge → re-fetch by ref → 200; grep of the
on-disk file for the secret value = 0.

**admin-MINT — DONE (lab-validated 2026-07-05).** When the caller does NOT supply a `secret`, admin
mints a strong random token (256 bits, two v4 UUIDs — `mint_entry_token`), stores it in vault as
above, and returns it in the externalize response `payload.token` (the node → its external clients).
A caller-supplied `secret` is still honored as an explicit opt-out. Lab: externalize shared-secret
with no secret → response carried a 64-hex token → `curl` with `Bearer <token>` → 200.

**Deferred:**
- **Per-request vault check (hardening):** the edge asks vault per request so the token never sits in
  DMZ RAM at all (today it's fetched once into RAM).

---

## 9. `set/get_node_config` — the edge's own config (distinct surface)

The edge's **own** params (DNS resolver, NIC/public-IP `expected_public_ip_cidr`, `listen`, TLS
material, `log_level`) are ordinary **node config** via generic `set/get_node_config` — through
admin, like any node. Distinct from externalize (§5/§7.6): `node_config` is the edge configuring
**itself**; it NEVER carries the URL table (a service the edge gives to others).

**Corrected (lab):** the edge used to treat `CONFIG_CHANGED subsystem="endpoints"` **and**
`"node_config"` identically — both replaced the endpoint table. That conflation is removed; the
endpoint table is now driven only by `EDGE_OPEN_URL`/`EDGE_CLOSE_URL` (§7.6), and `node_config` is
free for its real purpose.

**DONE (lab-validated 2026-07-05).** The edge handles `CONFIG_SET`/`CONFIG_GET` (`apply_node_config`,
via the generic `set/get_node_config` admin surface) and applies its OWN config live where it can: a
`log_level` change reloads the tracing filter in-process (no restart), and any other key is reported
back as `restart_required` (rebind `:443`, change NIC, swap TLS need a process restart). `CONFIG_GET`
returns the effective `log_level`. Lab: `config-set log_level` → `applied:[log_level]` + the filter
changed live; `config-set listen` → `restart_required:[listen]`; `config-get` → the effective level.
(Deferred: live DNS resolver — the current edge forwards by mesh L2 name, no DNS in the hot path.)

**DNS split:** the edge's own *resolver* is node config (here). The public *zone record*
(`fluxbee.ai/e/…` → edge IP) is an external DNS-zone op at core, deferred behind the wildcard cert.

---

## 10. `IO.cloud` — the cloud manager, in-mesh

`IO.cloud` is Fluxbee Cloud's relay into the mesh: a managed node on the motherbee that translates
each Cloud op into an `ADMIN_COMMAND` to SY.admin. It lives inside the mesh, never in the DMZ hive.
The operator opens its public door through the edge with
`POST /hives/{hive}/cloud/endpoint {"edge_node":"SY.edge@<edge hive>"}`, which mints the bearer.
The contract Cloud uses, the door and its checks: `docs/io-cloud-api.md`. The first design of this
section is in `docs/history/io-cloud-spec-v1.md`.

---

## 11. Security model — why gap #1 dissolves

The audit's #1 (edge routing table replaceable with zero sender verification) was real **only under
the wrong model** (an operator binding an *arbitrary* ilk to a hash → repoint/expose any node). The
self-externalize model **deletes that primitive**:
- `owner_l2_name` = the requester itself (router-stamped) → **you cannot repoint or expose a third
  party**, only make a door to your own channel.
- `IO.`-prefix grant → non-IO cannot externalize (I1).
- Closed mesh (I2) → no external actor can externalize.
- The entry **token** gates who *enters* the door.

What remains is minor and matches the invariants: the edge trusts its **local relay** for cache
pushes (defense-in-depth; but the edge is a DMZ cache — if the DMZ is compromised the cache is moot,
and the **durable** authority is inside, I3). The heavy "protected-action + admin-origin + edge-gate"
stack proposed earlier was defending a threat this model removes.

### 11.1 ✅ CLOSED — the `externalize`/`unexternalize` authz gate

**Status: implemented + lab-validated (2026-07-05).** `SY.admin` gates node-originated
`externalize`/`unexternalize` in `authorize_channel_command` (`sy_admin.rs`), threading the
router-stamped `caller_l2_name` (`msg.routing.src_l2_name`, un-forgeable) down to the handlers:
- **I1** — `caller` must start with `IO.` (only IO nodes may open/close a public channel).
- **I8** — the identity-resolved `owner_l2_name` of the `ICH` must equal `caller` (you act only on
  your OWN channel). Neither value comes from `params`.
- Trusted internal paths (HTTP operator / architect executor) pass `caller = None` and bypass — the
  gate is specifically about untrusted node origins.

Rejections return `UNAUTHORIZED` (HTTP 403). Lab proof: `IO.cloud` externalizing its own ICH →
`ok` → `curl /e/<ich>` 200; a second node `IO.web` attempting the SAME ICH → `UNAUTHORIZED` "a node
may act only on its own channel (I8); owner=IO.cloud@…, caller=IO.web@…". Unit-tested
(`externalize_authz_gate_io_prefix_and_ownership`). This closes the reopened form of audit gap #1.

---

## 12. Where the durable binding lives (the one open item)

**Implemented (step 1, 2026-07-05): the edge warm-starts from its own on-disk route cache.** The edge
now persists its route table (`ich → owner_l2_name, inbound_family, auth_mode, methods`) to
`edge.endpoints.json` on every `EDGE_OPEN_URL`/`EDGE_CLOSE_URL` (atomic temp+rename) and reloads it at
boot — so a restart/reboot recovers instantly (no 404 window) instead of born-zero. This relaxes I3
**only for the routes** (the edge's own operational state); it holds **no secrets** — the shared-secret
value is NEVER written to disk (only the route survives; a future `secret_ref` will re-fetch it from
vault at boot, like the TLS cert). Lab-validated: open URL → kill edge → it reloads `endpoints=1` and
serves 200 with no re-externalize; the secret never hits disk.

The disk cache covers restart/reboot. A **reimage** (disk wiped) still relies on re-externalize
(the IO nodes re-open at their own boot — option (a), chosen for simplicity). A durable-in-identity
backstop (below) is deferred; add it only if "edge empty until the IO nodes reboot" becomes a problem.

The externalized-channel binding is authoritative **inside the mesh**. Two shapes, both inside, both
edge-invisible:
- **As an `ICH` attribute in `SY.identity`** — reuse `IchEntry`'s flags for an "externalized"
  bit + the URL; free auto-propagation, single owner, `list_externalized` = an SHM read, `IO.cloud`
  reads it from identity. Cost: `auth_mode`/`secret`/`methods` are not identity → split to a small
  operational side-table.
- **As a separate operational table owned by admin/orchestrator** that *references* identity for
  resolution. Clean auth separation; cost: must react to identity `node_name` changes to re-render.

Parked consciously — the edge receives `ICH → owner_l2_name` either way.

---

## 13. `add_ingress` — provisioning (alpha deployability blockers)

**H1/H2/H3 RESOLVED + lab-validated (commit `1c2f507`).**

- **H1 — package `sy-edge` — DONE.** `packaging/build-deb.sh` adds `sy-edge:sy_edge` to
  `RUST_BINS` (staged into `/usr/bin` + `dist/core/bin`, auto-hashed into the core manifest) and a
  dedicated unit `After=network.target rt-gateway.service` / `Wants=rt-gateway.service`. **Note (code-
  verified):** the unit does NOT order `sy-vault.service` — an ingress hive has no local `sy-vault`;
  the edge fetches its TLS cert from the **motherbee** `SY.vault` over the mesh at boot
  (`fetch_tls_config_from_vault`), fail-closed, with `Restart=always` retrying until the mesh is up.
  `deb-prerm` stops it. Verified
  inside the built `.deb`: binary + unit + manifest entry present — the `MANIFEST_INVALID` gate now passes.
- **H2 — ingress `system_nodes` template — DONE.** `config/hive.yaml` +
  `packaging/hive.yaml.example` ship `system_nodes.ingress = [SY.config.routes, SY.edge]`, so
  `system_nodes_for_role(_, Ingress)` resolves and `add_hive role=ingress` no longer aborts.
- **H3 — TLS on `IngressSection`, fail-closed — DONE.** `IngressSection` accepts
  `ingress.tls_vault_key` + `vault_hive` (YAML-scalar-guarded) and renders them into the remote
  `edge:` block; absent them the edge sets `tls_requested=false` and binds cleartext, so an HTTPS
  ingress **requires** `tls_vault_key` + the secret seeded (owner `SY.edge@<edge_hive>`).
  Lab-proof: real `*.fluxbee.ai` cert seeded into `SY.vault`, edge fetched it by its deterministic
  ilk and bound HTTPS; `curl https .../e/<ich>` → 200 with the Sectigo cert served.
- **Edge born zero, then warm:** on the FIRST boot the seed file is empty/absent and endpoints
  arrive only via externalize (kills M1's "malformed seed → all-404"). From then on the edge
  **persists** its route table there (§12) and warm-starts from it on later restarts/reboots.

---

## 14. Static public artifacts: bounded local-serving exception

The edge's normal path is still `ICH → forward`: webhooks, APIs and commands live in IO nodes.
Large artifacts are the one accepted exception, because their bytes neither fit in nor should travel
in the mesh's envelope. For `/public/<key>`, `SY.edge` serves a file from a local receive-only
replica, and only if a row pushed by `SY.admin` exists for it.

Authority does not move to the edge: the producer calls admin directly, admin derives its tenant and
tells `IO.blob` to curate the file. The edge keeps only `{capability -> public_name + policy + expiry}`
and neither lists nor resolves tenants. See `io-blob-spec-v1.md` for the limits of this exception.

**Status 2026-07-17:** implemented and validated on Proxmox from a clean clone. `add_ingress`
installs Syncthing and links only `fluxbee-blob-public` (`sendonly` on the motherbee, `receiveonly`
on the ingress); `/public/:key` serves the registry admin acknowledged, with expiry, ETag, ranges, a
semaphore and an HTML sandbox. The lab verified a real replica, serving after a reboot and a
symmetric teardown. What remains is a product smoke: publish, expiry and unpublish from a real AI
or IO node.

---

## 15. Alpha scope line

**In scope:**
1. `externalize`/`unexternalize`/`list_externalized` as `SY.admin` commands, IO→admin direct,
   `IO.`-prefix grant + owner check (§7). Closes #1.
2. Edge row reshaped to `ICH → { owner_l2_name, inbound_family, auth_mode, secret?, methods? }`;
   stamp `meta.ich`; **remove `ilk`/`dst_ilk`** (§4, §7.5).
3. Edge **born zero** (no seed) + converge from pushes (§6).
4. Admin-minted entry token → vault owned-by-node, edge-local check (§8).
5. Package `sy-edge` (H1), ingress `system_nodes` template (H2), fail-closed public TLS (H3).
6. Header allowlist (**M2 — DONE**: `ALLOWED_REQUEST_HEADERS` fail-closed allowlist, raw bearer +
   every unnamed header dropped inward), bounded pending map → 503 (**L1 — DONE**: `MAX_INFLIGHT`
   semaphore in `invoke`, sheds fast at capacity), return-leg `UNREACHABLE` handling (**M4 — DONE**:
   fast 502, not a blocked timeout), scope down edge reachability (**M3 — partial**: router
   `vpn_allows_between` edge gate; per-handler owner-scope deferred to EDGE-05 Phase 2).
7. Cross-hive topology (H4): **CLOSED** — multi-hop cross-hive relay is now built (`65a3ff0`, the
   WAN reachability plane / Option B), so a spoke reaches a non-adjacent hive via the hub; the old
   adjacent-hub-or-same-hive limit no longer applies.

**Deferred by design:** the durable-binding shape decision (§12); edge-asks-vault token check;
`IO.cloud` end-user-ilk subject authz (Cloud's bearer is the alpha authority); a tenant check on
every artifact GET (v1 starts with the link capability); ~~multi-hop cross-hive~~ (BUILT, `65a3ff0`); JWT; ~~ACME~~ (BUILT
in 0.1.82: SY.admin's ACME client, [acme-edge-certificates-v1](acme-edge-certificates-v1.md)); public-zone
DNS (wildcard sidesteps); WS/SSE (not served: the door speaks HTTP/1 with no upgrade, and since
0.1.85 a web host answers an upgrade with 400 `UPGRADE_NOT_ALLOWED`, `src/bin/sy_edge.rs`); the
edge `config` subsystem (thread B) if not needed for the first proof.

---

## 16. Build order

1. **Reshape the edge row + forward** to the ICH model (`ICH → owner_l2_name`, stamp `meta.ich`,
   drop `ilk`/`dst_ilk`) and re-validate the forward pipe with an **IO handler** (not AI.test.gov).
2. **`externalize` command** in `SY.admin` + the `IO.`-prefix/owner grant + push to edge → closes #1
   and proves the real self-service flow.
3. **Admin-minted token** → vault owned-by-node, edge-local door check.
4. **H1 + H2 + H3** — a real from-scratch TLS-serving ingress that boots **zero** and converges.
5. **`IO.cloud` — DONE for alpha provisioning:** an authenticated bootstrap externalize and a bounded
   relay of tenant, token and spawn. Each product's runtime and the end user's identity are later
   verticals.
6. **M2/M3/M4/L1** — finish the non-deferred alpha surface.
7. Thread B (`config` subsystem) + spec/checklist cleanup.

---

## 17. Reference — file:line anchors

- **ICH:** `identity.rs` — `IchEntry` (its `node`), `IdentityChannel`, `stable_ich_id`,
  `read_identity_directory_from_*` (its `channels`); `Meta.ich` in
  `protocol.rs`.
- **Self-service authz pattern:** `identity.rs` — `is_authorized` (2815), `allowed_prefixes`
  `ILK_PROVISION → ["IO."]` (1762), `allowed_exacts` `ILK_REGISTER` (1798); router stamps
  `src_l2_name` (`mod.rs:975`, WAN 2848/3614).
- **Admin command plane:** `sy_admin.rs` — `ADMIN_ACTIONS` (68–100), `INTERNAL_ACTION_REGISTRY`
  (2941), `handle_admin_command` (2251/10300), `admin_origin_authorized` (2583/2637),
  `normalize_vault_put_payload` owner resolve (10885), action-help (7104+).
- **Vault (admin-only write, dedicated-owner read):** `sy_vault.rs` `handle_put` (is_well_known_admin);
  `VaultClient.get` dedicated-owner.
- **Delivery (verified):** `sy_orchestrator.rs` `send_node_config_changed_signal` (9852–9888;
  generalize `subsystem` + real `src_l2_name`, drop `:9861` `None`); router LOCAL CONFIG_CHANGED
  **broadcasts to local nodes** (`mod.rs:795-801`), peer path **swallows** (`3578`).
- **Edge (to reshape):** `sy_edge.rs` — forward+reply (716–885), hot-swap loop (259–283),
  `EndpointRow`/`EndpointEntry` (485/500 — becomes `ICH → owner_l2_name`, drop `ilk`, add `meta.ich`
  stamp), fail-closed TLS (205–245), `filter_request_headers` (allowlist M2).
- **add_ingress:** `sy_orchestrator.rs` `add_ingress_hive_flow` (17515), `IngressSection` (180),
  manifest gate (17677); packaging `packaging/build-deb.sh`; template
  `config/hive.yaml`, `packaging/hive.yaml.example`.

---

## 18. The shared door

Decided with the operator on 2026-12-30, in the talk on io.chat.slack
([io-slack-v1](io/io-slack-v1.md) §12.10 and §12.11). §18.1 to §18.10 are the text as agreed.
The part of SY.edge and SY.admin is built, and §18.11 says how, with what the build made exact.
The IO side (§18.6): the skeleton's part is built in 0.1.241, and the first node that declares a
door is Slack's. The code as it is: the pages of
[SY.edge](nodes/sy-edge.md) and [SY.admin](nodes/sy-admin.md).

### 18.1 What it is

- **The problem.** Some providers call ONE address for everything of an app, whatever account the
  event is for: Slack's Events API has one Request URL for an app, Meta has one callback URL for
  an app. Fluxbee runs one IO node for each binding (an account, a number). So one address has to
  reach several nodes.
- **The door.** A shared door is a row of the edge that no node owns. A call that comes in is
  handed, as one broadcast, to every node of that channel. Each node keeps what is its own (what
  passes its own app's signature and concerns its own account) and drops the rest.
- **One mechanism for every channel.** Slack first, WhatsApp next, Instagram or what comes after:
  each is a declaration of its IO node, never a change of the edge.
- **What it replaces.** The fan-out built for io.wapp in July: its greeting and its signature
  header are Meta's words in the edge's code (against I7), SY.admin gives its family a wrong
  default (FINDINGS A-364), and it has had no user since 0.1.178. It never ran with a real
  provider nor across hives. Its code is not deleted: it becomes this.
- **What stays as it is.** A row with one owner (§7): its authorization (I8), its token (§8), its
  request path (§7.5).

### 18.2 The decisions

- **A provider's particulars are data declared on the IO's side; the edge reads them.** No table
  of named providers in the edge. (The operator: *"El io tiene que resolver su problema"*.)
- **They live in the node's contract,** beside the reach it already declares. The operator asks
  for a channel's door once; SY.admin builds the row from the contract of a running node.
- **One door for a channel in an installation:** "the Slack door". Every app of that channel
  gives its provider the same address. A door for each app would narrow nothing: the pattern goes
  by the nodes' names, and a name does not say its workspace.
- **The edge checks no signature and holds no secret of a provider's app.** Each node checks, with
  its own app's secret. The one thing the edge may hold is a greeting's token, as today.

### 18.3 What an IO node declares

In its contract, where it says it is called in. Slack's:

```json
"reach": {
  "kind": "called_in",
  "family": "io.slack.inbound.v1",
  "door": {
    "greeting": {
      "method": "POST",
      "in": "body",
      "when": { "type": "url_verification" },
      "give_back": "challenge"
    },
    "headers": ["x-slack-signature", "x-slack-request-timestamp"]
  }
}
```

Meta's (WhatsApp), the tested case that keeps what July built:

```json
"door": {
  "greeting": {
    "method": "GET",
    "in": "query",
    "when": { "hub.mode": "subscribe" },
    "give_back": "hub.challenge",
    "token": "hub.verify_token"
  },
  "headers": ["x-hub-signature-256"]
}
```

- **`family`:** the message family of a call, as today. It comes from the contract alone, never
  from a default (closes A-364).
- **`greeting`:** the one call a provider makes to prove the address answers.
  - `method`: its HTTP method.
  - `in`: where its fields are read, `query` (the address's query) or `body` (the top level of a
    JSON body).
  - `when`: the fields that say "this call is the greeting"; each has to hold exactly that value.
  - `give_back`: the field whose value is the answer.
  - `token`, when the provider sends one: the field whose value has to equal the door's token.
- **`headers`:** the request headers handed inward, by name, lower case. No other header goes in.
- **Bounds, checked by SY.admin when it builds the row and by the edge when it takes it:** at most
  4 fields in `when`, at most 8 headers, names of at most 64 characters, never `authorization`,
  `cookie` or `host`.
- A node with no `door` in its contract cannot be behind a shared door.

### 18.4 The operator's act (SY.admin)

- **Asking for a door:** `externalize { channel }`, by two callers (§18.12, FINDINGS A-570): a
  node of the channel for its own channel's door, and the operator, who may name the edge
  (`edge_node`; with none, the installation's public edge). The operator does not see Archi as
  the path.
  `channel` is the node family's middle name: `slack` for the nodes named `IO.slack.*`.
- **What SY.admin does:**
  1. reads the contract the door is built from (`CONFIG_GET`, as it already does): the asker's
     own for a node's ask; for the operator's, a running node's of that channel, and with none
     running it refuses, saying so;
  2. mints the door's key, the unguessable part of the address, or reads the one this channel
     already has;
  3. mints the greeting's token when the contract names one, and keeps it in SY.vault for the
     edge, as today: for the operator's ask alone, a node's mints none (§18.12). A door's vault
     entries are named by its channel, never by its key: SY.vault's change notice names a key to
     every node (FINDINGS A-567);
  4. builds the row: the key, the family, the greeting, the headers, and the pattern `IO.<channel>.*`
     in every hive;
  5. opens it on the edge with `EDGE_OPEN_URL` (§7.6) and waits for its yes.
- **The answer:** to the operator, the address, the node and the runtime version the row was
  built from, and the greeting's token, shown this once; to a node, that its channel's door is
  open, and no more.
- **Asking again** rebuilds the row from the contract and keeps the address. A node's new
  version that declares a header more takes effect at that node's next start, when it asks, or
  when the operator asks again.
- **Closing:** `unexternalize { channel }`, the operator alone (`edge_node` as for the ask). The
  door's key and its token are deleted with it.
- **`list_externalized`** shows a door with its channel, its family, its headers and its pattern.
- **What goes:** the parameters `fanout_family`, `verify_token` and the operator-typed key of
  today's fan-out, and the family's default `user`.

### 18.5 What the edge does with a call to a door

1. **Capacity and lookup,** as for any row.
2. **Method:** the greeting's method and `POST`; any other is refused (405).
3. **Body:** read under the cap and the pace of any row (64 KiB).
4. **The greeting.** A call is the greeting when its method is the declared one and every field of
   `when` holds its value. Then:
   - with a `token` declared, its value has to equal the door's token (compared in constant time),
     else 403;
   - the answer is 200, `text/plain`, with the value of `give_back` (at most 512 bytes; with none,
     400).

   It is the only call a door answers with content.
5. **Any other call is handed inward** as one broadcast:
   - `routing.dst`: broadcast; `meta.target`: the row's pattern;
   - `meta.msg_type`: the row's family;
   - `meta.context`: `{ method, path, query, headers }`, the headers being the declared ones that
     came, by name;
   - payload: `{ "raw_body_base64": … }`, the body exactly as it came.
6. **The answer:** 200 with no body, at once; 503 when the edge could not hand the call to the
   router, so the provider sends it again.

A door's call carries no `meta.ich`: a door is no channel of identity, and its key is the secret
part of the address, which stays in the edge and the vault. Neither the router nor the skeleton
reads `meta.ich` on this path (read in the code, 2026-12-30).

### 18.6 On the IO's side (the skeleton)

Agreed 2026-12-31 by points and built in the skeleton in 0.1.241: the whole of it is in
[io-skeleton-v1](io/io-skeleton-v1.md) row 11, and SY.admin's side of a node's ask in §18.12.

- A door's call reaches a node's requests lane, and the node has no answer to give: the skeleton
  has no reply path.
- The channel gets the body's exact bytes and the declared headers, so it can check its provider's
  signature.
- The node keeps a call that is its own and drops the rest without a word.
- A node that is called in says `connected` once its login passed, identity holds its channel
  and its channel's door is open. Its status counts the door's calls that reached it and the
  ones that passed its check.

### 18.7 The model

- **I7 holds again:** no provider's word in the edge's code.
- **I8 unchanged** for a row with one owner; a door is the operator's act as built, and once
  §18.12 is built its channel's nodes' too: a node asks for its own channel's door and for no
  other.
- **I6:** the edge resolves nothing; a door's key is no `ICH`.
- **I3:** the edge keeps the door's row in its route cache, as any row, and no secret on disk. The
  door's key is also kept inside the mesh (SY.vault, written by SY.admin), so an edge that was
  reimaged gets the same address when the operator asks again.
- **I5:** the router is untouched. It already carries a broadcast by pattern, and already lets the
  edge reach IO nodes with a message that is no system message.
- **What protects a door:** the unguessable address; the edge's load limits and body cap; each
  node's check of its provider's signature. A call that passes no node's check costs each node
  one check.

### 18.8 Out of it

- A node's answer to a provider's call (a button that waits seconds for content).
- The edge checking a signature.
- Several families behind one door (one Meta app whose address serves WhatsApp and Instagram): to
  read on Meta's pages when io.wapp opens.
- A greeting whose answer has to be computed with the app's secret: no provider in view asks it.

### 18.9 Validation, by stages

1. **The crossing, on the code as it is, before any new code: DONE on 8.x, 2026-12-30 (0.1.236),
   17 checks of 17.** A test door on `SY.edge@ingress1` (today's fan-out) and a throwaway receiver
   on ingress1, the motherbee and worker1: each of four calls made from outside reached the
   three, the one on worker1 through the hub (the message's life went 16, 15, 14), about 2 to 3 ms
   a hop. A call of 60,054 bytes rode as a frame of 80,578 bytes, under the limit. The greeting
   was answered, a wrong token refused (403), and the closed door answered 404. Everything was
   removed (the row, its token, the receivers).
2. **The edge and SY.admin, in tests: DONE (§18.11).** Slack's shape and Meta's shape as cases;
   the greeting's refusals; the headers handed in; a body at the cap. By arithmetic a 64 KiB
   body is 87,384 bytes in base64, under the router's frame limit of 128 KiB; a test says it
   with the whole message, and says that a byte more is refused at the door (413).
   Then, before Slack: a gate on 8.x with throwaway receivers that answer a contract in Slack's
   shape and in Meta's, Cloud's door still answering. **DONE on 8.x, 2026-12-31 (0.1.240), 69
   checks of 70:** five receivers on ingress1, the motherbee and worker1; both shapes' greetings
   and refusals from outside; each call reaching every node of its channel with its exact bytes
   and the declared headers alone, on worker1 through the hub (the message's life 16, 15, 14); a
   body of 65,536 bytes taken (a frame of 87,910 bytes) and one of 65,537 refused (413); the
   address and the token kept when the door is asked again; both doors closed, their vault
   entries gone, Cloud's door answering before and after. The one check that failed was the
   gate's own expectation: a GET on a door whose greeting is a POST is refused by its method
   (405, §18.5), not as `NOT_A_GREETING`.
3. **Live on 8.x with Slack,** with the Slack node's part: the door asked by the node itself (§18.12), the
   address given to the test app, Slack's greeting answered, an event reaching two nodes and kept
   by one.
4. **To watch:** Slack turns an app's events off when more than 95% of its deliveries fail within
   60 minutes, and a person has to turn them on again. A node sweeps for what it missed when it
   comes back.

### 18.10 New in this text, beyond the thirteen details agreed

Put to the operator with this section, and OK'd by them on 2026-12-30 (*"OK a todo"*):

- the door is asked and closed by its channel's name (`externalize { channel, edge_node }`), and
  today's fan-out parameters go;
- the bounds of what a contract may declare (§18.3);
- the door's key is kept in SY.vault, so the address survives a reimage of the edge;
- closing a door deletes its key and its token from SY.vault (today's close leaves the token
  there), so a door opened again has a new address;
- a door's call carries no `meta.ich`;
- the row is built from ONE running node, and the answer names it and its version;
- the crossing tried first on the code as it is (§18.9, stage 1).

### 18.11 As built: the part of SY.edge and SY.admin

What the build made exact, beyond the text above. Each point is in the code and in its tests.

**The row and the edge**

- **The row names no pattern.** It names its channel, and the edge derives `IO.<channel>.*@*`
  from it. A door's row has no owner.
- **One door for a channel on an edge.** Opening a channel's door under a new key takes the place
  of its old one. A door is closed by its channel's name (`EDGE_CLOSE_URL { channel }`).
- **A greeting in the query is answered before the body is read.** A greeting in the body is
  looked for among the body's top-level text fields.
- **A method the door does not take** (any but its greeting's and `POST`) is refused with 405
  `METHOD_NOT_ALLOWED`, before the body is read. **A call in the greeting's method that is no
  greeting and no POST** is refused with 400 `NOT_A_GREETING`. A greeting
  with a wrong, missing or unread token is 403; one with no value to give back, or one over
  512 bytes, is 400 `BAD_GREETING`.
- **A call handed inward** is one broadcast: the family as its type, the pattern as its target,
  `meta.context` with the method, the path after the key, the query and the declared headers
  that came, and the payload `{"raw_body_base64"}`. No `meta.ich`. The edge answers 200 with
  an empty body, or 503 `DOOR_SEND_FAILED` when its router did not take the message.
- **The edge's logs name a door by its channel** (`door:slack`), never by its key.
- **A stored row of the July fan-out is dropped when the edge starts,** with a warning. Stored
  data is not migrated: the operator asks for the door.
- **The bounds** of what a contract may declare (§18.3) live in `fluxbee_sdk::shared_door`, one
  text for the edge, SY.admin and the skeleton.

**SY.admin**

- **The ask** holds `channel` and `edge_node` and nothing else. `edge_node` is `SY.edge@<hive>`,
  the hive in lower case.
- **The node asked.** Of the channel's running nodes (`IO.<channel>.*`, any hive), SY.admin asks
  at most three, in name order, and the first that answers decides: its contract is the row,
  or the refusal. No node running: 409 `NO_NODE_RUNNING`. No door declared: 409
  `NO_DOOR_DECLARED`. None answers: 504 `NO_NODE_ANSWERED`.
- **The answer** names the node the row was built from. Its `runtime_version` is what the
  skeleton says in its `CONFIG_GET` answer since 0.1.241, and null for an older node.
- **Two entries in SY.vault,** named by the channel and the edge's hive:
  `edge_door_key:<channel>:<hive>` (SY.admin's) and `edge_door_token:<channel>:<hive>` (the
  edge's). The admin API neither reads nor writes them: metadata, the list and the delete
  alone. Cloud's relay refuses them as it refuses every infrastructure key.
- **The greeting's token is shown only in the answer that minted it.** SY.admin cannot read it
  back. Asking again keeps the token and says so (`token_kept`). A token that was lost: close
  the door and ask for it again, which gives a new address and a new token.
- **A token minted for a door the edge then refused** is deleted in the same call.
- **Closing** asks the edge first. With the edge's yes, the key and the token are deleted. With
  no answer or a refusal, nothing is deleted.
- **The address** is in the operator's answer and in `list_externalized`. It is in no log, no
  trace and no message.
- **The family's default `user`** goes for a door alone: a node's own endpoint keeps it.

**Owed**

- **How a door gets asked.** The three channel actions (`externalize`, `unexternalize`,
  `list_externalized`) are not in SY.admin's action catalog, so a plan of Archi's cannot run
  them. The door is asked today at the motherbee's admin API (`POST /channels/externalize`,
  `POST /channels/unexternalize`, `GET /channels/externalized`). The operator does not see
  Archi as the path (2026-12-31), so the catalog rows are not built. Decided 2026-12-31: the
  channel's IO node asks for its own channel's door (§18.12, FINDINGS A-570).
- **The IO side** (§18.6): the skeleton's part is built in 0.1.241
  ([io-skeleton-v1](io/io-skeleton-v1.md) row 11). The first node that declares a door is
  Slack's.

### 18.12 A node asks for its channel's door (agreed 2026-12-31; built in 0.1.241)

*Built: SY.admin's side, below under "As built in SY.admin"; the skeleton's ask
([io-skeleton-v1](io/io-skeleton-v1.md) row 11); and SY.deploy's read for `cd_get`
([SY.deploy](nodes/sy-deploy.md), "A node's `door`").*

Agreed with the operator by points, each read in the code first. Their words are in
[io-slack-v1](io/io-slack-v1.md) §12.12, and the node's side in
[io-skeleton-v1](io/io-skeleton-v1.md) row 11. This is SY.admin's side, and what Cloud reads.

- **Who asks.** A channel's IO node, by its skeleton, at each start: `externalize { channel }`
  from `IO.<channel>.*@<hive>`. The operator's routes stay (§18.11). Archi is not the path, and
  no deploy asks.
- **Whom SY.admin admits.** A node for its own channel alone: the channel of the ask is the
  middle of the asker's name, which the router stamps. `IO.slack.ed33nqduod@worker1` asks for
  `slack`: yes. For `wapp`: 403. Closing a door stays the operator's, and nothing closes one by
  itself.
- **Which edge.** The installation's public edge, found as a published page's is:
  `admin.public_edge_node` when it is set, else the one connected ingress. With none, or with
  several and no setting, the ask is refused with why. The operator's route takes `edge_node` as
  optional, by the same rule.
- **One at a time.** Opens and closes of doors run one at a time in SY.admin, the operator's
  included: an ask waits its turn and is not refused.
  - Why: SY.admin runs each mesh command in a task of its own, and a door's key is read, then
    minted when there is none. Two asks at a first open would mint two keys.
  - A node whose wait runs out asks again by itself. The open nobody waits for any more does no
    harm.
- **By channel, not by workspace.** The queue is the door's: one door for a channel in an
  installation (§18.2). What is by workspace is the provider's app: its signing secret and each
  account's token, which the nodes hold.
- **Every ask gets the whole open:** the asker's contract (one `CONFIG_GET` to the asker, which
  runs), the key, the row, the edge. SY.admin keeps no memory of "already open", so a door the
  edge lost comes back at any node's start. Asking again gives the same door (§18.11).
- **What the node gets:** a yes, or a refusal with its code and words. No address, no key, no
  token.
- **Two versions of a channel** that declare different doors leave the door of the last node
  that started.
- **A greeting's token** (Meta's; Slack has none) is left to io.wapp's own talk, with the first
  node that needs it. Until then a door whose contract names a token is opened first by the
  operator, as built: the token is born where it is shown. A node's ask for such a door that has
  no token yet is refused with a code that says so, and tried again.
- **Reading a door.** SY.admin gets one read, a channel's door: whether it is open, and its
  public address. It asks the edge's list and reads no vault entry. The operator, Archi and
  SY.deploy may ask it; no IO node, and not Cloud's door.
- **What Cloud reads.** The door's address, in `cd_get` of the connection's deployment, beside
  the node's status. SY.deploy asks SY.admin's read for an IO whose status says it sits behind a
  door, and what does not come in time is named so. No new action for Cloud, and the address is
  stored nowhere.
  - As built: one read for a channel, after the statuses, with one status read's wait of its
    own (3 s), so `cd_get` answers within 8 s. The node shows `door: { channel, open, url,
    public_url }`; a read that was refused or did not come shows `open` null and its error.
    `cd_list` and `cd_tree` read no door.
- **Not built with it:** a node noticing that its door was closed or lost after the yes; the
  three channel actions in Archi's catalog.

**As built in SY.admin** (`src/bin/sy_admin/doors.rs`; [SY.admin](nodes/sy-admin.md), "A
channel's shared door"):

- **A node's ask:** `externalize { channel }` over the mesh, `channel` its only field. Admitted
  when the router-stamped caller is `IO.<channel>.*`; any other mesh caller, and a node's
  `unexternalize`, get `403 UNAUTHORIZED`. Its answer is `{ channel, open: true }`.
- **Its refusals**, each with words: `504 NO_NODE_ANSWERED` (the asker did not answer the read of
  its contract within 5 s), `409 NO_DOOR_DECLARED`, `409 DOOR_TOKEN_NOT_SET` (the contract names
  a greeting token and the door has none yet: the operator opens it once), `502
  EDGE_NOT_CONFIGURED` (the public edge cannot be told), `502 EDGE_REFUSED` or
  `EDGE_UNREACHABLE`, `503 VAULT_UNAVAILABLE`. None is final for the node: it asks again.
- **The order of a node's open:** its contract, the token (kept, or the refusal above, so that a
  door that waits for the operator leaves nothing in the vault), the key, the edge.
- **One at a time:** one lock in SY.admin (`channel_door_lock`) held by an open and by a close
  for their whole work. The asker's own wait is the skeleton's.
- **The read:** `get_channel_door { channel }`, `GET /channels/{channel}/door`, in the catalog.
  It answers `channel`, `edge_node`, `open`, `url` (`/e/<key>`) and `public_url` (the hive's
  public base and that path), the last two `null` while the door is not open. Over the mesh
  Archi and SY.deploy (its row's twenty-fifth action) ask it; an IO node and Cloud's door are
  refused. SY.admin's command log does not record it.
