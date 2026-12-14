# Deployment versions (v1)

**Status:** design, 2026-12-04. It comes from the talk of the same day on what runs and its
versions, which began at the corner the catalog's design left open
([package-catalog-one-store-v1.md](package-catalog-one-store-v1.md) §9). Its five topics (§3) are
the operator's calls, each quoted where it is set out. The operator's review of the same day
decided the four points it left open (§9). Release 1 is live in 0.1.186 (gate0286, 2026-12-04),
built in six parts on `coa/deploy-versions`; what the build settled is in §10. Releases 2 and 3
are not built.

What it answers or changes:

- [The design](digital-executive-v1.md) §6.1 named an upgrade in waves and a rollback to the
  previous version, and left both for later; [stage 2](digital-executive-v1-stage-2.md) §12 and
  [stage 3](digital-executive-v1-stage-3.md) §10 deferred upgrades "with the first new version".
  §3.2 to §3.4 answer them.
- A-417's `runtime_version` of a package's node goes (§3.6).
- The catalog's open corner closes (§3.5).

---

## 1. The problem

A deployment runs what its order gave it, and nothing changes it after:

- **What runs has no versions.** A record holds its package's id, version and hash, and its
  blanks. There is no upgrade and no going back: SY.deploy's writes are `cd_deploy`, `cd_remove`
  and `cd_forget`.
- **A new version reaches nothing deployed.** A grouping runs a package once, so moving a
  deployment to a new version is its removal and a new order. An ED's founding deployment is never
  removed alone, so an ED's own package never changes.
- **A general update has no way.** A Fluxbee solution deployed in ten tenants is ten deployments of
  one package version, and a new version reaches none of them.
- **The runtime is the one thing that moves, and it moves everything at once.** Each Fluxbee
  release moves every node that follows `current` within a minute: every ED of every tenant
  together. A node pinned to a version of a runtime the .deb brings dies at the next release
  (A-417).
- **The catalog's corner.** One of Archi's versions is deleted and released again with another
  content while a deployment's copy holds the old one. SY.deploy leaves the new one out of its
  catalog, and Archi's listing shows it offered (one-store §9).

The operator's frame (2026-12-04): *"las soluciones se deployan por tenant, por versiones, y
asociadas a un ED, o a un tenant... eso no es simplemente una versión, es un hash para cada
deploy"*, and *"tenemos que tener registrado los versionados por hash y el deploy exitoso es una
versión nueva, esto para el CD"*.

## 2. What the code says (read on 2026-12-04)

- **The record** (`src/bin/sy_deploy/store.rs:167`):
  - its package as `source {id, version, hash}` (:33) and its `blanks` (:189);
  - its `state` (:91): `deploying`, then `active` or `failed`, then `removing` and `removed`;
  - its `failure` (:115), whose operation is `deploy` or `remove`, and its `history` (:154).

  It names one version: the one its order gave.
- **The orders** (`src/bin/sy_deploy/service.rs:97-98`): `cd_deploy`, `cd_remove` and `cd_forget`;
  `cd_get`, `cd_list`, `cd_catalog` and `cd_tree`.
  - SY.admin forwards the seven (`DEPLOY_ORDERS`, `src/bin/sy_admin.rs:16419`).
  - Archi's writes take a CONFIRM (`admin_action_requires_confirmation`).
  - Cloud reaches six through its door, for its own tenant only (`CLOUD_EXPOSED_ACTIONS`,
    `crates/fluxbee_sdk/src/cloud.rs:142`).
- **One package per grouping:** a second order of a package a grouping runs is refused
  (`service.rs:906`). An ED's founding deployment is not removed alone (`DEPLOYMENT_NOT_REMOVABLE`,
  `service.rs:1906`).
- **The copies:**
  - one per id and version under SY.deploy's `sources/` (`store.rs:295`, `keep_source_copy` :406);
  - written once, at the order (`service.rs:1049`);
  - a copy goes with the last record that names it (`cd_forget`, `service.rs:2372-2387`);
  - at the start, a copy no record names is removed (`load_sources`, `service.rs:501-518`).
