# The system IO nodes become SY nodes (v1)

**Status:** the operator's talk, opened 2026-12-02; points 1 to 4 decided. Nothing is built before the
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

## 3. To talk, one at a time (outside in)

5. **Identity and authority:** their identities (an SY node computes its ILK from its name,
   `deterministic_system_ilk_id`; IO.cloud's sits in the root tenant today); what each may do, so
   that being SY gives none of them more than it does today (SY.cloud's bounded relay above all);
   the rules that name `IO.`: the router's, SY.admin's, and SY.identity's (only `IO.*` may
   `ILK_PROVISION`, which IO.cloud does for `register_human`).
6. **The edge:** Cloud's door, the exposures and the public blobs reaching SY nodes; the edge's
   externalize rule, and its data path, which runs only to and from `IO.*` today
   (`edge_data_path_allowed`).
7. **The move:** one release on an installation that runs the old nodes (8.x, Cloud's development
   on it): the old managed nodes retired, the door's URL and token, the exposures and the public
   blobs kept working.
8. **Cloud and Archi:** the contract's and the handbook's texts; FINDINGS A-398 and A-399 (IO.cloud's
   `get_ilk`) fixed inside the move.
