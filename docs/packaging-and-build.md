# Fluxbee — Packaging, Build & Install

**Status:** v1 (2026-07-22) · **Audience:** dev/ops who build the `.deb`, set up a backend or add nodes.

This document explains how Fluxbee is packaged, how any dev builds the `.deb` from
GitHub without thinking, what is left running after the install, and how to add a new IO/AI node to the
base set.

---

## 1. Packaging model (summary)

Fluxbee ships as **ONE single integrated Debian package** (`fluxbee_<ver>_amd64.deb`,
motherbee only — see [07-operaciones.md](history/07-operaciones.md) for the deploy model). The package carries:

- The **core** (`SY.*`): rt-gateway, sy-admin, sy-config-routes, sy-architect, sy-vault,
  sy-orchestrator, sy-storage, sy-identity, sy-cognition, sy-edge, sy-deploy (Rust) +
  sy-opa-rules, sy-timer, sy-wf-rules (Go) + sy-frontdesk-gov + sy-cloud, sy-web, sy-blob (Rust
  crates of their own in `nodes/sy/`, the motherbee's alone). Each core
  binary travels in `/usr/bin` **and** in `/var/lib/fluxbee/dist/core/bin` (this copy is the one the
  dist-sync replicates to the spokes; its hashes are baked into `dist/core/manifest.json`).
  wf-generic (Go) is not core since 0.1.124: it ships only as the `wf.engine` runtime below.
- The **base runtimes** (`ai.generic`, `wf.engine`), defined declaratively in
  [`packaging/base-nodes.json`](../packaging/base-nodes.json) (the single source of truth).
- The **system solutions** ([package-catalog-one-store-v1](package-catalog-one-store-v1.md)):
  the deployable packages that ship with Fluxbee, `packaging/solutions/<id>/<version>.json` in the
  repo (today the plain Digital Executive, `plain-ed/7.json`, born with its system mailbox, and a
  customer's mailbox on a mail server, `email-imap/2.json`, io.email.imap's),
  installed read-only (`0644`) at `/usr/share/fluxbee/solutions/<id>/<version>.json`. They are the
  package's, never config: replaced on every upgrade, removed with the package, kept by the factory
  reset. Archi lists them as `system` (it may derive a custom copy, never edit one), and SY.deploy
  offers them from there, read through the same reader as Archi's releases
  ([sy-deploy](nodes/sy-deploy.md)). A new system package, or a new version of one, is a file
  there and a Fluxbee release; a package dropped from here leaves SY.deploy's catalog with the
  update that drops it, and the deployments that run it keep running on their copies.

There are **two layers**:

- **Layer 1 — installer baseline:** the `.deb` bakes in the core + the base set of nodes. A
  from-scratch install is **self-sufficient** (it needs no external fetch for the base nodes).
- **Layer 2 — growth:** new nodes or version bumps are published and deployed through the
  runtimes channel (`publish` + `POST /hives/{id}/update category=runtime` over the dist-sync),
  **with no new `.deb`** for whoever is already installed.

**There are no separate apt packages (core vs nodes)**: the runtimes channel already provides the
separate, versioned and hash-verified lifecycle; a second package would be redundant.

### What an entry is

Each entry of `base-nodes.json` is a **runtime**: an instanced node, spawnable per tenant via
`run_node` from `dist/runtimes/<runtime>/<ver>`. It stays baked in and spawnable on demand: the
install starts none. An SY service is no entry: it is installed as every SY node (§3).

---

## 2. Current base set

Defined in `packaging/base-nodes.json`:

| Runtime | At boot |
|---------|---------|
| ai.generic | baked in, NOT at boot: the `AI.*` instances are created with `run_node` when they are needed |
| wf.engine | baked in, NOT at boot — the WF.* nodes are spawned from a **workflow package** that runs on this runtime, not by `run_node` on the bare runtime (that gives `WF_RUNTIME_PACKAGE_REQUIRED`) |

The channel IO runtimes (io.api, io.slack, io.wapp, io.imap, io.linkedhelper) are no longer in
the base set: they were set aside in TOMIGRATE/ on 2026-12-01, and channel IOs come back built on
the IO skeleton ([io-skeleton-v1](io/io-skeleton-v1.md)).

The install starts no runtime. Fluxbee Cloud's door, the exposures' web node and the public
blobs' curator are SY nodes of the motherbee: SY.cloud, SY.web and SY.blob
([io-to-sy-v1](io-to-sy-v1.md)). Each has its unit and starts with the core, always running, and
says why while it cannot serve (FINDINGS A-91). SY.blob's defaults cover everything it does, so it
is CONFIGURED on them, HEALTHY. SY.cloud drops every Cloud request while it trusts no edge, so it
is UNCONFIGURED, its status DEGRADED and its CONFIG_GET naming `missing_edge_node`, until it
trusts an `SY.edge`: `publish_cloud_endpoint` records the edge in its config and applies it to the
running SY.cloud at once (FINDINGS A-255, [io-cloud-api](io-cloud-api.md) §7). SY.web is DEGRADED
until its port serves ([SY.web](nodes/sy-web.md)).
In the root tenant (the genesis one) only the core is born: the SY.\* and the RT.\*. The
orchestrator defines this and rejects any other node there (IO, AI or WF) with
`TENANT_ROOT_NOT_ALLOWED` (operator decision 2026-10-14, `docs/ilk-tenant-model-v1.md` D10).

---

## 3. Add a new IO/AI node to the install

**It is a one-line edit** in `packaging/base-nodes.json`:

```json
{ "runtime": "io.foo", "crate": "io-foo", "bin": "io-foo", "workspace": "nodes/io" }
```

Requirements:
1. The crate exists (e.g. `nodes/io/io-foo`, a member of the `nodes/io` workspace).
2. Add the entry to the manifest (above): baked in and spawnable, a tenant launches it with
   `run_node`. Nothing starts it at the install, and the orchestrator rejects in the root tenant
   everything that is not core (`TENANT_ROOT_NOT_ALLOWED`, A-43 and D10).

`build-deb.sh` compiles the crate and publishes it as a runtime. **There is no need to touch the
build script.**

**An SY service** is not a `base-nodes.json` entry: its crate goes in `nodes/sy/<name>`
([nodes/README.md](../nodes/README.md)), `build-deb.sh` builds and stages its binary and gives it a
unit, and its hive role lists it in `src/release_settings.rs` (the release's, which reaches every
hive with the core update; it holds `SY.*` nodes only, `check_system_nodes`). SY.cloud, SY.web and
SY.blob are installed so.

**Taking a runtime out of the install** is the same one-line edit, the other way. At the upgrade
dpkg deletes the version the previous package brought, and `fluxbee-seed-runtimes` retires the
runtime from the live manifest (`publish-runtime.sh --retire-package`, FINDINGS A-413): its
`package_version` goes, with every version gone from disk; a version published by hand and still
on disk stays (the newest current), and the entry goes once nothing of it is on disk. dpkg's output
names each one in a NOTE. A node still running that runtime keeps its process until it stops, and
then cannot start: stop or remove those nodes as part of the change.

> **Invariant (U-3): `dist/runtimes/manifest.json` is OPERATOR STATE, never package
> payload.** The `.deb` ships only the artifact tree (`dist/runtimes/<runtime>/<version>/`) and
> **registers it at install time** with `fluxbee-seed-runtimes`, which **merges** against the
> live manifest by calling the single merger (`scripts/publish-runtime.sh`), the one every
> runtime publish uses. Packaging it **replaced** it on every upgrade and left
> every hot-published runtime orphaned. `build-deb.sh` has a post-build guard that
> rejects the package if the manifest sneaks back into the payload.
>
> `packaging/deb-preinst` takes a copy of the live manifest **before** the unpack. It is not optional:
> once it is no longer payload, dpkg treats it as an *obsolete file* and **deletes** it on the first upgrade
> to the fixed package; and only the `preinst` of the NEW package runs in time, because the scripts
> of the one already installed cannot be changed retroactively.

A node that is NOT in the base set can still be added to an already installed backend through the
runtimes channel (`scripts/publish-runtime.sh` + `POST /hives/{id}/update category=runtime`), with no
new `.deb`.

---

## 4. Build box — build the `.deb` (any dev, without thinking)

Fluxbee separates **BUILD** (on a machine with a toolchain) from **INSTALL** (the `.deb` on the target).

### 4.1 Build box prerequisites (once)

Ubuntu 24.04 with:

- `git`
- Rust toolchain (stable `rustup`) — `cargo`
- Go (for sy-opa-rules/sy-timer/sy-wf-rules/wf-generic)
- `protobuf-compiler` (`protoc`)
- `python3`, `dpkg-deb` (they come with Ubuntu)

```bash
sudo apt-get update
sudo apt-get install -y git build-essential protobuf-compiler golang python3 apt-utils
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
```

### 4.2 Build the `.deb`

```bash
git clone git@github.com:4iplatform/fluxbee.git ~/fluxbee   # (or https)
~/fluxbee/scripts/make-deb.sh --branch main --version 0.1.0
```

`scripts/make-deb.sh` clones or updates the repo, checks the toolchain, runs
`packaging/build-deb.sh`, and leaves the package in `dist/fluxbee_<ver>_amd64.deb`. A new dev only
needs access to GitHub and the toolchain — nothing else.

> Reference box: the **fb-build** VM (VM 110 on the PROD Proxmox; the dev cluster has
> another one, VM 210 on `PC-004-165`, §4.4) already has the
> toolchain and `/opt/fluxbee`. `scripts/make-deb.sh` reproduces that setup on any machine.

### 4.3 Internal apt repo (install over the network, without copying the `.deb`) — recommended

Instead of copying the `.deb` to each box, make the build machine an **internal apt repo**: it serves the
`.deb` over HTTP and any box on the network runs `apt install fluxbee`. apt resolves `postgresql` (and
the other Depends) from the Ubuntu archive automatically — the clones stay as bare Ubuntu.

On the build+repo box (after `make-deb.sh`):

```bash
scripts/apt-repo-publish.sh --serve          # publishes the .deb in a flat repo + serves it on :8900
```

`apt-repo-publish.sh` builds a flat repo (`apt-ftparchive packages` + `apt-ftparchive release`) and serves it.
It is **unsigned** + `[trusted=yes]` (internal use). For a **public/internet** repo, sign the
`Release` with GPG (`InRelease`) and remove `[trusted=yes]` — the `.deb` itself does not change. Run
the script again after each new build to regenerate the index. With `--keep N` the repo keeps only
the newest N versions, by version order, and prints each one it removes (PROD's `ops publish`
passes 10).

> **Pin the repo box IP — OUTSIDE the DHCP pool.** The repo URL (`http://<host>:8900`) is
> written into every client; if the build box is on DHCP and its IP drifts, every `apt update`
> fails with *no route to host*. Give it a static IP (netplan `dhcp4:false` + `addresses`, and
> `network:{config:disabled}` in `/etc/cloud/cloud.cfg.d/` if it is cloud-init) **above the router's DHCP
> range** (otherwise the router can reassign that IP and it collides). In the lab: DHCP pool
> `192.168.4.20–.150`, repo pinned at `192.168.4.200`.

On any client (clean Ubuntu):

```bash
echo 'deb [trusted=yes] http://<build-host>:8900 ./' | sudo tee /etc/apt/sources.list.d/fluxbee.list
sudo apt-get update && sudo apt-get install -y fluxbee
sudo nano /etc/fluxbee/hive.yaml && sudo fluxbee-firstboot
```

### 4.4 Dev cluster layout (Proxmox lab `PC-004-165/157/156`)

| Server | Role | What runs |
|--------|-----|-----------|
| PC-004-165 | build+repo + dev | fb-build (toolchain + `make-deb` + apt repo `:8900`) + disposable test VMs |
| PC-004-156 | stable | fluxbee backend installed from the repo, kept between majors |
| PC-004-157 | dev/spare | disposable VMs |

> A **dedicated build box on 157** only needs a **GitHub deploy key** to clone the
> private repo (the Ubuntu cloud image does not ship `qemu-guest-agent`, so the lab VMs are created by
> cloning the base template already provided and migrating it between nodes). Follow-up when there is a key.

---

## 5. Install the backend (motherbee)

On the motherbee (a clean Linux box; see [07-operaciones.md](history/07-operaciones.md) §2):

```bash
sudo apt-get install ./fluxbee_0.1.0_amd64.deb   # brings PostgreSQL (hard Depends)
sudo nano /etc/fluxbee/hive.yaml                 # copied from hive.yaml.example; edit hive_id/wan
sudo fluxbee-firstboot
```

On a development host, `scripts/install.sh [<version>]` replaces the first line: it builds the
package from the local checkout with `packaging/build-deb.sh` and installs it with
`apt-get install --reinstall`, so a rebuild at the installed version goes in too.

`fluxbee-firstboot` (idempotent): boots PostgreSQL + creates the role/DBs, starts the orchestrator,
does the `vault_put` of the postgres secret (the **DB connection is resolved on its own in the
vault**) and reconnects the consumers; it spawns no runtime. When it finishes it prints the **next
steps**.

After the firstboot the `SY.*` core is left **running**, SY.cloud, SY.web and SY.blob among it.
SY.blob is CONFIGURED on its defaults; SY.cloud is **degraded** (`missing_edge_node`) until it
trusts the ingress' edge, SY.web until its port serves, and the core's AI until its provider key is
in the vault. (`ai.generic` and `wf.engine` stay **baked in but NOT at boot**; their nodes are
created on demand, for a tenant.)

A hive installed before 0.1.56 may have `IO.api@motherbee` and `IO.wapp.default@motherbee` in
the root tenant. The orchestrator no longer starts, restarts or relaunches them at boot
(`TENANT_ROOT_NOT_ALLOWED`); if they are still running, it does not kill them. Delete them
(`DELETE /hives/motherbee/nodes/<node>` with `{"purge_instance":true}`) and launch each node from its
tenant.

### 5.1 What the user provides (secrets in the vault)

Postgres is already resolved by the firstboot. The rest is up to the operator:

```bash
# AI provider key for the core (architect, admin, cognition and frontdesk use it). An AI.* node does not
# use it: it reads the general key of its own tenant (no fallback to the root since 0.1.66).
curl -sS -X POST http://127.0.0.1:8080/hives/motherbee/vault/secrets \
  -H 'content-type: application/json' \
  -d '{"key":"openai_root_pool","value":{"api_key":"sk-..."},"metadata":{"tenant_id":"tnt:00000000-0000-0000-0000-000000000001","resource_type":"openai"}}'
# (resource_type "anthropic" for an Anthropic key. CAREFUL: the provider is the installation
#  file's, /var/lib/fluxbee/dist/installation/installation.json, written by the orchestrator's
#  first start from `ai` in /etc/fluxbee/hive.yaml and ignored there after it. Set
#  `ai.default_provider: anthropic` in hive.yaml before fluxbee-firstboot; after it, change it
#  with SY.admin's set_installation_ai, or ask Archi, or the core keeps resolving the openai pool:
#  read GET /installation, then send the whole new ai with its expected_version, as below. It
#  writes the next version and restarts what reads it, on every hive.)
# curl -sS -X PUT http://127.0.0.1:8080/installation/ai -H 'content-type: application/json' \
#   -d '{"ai":{"default_provider":"anthropic","providers":{"anthropic":{"model":"claude-sonnet-5-5"}}},"expected_version":1}'

# Slack credential of an ED's Slack connection (io.chat.slack, the ED as a member of its workspace;
# Fluxbee Cloud loads it under the connection's key): resource_type "slack", value {user_token, signing_secret}.
```

**Architect (Archi):** `http://127.0.0.1:3000` on the motherbee · **Admin API:** `http://127.0.0.1:8080`.
Both listen only on loopback (they have no authentication, FINDINGS A-46). From another machine,
use an SSH tunnel that carries both ports (the Archi UI says to call the admin on 8080):
`ssh -L 3000:127.0.0.1:3000 -L 8080:127.0.0.1:8080 <user>@<motherbee>` and open `http://127.0.0.1:3000`.

`SY.cloud` runs even if no Fluxbee Cloud is configured (the Cloud lives in another repo); that is
the problem of whoever connects a Cloud, not of the backend.

---

## 6. References

- [`packaging/base-nodes.json`](../packaging/base-nodes.json) — the declarative base set.
- [`packaging/solutions/`](../packaging/solutions) — the system solutions, one
  `<id>/<version>.json` each, which `build-deb.sh` installs at `/usr/share/fluxbee/solutions/`.
- [`packaging/build-deb.sh`](../packaging/build-deb.sh) — build of the `.deb` (reads the manifest).
- [`packaging/fluxbee-firstboot`](../packaging/fluxbee-firstboot) — bootstrap.
- [`packaging/fluxbee-seed-runtimes`](../packaging/fluxbee-seed-runtimes) — registers the base runtimes
  in the **live** manifest at install time (merge, not replacement). It is also the
  operator's repair surface: `sudo fluxbee-seed-runtimes`.
- [`packaging/deb-preinst`](../packaging/deb-preinst) — copies the live manifest before the unpack.
- [`packaging/deb-prerm`](../packaging/deb-prerm) / [`packaging/deb-postinst`](../packaging/deb-postinst)
  — on an upgrade the `prerm` stops only `sy-orchestrator`, `sy-admin`, `sy-wf-rules` and `sy-deploy`
  (whose steps go through SY.admin, so it resumes a deployment under way instead of failing a step
  meanwhile); the rest of the core keeps serving with the old binaries until the boot of the new
  orchestrator restarts it in order (A-45). Details in [07-operaciones.md](history/07-operaciones.md)
  §6.1. On a removal the `prerm` stops every unit the package installs, named in its `ALL_UNITS`
  (`sy-orchestrator` first), and disables `sy-orchestrator`, the only one the `postinst` enables;
  `build-deb.sh` refuses to build a package that installs a unit `ALL_UNITS` does not name (A-508).
  The `postinst` creates each core service's state directory, `state/sy-deploy` among them.
- [`scripts/make-deb.sh`](../scripts/make-deb.sh) — build entrypoint for devs.
- [07-operaciones.md](history/07-operaciones.md) — deploy and lifecycle (add_hive, update, roles).
- [14-runtime-rollout-motherbee.md](history/14-runtime-rollout-motherbee.md) — runtimes update channel.