- **The catalog's `deployments`** of a version counts every record that holds it, in every tenant
  (`service.rs:2271-2280`).
- **The step builder** (`src/bin/sy_deploy/steps.rs:1-31`, its steps at :90) converges on:
  - the person and its document;
  - each node's presence (`run_node`, `start_node`);
  - the assets, the definitions (`set_ilk_definition`), the relations and the keys;
  - a WF's compile.

  It never compares a running node's config, nor its runtime.
- **A failure** (`src/bin/sy_deploy/runner.rs:1-5`): a step that fails for good leaves the
  deployment `failed`, with the step and its error, and nothing is undone by itself.
  - The one exception is a connection that did not connect: its IO is retired (:13-16).
  - The operator's call of 2026-12-03 removes it ([cloud-asks](digital-executive-v1-cloud-asks.md)
    §2.4: no state retires the IO), built for 0.1.189 ([io.email.imap v1](io/io-email-imap-v1.md)
    §4).
- **Retired ILKs:** a removal retires each node's ILK (`kill_node` with `retire_instance`) and never
  purges it. A later node of the same name takes it back (`restore_ilk`, A-373; A-393's take-back
  of a failed connection's IO went in 0.1.189; `runner.rs:7-10`, :19-24).
- **What SY.deploy may ask of SY.admin** ([sy-admin.md](nodes/sy-admin.md):297):
  - a node's whole life, `set_node_config` and `node_control_config_set` included;
  - `restart_node`, and `kill_node` plain or retiring, never purging;
  - `restore_ilk` and the WF actions.

  An upgrade needs no new right.
- **A node's config:**
  - `set_node_config` writes the file the node reads at its next start.
  - `node_control_config_set` (CONFIG_SET) reaches the running node. ai.generic applies it live
    (`nodes/ai/ai-generic/src/bin/ai_node_runner.rs:1780`), except what it reads only at its start
    (`runtime.cognitive_definition`, `speaks_as`).
  - ai.generic refuses the cognitive assets' hashes in a CONFIG_SET; they go through
    `set_ilk_definition` (:1906).
- **ai.generic's config** refuses a field it does not know in `behavior` and in `runtime`
  (`ai_node_runner.rs:131`, :184, :208). A field that is missing takes its default.
- **Runtimes:**
  - A package's AI or IO node may name `runtime_version`, which is `current` unless it names one
    (`src/solution_package.rs:488-492`, :842; A-417).
  - `cd_deploy` checks it against the motherbee's runtimes manifest (`service.rs:938-966`,
    `RUNTIME_NOT_AVAILABLE`; `mesh.rs:199`).
  - The .deb's version of a base runtime belongs to dpkg. The next release deletes it at the
    unpack, and the seed takes it out of the manifest (`packaging/fluxbee-seed-runtimes:150-160`;
    A-39).
  - Every hive's orchestrator moves the running nodes that follow `current` within 60 s
    (`src/bin/sy_orchestrator.rs:2939-2942`; A-109).
  - A version published by hand outlives releases, and `remove_runtime_version` refuses it while a
    node runs it (`RUNTIME_IN_USE`).
- **Only `plain-ed` 4 ships** (`packaging/solutions/plain-ed/4.json`; 5 in its place since 0.1.192,
  6 since 0.1.213).
  It names no runtime version.
- **SY.deploy runs its jobs one at a time, in the order they came** (`runner.rs:219-227`).

## 3. The design

### 3.1 A deployment's versions

The operator: *"la versión es atómica y contiene lo que sea necesario para que no se rompa"*.

- **A deployment's version is its package and its blanks' values:** the package's id, version and
  hash, and each blank's value. A credential counts by its key's name, never by its secret. The
  version's hash covers all of it.
- **Two hashes.** The package's hash is shared by every deployment of that version, and it makes a
  group (§3.3). The version's hash belongs to each deployment alone.
- **Only a run that ends well makes a version.** `cd_deploy`'s makes the first, and each upgrade or
  going back that ends well makes the next. A failed run makes none; the history keeps it.
