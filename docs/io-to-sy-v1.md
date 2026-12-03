# The system IO nodes become SY nodes (v1)

**Status:** the operator's talk, 2026-12-02: all eight points decided; consolidated with the build (§3) and the release (§4). Development started on `coa/io-to-sy`. Nothing is built before the
points below are talked, one at a time (the order of work set on 2026-12-01: the ED's topics, then
this, then the channel IOs on the IO skeleton, docs/io/io-skeleton-v1.md).

**Why:** an IO node is a channel node, the exchange is messages with people (the IO talk,
2026-11-30, docs/io/io-family-v1.md §5). IO.cloud, IO.web and IO.blob are none of that: they are
services of the system. The operator, 2026-12-01: *"io.web, io.blob y io.cloud en realidad son
sy.cloud, sy.web, sy.blob.. es momento de hacerlo"*, before any channel IO is written.

---

## 1. What they are today (read in the code, 2026-12-02)

| node | what it does | size | how it runs |
|---|---|---|---|
| `IO.cloud@motherbee` | Fluxbee Cloud's door: takes Cloud's requests from SY.edge, relays its bounded set to SY.admin (`fluxbee_sdk::cloud::CLOUD_OP_ACTIONS`), answers identity reads itself, hands `register_human` to the frontdesk; registers its own ICH on SY.identity so the edge can externalize it | ~5,400 lines (`nodes/io/io-cloud`) | boots with the install (`boot: true`) |
| `IO.web@motherbee` | the exposures' web node: the edge proxies each exposure's host to it over the mesh's mutual TLS on its own port; it holds the exposures SY.admin pushes, mints and redeems their one-time links, and is a transparent reverse proxy to each upstream | ~9,900 lines (`nodes/io/io-web`) | started once by the operator (`boot: false`: the explicit step for a new runtime on an existing hive) |
| `IO.blob@motherbee` | the public artifacts' curator: SY.admin authenticates a producer and sends it bounded commands; it copies a blob's bytes to `public/<sha256>` and keeps the publication ledger; no public channel | ~1,900 lines (`nodes/io/io-blob`) | boots with the install (`boot: true`) |

- **SY nodes** are system services the package installs, each with its systemd unit, listed per
  hive role (`src/release_settings.rs`: twelve on the motherbee, SY.edge on the ingress); they move
  with the core's update, carry no tenant and are never launched by the orchestrator.
- **These three are "core IO runtimes"** (`CORE_IO_RUNTIMES`, `src/bin/sy_orchestrator.rs`):
  managed nodes the orchestrator launches in the root tenant, the only non-SY nodes allowed there,
  each with its runtime version, its config through the common IO control plane (CONFIG_GET/SET,
  `nodes/io/common`), and an ILK in the root tenant.
- **Where they lean on being `IO.`:** the router lets an `IO.*` node send across hives
  (`src/router/system_policy.rs`); the edge forwards only to `IO.*` nodes (Cloud's door, the
  exposures, the public blobs; its externalize rule: the `IO.` prefix and the owner the router
  stamps); SY.admin's list of what IO.cloud may ask (`mesh_access`); the orchestrator's core-IO
  rule. About 1,300 references to their names in code and docs.

## 2. Decided