- **The record keeps every version:** its number, hash, package, values, when, who and how. It also
  says which version is current and, while a run goes, its target.
- **The runtime is not in the version.** Every node runs its runtime's `current` (§3.6). What ran at
  a given moment is the deployment's version plus Fluxbee's version.

### 3.2 One deployment's upgrade: `cd_upgrade`

The operator: *"hacé upgrade, porque puede complicarse: mejor separar"*; *"evitar de la mejor forma
la transición; después veremos si es más fácil redeployar todo"*.

- **An order of its own,** on one deployment: a target version of its package, and the blanks that
  change.
- **The deployment stays itself:** its id, its ED, and its nodes' names and ILKs.
  - A blank not sent keeps its value.
  - A blank the target adds takes its default, or must be sent.
- **The target must be offered to the deployment** (to its tenant, and to its ED for a capability;
  §3.5).
- **In place, with the least transition:**
  - the same ILKs;
  - a config change goes live (CONFIG_SET) where the runtime takes it, and a node restarts only
    where it must (a config read at its start);
  - definitions, keys and relations converge as they do today;
  - a node the target adds is launched; a node it drops is killed and its ILK retired, never
    purged;
  - a WF is compiled again;
  - an executive's upgrade never writes the person or its document again.
- **The order's checks run first:** the keys, the credentials, the runtimes and the configs (§3.6).
  If one fails, the order is refused and nothing moves.
- **A failure** makes no new version:
  - the record says that the upgrade to X failed at step Y;
  - what was done stays (§3.7);
  - the operator or Cloud chooses what follows: the same upgrade again, which converges, or going
    back (§3.4);
  - an upgrade to the version it runs, no blank changed, leaves it on the content it ran: the
    next version, with that content (FINDINGS A-434, the operator, 2026-12-04);
  - nothing goes back by itself.

### 3.3 A group update: `cd_update`

The operator: *"imaginemos una solución que tenemos de prospección que sale desde Fluxbee, no es a
medida para un tenant, y que esa solución está deployada en 10 tenants: si sale un update de eso,
ese update sería general... entonces para que eso ocurra esos deploys tienen que compartir hash."*

- **The group** is the deployments that run one or several package hashes. It may be narrowed to
  some tenants (a pilot of tenants).
- **Only the operator orders it,** through Archi, with CONFIRM, and it is recorded. Cloud upgrades
  one deployment of its tenant (§3.2). For now, no tenant opts out of a general update of a Fluxbee
  solution.
- **In waves:**
  1. a pilot of one deployment, and then a stop until the operator's OK (the pilot is there to be
     looked at);
  2. waves of a few (five), each one started only once the previous one ended well;
  3. the first failure stops the update, and it is reported;
  4. the operator may stop it between two waves.

  SY.deploy runs the waves, and an update under way resumes after SY.deploy restarts.
- **A version that adds a blank with no default never goes in a group update.** It goes one
  deployment at a time.
- **Only the deployments the target is offered to.** The rest are left out, and the answer names
  them.
- **The update keeps its list:** each deployment, and the version it came from.

### 3.4 Going back: `cd_rollback`

- **Going back makes a new version** with a past version's content: its package and its values. A
  history reads 1 (A), 2 (B), 3 (A). The number is the order; the hash is the content.
- **To any of the deployment's last three versions,** the previous one by default. The record keeps
  every version as history. Three avoids looping between two bad ones.
- **Never to the content it runs:** a version with the current one's hash is no going back's, since
  it would change nothing. After a going back, the version it took (3 (A) leaves 2 (B) alone); after
  the way out of a failed upgrade (§3.2), the version it ran (FINDINGS A-435).
- **SY.deploy keeps a copy while a record holds it among its last three versions.** Today it keeps
  one while a record names it.
- **It does not depend on the CI.**
  - A version withdrawn or deleted there can be gone back to, and the answer says so.
  - The order's checks run again: a key that is no longer there refuses it (`CREDENTIAL_MISSING`),
    and so does a config the runtime no longer takes (§3.6).
- **It works in place, as an upgrade does.** A node the version brings back takes back its retired
  ILK, as a node does today (A-373).
- **Undoing an update** is the operator's, through Archi, with CONFIRM. Each deployment the update
  moved goes back to the version it came from, in waves of five, with no pilot: that version
  already ran on each of them (§9). The first failure stops it, and the operator may stop it
  between two waves (§3.3). Cloud goes back one deployment of its tenant.

### 3.5 The CI and what runs

The CI is only the offer: new deployments, and the targets of an upgrade. What runs, and what can
be gone back to, are SY.deploy's records and copies. Archi's three versions of a package and a
deployment's three are independent.

- **A withdrawal touches only the offer:**
  - no new deployment of it, and no upgrade to it;
  - what runs it stays, and going back to it is allowed;
  - it never moves anything;
  - it stays global: a version's `offered_to` says who gets it, and a group update narrows by
    tenant.
- **Pulling a bad version takes two explicit steps by the operator:** withdraw it, then either run
  a group update to the fixed version or undo the update that brought it. A deployment born on the
  bad version can only go forward.
- **An upgrade targets only a version offered to the deployment.** In a group update the others are
  left out, by name.
- **A Fluxbee release moves nothing deployed by itself.** A new ED is born on the version the
  release ships. The others stay on their copies until the operator's group update after the
  deploy (stage 2 §4).
- **The catalog's corner** (one-store §9) closes with the operator's option (a):
  - the stores' reader also reads SY.deploy's copies, those that can be gone back to included;
  - Archi refuses at staging a release whose id and version a copy holds with another content
    ("use a new version"); the same content is a restore, and is taken;
  - so Archi's listing and Cloud's catalog say the same, the .deb's packages included.

### 3.6 The runtime and a node's config

The operator: *"que ponga current y listo, ¿no?"*; *"upgrade de nodo puede traer upgrade de CD, ¿qué
cosa primero?"*

- **Every node runs its runtime's `current`.** A package's `runtime_version` goes:
  - a pinned version of a runtime the .deb brings lasts one release;
  - the runtimes a package names are Fluxbee's own and come in the .deb (ai.generic, and each IO).
- **The runtime goes first, and the CD after.** A release moves every node at once, so a new
  runtime must take the config of every version deployed. A package version written for a new
  runtime would start on the old one, so the CD never goes first.
- **The rule, which binds the runtime's author: a runtime never refuses the config of a deployed
  version.**
  - A new field is optional, with a default, and takes one release.
  - A field removed or renamed takes two releases with a group update between them:
    1. the first release reads both fields and brings the package's new version;
    2. the group update moves the deployments;
    3. a later release drops the old field, once no deployed version uses it.
  - The same holds for wf.engine and the deployed WF definitions, and for each IO from its first
    release.
- **Three checks:**
  1. **The CD checks a config against its runtime.**
     - ai.generic's and each IO's config types go into libraries that both the runtime and the core
       build (D10).
     - Archi refuses at staging a package whose config the current runtime does not take.
     - `cd_deploy`, `cd_upgrade` and `cd_rollback` refuse it too.

     A CD that went first fails in the CD.
  2. **In CI**, each runtime reads the config of every package the .deb ships.
  3. **After a release**, SY.deploy checks each deployment's config at its start against the
     runtime's config types. It marks the configs the runtime no longer takes with an ERROR, shown
     in `cd_get`, `cd_list` and Archi. This only warns; the two-release rule is what prevents the
     break.

### 3.7 A failure stays at its step

The operator: *"si no se puede instalar, falla, en la etapa que dé error... si se pudo instalar el
IO, no sé por qué no dejarlo."*

- **Each order fails at the step where its error shows.** What was done stays, and nothing is
  undone by itself. The operator or Cloud chooses what follows.
- **A release that installed a runtime keeps it.** Check 3 marks what that runtime does not take.
- **Today's one exception goes** (cloud-asks §2.4): a connection that does not connect keeps its
  IO.

### 3.8 Who orders what

| Order | Fluxbee Cloud, through its door | The operator, through Archi with CONFIRM |
| --- | --- | --- |
| `cd_upgrade` | one deployment of its tenant | any deployment |
| `cd_rollback` | one deployment of its tenant | any deployment |
| `cd_update`, and its continue, stop and undo | no | yes, recorded |
| an update's reads | no | yes |