1. **They become SY nodes for real** (the operator, 2026-12-02, option B: *"es B lamentablemente
   con todos los cambios que eso implique"*): system services the package installs, in the
   motherbee's list, moving with the core's update, with no tenant and no orchestrator lifecycle;
   the core-IO rule goes. Not a rename that keeps them managed nodes (option A).
2. **The shape** (the operator, 2026-12-02: *"sin dudas siguen siendo tres. sí a lo demás"*):
   - three SY nodes, **SY.cloud**, **SY.web** and **SY.blob**, each doing exactly what it does
     today;
   - on the motherbee, in its role's list;
   - always running, as every SY node. SY.web too (*"podría iniciarse pero degraded"*): it starts
     with the core and stays DEGRADED, with the reason, until it can serve. That is today's rule,
     kept for the three: IO.web is HEALTHY only while its config is in use and its port serves
     (`nodes/io/io-web/src/main.rs`), IO.cloud is DEGRADED with `missing_edge_node` until the door
     is published, and IO.blob is HEALTHY on its defaults.
3. **Where the code lives, and how it is installed** (the operator, 2026-12-02: *"ok … dejá
   anotado que se pone en ese nodes/sy como formato"*):
   - **`nodes/sy/`**, with four crates, members of the root workspace: `sy-cloud`, `sy-web` and
     `sy-blob` (from `io-cloud`, `io-web` and `io-blob`, moved whole, their modules and tests), and
     `sy-common` (what is left of `io-common`, which only they use). SY.frontdesk.gov's
     `nodes/gov/` is the precedent: an SY service in a crate of its own, which the package builds
     and installs as any SY node (`packaging/build-deb.sh`).
   - **The convention, for anything like them later:** an SY service of Fluxbee written as a crate
     of its own lives in `nodes/sy/<name>`, crate and binary `sy-<name>`, its shared code in
     `nodes/sy/common` (`nodes/README.md`). The SY binaries of the root crate (`src/bin/sy_*.rs`)
     and the Go ones (`go/sy-*`) predate it.
   - **Installed as every SY node:** the package builds `sy-cloud`, `sy-web` and `sy-blob` and
     installs them as core binaries; each has its systemd unit for the motherbee role; they join
     the motherbee's list in `src/release_settings.rs`.
   - **They leave `packaging/base-nodes.json`:** at the install, the package's seed retires the
     three runtimes from the runtime manifest, a NOTE each (FINDINGS A-413, live since 0.1.180).
     The old managed nodes on an installation are the move's (point 7).
   - **`nodes/io` keeps the IO skeleton and the channel IOs alone:** `io-common` goes, and the
     skeleton's guard (`scripts/check_io_skeleton.py`) loses its one exception, these three.
4. **Their configuration** (the operator, 2026-12-02: *"sí, me cierra"*): as the SY nodes that have
   one (SY.architect, SY.cognition, SY.storage, SY.identity):
   - only through `CONFIG_GET` and `CONFIG_SET` from SY.admin (nothing without the admin, and
     Archi reaches it);
   - kept in the node's own directory, `/var/lib/fluxbee/nodes/SY/<node>/config.json`
     (`architect_node_dir`, `src/bin/sy_architect.rs`); without one, its defaults;
   - the same contracts as today: SY.cloud's `edge_node` (written by SY.admin's door publish,
     never a secret), SY.blob's optional `max_bytes` and `admin_hive`, SY.web's none;
   - what goes: the orchestrator's seed and the managed node's keys (`tenant_id`); the shared code,
     a store and the two answers sized for these three contracts, lives in `sy-common`, not the
     IO control plane carried over whole;
   - the health of decision 2 stays: SY.cloud DEGRADED with `missing_edge_node` until the door is
     published. IO.cloud's `edge_node` on an installation is the move's (point 7).
5. **Identity and authority** (the operator, 2026-12-02: *"sí, me cierra"*). Read in the code: being
   SY grants nothing by itself; the system Rego (`policy/system.rego`), SY.identity (a list of
   callers per message) and SY.admin (`mesh_access`: Cloud's door is `IO.cloud@motherbee`'s relay
   alone) name their callers exactly. What the three get today only for being `IO.`:
   `ILK_PROVISION`, `ILK_ADD_CHANNEL`, `ICH_SET_ENABLED`, publishing artifacts, externalizing
   their own channels, sending across hives.
   - **Identities:** each gets the system ILK SY.identity seeds from its name for every SY node of
     its role's list, in the root tenant (`ensure_system_ilks_from_hive`, `src/bin/sy_identity.rs`):
     nothing to build. The old IO nodes' ILKs are retired by the move (point 7), never deleted.
   - **Least authority, by exact name:** they leave every `IO.*` rule, and each gets back by its
     exact name only what it uses today:
     - SY.cloud: SY.admin's Cloud relay, its bounded set as today; in SY.identity,
       `ILK_PROVISION` (for `register_human`) and its own door channel; the router's rule that
       copies nothing of Cloud's channel to cognition (FINDINGS A-349);
     - SY.web: SY.admin's exposure commands alone (already `SY.admin@motherbee` only); its data
       over the edge's TLS port (point 6);
     - SY.blob: SY.admin's commands alone.
     None ends with more than today: fewer (IO.cloud, as an `IO.*`, could provision a temporary
     person in any tenant, or add a channel to anyone).
   - **The door's channel:** IO.cloud registers it on its own ILK, and the edge externalizes it. On
     SY.cloud's system ILK, the narrow rule: SY.cloud adds and enables its own door channel, on
     its own ILK, and nothing else (FINDINGS A-387 recorded that changing a system ILK is
     unguarded).
6. **The edge** (the operator, 2026-12-02: *"sí, me cierra"*):
   - **SY.cloud, Cloud's door:** two rules admit `IO.*` alone today: the edge's row owner
     (`src/bin/sy_edge.rs`, `owner_l2_name must be a fully-qualified IO.* node`) and the router's
     edge data path (EDGE-05, `edge_data_path_allowed`, `src/router/mod.rs`: data only, never a
     SYSTEM frame). Both admit, besides `IO.*`, exactly `SY.cloud@motherbee`; EDGE-05's guard
     stays. The door stays an externalized channel: the same `/e/<ich>`, the same token in the
     vault; Cloud changes nothing. Not redesigned as a fixed route of the edge.
   - **SY.web, the exposures:** the edge reaches it over TLS straight to the motherbee's host on its
     own port (9200), not by the router's messages; the node's name plays no part. The constants
     may be renamed (`IO_WEB_PORT` to `SY_WEB_PORT`), the port stays.
   - **SY.blob, the public blobs:** not on the edge's path: the edge serves `/public/<sha256>` from
     the files Syncthing copies to the ingress. Nothing changes.
7. **The move on an installation that runs the old nodes** (the operator, 2026-12-02: *"no hay
   problema de ser backcompatible, borrás y rehacés todo, después informamos a Cloud que arregle
   … después me pasás el nuevo token"*): no transfer code, no compatibility.
   - Read in the code first: the door's channel id is fixed (`stable_ich_id` of `cloud`/`demo`,
     `nodes/io/io-cloud/src/main.rs`), so a transfer could have kept its URL and token; the new
     SY.admin refuses IO.cloud's relay (point 5), and IO.web holds SY.web's port (9200). The
     operator chose against a transfer.
   - **After the deploy**, on 8.x: the three old managed nodes are stopped and removed (their
     units, the orchestrator's records, their node directories); their ILKs are retired, marked and
     never purged (ILKs with history are disabled, never deleted). SY.web then takes its port.
   - **The door is published again** on SY.cloud (`publish_cloud_endpoint`): a new token, handed
     to the operator by the path of a 0600 file, never in a chat. Cloud is told to take it.
   - **What carries over by itself, at no cost:** SY.admin's exposures registry (pushed to SY.web
     once it runs) and SY.blob's files (the same paths). Anything that does not, Cloud redoes.
   - **A new installation** has nothing to move: SY.cloud stays DEGRADED with `missing_edge_node`
     until the operator publishes the door, as today.
8. **Cloud and Archi** (the operator, 2026-12-02: *"sí, me cierran los tres"*):
   - **The texts:** everything that names IO.cloud, IO.web or IO.blob moves with them: Cloud's
     contract, Archi's handbook (its instruction to start IO.web by hand goes), the nodes' docs,
     `list_cloud_actions`' summaries, Cloud's page.
   - **The door's URL changes too, not only its token:** the old door channel stays reserved by
     IO.cloud's identity, which is marked and never purged (a marked ILK keeps its keys,
     `check_channel_free`, `src/bin/sy_identity.rs`), so SY.cloud registers its own under another
     address. Cloud takes the new URL and the new token together.
   - **FINDINGS A-399, fixed by deletion:** `get_ilk` by email without a tenant scanned the `cloud`
     channels of every scope and grouped them by the charged tenant, which the SHM's index does
     not key by. The scan, and the tenant scope's fallback (`account_by_email`), served only the
     leftovers of 0.1.65's scope migration; on 8.x all twelve Cloud logins are installation-wide.
     `get_ilk` by email answers the ED, else the installation-wide account, else nothing: one
     identity at most, and `matches` goes.
   - **The operator's brake on the exposures** (the operator, 2026-12-02: *"A, hacelo en esta
     release con el handbook"*): IO.web's brake was `kill_node IO.web@motherbee`
     (docs/io-web-v2-stage-2-1.md, decision 3), which an SY node does not take. It becomes an
     operator action of SY.admin, `close_all_exposures`: every enabled exposure closed at once, as
     `disable_exposure` closes one (links and sessions cut, the exposures still published, Cloud
     enables them again), on the operator's word alone (loopback, or a step of Archi's plan with
     CONFIRM).
   - **FINDINGS A-398, closed as documented behavior:** the identity SHM holds active identities
     alone, by design (every node reads it), so a removed ED's email answers `exists: false` to
     `get_ilk` while `register_human` answers `ILK_DELETED` until the operator purges it; the
     contract says so, and `register_human`'s answer is the one that counts. Changing what the
     SHM holds would be a talk of its own.