## 4. Case by case

- **A Fluxbee solution in ten tenants.** Prospecting 1 runs in ten tenants: ten deployments, one
  package hash. Prospecting 2 is released, and the operator's group update moves them from 1 to 2:
  - the pilot in one tenant, then the operator's OK;
  - a wave of five, then a wave of four.

  A failure stops the update. The operator then chooses between the same update again for what
  failed and undoing the update.
- **A bad version.** Prospecting 2 misbehaves after the update.
  1. The operator withdraws it, so no new deployment takes it.
  2. Then one of two:
     - undo the update: each deployment goes back to 1, as a new version with 1's content;
     - release Prospecting 3 and run a group update to it.

  A deployment born on 2 can only go forward to 3.
- **A blank changed.** A tenant's mailbox address changes. Cloud sends a `cd_upgrade` of that
  deployment to the version it runs, with the new blank. The result is a new version with the same
  package hash.
- **A Fluxbee release with a new plain ED.** 0.1.192 brings an ai.generic that reads one more setting,
  and `plain-ed` 5, which writes it.
  - At the deploy, every ED's conscious moves to 0.1.192, which takes its `plain-ed` 4 config.
  - A new ED is born on 5.
  - The operator's group update moves the others from 4 to 5.
- **A field renamed**, say ai.generic's `behavior.multimodal` (an example):
  1. one release reads both names and brings the package's new version with the new one;
  2. the group update moves the deployments;
  3. a later release drops the old name, once no deployed version uses it. Check 3 marks any left.
- **Going back after a key was deleted.** A `cd_rollback` to a version whose blanks named a
  credential since deleted is refused (`CREDENTIAL_MISSING`), and nothing moves.

## 5. The details (proposed, for the operator's OK)

- **D1, the record:**
  - `versions: [{n, hash, package {id, version, hash}, blanks, at_ms, by, how}]`. `how` is
    `deploy`, `upgrade` or `rollback`, with the update's id when an update made the version.
  - `current: n`, and `target {package, blanks, how, update_id?}` while a run goes.
  - `source` and `blanks` stay as the current version's, so `cd_get`'s readers keep reading them.
  - No code for the old layout (§9): a record written before does not read, and SY.deploy leaves
    it alone with an ERROR, as it does any record that does not read (`store.rs:304`). 8.x's
    deployments are removed and forgotten before Release 1's deploy, and the standing ED is born
    again after it (§7).
- **D2, the version's hash:** the SHA-256 of the canonical JSON of `{package hash, blanks}`.
- **D3, a run's state:**
  - an upgrade or a going back runs as `upgrading`;
  - if it ends well, the deployment is `active` on the new version;
  - if it fails, it is `failed`, with `failure.operation` `upgrade` or `rollback`, the step and the
    code, and `current` still names the last good version.

  A `failed` deployment still holds (`store.rs:228`), with its nodes there.
- **D4, `cd_upgrade {deployment_id, version, blanks?, request_key}`:** it answers `accepted` (202)
  at once, and `cd_get` follows it. The target may be the version the deployment runs, with only
  its blanks changing. It is refused, with nothing moved, with:
  - `NOT_FOUND`;
  - `BUSY`, while its grouping has a run under way;
  - `INVALID_REQUEST`:
    - a deployment that is neither `active` nor `failed` by an upgrade or a going back (one whose
      birth failed resumes with its own order);
    - an order that changes nothing;
  - `SOURCE_NOT_FOUND`, for a version not offered to it;
  - `BLANK_INVALID`:
    - a new blank with no default that is not sent;
    - a founding package's blank that goes into the person, since the ED's information is edited
      in identity (cloud-asks §1);
  - `CREDENTIAL_MISSING`, `AI_KEY_MISSING` or `RUNTIME_NOT_AVAILABLE`;
  - `CONFIG_REFUSED`, which is new (§3.6, D10).
- **D5, `cd_rollback {deployment_id, to?, request_key}`:**
  - `to` is one of the deployment's last three versions, other than the current one and those with
    its content (§3.4); the previous one by default;
  - the answer's `warning` names a version that is withdrawn or no longer in the CI.
- **D6, `cd_update {package, from: [versions], to, tenants?, pilot?}`:**
  - It answers with the update's id and its list: each deployment, its tenant and its version, and
    those left out, with why. The pilot runs at once: the first in the list, unless the operator
    names another (§9).
  - `cd_update_continue {update_id}`: the operator's OK after the pilot.
  - `cd_update_stop {update_id}`: no wave starts after the one under way.
  - `cd_update_undo {update_id}`: each deployment the update moved goes back to the version it came
    from, if it is still on the version the update brought. One moved since is left out, by name.
    It has no pilot: its waves start at once (§9).
  - `cd_update_get {update_id}` and `cd_update_list`.
  - Waves of five, fixed for now (§9), run one deployment after another, as SY.deploy runs its
    jobs. The first failure starts nothing more.
  - The update's record lives in SY.deploy's state (`updates/<update_id>.json`) and is written at
    each change. SY.deploy reads it at its start, and an update under way goes on.
- **D7, the copies:** a copy stays while some record not yet forgotten holds it among its last three
  versions. `cd_forget` and the start apply this rule.
- **D8, live or restart:** the config types (D10) say which fields a runtime reads only at its
  start. SY.deploy sends a CONFIG_SET, and restarts the node only when one of those fields changed.
- **D9, SY.admin and the doors:**
  - the new orders join `DEPLOY_ORDERS`, with their help and routes:
    - `POST /cd/deployments/{id}/upgrade` and `POST /cd/deployments/{id}/rollback`;
    - `POST /cd/updates`, then `/cd/updates/{id}/continue`, `/stop` and `/undo`;
    - `GET /cd/updates` and `GET /cd/updates/{id}`;
  - Archi's writes take a CONFIRM;
  - `cd_upgrade` and `cd_rollback` join `CLOUD_EXPOSED_ACTIONS`, for the tenant's own deployments;
    no `cd_update*` does;
  - `cd_get` and `cd_list` give a deployment's versions, its current one, its target, and the update
    it is in.
- **D10, the config types:**
  - ai.generic's go in the AI SDK (`crates/fluxbee_ai_sdk`), which the core builds
    (`Cargo.toml:79`);
  - an IO's go in the SDK its skeleton builds on (`crates/fluxbee_sdk`, `nodes/io/Cargo.toml:24`),
    which the core builds too (`Cargo.toml:78`);
  - a config the types refuse answers `CONFIG_REFUSED`, naming the field and why.
- **D11, `runtime_version` goes:** a package that names it is refused at its read, like any unknown
  field. Before the deploy, Archi's store on 8.x is checked for a package that names it.

## 6. The parts

Three releases, each on its own `coa/` branch, with a commit and CI per part, then its gate on 8.x.

**Release 1, one deployment's versions:**

- **Part 1:** the record's versions (D1 to D3), the copies' rule (D7), and `cd_get`'s and
  `cd_list`'s answers.
- **Part 2:** the run in place: the config compared (live or restart, D8), a node added or dropped,
  the executive's guard; `cd_upgrade` (D4).
- **Part 3:** `cd_rollback` (D5).
- **Part 4:** the catalog's corner (§3.5): the reader reads SY.deploy's copies, and Archi checks at
  staging.
- **Part 5:** SY.admin, Cloud's door and Archi (D9): the registry, the help, the routes, the
  CONFIRM, and Archi's tools and handbook.
- **Part 6:** the docs: SY.deploy's, SY.admin's and SY.architect's pages, Archi's handbook, Cloud's
  contract (§9), and FINDINGS.

**Release 2, the group update:**

- **Part 7:** `cd_update` and its orders (D6), its record and its resume; Archi's flow (pilot, OK,
  waves, stop, undo).
- **Part 8:** the docs.

**Release 3, the runtime and the config:**