---

## 3. The build, by parts

One branch, `coa/io-to-sy`, a commit per part, CI green on each (`lab/logbook/METHOD.md`
§9); one release at the end. Each part leaves the tree building and its tests
passing; the system works whole only at the release.

1. **The move:** `nodes/io/{io-cloud,io-web,io-blob,common}` go to `nodes/sy/{cloud,web,blob,common}`
   as crates `sy-cloud`, `sy-web`, `sy-blob` and `sy-common`, members of the root workspace;
   `nodes/io` keeps the IO skeleton alone. The build, the CI and `base-nodes.json` follow the new
   paths. No behavior changes.
2. **The SY body,** each of the three: its name `SY.<x>@<hive>` from the hive file, as SY.architect;
   the motherbee alone; its config as decision 4 (a small store in `sy-common`: `CONFIG_GET` and
   `CONFIG_SET` from SY.admin, `/var/lib/fluxbee/nodes/SY/<node>/config.json`, defaults); the IO
   control plane's managed pieces gone; its health as decision 2. SY.cloud's door channel on its
   system ILK under its new address; A-399's deletion.
3. **The install:** `packaging/build-deb.sh` builds and stages `sy-cloud`, `sy-web` and `sy-blob`,
   each with its unit gated to the motherbee; `src/release_settings.rs` lists them on the
   motherbee; `base-nodes.json` drops `io.cloud`, `io.blob` and `io.web` (the seed retires them,
   A-413); the orchestrator's core-IO rule (`CORE_IO_RUNTIMES`, `core_io_refusal`) goes, and so do
   `fluxbee-firstboot`'s boot instances of them.