- **Part 9:** `runtime_version` out (D11), and the config types in the libraries (D10). Then the
  three checks of §3.6: at staging and at the orders, in CI, and at SY.deploy's start.
- **Part 10:** the docs, the handbook's rule for a runtime's config (§3.6) included.

## 7. The gates on 8.x

Each step is timed.

- **Release 1:** an ED born for the gate, and a capability with two versions released through
  Archi.
  - Before the deploy, 8.x's deployments are removed and forgotten (`cd_remove`, `cd_forget`), each
    one recorded. After it, the standing ED is born again on `plain-ed` 4 in the tenant `pruebas`,
    and `cd_get` and Cloud's door show its version 1.
  - `cd_upgrade` from 1 to 2: a config sent live, a node added, a node dropped with its ILK retired,
    and the versions shown in `cd_get`.
  - An upgrade with only a blank changed: a new version with the same package hash.
  - A failed upgrade: a config with a field ai.generic does not know, which check 1 does not refuse
    yet. It fails at its CONFIG_SET, with no new version and the step named. After the fix, the
    same order again converges.
  - `cd_rollback` to 1: version 3, with 1's hash, and the dropped node back on its ILK.
  - A withdrawn version keeps running, and going back to it is allowed with a warning. An upgrade
    to it is refused.
  - Cloud's door: an upgrade for its own tenant is taken, one for another tenant is refused.
  - The standing ED stays active through it all.
  - The cost: Archi's two releases take its model calls; nothing else calls a model.
- **Release 2:** seven deployments of one package version, in two tenants.
  - The pilot, the OK, and the waves of five.
  - A failure provoked in a wave stops the update.
  - SY.deploy, restarted between two waves, resumes.
  - An update undone.
- **Release 3:**
  - A package that names `runtime_version` is refused.
  - A config with a field ai.generic does not know is refused at staging and at `cd_deploy`.
  - The deploy's check 3 marks nothing.

## 8. Withdrawn ideas