4. **Least authority, by exact name** (decisions 5 and 6): SY.admin (Cloud's relay and door,
   the exposures' and the blobs' commands, the web status), SY.identity (`ILK_PROVISION`, and
   SY.cloud's own channel on its own ILK alone), the router (Cloud's channel rule, EDGE-05's data
   path), SY.edge (the row owner), the system Rego where it names them, the web port's constant;
   none of the three matches an `IO.*` rule any more.
5. **The texts** (decision 8): Cloud's contract, Archi's handbook and catalog texts, the nodes'
   docs (`docs/io/io-web.md` and `docs/io/io-common.md` among them), `list_cloud_actions`'
   summaries, the skeleton's guard without its exception.

## 4. The release on 8.x

1. Build, publish, `ops deploy` with its snapshot.
2. After the deploy, the old nodes go: `IO.cloud@motherbee`, `IO.web@motherbee` and
   `IO.blob@motherbee` stopped and removed (units, records, node directories), their ILKs marked.
3. SY.web takes its port; SY.cloud waits DEGRADED (`missing_edge_node`); SY.blob serves.
4. The door published again on SY.cloud: the new token into a 0600 file, its path to the
   operator; the new URL with it.
5. The gate: the smoke; Cloud's door through the edge with the new token (`list_cloud_actions`,
   `get_ilk` by email in its new shape, a `cd_*` read, `register_human`'s refusal of an ED's
   email); the exposures (`web_status`, an enabled exposure answering through the edge); a
   public blob published and fetched from the edge; each node's health; times.
6. Cloud's page: the new URL and token (the token by the operator's private channel), the
   renames, `matches` gone.