- **The runtime in the version, kept per deployment** (topic 5's options (b) and (c)). Old runtimes
  would be kept out of dpkg's reach while a version uses them, and the orchestrator would no longer
  move deployed nodes. Each release's core would then have to run the previous runtimes.
- **A runtime's version number in the package** (A-417). One of a runtime the .deb brings lasts one
  release, and the next release kills the node (A-417's 14,666 restarts). Refusing it only for the
  .deb's runtimes left it only for a version published by hand. The operator: `current`, and done.
- **Redeploying everything at an upgrade,** with new nodes and new ILKs. The operator: *"después
  veremos si es más fácil redeployar todo"*.
- **Going back by itself** when an upgrade fails.
- **A tenant that opts out of a general update:** not for now.
- **A used version number never comes back** (the corner's option (b)): Archi would keep a record of
  every version it ever released. It is not needed, since SY.deploy keeps each deployment's history
  by hash.

## 9. The review (the operator, 2026-12-04)

The four points the design left open, decided:

- **The records written before:** born again, with no code for the old layout (D1). *"Me siento más
  tranquilo que los hagamos nacer de nuevo."*
- **An update's pilot:** the first deployment in the list, unless the operator names another (D6).
- **An update's waves:** five, fixed for now (D6).
- **An update's undoing:** straight to its waves, with no pilot, since the version each deployment
  goes back to already ran there (§3.4, D6).

## 10. What the build settled (Release 1)

Built in six parts, each with its CI: the record's versions (`fef8584c`), the run in place and
`cd_upgrade` (`3843cad8`), `cd_rollback` (`a2c16fc6`), the catalog's corner (`e6f206c4`),
SY.admin, Cloud's door and Archi (part 5), and the docs (part 6). The pages:
[SY.deploy](nodes/sy-deploy.md#its-versions-cd_upgrade-and-cd_rollback),
[SY.admin](nodes/sy-admin.md#sydeploys-orders), [SY.architect](nodes/sy-architect.md), Archi's
handbook (§4.4.7) and [Cloud's contract](io-cloud-api.md) (§5.9, §9 0.1.186).

What the design left to the build, and how it went:

- **An upgrade to the version a deployment runs** needs no offer: it runs on its own copy, withdrawn
  or not, for its blanks alone (§4's "a blank changed"). Any other version must be offered to it
  (D4).
- **A version is the same part:** its grouping's kind, founding or not, and its channel's family
  (`INVALID_REQUEST` otherwise). It keeps each role's node, its name and its runtime: a version
  that would rename a role's node or change its runtime is refused; that is a role dropped and
  another added. A role it adds never takes a name another role of the deployment runs or ran.
- **An executive's personality is its birth's** (FINDINGS A-431, 0.1.219, the operator's word of
  2026-12-11 and 2026-12-14): its first and second layers never change by a version. A blank its
  personality reads is kept as the person's are (`BLANK_INVALID`), and a version whose template
  builds another personality from them is refused for that deployment (`INVALID_REQUEST`), so the
  person's document, written at the birth only, keeps naming what its conscious loads.
- **A blank the version no longer declares goes;** one it adds is sent, unless it is optional.
  There are no blank defaults in a package, so D4's "takes its default" is an optional blank left
  out.
- **D8 before Release 3's config types:** ai.generic takes its `behavior` live and restarts for any
  other top-level key (`speaks_as`, `runtime`); a node on the IO skeleton takes its whole config
  live; any other runtime restarts. The CONFIG_SET's `config_version` is the time in milliseconds,
  since SY.deploy has no CONFIG_GET; `stale_config_version` is tried again.
- **Each node records what it was last given** (`config`), so a run compares the target with
  that, and a dropped node is `retired` in the record, never deleted from it: a version that
  brings its role back takes its ILK back.
- **A request key is one order's** across births, upgrades and goings back, in its tenant.
- **A failed deployment by an upgrade or a going back takes any new order in place,** its target
  replaced: the same order again resumes, another order goes to its own target. `CONFIG_REFUSED`
  (D4) waits for Release 3 (D10): until then a config the runtime refuses fails the run at its
  CONFIG_SET (ai.generic's `invalid_config`).
- **A going back's `to` is a number;** the previous version is the default, and a going back to
  the content the deployment runs changes nothing and is refused.
- **`cd_list` gives each version without its blanks;** `cd_get` gives them whole. Neither gives an
  order's content hash.
- **D9's CONFIRM in Archi:** the four writes are the operator's SCMDs, never the AI's, as
  `cd_deploy`, `cd_remove` and `cd_forget` were; SY.admin's help marks them
  `confirmation_required`, and an SCMD the operator types is that confirmation. Their HTTP routes
  take the deployment from the path, and refuse a body that names one.
- **The Cloud catalog's bound:** the two orders took `list_cloud_actions` past the 100 KiB its test
  holds it to, so their texts are short and point to `cd_deploy`'s notes for the codes; it has
  698 bytes of room left (FINDINGS A-433). That catalog was SY.admin's copy, which nothing read:
  Cloud's door answers `list_cloud_actions` from the SDK's catalog. It went in 0.1.187, with its
  bound (SY.admin's registry 36, 139 actions).
- **SY.admin's registry** goes to 35, with 140 actions.

Found while building, pending, each in FINDINGS: a connection's upgrade does not check its
connection again (A-429); a key a version no longer gives stays assigned (A-430); an ED's
document keeps its birth's personality reference (A-431); the room check does not count an
upgrade's new nodes (A-432); the Cloud catalog's room (A-433); and after a failed upgrade,
`cd_rollback` does not go back to the version the deployment runs, `cd_upgrade` to that version
does (A-434, the operator's call). Found in Release 1's gate (gate0286): after that way out,
`rollback_to` offers the version whose content the deployment runs, which a going back refuses
(A-435, one call with A-434).

The operator's call on A-434 and A-435 (2026-12-04), live in 0.1.187 (gate0287): the way out of a failed upgrade
stays `cd_upgrade` to the version it runs, no blank changed, so each run that ends well makes a
version; `cd_rollback`'s refusal names it when a failed deployment has no version to go back to;
and `rollback_to`, as a going back's `to`, leaves out the versions with the content the deployment
runs (§3.2, §3.4, D5).
