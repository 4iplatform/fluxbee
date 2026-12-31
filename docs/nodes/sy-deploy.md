# SY.deploy

SY.deploy is the CD node: it deploys solutions from their packages into groupings, step by step
through SY.admin, and records what it did. It only deploys solutions: its catalog is the package
stores ([below](#the-catalog-the-package-stores)), the packages Fluxbee ships (the plain Digital
Executive, `plain-ed`) and the ones Archi releases. A package is of one of four kinds: an `executive`, whose
deployment is an ED's birth, the ED born with its email and no connector; a `capability`, agents
behind an ED with a WF at its door; an `infrastructure`, general for a tenant's EDs; a
`connection`, one IO that is an ED's channel (its mailbox), always a later order into the ED's
grouping. It keeps no ED data: what an ED is lives in identity (each part's
`works_for`, the ED's identifiers and channels, the person's document); SY.deploy's records are
its deployments.
A deployment has versions, each its package and its blanks' values, and only a run that ends well
makes one: its order's first, then each upgrade (`cd_upgrade`) or going back (`cd_rollback`),
which run on the deployment in place ([below](#its-versions-cd_upgrade-and-cd_rollback)).

Design: [digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md) §2 to §5 and §9,
[digital-executive-v1-stage-3](../digital-executive-v1-stage-3.md) §1 to §4,
[package-catalog-one-store-v1](../package-catalog-one-store-v1.md) (the catalog),
[deployment-versions-v1](../deployment-versions-v1.md) (a deployment's versions, its upgrade and
its going back),
[digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §2, §5 and §6,
[digital-executive-v1](../digital-executive-v1.md) §61 (an ED born with its email and no
connector), and [digital-executive-v1-design](../digital-executive-v1-design.md) §5. Source:
`src/bin/sy_deploy.rs` and `src/bin/sy_deploy/` (the module of each part is named below). The
package format, its checks and its templates are the core library's: `src/solution_package.rs`;
so is the reader of the package stores, `src/package_store.rs`.
The agent assets' code it shares with Archi: `src/agent_assets.rs`.

| | |
| --- | --- |
| Binary | `/usr/bin/sy-deploy` (`packaging/build-deb.sh`, `RUST_BINS` entry `sy-deploy:sy_deploy`) |
| Node name | `SY.deploy@motherbee`, its system ILK seeded by SY.identity from the release's list |
| Role | motherbee only |
| systemd unit | `sy-deploy.service` (`Restart=always`, `RestartSec=5`, `ExecCondition` on `role: motherbee`) |
| Listens on | the local router socket only; no TCP port |
| State | `/var/lib/fluxbee/state/sy-deploy/`, lock `/var/run/fluxbee/sy-deploy.lock` |

## Where it runs, and how it starts

`SY.deploy` is in the motherbee's list of the release (`src/release_settings.rs`), after
SY.wf-rules, in no `wait_for`. Like SY.admin, it exits at once on any other role (and refuses a
motherbee whose `hive_id` is not `motherbee`); its unit's `ExecCondition` keeps it from starting
there at all.

At its start it takes its instance lock, connects to the router as `SY.deploy`, and opens its
state (`Deployer::open`, `service.rs`): it reads every record and the package copies they hold,
removes a copy no record holds ([its state](#its-state)), and queues every deployment it left
`deploying`, `upgrading` or `removing`, which its runner resumes. Its catalog is read from the package stores when an order asks
([below](#the-catalog-the-package-stores)): a new installation offers the packages the .deb ships
from SY.deploy's first answer.

## The orders

SY.admin forwards each `cd_*` action to `SY.deploy@motherbee` (`send_l2_action_request`): a write
as a `command`, a read as a `query`, and waits 10 s. SY.deploy takes orders from
`SY.admin@motherbee` alone (the router stamps the sender); any other node is answered
`UNAUTHORIZED`. Every order is answered before any step: the writes one at a time, in the order
they come, and each read in a task of its own. The answers are SY.wf-rules' envelope:
`{"status":"ok", ...}` or `{"status":"error","error_code":"...","message":"..."}`, with
`retryable: true` on `BUSY` and `HIVE_UNAVAILABLE`.

| Action | Kind | Fields | What it answers |
| --- | --- | --- | --- |
| `cd_deploy` | command | `tenant_id`, `request_key`, `source` `{id, version?}`, `grouping` `{kind, id?}`, `blanks`, `hive?` | `{"accepted": true, "deployment_id", "grouping": {kind, id, short_id, conscious?}, "source": {id, version, hash}, "state": "deploying"}`, which SY.admin answers 202; an ED's birth adds its `email` |
| `cd_upgrade` | command | `deployment_id`, `version`, `blanks?` (the ones that change), `request_key`, `tenant_id?` | `{"accepted": true, "deployment_id", "grouping", "source", "state": "upgrading", "current", "target": {package, how: "upgrade", by, at_ms}}` ([its versions](#its-versions-cd_upgrade-and-cd_rollback)) |
| `cd_rollback` | command | `deployment_id`, `to?` (a version's number), `request_key`, `tenant_id?` | the same, its `target` with `how: "rollback"` and `back_to`; a `warning` when that version is withdrawn or no longer in the catalog |
| `cd_remove` | command | exactly one of `deployment_id`, `grouping_id` (an ED's ILK, a tenant's id, or a grouping's short id); `tenant_id?` | `{"accepted": true, "deployment_id", "deployment_ids", "grouping", "state": "removing"}` |
| `cd_forget` | command | `deployment_id` | `{"deployment_id", "forgotten": true}` ([housekeeping](#housekeeping-cd_forget)) |
| `cd_get` | query | `deployment_id`, `tenant_id?` | `{"deployment": <the record, each node with its status (and its channel's `door`, below), and the last try's steps in progress>}`: its `versions`, its `current` one, its run's `target`, and `rollback_to`, the versions a going back takes |
| `cd_list` | query | `tenant_id?`, `grouping_kind?`, `grouping_id?`, `limit?` (100, at most 200), `cursor?`, `node_status?` | `{"deployments": [...], "count", "next_cursor"?}`, newest first, each node with its status by default, its `current` version and each version by its number, hash, package, how and when, with no values |
| `cd_catalog` | query | `tenant_id?`, `kind?`, `grouping_id?` | `{"sources": [{id, kind, origin, offered_to, deploys_into, title, description, founds, newest, blanks, versions: [{version, hash, blanks, parts, deployments}]}]}`; a connection's, and each of its versions, with its `family`, `address`, `credential` and `reports_connection` |
| `cd_tree` | query | `tenant_id`, `node_status?` | the tenant's tree (below) |

- **Who asked:** SY.admin adds `_caller` `{by, tenant_id}` to every order; no caller may send it.
  `by` goes into the record's history. With `_caller.tenant_id` set (Fluxbee Cloud's claim),
  nothing of another tenant is found: `cd_get`, `cd_remove`, `cd_tree`, `cd_deploy`, `cd_upgrade`
  and `cd_rollback` answer `NOT_FOUND` for another tenant, also when the order's own `tenant_id` names another than the
  claimed one; `cd_list` and `cd_catalog` list only for the claimed tenant, and nothing when the
  order names another. A deployment's forgetting is Archi's and the operator's: with a claimed
  tenant it is refused (`INVALID_REQUEST`); SY.admin never forwards it from Cloud.
- **A null is an absent field,** at every depth (SY.admin drops the top-level ones).
- **A field an order does not take** is refused (`INVALID_REQUEST`), never dropped.
- **Each node's `status`** (`cd_get`, `cd_list`, `cd_tree`'s parts) is what `get_node_status`
  says of it: `lifecycle_state`, `health_state`, `runtime_version`, and its `extensions`,
  `last_error` and `launched_by` when it says them. A node its hive holds no instance of, as the
  runs read it ([below](#a-retry-converges-it-does-not-replay)), shows `{"lifecycle_state":
  "NOT_FOUND"}`: SY.deploy's word, which no orchestrator answers. A read that failed, or did not
  come within the answer's time, shows `lifecycle_state` null and its error. A removed
  deployment's nodes show none. On `cd_list` and `cd_tree`, `node_status` defaults to `true`.
  With `false`, SY.deploy skips the calls to `get_node_status` and omits the nodes' or parts'
  `status`. The deployments keep their `state`.
- **A node's `door`** (`cd_get` alone, from 0.1.241): the shared door of the node's channel, with
  the address the channel's provider is given (docs/edge-ingress-spec-v6.md §18.12).
  - For which node: one whose status says `extensions.door`, the IO skeleton's word of a channel
    that is called in (docs/io/io-skeleton-v1.md row 11). The channel is the middle of the
    node's name (`IO.<channel>.…`).
  - What it shows, beside the node's `status`: `{"channel", "open", "url", "public_url"}`, as
    SY.admin's `get_channel_door` reads it on the installation's public edge. `url` is the
    door's path on the edge and `public_url` its whole address; both are null while the door is
    not open.
  - When it is read: after the statuses, one read for a channel, with one status read's wait of
    its own (3 s). The answer takes at most 8 s, within the 10 s SY.admin waits for SY.deploy.
  - A read SY.admin refused shows `open` null with its `error_code` and `error`; one that got no
    answer, or did not come in time, shows `open` null and its `error`. The node's status is
    there all the same.
  - The address is the answer's alone: no record, no journal and no log line keeps it.
  - `cd_list` and `cd_tree` read no door. They show the node's own `extensions.door`, which
    carries no address.
- **The codes:** `NOT_FOUND`, `REQUEST_KEY_REUSED`, `SOURCE_NOT_FOUND`, `INVALID_REQUEST`,
  `BLANK_INVALID`, `AI_KEY_MISSING`, `CREDENTIAL_MISSING`, `CREDENTIAL_IN_USE` (below),
  `HIVE_UNAVAILABLE` (retryable), `BUSY` (retryable), `DEPLOYMENT_NOT_REMOVABLE`,
  `RUNTIME_NOT_AVAILABLE`; an address's and a connection's `ADDRESS_TAKEN`, an ED's birth's `MAILBOX_NOT_CONFIGURED` (below), and a connection's credential's
  `RESOURCE_TYPE_MISMATCH` (below); and
  the housekeeping's `DEPLOYMENT_NOT_FORGETTABLE` (below). A refusal names what is wrong, never a
  value.

## The package

One format for every solution (stage 3 §2), read and checked by the core library
(`src/solution_package.rs`, `parse_package`), which SY.deploy reads every package and every copy
through. Its sections:

- `schema` (1), `id` and `version` (each 1 to 64 of `[a-z0-9._-]`), `title`, `description`;
- `kind`: `executive`, `capability`, `infrastructure` or `connection`;
- `origin`: `system` (ships with Fluxbee), `catalog` (Archi's, for every tenant) or `custom`
  (Archi's, for one tenant); `offered_to`: `{"tenants": "all"}` or `{"tenants": ["tnt:..."]}` (a
  custom package names exactly one tenant), and for a capability `"eds": "all"` (the default) or
  `"eds": ["<short_id>", ...]`;
- `blanks`, each with a name, a type that carries its check, its `description` (Cloud's help) and
  `optional` (false by default): `name` (with `max_bytes`, 128 without it), `personality`,
  `vault_key` (with its `resource_type`), `tenant_ilk`, `value`, `email` (one `@`, a local part of at most 64 bytes, a domain with a dot, at most 254
  bytes, no white space or bracket), `host` (an IP address, or a host name of letters, digits and
  hyphens in labels), `port` (a JSON number from 1 to 65535), `choice` (one of its `options`,
  which only a choice names), `fingerprint` (64 lowercase hex) and `mailbox_name` (a system
  mailbox's name before the `@`: 1 to 64 of `[a-z0-9._-]`, starting with a letter or a digit, no
  `..`, not ending in `.`). An optional blank may be left
  out of an order; every `$blank` that names it is optional too (the package is refused
  otherwise), so its key drops;
- `founds` (an executive only, and every executive): the person it founds, its names and its
  `email`, and its document. The person's `email` is exactly `{"$ref": "mailbox.address"}`, its
  system mailbox's address (docs/ed-system-mailbox-v1.md): an ED is born with its mailbox;
- `mailbox` (an executive only, and every executive): `{"name": {"$blank": "<blank>"}, "node":
  "<role>"}`, the blank that holds the mailbox's name (of type `mailbox_name`, not optional) and the
  package's one channel, the IO that reads and sends it, whose config's `io.person_ilk` is
  `{"$ref": "grouping.ilk_id"}`. Its references, which SY.deploy fills from the record (the
  address and the key) and from the installation's mail server (the rest): `mailbox.address`,
  `mailbox.credential_key`, `mailbox.imap_host`, `mailbox.imap_port`, `mailbox.imap_security`,
  `mailbox.smtp_host`, `mailbox.smtp_port`, `mailbox.smtp_security`, `mailbox.tls_fingerprint`;
  only an executive names them;
- a connection's own sections (a connection only, and every connection, stage 4 §2.1):
  - `family`: a token, `email` (more with more IOs);
  - `address`: exactly `{"$blank": "<blank>[.<field>]"}`, the blank that holds the connection's
    address, a blank that is not optional; for the family email a blank of type `email`, whole.
    Left out by a connection whose channel learns its address once connected, as an ED's Slack
    account (never an email): its catalog sheet says `address: null`, so Cloud asks for none;
  - `credential`: `{kind: password | token | oauth, resource_type, fields?, provider?, scopes?}`,
    what Cloud asks for and the vault key's `resource_type` it writes it under: a password and a
    token name their value's `fields` (`[{name, description}]`, each name once), an oauth its
    `provider` and optionally its `scopes`, and no fields. A `vault` entry gives the connection's
    IO the key of its credential blank (a blank of that `resource_type`);
  - `reports_connection`: whether its IO's status says its connection's state
    (`extensions.connection`), which SY.deploy waits for (below): `true` for io.email.imap; `false` for
    an IO that keeps no connection of its own (one its provider calls by a webhook), whose run is
    not waited for;
- `nodes`, each with its `role` (its name in the package), its `kind` (`AI`, `IO` or `WF`), its
  `middle` name part, its `work_role`, and:
  - an `AI` or an `IO`: its `runtime` and its `config`; an agent (`AI`) also its `provider` and,
    optionally, its `definition`'s assets (`role`, `skills`, `handbooks`, `personality`);
  - a `WF`: its `definition` alone, the WF definition; a `runtime` or a `config` refuses the
    package (SY.deploy deploys a WF with `wf_rules_compile_apply`, and SY.wf-rules runs it on
    `wf.engine`);
- `vault`: which blank's key goes to which node (an `AI` or an `IO`), each entry
  `{"key": {"$blank": ...}, "resource_type", "to": "<role>"}` (FINDINGS A-400..A-402):
  - its key is exactly a blank's: `{"$blank": "<a vault_key blank>"}`; never a literal or a `$ref`,
    since a package deploys more than once and each order names its own key;
  - its `resource_type` is its blank's, the one SY.deploy checks the key by
    (`CREDENTIAL_MISSING`; a connection's own credential's, `RESOURCE_TYPE_MISMATCH`,
    [below](#a-connections-own-credential)), and never an AI provider's (`anthropic`, `openai`):
    every agent reads its tenant's general key of its provider, which the assignment would make
    one node's;
  - a blank goes to one entry: SY.vault keeps one list of the nodes that read a key.

  Anything else refuses the package: it is left out of the catalog, and Archi's listing says why.

What its kind allows:

| Kind | Its nodes' work roles | Deployed into |
| --- | --- | --- |
| `executive` | exactly one `conscious` (an `AI`), and one `channel` (an `IO`), its mailbox's | a new ED grouping |
| `capability` | `agent`s (`AI`), `connector`s (`IO`), and exactly one `capability`, its door, a `WF` | the ED's grouping, or for every ED its tenant's |
| `infrastructure` | `agent`s (`AI`), `connector`s (`IO`) | the tenant's grouping |
| `connection` | exactly one `channel` (an `IO`) | an ED's grouping, always after the ED's birth |

A capability's, an infrastructure's and a connection's nodes each have a `middle` part, since they
share their grouping with other packages' nodes; a WF's starts with a letter. Two nodes of one kind
never get one name. A section SY.deploy cannot build yet (`workflows`, `routes`, `vpns`, `policy`,
`hives`, `runtimes`) refuses the package.

**The door** of a capability starts from its ED's conscious or from every conscious of its tenant,
nothing else (docs/wf-orchestration-v1.md §5.6): its definition's `start_from` is exactly
`[{"$ref": "grouping.conscious"}]`, a capability of one ED, deployed into that ED's grouping; or
`[{"consciouses": "tenant"}]`, written as it is, a capability of every ED of its tenant, deployed
into the tenant's grouping, which names no ED (no `grouping.ilk_id`, no `grouping.conscious`) and
is offered to all of them (no `eds` list).

**The templates.** Configs, the person and its document, assets, vault keys (a `$blank` alone,
above) and WF definitions are templates: `{"$blank": "<blank>[.<field>]"}` (with `"optional": true`, a missing value drops its
key) and `{"$ref": "<name>"}` for what SY.deploy makes concrete:

- the grouping's: `grouping.ilk_id` (the ED's ILK, in an ED's grouping), `grouping.short_id`,
  `grouping.tenant_id`, `grouping.hive`, and `grouping.conscious` (a capability of one ED and a
  connection: the node name of the ED's conscious, from the ED's founding deployment);
- the deployment's: `deployment.created_at`, for any package, the RFC 3339 instant in UTC, to the
  second, at which SY.deploy made the deployment's record (`2026-11-28T14:02:11Z`): email-imap's
  `email.take_since`, where the mailbox's history ends for the ED;
- each node's: `nodes.<role>.node_name`, and `nodes.<role>.ilk_id` of an `AI` or an `IO` (a WF's
  ILK is the orchestrator's, known only once it runs);
- each agent's assets: `assets.<role>.role|personality`.

A `$ref` the package does not have refuses it. **In a WF definition,** which uses `$ref` itself
(`{"$ref": "input.number"}`, `event.*`, `state.*`, `vars.*`), SY.deploy fills the `$blank`s and
only the `$ref`s whose path starts with `grouping.`, `deployment.`, `nodes.` or `assets.`; every
other `$ref` stays exactly as written, for the WF engine, and so do a JSON Schema's `$` keys
(`$schema`, `$defs`).

## The catalog: the package stores

SY.deploy's catalog is the package stores (docs/package-catalog-one-store-v1.md), read at each
`cd_catalog` and `cd_deploy` through the core library's one reader (`src/package_store.rs`), the
one Archi lists its CI with. No action writes it: a package comes with the .deb, or by Archi's
release with the operator's CONFIRM.

- **The two stores:** the packages Fluxbee ships, which the .deb installs read-only
  (`/usr/share/fluxbee/solutions/<id>/<version>.json`, origin `system`), and Archi's releases, each
  written once (`/var/lib/fluxbee/state/packages/<id>/<version>.json`, origin `custom` or
  `catalog`; three versions of a package at most).
- **The checks:** each file where it lives: its id and version its place's, an origin of its
  store, at most 128 KiB compact, and every check above. A file that does not read or does not
  pass is left out, with one WARN per content, and Archi's listing says why; so is a release of an
  id and version Fluxbee ships. A file is checked again only when its bytes change.
- **The withdrawals:** `/var/lib/fluxbee/state/packages/withdrawn.json`, written by Archi alone, on
  the operator's SCMD ([sy-architect](sy-architect.md)). A withdrawn version is not offered,
  whatever restarts, until it is offered again. A withdrawals' file that does not read makes
  SY.deploy offer nothing, with an ERROR: it fails closed.
- **An order pins its version:** the package's copy, its canonical bytes, written once under
  `sources/<id>/<version>.json` when the order is taken (a `cd_deploy`, or a `cd_upgrade` to
  another version; under the lock its record is taken under); the record keeps its hash, `sha256:`
  of those bytes. The deployment runs on its copy whatever the stores do after: a version
  withdrawn, deleted by Archi, or no longer shipped after an update leaves the catalog, and the
  deployments that run it keep running, converge, go back to it and are removed on their copies.
  A copy stays while a record holds it ([its state](#its-state)).
- **A change is a new version:** the stores' reader reads SY.deploy's copies too, each by its
  content's hash (docs/deployment-versions-v1.md §3.5), so a version the stores hold with another
  content than a copy is left out of the catalog by the reader itself, with an ERROR here, and
  Archi's listing says the same (`not_offered`, with why), the .deb's packages included. Archi
  refuses such a release at its staging and at its write (`VERSION_IN_USE`: a new content takes a
  new version), and takes one with the copy's own content, a restore. An order whose version
  changed while it was checked takes nothing (`SOURCE_NOT_FOUND`); one checked before a withdrawal
  or a deletion is taken, on the copy of what it read.
- **What `cd_catalog` lists:** the versions offered to the caller's tenant (`system` and
  `catalog` packages to the tenants their `offered_to` names, every one for `all`; a `custom` one to
  its tenant), by `kind`; with a `grouping_id` (an ED's ILK or short id),
  the capabilities of one ED whose `eds` does not offer that ED are left out. Each package with its
  newest version's `kind`, `origin`, `offered_to`, `deploys_into` (`ed` or `tenant`), `blanks`
  (each `{name, type, description, optional, max_bytes?, resource_type?, options?}`), and each
  version with its hash, blanks, parts and how many deployments run it; a connection's, and each
  of its versions, with its `family`, `address`, `credential` and `reports_connection`: the sheet
  Cloud draws its form from (stage 4 §5).

## The groupings

- **An ED's** (`ed`): its id is the ED's ILK (its person), founded by an executive's deployment;
  every node deployed into it works for the ED, in its role, and never `speaks_as` it.
- **A tenant's** (`tenant`, stage 3 §4): one per tenant, its id the tenant's id, its short id `tn`
  and the same form. The first deployment that needs it makes it: an infrastructure, or a
  capability of every ED. The next ones go into it while it has a deployment that is not removed;
  once none is left, the next one makes a new one. Only a capability's door carries a relation
  there: `works_for` nobody, `work_role` `capability` (identity takes that from a capability alone,
  0.1.162); its agents and connectors, and an infrastructure's nodes, carry none in this release.

## The model: one reader, one desired state, one step builder, one runner

SY.deploy is general from the first line (stage 2 §3): a new package is data; a new kind of part
is one more section in the desired state and in the step builder.

- **The package reader** is the core library's (above), with the blanks' checks (`check_blanks`).
- **The desired state** (`desired.rs`): the package plus its blanks' values, with every name and
  id concrete. It is computed from the deployment's record (its ids, its hive, its grouping and its
  conscious, a WF's ILK once learned) and the package's copy, whose nodes name their runtime
  versions (`current` unless the package names one, FINDINGS A-417), so a restart computes the
  same. Each asset is made as Archi makes it (its type's builder, its checks,
  its canonical bytes and their SHA-256); the person's document is written at its birth only,
  while the person has none: after it the document is the ED's own, which an edit changes
  (`set_person_document`'s settings, docs/digital-executive-v1-cloud-asks.md §1.3), and no run of
  the founding deployment writes it again; each node has its relation (whom it works for, and as
  what) or none.
- **The step builder** (`steps.rs`, `build_steps`): from the desired state and what runs, the
  SY.admin actions still missing, in order, with their exact arguments; the record's step last. An
  ED's person with its email first; a connection's IO first, its key and its check, then its
  relation; a node that takes back a removed deployment's retired ILK has it restored before its
  launch (FINDINGS A-373); each IO that carries a person is read until identity confirms it, before
  the record (FINDINGS A-382). One order is one deployment and one run.
- **The runner** (`runner.rs`): one run at a time, in the order they were taken, with a lock per
  grouping (a removal never crosses a deployment under way: `BUSY`).

## The packages Fluxbee ships

`packaging/solutions/<id>/<version>.json`, each a `system` package offered to every tenant, shipped
by the .deb at `/usr/share/fluxbee/solutions/<id>/<version>.json`, offered from the first answer.
A new version is a Fluxbee release, and a version a release stops shipping leaves the catalog with
the update. A test of the core library reads every file there (`every_package_the_deb_ships_is_offered`).

### The plain ED (`plain-ed`)

**Version 7** (docs/ed-system-mailbox-v1.md §8, docs/digital-executive-v1.md §61 and §64,
docs/digital-executive-v1-layer-3.md §7), the one a new ED is born from: an executive born with its
system mailbox on Fluxbee's mail server, which its own IO reads, its address the ED's email. Each
of its other channels is a connection added later into its grouping (a customer's mailbox with its
own address).

- **Its blanks:** `display_name` and `company_name` (names, at most 128 bytes); `mailbox_name`
  (`mailbox_name`, not optional: the system mailbox's name before the `@`, 1 to 64 of
  `[a-z0-9._-]`, chosen by Fluxbee Cloud and taken as given); `personality`
  (`timezone`, a zone as the IANA database names it, `BLANK_INVALID` otherwise; `country_code`,
  `primary_language`, and optionally `region_code`, `deals_with` (what the ED deals with, one
  paragraph of at most 1,024 bytes), `description`, `biographical`, `narrative`).
- **Its mailbox** (`mailbox`): `{"name": {"$blank": "mailbox_name"}, "node": "mailbox"}`: the
  name, and the node that reads it. The address is the name `@` the domain SY.admin's
  configuration names, and the server's data come from there too, never from the order.
- **What it founds:** a virtual person with the two names and its email (`founds.person.email`,
  `{"$ref": "mailbox.address"}`), and its document (`schema` 1, `display_name`, `company_name`,
  `short_id`, `personality` with its asset's `sha256:` hash and the ED's settings: `timezone`,
  `country_code`, `region_code`, `primary_language` and `deals_with`), which lists no channels:
  identity holds them, each with the IO that carries it (stage 4 §2.7). The settings are in the document alone:
  the conscious reads them there, and an edit changes them there.
- **Its conscious** (`conscious`): `AI`, `ai.generic`, `work_role` `conscious`, provider
  `anthropic`, config `{"behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"},
  "speaks_as": <the ED>}`; its definition: the native role ("Digital executive") and handbooks
  ("Working with people on messaging channels" and "Working with the other Digital Executives of
  your company"), the operator's texts, and the personality made from its blank under the ED's
  name, with no settings: its name, description, biography and narrative. Its config names
  `system_mailbox`, the mailbox's node, so the ED writes first by a customer's mailbox when it has
  one.
- **Its mailbox's IO** (`mailbox`): `IO`, middle part `mailbox`, `io.email.imap`, `work_role`
  `channel`, config as the `email-imap` connection's IO's (below), its `email` from the references
  `mailbox.address`, `mailbox.imap_host`, `mailbox.imap_port`?, `mailbox.imap_security`?,
  `mailbox.smtp_host`, `mailbox.smtp_port`?, `mailbox.smtp_security`?, `mailbox.tls_fingerprint`?
  and its password `{"type": "vault_ref", "resource_type": "imap", "key": <mailbox.credential_key>}`.
- **Its vault:** the mailbox's key, `ed_mailbox:<short id>`, to the mailbox's IO (SY.admin's
  `ed_mailbox_make` writes it, assigned already).

### The connections

Each channel IO on the IO skeleton brings its own connection package, which the .deb ships with it
(docs/io/io-skeleton-v1.md). Two ship now: the mailbox, below, and `chat-slack` (version 2 from
0.1.241): an ED as a member of a Slack workspace (docs/io/io-slack-v1.md §12.14), a `connection`
of the family `chat` whose channel learns its address once logged in, whose credential is
`{user_token, signing_secret}`, and whose IO, `io.chat.slack`, is called in at the channel's shared
door (`cd_get` shows it, above) and works the DMs of the ED's account.

**The mailbox (`email-imap` version 2, docs/io/io-email-imap-v1.md §3).** A `connection` of the
family `email`: one `io.email.imap` per mailbox, IMAP in and SMTP out.

- **Its credential:** `{kind: password, resource_type: imap, fields: [{name: password}]}`: Cloud
  writes `{password}` to the tenant's vault, under the key the blank `credential_key` names, before
  its order or after it ([below](#a-connections-own-credential)).
- **Its address:** the blank `address`, the customer's mailbox (never the ED's system mailbox).
  `reports_connection`: `true`.
- **Its sheet:** `address` (`email`), `imap_host` (`host`), `imap_port` (`port`, optional),
  `imap_security` (`choice` of `tls` and `starttls`, optional), `smtp_host`, `smtp_port` and
  `smtp_security` (the same), `username` (a `name` of at most 254 bytes, optional),
  `tls_fingerprint` (`fingerprint`, optional), `credential_key` (`vault_key` of `resource_type`
  `imap`).
- **Its IO** (`mailbox`): `IO`, middle part `imap`, `io.email.imap`, `work_role` `channel`, config
  `{"io": {"dst_node": <the conscious>, "person_ilk": <the ED>}, "email": {"address",
  "imap_host", "imap_port"?, "imap_security"?, "smtp_host", "smtp_port"?, "smtp_security"?,
  "username"?, "tls_fingerprint"?, "take_since": <deployment.created_at>, "password": {"type":
  "vault_ref", "resource_type": "imap", "key": <credential_key>}}}`, an optional blank left out
  dropping its key (the IO then takes its defaults).
- **Its vault:** the credential key, to the IO.

## A deployment: the checks, then the steps

`cd_deploy` checks, in this order, with no AI and before it records anything:

1. the tenant: a user tenant (never the root one), active in the identity SHM;
2. the request key: 1 to 64 of `[A-Za-z0-9._:-]`, new in the tenant, or the same order as before
   (its tenant, package, grouping, blanks and hive, a null read as absent at every depth): the
   same deployment comes back; a `failed` one resumes where it stopped (a removal that failed
   answers `INVALID_REQUEST`: remove it again); another order under the key is
   `REQUEST_KEY_REUSED`;
3. the package: in the catalog, offered to the tenant, at the version named or the newest
   (`SOURCE_NOT_FOUND`);
4. the grouping, of the kind the package deploys into (`grouping.kind`, else `INVALID_REQUEST`):
   - an executive: a new ED grouping, named by no id. An order carries no connection: a
     `connections` field is refused as any field an order does not take (`INVALID_REQUEST`), and
     every connection is a later order into the ED's grouping (docs/digital-executive-v1.md §61);
   - a capability of one ED, or a connection: the ED's (`grouping.id`, its ILK or its short id),
     founded by an active deployment of the tenant (`NOT_FOUND`; `INVALID_REQUEST` while it is not
     active), offered to that ED by its `eds` (`SOURCE_NOT_FOUND`), on the ED's hive;
   - an infrastructure or a capability of every ED: the tenant's (an id, when given, its tenant's
     id or its short id), or a new one;
   - a grouping with a run under way is `BUSY`; one that runs the package already, in a
     deployment that holds what its blanks gave it (not removed), is `INVALID_REQUEST`, but for a
     connection whose order carries its address, which runs again with another one, each mailbox
     its own IO (FINDINGS A-516; the same address is the address check's `ADDRESS_TAKEN`);
5. the blanks: exactly the package's, each by its type, an optional one left out
   (`BLANK_INVALID`, naming the blank); each credential key the blanks give a node (every vault
   entry's key, a `vault_key` blank's) the node's alone (`CREDENTIAL_IN_USE`, FINDINGS A-395,
   [below](#one-key-one-node));
6. the hive: the grouping's, or for a new one the one named or the live worker with the most room:
   connected in the hive registry, its router's link state fresh, and room for the order's nodes
   under the router's 1024 and the installation's 1024 remote nodes, counting the deployments
   under way (`HIVE_UNAVAILABLE`); each `AI`'s and `IO`'s runtime at the version its package
   names, a `current` one unless it names one (`RUNTIME_NOT_AVAILABLE`), never pinned: a release
   removes the old version of a runtime the .deb brings (FINDINGS A-417);
7. the keys, through SY.admin's `vault_list` (metadata only): for each agent, a general key (no
   owner, no assignment) of its provider in the tenant, with a value (`AI_KEY_MISSING`); each
   credential the blanks name, of its type, in the tenant, with a value (`CREDENTIAL_MISSING`: a
   key reserved for its node holds none until a put gives it one). A connection's own credential
   is not required, since its IO waits for it, but a key of its name of another type refuses the
   order (`RESOURCE_TYPE_MISMATCH`, [below](#a-connections-own-credential));
8. the address (stage 4 §2.4, docs/ed-system-mailbox-v1.md §8), letter case not counting: an
   executive's, its system mailbox's, `<mailbox_name>@<domain>` in lowercase, the domain and the
   server's data read through SY.admin's `ed_mailbox_status` (not answered: `BUSY`; no mail server
   configured: `MAILBOX_NOT_CONFIGURED`); a connection's, its address. One rule for both, in
   SY.deploy's own records:
   - an email connection never carries its ED's system mailbox (`ADDRESS_TAKEN`);
   - no other deployment that holds one has the address in the same family, nor another ED as its
     email (`ADDRESS_TAKEN`). The ED a connection is for is no other;
   - SY.deploy reads no address in identity: who else holds one is identity's to say
     ([ich-and-identifiers-v1](../ich-and-identifiers-v1.md) §5.6). At a birth,
     `create_virtual_person` refuses an email another ILK holds in any scope (`ADDRESS_TAKEN`;
     `ILK_DELETED` while a marked ILK keeps it): the order was accepted, and its run fails at that
     step with identity's code ([below](#an-eds-birth)). For a connection, identity refuses the
     channel when its IO registers it, and the IO's status says so: `health_state` `DEGRADED`,
     `last_error.code` `address_refused` (another ILK or another node holds the channel; its
     `extensions.connection.state` says it too) and no `extensions.ich`, which names the channel
     once identity holds it. Its channel takes and sends nothing until a new credential or a new
     config, which the order to try again gives it ([below](#the-order-to-try-again)). Since
     0.1.225 it never says `connected` first: it writes its channel only once its server took its
     login, and says `connected` only once identity holds it (FINDINGS A-537, A-539);
   - a connection whose channel learns its address once connected holds none: nothing is checked,
     and its record's `connection` is `{family, address: null}`. Identity keeps a channel one
     ILK's and one node's when the IO registers it, and refuses a second ED's IO, whose channel
     then stops (docs/io/io-skeleton-v1.md row 10, FINDINGS A-512);
9. the ids: a new grouping's short id (and an ED's ILK), the deployment's id, one ILK id for each
    `AI` and `IO`, none held by an SHM entry or a record, nor the node names; in a grouping that
    is there already the names are fixed: one that is taken refuses the order
    (`INVALID_REQUEST`), by a node of a deployment that holds its names (not removed: a failed one
    holds them until it is removed) or by an ILK the identity SHM holds active; one that only
    removed deployments of the grouping left takes back the ILK of the newest one's node
    (FINDINGS A-373, [below](#a-removed-deployments-nodes-taken-back)).

Then it writes the record (`deploying`) and the journal's first line (the ids), answers
*accepted*, and the runner takes the steps: an ED's birth's, a connection's and a capability's
below. Each call waits 40 s (`kill_node` 190 s, `wf_rules_compile_apply` and `wf_rules_delete` 90 s),
longer than SY.admin's own wait on the orchestrator, on SY.identity and on SY.wf-rules (75 s), so
SY.deploy never gives up while SY.admin's call still runs.

### An ED's birth

The order (docs/ed-system-mailbox-v1.md §8), through Cloud or the operator's
`POST /cd/deployments`, the mailbox's name Cloud's:

```json
{
  "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
  "request_key": "ed-laura-1",
  "source": {"id": "plain-ed", "version": "7"},
  "grouping": {"kind": "ed"},
  "blanks": {"display_name": "Laura", "company_name": "Acme", "mailbox_name": "laura",
             "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR", "primary_language": "es"}}
}
```

One record in a new grouping, `ed4qm7k2xa`: the executive's `dp7xk3m2qa`, founding, with `email`
`laura@ed.fluxbee.ai`, checked free among SY.deploy's deployments before anything (step 8 of the
checks), and its `mailbox` (`name`, `address`, `credential_key` `ed_mailbox:ed4qm7k2xa`, and the
server's data as SY.admin named them). Its run:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `ed_mailbox_make` | `ed_mailbox_make` (motherbee) `{tenant_id, address: laura@ed.fluxbee.ai, credential_key: ed_mailbox:ed4qm7k2xa, assigned_ilk: <the mailbox IO's ILK>}`: the mailbox on the mail server, its password in the tenant's vault, assigned to its IO; skipped when the key holds a value (an earlier try made it) |
| 2 | `create_virtual_person` | `create_virtual_person` (motherbee) `{tenant_id, display_name, company_name, ilk_id, email: laura@ed.fluxbee.ai}` |
| 3 | `set_person_document` | `{ilk_id, document}` |
| 4 | `write_assets:conscious` | none: the conscious's assets |
| 5 | `run_node:conscious` | `run_node` `{node_name: AI.ed4qm7k2xa@worker1, ...}` |
| 6 | `set_ilk_works_for:conscious` | `{ilk_id, works_for: <the ED>, work_role: conscious}` |
| 7 | `set_ilk_definition:conscious` | its definition's hashes |
| 8 | `run_node:mailbox` | `run_node` `{node_name: IO.imap.ed4qm7k2xa.laura_ed.fluxbee.ai@worker1, runtime: io.email.imap, ...}` |
| 9 | `set_ilk_works_for:mailbox` | `{ilk_id: <the IO's>, works_for: <the ED>, work_role: channel}` |
| 10 | `vault_assign:mailbox` | the mailbox's key to its IO, as SY.admin left it |
| 11 | `check_person:mailbox` | as a connection's ([below](#the-persons-check)) |
| 12 | `record_active` | none |

**The mailbox first** (the operator: *"casilla interna es el primer paso, si falla eso, falla el
ED"*): a name the mail server holds already (`MAILBOX_TAKEN`), a key SY.admin's mail server does
not know (`MAILBOX_KEY_NOT_REGISTERED`) or a domain changed since the order
(`MAILBOX_DOMAIN_CHANGED`) fails the birth there, with nothing made; a service that does not answer
(`MAILBOX_SERVICE_UNAVAILABLE`) is tried again, as SY.admin says it may be.

Identity keeps the ED's email once, as its `email` identifier in the installation's scope, and
makes no channel: the mailbox's IO writes its own once it confirms its person, as a connection's IO
does ([ich-and-identifiers-v1](../ich-and-identifiers-v1.md) §4, §5). **Who else holds the
email** is identity's to say, at step 2: another ILK that holds it in any scope (another ED, a
Fluxbee Cloud account, a person of any tenant) answers `ADDRESS_TAKEN`, and a marked ILK that
keeps it until it is purged, `ILK_DELETED`. The birth fails there, its person not made, its
record's `failure` naming the step and identity's code, its system mailbox made; `cd_remove` ends
it, the mailbox with it. A birth that fails at any other step resumes with the same order, and
makes no second mailbox.

### A connection added later

Every connection, the email's too, is a later order into an ED's grouping (`{kind: ed, id}`), the
ED's founding deployment active, as a capability of one ED (stage 4 §2.4). A customer's mailbox,
with its own address, into `ed4qm7k2xa`:

```json
{
  "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
  "request_key": "ed-laura-1-mail",
  "source": {"id": "email-imap", "version": "2"},
  "grouping": {"kind": "ed", "id": "ed4qm7k2xa"},
  "blanks": {"address": "laura@acme.example", "imap_host": "mail.acme.example", "imap_port": 993,
             "smtp_host": "mail.acme.example", "smtp_port": 465, "credential_key": "imap-laura"}
}
```

Its record, `dp5ccccccc`, holds its `connection` `{family: email, address}` and its grouping's
`conscious`, the ED's. Its run:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `run_node:mailbox` | `run_node` (the hive) `{node_name: IO.imap.ed4qm7k2xa.laura_acme.example@worker1, runtime: io.email.imap, runtime_version, tenant_id, ilk_id, config}`, the config with `io.person_ilk` the ED, `io.dst_node` `AI.ed4qm7k2xa@worker1` and `email.take_since` its record's `deployment.created_at` |
| 2 | `vault_assign:mailbox` | `vault_assign` (motherbee) `{key: imap-laura, tenant_id, assigned_ilks: [<the IO's ILK>], resource_type: imap}`: SY.vault reserves the key for the IO when the tenant holds none yet ([below](#a-connections-own-credential)) |
| 3 | `set_ilk_works_for:mailbox` | `{ilk_id: <the IO's>, works_for: <the ED>, work_role: channel}` |
| 4 | `check_connection:mailbox` | `get_node_status` (the hive), every 2 s, until `node_status.extensions.connection.state` says a state that is not `connecting`, which is recorded (below); only for an IO that reports its connection |
| 5 | `check_person:mailbox` | `get_node_status` (the hive), every 2 s, until `node_status.extensions.person_ilk` says `confirmed` for the ED, or its connection says `waiting_credential` ([below](#the-persons-check)) |
| 6 | `record_active` | none |

After step 3 the IO confirms its person, which it looks for every second, and, once its server took
its login, writes its channel on the ED and starts taking mail since `email.take_since`; one that
waits for its credential does so once its key has a value. Only then its status says `connected`,
which step 4 waits for, and step 5 reads its person confirmed. The relation comes before the check
since 0.1.225 (FINDINGS A-537): before, the check came first, and an IO said `connected` at its
login, a moment before identity could refuse its channel, so a mailbox that took and sent nothing
was recorded connected. The channel is the mailbox's ICH, which
holds no address: its id comes from its type and its address. The IO sends the address with it as
the ED's own identifier, which is the email identity holds since the ED's birth, kept as it is. The
IO's status then names the ICH in `extensions.ich`.

**The check** (step 4, docs/io/io-email-imap-v1.md §4) reads the IO's status until its connection
says a state that is not `connecting`, within 90 s, and writes what it read into the connection's
record: `connection_check` `{at_ms, state, detail?, fingerprint?, subject?, issuer?}`, which
`cd_get` shows. Whatever the state says, the run goes on and the deployment goes `active`; no state
retires the IO. Each state heals by itself or by an order:

| State | What the IO says | How it heals |
| --- | --- | --- |
| `connected` | IMAP and SMTP both took the login, and identity holds the IO's channel on the ED | |
| `waiting_credential` | its credential's key holds no value yet | Cloud's `put_token` on that key: the IO connects |
| `auth_failed` | IMAP or SMTP refused the login; nothing of it is written in identity | a `put_token` of a new value on the same key: the IO connects by itself (A-441). With the right value already there (the account was locked), [the order to try again](#the-order-to-try-again): the same value saved again starts nothing (A-538) |
| `address_refused` | its server took the login and identity refused its channel: another ILK or another node holds its address (`detail` names identity's code) | once the address is free, [the order to try again](#the-order-to-try-again) |
| `untrusted_certificate` | a certificate no public authority signed for the host, and not the one pinned: its `fingerprint`, `subject` and `issuer` | `cd_upgrade` with its fingerprint in `tls_fingerprint`, once the user accepts it |
| `unreachable` | the server does not answer | itself: the IO keeps trying; a wrong host or port, `cd_upgrade` |

- Past the 90 s the check records what the IO last said (`connecting`, with its detail), or
  `unknown` when its status said nothing of its connection: SY.deploy's word, which no IO says.
- An IO its hive holds no instance of (absent, as a try reads it,
  [below](#a-retry-converges-it-does-not-replay)) is read again on the next try, which launches
  it (`NODE_ABSENT`).
- It runs once a run: a retry or a restart after it never checks again within the run. An
  upgrade's or a going back's start clears it, and its run checks again (FINDINGS A-429).

#### The order to try again

"Try again" is an order, never a side effect (the operator, 2026-12-22, FINDINGS A-538): a
connection's `cd_upgrade` to the version it runs, with no blank changed. For any other deployment
that order changes nothing and is refused; for a connection it is taken:

- its start forgets what its IO was last given, so its run gives the IO the config it holds once
  more (`node_control_config_set:mailbox`): a new instance of its channel, which logs in once and
  writes its channel in identity again;
- its connection is checked again (`check_connection:mailbox`) and the record's `connection_check`
  holds what the IO says then;
- it ends as any run does, with a version, of the same content. Its `request_key` asked again is
  done; a new key tries once more.

It is what heals a login a server refused with the right credential in place, and a channel
identity refused once its address is free. A credential saved again with the same value starts
nothing: SY.vault tells no node of a put that changes nothing, and the IO skeleton holds no path
for it (the same one saved again, of 2026-12-05, is withdrawn; the rest of A-441 stands). An IO
that is stopped is started instead, which is a new instance as well. Each try is a version, so
two in a row leave `cd_rollback` none of another content among its last three, the one it runs
counted (FINDINGS A-542); the way back is then a `cd_upgrade` with the earlier values. The ED's own
system mailbox has no such order: its IO is the hive's, a node of the ED's founding deployment.

An ED holds an email connection per address, as many as it has, each IO named by its address
(FINDINGS A-516); the same address twice, the same ED's included, is `ADDRESS_TAKEN`, and so is
one whose IO's name another of the ED's mailboxes holds (two addresses that differ only in
characters a name turns into `-`). An email connection never carries the ED's system mailbox
(`ADDRESS_TAKEN`). The same address added again, its mail server changed for one, takes back its
removed IO's ILK ([below](#a-removed-deployments-nodes-taken-back)); another address gets an IO
of its own.

#### The person's check

Before the record goes active (FINDINGS A-382), each IO that carries a person, an `IO` in the work
role `channel` that works for its ED (a connection's), has its status
read (`get_node_status`) every 2 s until its
`node_status.extensions.person_ilk` (the IO skeleton's `{ilk, confirmed, reason?}`) says `confirmed`
for the ED, within 30 s (`check_person:<role>`). The IO checks its person against its hive's identity
SHM every second until it is confirmed, then every 10 s (FINDINGS A-453), and writes its channel
on the ED once it is.

- An IO whose status said so when the try began is not read again; no other node (a conscious,
  an agent, a connector, a door) is read for a person.
- Past the 30 s the step is tried again, as any step is (`PERSON_NOT_CONFIRMED`, with what the
  status last said); after the last try the run fails with it, at `check_person:<role>`, its IO
  running and working for the ED, and the same order resumes it.
- An IO read absent is not waited for: the step is tried again at once (`NODE_ABSENT`), and the
  next try launches it.
- An IO whose status says it waits for its credential (`waiting_credential`) is not waited for: its
  channel does not run until its key has a value, and it confirms its person then, taking nothing
  in before. The step is done, its answer naming that state.

A connection whose IO waits for its password, as `cd_get` shows it:

```json
"connection": {"family": "email", "address": "laura@acme.example"},
"connection_check": {"state": "waiting_credential", "detail": "the secret 'imap-laura' has no value yet",
                     "at_ms": 1795874531000}
```

#### A connection's own credential

A connection's credential may come after its order (docs/io/io-email-imap-v1.md §4, FINDINGS
A-424): its IO, on the IO skeleton, waits for its key's value. So an order does not require it (no
`CREDENTIAL_MISSING` for it), a new one, an upgrade or a going back alike:

- **Its key not there yet:** the run's `vault_assign` names the credential's `resource_type`, and
  SY.vault reserves the key for the IO, with no value (version 0, `has_value: false` in
  `vault_list` and Cloud's `list_tokens`). The IO's status says `waiting_credential`, the check
  records it, and the person's check passes it. Cloud's `put_token` on the key gives it its value,
  and the IO connects.
- **Its key there,** with a value or reserved with none: taken as it is.
- **A key of its name of another `resource_type`:** refused before anything
  (`RESOURCE_TYPE_MISMATCH`, a `409` through SY.admin), naming the blank by its place in the order,
  never the key:

```json
{"status": "error", "error_code": "RESOURCE_TYPE_MISMATCH",
 "message": "the blank 'credential_key' names a key of resource_type api_key, and the connection's credential is of imap",
 "blank": "blanks.credential_key"}
```

A connection's own credential is the vault entry that gives the connection's IO the key of its
credential's `resource_type`. Every other node's key (a capability's connector's, an agent's
general key) is required as before, with a value.

### One key, one node

A credential key the blanks give a node is that node's alone (FINDINGS A-395): SY.vault's
`vault_assign` names the nodes that read the key and replaces the ones before, so a second
deployment given the same key would take it from the first, whose IO could no longer read its
password or token. `cd_deploy` refuses, before anything is recorded or sent
(`CREDENTIAL_IN_USE`, a `409` through SY.admin):

- a key a vault entry gives a node (always a `vault_key` blank's) that another deployment of the
  tenant holds: one whose record's `vault` names it and that holds what its blanks gave it (not
  removed);
- a key two blanks of the order name (two blanks of its package).

Not refused: the order's own replay (the same `request_key`); a key of a removed deployment (a
connection added again after its removal takes its key back). The tenant's general AI key is
never given: no vault entry is of an AI provider's `resource_type` (the package's check, FINDINGS
A-402). The answer names the blank by its place in the order (`blank`) and the deployment that
holds the key (`held_by`) or the order's other blank (`same_key_as`), never the key:

```json
{"status": "error", "error_code": "CREDENTIAL_IN_USE",
 "message": "the blank 'credential_key' names a key the deployment dp5ccccccc holds: a key goes to one node, so this credential needs a key of its own",
 "blank": "blanks.credential_key", "held_by": "dp5ccccccc"}
```

It guards the key's assignment, not its value: a credential Cloud writes with `put_token` before
its order, under a key another connection holds, has that key's value replaced already by the
refusal. Each connection's credential goes under a key of its own.

### A capability's steps

Its nodes in the package's order, each as the plain ED's are (assets, launch, relation,
definition), and a `WF` by its own steps. A capability with its agent first, its connector, and its
door last (so the conscious finds the door only once the rest runs), into the ED `ed4qm7k2xa` on
`worker1`:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `write_assets:billing` | none: the agent's assets |
| 2 | `run_node:billing` | `run_node` `{node_name: AI.billing.ed4qm7k2xa@worker1, ...}` |
| 3 | `set_ilk_works_for:billing` | `{ilk_id, works_for: <the ED>, work_role: agent}` |
| 4 | `set_ilk_definition:billing` | its definition's hashes |
| 5 | `run_node:crm` | `run_node` `{node_name: IO.crm.ed4qm7k2xa@worker1, ...}` |
| 6 | `set_ilk_works_for:crm` | `{ilk_id, works_for: <the ED>, work_role: connector}` |
| 7 | `wf_rules_compile_apply:door` | `wf_rules_compile_apply` (the hive) `{workflow_name: billing.ed4qm7k2xa, definition, auto_spawn: true, tenant_id}`: SY.wf-rules makes `WF.billing.ed4qm7k2xa@worker1`, and the orchestrator its ILK |
| 8 | `read_node:door` | none: the nodes are read again (`get_node_status`), and the WF's ILK, from its status's `identity.ilk_id`, goes into the record (the journal's `learned`) |
| 9 | `set_ilk_works_for:door` | `{ilk_id: <the WF's>, works_for: <the ED>, work_role: capability}` |
| 10 | `set_capability_document:door` | `set_capability_document` (motherbee) `{ilk_id: <the WF's>, document: {schema: 1, capability: billing, version: "1", responsibilities: []}}` |
| 11 | `vault_assign:crm` | the connector's key |
| 12 | `record_active` | none |

Its WF definition goes with its blanks and SY.deploy's refs in place: `start_from` the ED's
conscious (`AI.ed4qm7k2xa@worker1`), the agent's and the connector's names where it sends. The
door's document (step 10, [digital-executive-v1-layer-3](../digital-executive-v1-layer-3.md) §14
step 4) is the package's `responsibilities`, `[]` for none, with their limits' blanks filled (a
value that is not text fails the order, `BLANK_INVALID`, naming the responsibility); the step is
skipped once the identity SHM's `document_hash` of the door's ILK names it. The read
again (step 8) is part of the same try, and `cd_get`'s progress shows it with the rest. A WF that
runs and whose status names no ILK yet is tried again (`NODE_ILK_UNKNOWN`), and SY.wf-rules'
`WF_NODE_NOT_DEPLOYED` (its definition current, its node not running it) is retryable. In the
tenant's grouping the same capability's door goes with `works_for` null, and its agent and
connector with no relation step. No node of a capability carries a person: none is read for one.
The same capability added again after its removal takes back its nodes' ILKs, the door's among
them ([below](#a-removed-deployments-nodes-taken-back)).

### A removed deployment's nodes, taken back

A deployment into a grouping that is there already (a capability or a connection into an ED's; an
infrastructure or a capability of every ED into the tenant's, while it lives) whose node names
only removed deployments of the grouping left (FINDINGS A-373) takes back their nodes' ILKs: each
node of the new record takes the ILK of the newest such deployment's node of its name, retired by
its removal and still holding the name, and `revived_from` names that deployment. Identity refuses
a node of a name a marked ILK holds (`ILK_DELETED`), so the ILK is restored before the node is
launched on it:

- **A node of its own** (`AI`, `IO`): `restore_ilk:<role>` (`restore_ilk` (motherbee) `{ilk_id,
  tenant_id}`), right before its `run_node` with that `ilk_id`.
- **A WF** (a capability's door): `restore_ilk:<role>` before its `wf_rules_compile_apply`.
  SY.wf-rules launches its node naming no ILK, the orchestrator registers it on the active ILK that
  holds its name (`ILK_REGISTER` by `identification.node_name`), the one restored, and `read_node`
  reads it back as before. A WF's ILK its record never learned (a door whose run failed before its
  read) is read from the SHM before its removal and written into its record, so its name is taken
  back too.
- **Then as from nothing:** its key's assignment (read from the vault: one the vault kept needs no
  step), its relation, a connection's check, its definition, the person's check, the record. The
  try that restores the ILK made its plan before it saw the ILK again, so it sends the relation and
  the definition as for a new node, the same values; a later try, which sees the ILK restored with
  what it kept, sends only what differs. A connection's check runs once, as in any run.
- **Its answers:** `ILK_NOT_DELETED` (an earlier try restored it) is done. `ILK_NOT_FOUND` is an ILK
  the operator purged: the record's node takes a new one, as a deployment from nothing mints it (a
  WF's left to the orchestrator), `revived_from` goes, the journal says `minted` `{role, ilk_id,
  purged, revived_from}` and the history `ilk_minted`, and the plan is made again within the try.
  SY.deploy cannot tell a purged ILK from a marked one before that step: the identity SHM shows
  neither, and its row has no `get_ilk`. Whatever marked it (the retire's `node_retired`, or
  SY.deploy's own `delete_ilk` after a retire whose mark failed), the restore takes it back.
- **What still refuses** (`INVALID_REQUEST`): a name a deployment that holds its names holds (not
  removed), and a name, or a taken-back ILK, the identity SHM holds active (restored by hand: its
  node might run).
- **Convergence:** each try reads first: an ILK the SHM holds active is not restored again, and a
  node that runs is not launched again; a restart between the restore and the launch launches it
  once. The removed record stays as it was; the new record is a new deployment.

The ED's mailbox added again on another mail server, into `ed4qm7k2xa`:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `restore_ilk:mailbox` | `restore_ilk` (motherbee) `{ilk_id: <the removed IO's ILK>, tenant_id}` |
| 2 | `run_node:mailbox` | `run_node` (the hive) `{node_name: IO.imap.ed4qm7k2xa.laura_acme.example@worker1, ..., ilk_id: <the same ILK>, config}`, the config with the new blanks |
| 3 | `set_ilk_works_for:mailbox` | `{ilk_id: <the same ILK>, works_for: <the ED>, work_role: channel}`, the relation it kept |
| 4 | `check_connection:mailbox` | `get_node_status`, until its connection says a state that is not `connecting`, recorded |
| 5 | `check_person:mailbox` | `get_node_status`, until its status says identity confirms the ED |
| 6 | `record_active` | none |

Its key's assignment is read from the vault: the retire keeps it (`vault_secrets_kept`), so it
needs no step unless the vault no longer lists the ILK; with a purged ILK the new one takes it
(`vault_assign:mailbox`, after its launch). A capability's: each node's `restore_ilk:<role>` before
its `run_node`, the door's before its `wf_rules_compile_apply` (its relation, which the read after
the compile sees kept, is not sent again).

### A retry converges, it does not replay

Every try first reads what runs (`observe`): the person's ILK and its document's hash, each node's
ILK with its `works_for`, `work_role` and definition's hashes, in the identity SHM; the assets on
disk; each node through `get_node_status` (absent, below, and launched; `STOPPED`: started with
`start_node`, never launched again; a WF's ILK from its status; an IO's `person_ilk`); each key's
assignment through `vault_list`. It builds the steps from that and sends only what is missing; a
`run_node` answered `NODE_ALREADY_EXISTS` and a `restore_ilk` answered `ILK_NOT_DELETED` are done,
and a WF that runs is not compiled again. So a restart of SY.deploy in the middle, a step with no
answer, and a `cd_deploy` that resumes a failed one, all converge on one ED and one ILK per node.

A node is **absent** when its hive holds no instance of it (FINDINGS A-373): its status is refused
`NODE_NOT_FOUND`, or answered `ok` with neither its config nor its state on disk
(`config.exists` and `state.exists` false) and its unit not running (any `lifecycle_state` but
`RUNNING` and `STARTING`). The orchestrator answers `NODE_NOT_FOUND` only once nothing of a managed
node is left, its router's view included, and a router rewrites its own hive's link state at its
hello, every 10 s: a node retired or purged a moment ago reads `ok`, `UNKNOWN`, with neither file,
until then (and so does any managed node while systemctl gives no answer for its unit). Its
`run_node` makes its instance, so a capability or a connection added again right after its removal
is restored and launched (0.1.169 read that answer as a node there, and launched nothing).

A step with no answer, or one its answer says may pass again (`payload.retryable`, or `BUSY`,
`NOT_TAKEN`, `TIMEOUT`, `UNREACHABLE`, `DB_NOT_READY`, `DOCUMENT_WRITE_FAILED`,
`IDENTITY_UNAVAILABLE`, `RUNTIME_NOT_PRESENT`, `RUNTIME_MANIFEST_BUSY`, `NODE_STATUS_GET_FAILED`,
`WF_NODE_NOT_DEPLOYED` ..., the person's check's `PERSON_NOT_CONFIRMED`, and a check's
`NODE_ABSENT`), is tried again after 3, 10 and 30 s, each try reading the state first.
A step that fails for good (a WF definition SY.wf-rules refuses, `COMPILE_ERROR`, among them), or
still fails after the last try, leaves the deployment `failed` with
`failure: {operation, step, error_code, error_detail, at_ms}`. Nothing is undone by itself.

## Its versions: `cd_upgrade` and `cd_rollback`

A deployment's version (docs/deployment-versions-v1.md §3.1, D1 to D3) is its package and its
blanks' values, a credential by its key's name, never its secret. Its hash is the SHA-256 of the
canonical JSON of `{package_hash, blanks}`: the package's hash is every deployment's of that
version, the version's is the deployment's alone. The runtime is not in it: what ran at a moment
is the deployment's version and Fluxbee's.

- **Only a run that ends well makes one:** a `cd_deploy`'s makes version 1, and each upgrade or
  going back that ends well the next. A failed run makes none; its history keeps it.
- **The record keeps them all** (`versions`, oldest first, each `{n, hash, package {id, version,
  hash}, blanks, how, back_to?, at_ms, by, request_key}`, `how` being `deploy`, `upgrade` or
  `rollback`), its `current` one, and while a run goes, or after it failed, its `target`. Its
  `source` and `blanks` are its current version's.
- **A run in place is `upgrading`:** it ends `active` on its new version, or `failed` with
  `failure.operation` `upgrade` or `rollback`, its step and its code, `current` still the version
  it ran, and its nodes there (a failed deployment holds what it holds).
- **One request key, one order:** a request key is new in its tenant across births, upgrades and
  goings back. The same order again under its key is done (`accepted: false`), answered as it is
  while it runs, and resumes where it stopped when it failed (`resumed` in the history); another
  order under it is `REQUEST_KEY_REUSED`.

### One deployment's upgrade

`cd_upgrade` takes one deployment, in place, to another version of its package, or to the version
it runs with other blanks. Through Cloud's door for a deployment of its tenant, or the operator's
`POST /cd/deployments/{deployment_id}/upgrade` (Archi's SCMD, with its CONFIRM):

```json
{"deployment_id": "dp7xk3m2qa", "version": "2", "blanks": {"erp_key": "acme-erp"}, "request_key": "billing-up-2"}
```

- **The version:** one the catalog offers the deployment (to its tenant, and for a part of one ED
  to that ED; `SOURCE_NOT_FOUND` otherwise), or the one it runs, on its own copy, offered or not,
  for its blanks alone. A withdrawn version is no upgrade's target, but a deployment that runs it
  takes other blanks on it.
- **Its blanks:** a blank sent takes its value; one not sent keeps the deployment's while the
  version declares it; one the version adds with no value is refused unless optional
  (`BLANK_INVALID`), as a new order's is.
- **The deployment stays itself:** its id, its grouping, and its nodes' names and ILKs.
  - A version deploys the part the deployment is (its grouping's kind, founding or not, its
    channel's family) and keeps each role's node, its name and its runtime; a role it adds never
    takes a name another role of the deployment runs or ran (`INVALID_REQUEST`).
  - An executive's version changes no blank that goes into its person (its names, its email, its
    document's settings: `BLANK_INVALID`): identity holds the ED's information since its birth,
    and it is edited there (docs/digital-executive-v1-cloud-asks.md §1).
  - An executive's version never changes its personality (FINDINGS A-431), its first and second
    layers, written at its birth: a blank the personality reads (its `description`, `biographical`
    or `narrative`) is `BLANK_INVALID`, and a version whose template builds another personality
    from the same blanks is `INVALID_REQUEST` for that deployment, so the person's document keeps
    naming the personality its conscious loads. What a version changes is its texts and its
    functions; its capabilities (the third layer) change with their own versions.
- **Its checks, before anything moves,** in this order: the deployment (`NOT_FOUND`, another
  tenant's too); the request key; the deployment `active`, or `failed` by an upgrade or a going
  back (`INVALID_REQUEST`: a failed birth resumes with its own order, a failed removal is removed
  again), with no run in its grouping (`BUSY`); the version; the part and the blanks; an order
  that changes nothing (`INVALID_REQUEST`, but a connection's, which is
  [the order to try again](#the-order-to-try-again)); a new order's credentials (`CREDENTIAL_IN_USE`), names
  and ILKs for the roles it adds and room for them on its hive (`HIVE_UNAVAILABLE`), runtimes
  (`RUNTIME_NOT_AVAILABLE`), keys (`AI_KEY_MISSING`, `CREDENTIAL_MISSING`; a connection's own
  credential is waited for, `RESOURCE_TYPE_MISMATCH` for a key of another type) and address (a
  connection's, as a new one's; an ED's email stays its own).
- **A connection keeps its address** (docs/io/io-email-imap-v1.md §4): a version that changes it
  is `BLANK_INVALID`, naming the blank, letter case not counting. The IO writes its channel on
  the ED once, its ICH made from its type and its address, and identity removes no channel, so a
  new address is a new connection: this one removed and another added. Its connection is checked
  again by the run, its record's
  `connection_check` cleared when the order is taken (FINDINGS A-429).

Then its target is recorded, with the copy of its version pinned, the deployment goes
`upgrading`, the order is answered *accepted* (202) with its `current` and its `target`, and its
run is queued.

### Going back

`cd_rollback` takes one deployment back to one of its last three versions, other than the one it
runs and those with its content (a going back to them would change nothing), the previous one by
default; `cd_get`'s `rollback_to` lists them, newest first. The
operator's `POST /cd/deployments/{deployment_id}/rollback`, or Cloud's door:

```json
{"deployment_id": "dp7xk3m2qa", "to": 1, "request_key": "billing-back-1"}
```

- **A new version with that one's content:** its package, on SY.deploy's copy, and its blanks;
  its number the next, its `back_to` the one it took. A history reads 1 (A), 2 (B), 3 (A).
- **It does not depend on the catalog:** a version withdrawn, or no longer in the catalog, is gone
  back to all the same, and the answer says so (`"warning": "billing version 1 is withdrawn: the
  deployment goes back to it on SY.deploy's copy, and no new deployment or upgrade takes it"`).
- **Its checks are an upgrade's:** a key its blanks name that is no longer in the tenant's vault
  refuses it (`CREDENTIAL_MISSING`; a connection's own credential is waited for, its key reserved
  again), with nothing moved. A deployment that ran one version, or a
  `to` not among the three, is `INVALID_REQUEST` (naming the ones it takes), and so is a going back
  to the content it runs. A failed deployment with no version to go back to is told its way out.
- **The way out of a failed upgrade** is `cd_upgrade` to the version it runs, no blank changed: a
  failed deployment takes it (the "changes nothing" refusal is an active one's), and it makes the
  next version with that content. Its earlier versions with that content leave `rollback_to`
  (FINDINGS A-434, A-435).

### The run in place

An upgrade's and a going back's run takes the deployment to its target with the same ILKs, as any
run does: each try reads first and sends only what is missing.

- **A node that runs, given another config,** takes it live: `node_control_config_set` (the hive)
  `{node_name, schema_version: 1, config_version, apply_mode: replace, config, requested_by:
  SY.deploy}`, with `subsystem: ai_node` for ai.generic, its `config_version` stamped as it is sent
  (the time in milliseconds), past the one the node holds.
- **A restart only where it must** (D8): after the node's relation and definition,
  `restart_node`, when its runtime reads what changed only at its start. ai.generic swaps its
  `behavior` live and reads every other key (`speaks_as`, `runtime`) at its start; a node on the IO
  skeleton applies a whole config live; any other runtime restarts.
- **A WF given another definition** is compiled again (`wf_rules_compile_apply`).
- **A role the version adds** is launched as a new order's node, a name the grouping's
  deployments that hold nothing left took back on its retired ILK
  ([below](#a-removed-deployments-nodes-taken-back)).
- **A role it drops is retired** (`retire_node:<role>`: `kill_node` with `retire_instance`, or
  `wf_rules_delete` in its retire mode for a WF), its ILK marked, never purged, and its record's
  node `retired` (`node_retired` in the history). A later version that brings the role back takes
  that ILK back (`restore_ilk`, `revived_from` the deployment itself).
- **The person and its document are never written again;** definitions, relations and keys
  converge as in any run.
- **Each node is recorded with what it was given** (`config`: an AI's or an IO's config at its
  launch or its last CONFIG_SET, a WF's definition at its compile), as each step ends, so a try
  that follows sends only what differs. `stale_config_version` and a node gone (`NODE_ABSENT`) are
  tried again; a config the runtime refuses (ai.generic's `invalid_config`) fails the run at its
  step.

billing's version 2 adds an ERP connector, changes its agent's model and its door's text, and
drops its CRM connector. Its upgrade, in `ed4qm7k2xa`:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `node_control_config_set:billing` | `node_control_config_set` (the hive) `{node_name: AI.billing.ed4qm7k2xa@worker1, subsystem: ai_node, config, ...}` |
| 2 | `restart_node:billing` | `restart_node` `{node_name}`: a key beyond its `behavior` changed |
| 3 | `run_node:erp` | `run_node` `{node_name: IO.erp.ed4qm7k2xa@worker1, ...}` |
| 4 | `set_ilk_works_for:erp` | `{ilk_id, works_for: <the ED>, work_role: connector}` |
| 5 | `wf_rules_compile_apply:door` | its new definition |
| 6 | `set_capability_document:door` | `{ilk_id, document}`: version 2's |
| 7 | `vault_assign:erp` | the ERP's key, to its connector |
| 8 | `retire_node:crm` | `kill_node` `{node_name: IO.crm.ed4qm7k2xa@worker1, retire_instance: true}` |
| 9 | `record_active` | none: version 2 |

Its going back to 1 gives the agent its config of version 1 again (and restarts it), restores the
CRM connector's ILK and launches it on it, compiles the door again, writes its document of version
1 again and retires the ERP connector: version 3, with version 1's hash.

## The end: `cd_remove`

- **A grouping** (`grouping_id`): its deployments that are not removed, the newest first (an ED's
  capabilities and connections before its executive, which founded it first); each one's nodes in
  the package's reverse order (a capability's door first, so nothing more comes in); a `WF` by `wf_rules_delete` `{workflow_name, force: true, retire:
  true}` on its hive (its running instances go with it; SY.wf-rules removes its node with the
  orchestrator's retire, its ILK marked `node_retired`, never purged; `WORKFLOW_NOT_FOUND` is
  done), any other node by `kill_node` `{node_name, retire_instance: true}`; then, for an ED,
  `delete_ilk` `{ilk_id, tenant_id, reason: ed_removed}` on the ED, which marks it and frees every
  address its person holds in identity (since 0.1.225, FINDINGS A-535: a new ED is born with its
  mailbox name and no purge; the mark is sent whether the SHM holds the person or not, so one
  marked before its removal is freed too, and an ILK identity holds no more is done), and, last,
  its system mailbox and its password's key by SY.admin's `ed_mailbox_delete` `{tenant_id, address,
  credential_key}` (only when its key holds a value: a birth that failed at its make made none, and
  a removal tried again after the key went has nothing left to delete; FINDINGS A-540); then the
  records go `removed`. A tenant's grouping is named by the tenant's id or its short id, and has no
  person to mark. Only an ED's person goes with a reason: each node's mark names none.
- **One deployment** (`deployment_id`): its nodes alone. The founding deployment alone is refused
  while the grouping has others, its connections among them (`DEPLOYMENT_NOT_REMOVABLE`);
  alone in its grouping, it ends the grouping as above. A connection's removal retires its IO: the
  ED keeps its email in identity, and its founding deployment stays active.
- **A node's mark:** the orchestrator removes a node's map entry before it marks its ILK, so a
  retire whose answer says the mark failed or is unknown (`ilk_retired` not `true`) is followed by
  SY.deploy's own `delete_ilk` on the ILK it recorded. A node already gone (`NODE_NOT_FOUND`), and a
  WF after its workflow's delete, have their ILK marked the same way while the SHM still holds it
  as active; an ILK already marked or gone (`ILK_NOT_FOUND`) is done.
- **A node a version dropped** is retired already: a removal leaves it as it is.
- A removal is `BUSY` while its grouping has a run under way, an upgrade's or a going back's among
  them; a deployment whose upgrade failed is removed as any. One that fails leaves its records
  `failed` (`operation: remove`), and `cd_remove` again resumes it.
- **What stays:** the ILKs, marked, with their relations; the ED's document; the ED's email, held
  by its marked ILK until it is purged, and its address held on the mail server by the installation;
  the credentials, the system mailbox's key among them, for Cloud to delete; pages until their
  expiry; the removed deployments' records, with their nodes' names and ILKs, which a later
  deployment of the same names into the grouping takes back
  ([above](#a-removed-deployments-nodes-taken-back)). Purging stays the operator's.

## Housekeeping: `cd_forget`

A command, Archi's and the operator's (never Cloud's), for what SY.deploy keeps past its use: it
does not undo itself, and it touches no node, ILK or key.

- **A deployment's forgetting** (`cd_forget` `{deployment_id}`): its record and its journal go,
  and with them its request key, which a later order may use again; `cd_get` then answers
  `NOT_FOUND`. Only a removed deployment is forgotten (`DEPLOYMENT_NOT_FORGETTABLE` otherwise), and
  only once its whole grouping holds nothing (no deployment of it that holds, as above): a removed
  deployment's record names its nodes' retired ILKs, which the grouping takes back when it deploys
  them again ([above](#a-removed-deployments-nodes-taken-back)). An ED's records are forgotten
  once the whole ED is removed. `BUSY` while the grouping has a run under way. A package copy
  goes once no record holds it ([its state](#its-state)).

## Its state

Under `/var/lib/fluxbee/state/sy-deploy/` (`store.rs`), with no secret in any file, only key names:

- `deployments/<deployment_id>.json`: the record, written to a temporary file, synced and renamed:
  `deployment_id`, `grouping` `{kind, id, short_id, conscious?}`, `tenant_id`, `request_key`,
  `source` `{id, version, hash}` and `blanks` (its current version's, its first order's until
  that run ends well), `founding`, a founding deployment's `email` (its ED's, its executive's blank
  of type email, lowercased), a connection's `connection` `{family, address}` and
  `connection_check` (what its run's check read, `{at_ms, state, detail?, fingerprint?, subject?,
  issuer?}`, cleared at an upgrade's or a going back's start), `hive`, `nodes` (`role`,
  `node_name`, `ilk_id`, `runtime`, `work_role`; a WF's ILK empty until learned, its runtime
  `wf.<workflow>`; `revived_from`, the removed deployment whose node's ILK it took back, or the
  deployment itself for a role a version brings back; `config`,
  what the node was last given; `retired`, a node a version dropped), `assets` (each agent's
  hashes), `vault` (`key`, `resource_type`, `assigned_to`, the keys it gives its nodes, which no
  other deployment of the tenant that holds one may name, [above](#one-key-one-node)), `versions`,
  `current` and `target` ([its versions](#its-versions-cd_upgrade-and-cd_rollback)), `state`,
  `failure` (`operation`: `deploy`, `upgrade`, `rollback` or `remove`; `step`, `error_code`,
  `error_detail`, `at_ms`), `removal`,
  `requested_by`, the times and the `history` (`at_ms`, `what`, `by`; `ilk_minted` when an ILK to
  take back was purged; `upgrade_accepted`, `rollback_accepted`, `upgraded`, `rolled_back` and
  `node_retired` for a run in place). A record written before versions (0.1.185 and before) does
  not read: SY.deploy leaves it alone, with an ERROR at its start (no code reads the old layout;
  the deployments it held are born again, docs/deployment-versions-v1.md §9).
- `journal/<deployment_id>.jsonl`, appended and synced: `accepted` (with the ids, before step 1;
  an upgrade's or a going back's with its `operation`, its target and its nodes);
  each run (`run`, with its plan; `continues: true` on a read again or a plan made again within a
  try); each step's `start` (its action, target and arguments) and its end (`done`, `retry` or
  `failed`, with `duration_ms`; a connection's check with what it read, `connection`; a
  restore that found the ILK purged with `ilk_purged`); a WF's ILK `learned` (at its read, or at
  its removal when its record had none); a purged ILK's new one `minted`; each state (`active`
  with the version its run made).
  `cd_get`'s `progress` is the last try's steps from it, the gate's timings.
- `sources/<id>/<version>.json`: the copy of each version an order pinned, its canonical bytes,
  written once when the order is taken. A copy stays while a record not forgotten holds it (D7):
  its current version's, the one its run goes to, and those of its last three versions, the ones
  it can go back to. It goes at `cd_forget` once no record holds it, and at SY.deploy's start; a
  record whose copy is missing is logged (it cannot converge on it, nor go back to it). The stores'
  reader reads these copies ([the catalog](#the-catalog-the-package-stores)).

The motherbee's snapshot is the backup. The factory reset removes `deployments/` and `journal/`
with SY.deploy held down, and `sources/` with them: the copies are the records'. It keeps the
package stores, the .deb's and Archi's (its releases and the withdrawals).

## Ids and names

- A grouping's short id: its kind's two letters (`ed` for an ED's, `tn` for a tenant's; `ts` kept
  for test), a digit from 2 to 7, and 7 of `[a-z2-7]`: `ed4qm7k2xa`, `tn5aaaaaaa`. A deployment's
  id: `dp` and the same form.
- Node names: `<KIND>.<middle.>?<short_id>@<hive>`: `AI.ed4qm7k2xa@worker1`,
  `AI.billing.ed4qm7k2xa@worker1`, `IO.slack.ed4qm7k2xa@worker1`. The IO an address names (an
  executive's system mailbox's, a connection's whose order carries its address) adds it after the
  short id (R8 of docs/io/io-skeleton-v1.md, FINDINGS A-516): the whole address, its domain after
  a `_`, in lowercase, each character a node name does not take turned into `-`,
  `IO.imap.ed4qm7k2xa.laura_ed.fluxbee.ai@worker1`. A full name is at most 128 bytes, what identity's
  shared memory holds for a node: a longer address is `BLANK_INVALID` at its order. No two nodes of
  one package have one name. A WF's workflow is `<middle>.<short_id>`, unique per grouping (`billing.ed4qm7k2xa`,
  or `billing.tn5aaaaaaa` for every ED of a tenant), its node `WF.<workflow>@<hive>`.
- ILK ids: `ilk:<uuid>`, minted before the record for the person and each `AI` and `IO`, passed to
  `create_virtual_person` and `run_node`; a WF's is the orchestrator's.

## The tree

`cd_tree` (`tree.rs`) reads, when asked: the tenant's general infra, its tenant grouping's
deployments (its infrastructure and its capabilities of every ED), under `infra`; its EDs, the
tenant's virtual persons in the identity SHM, each with its document read from
`<blob>/people/person-<uuid>_<hash16>.json` (`document_state`: `ok`, `not_yet` while the file has
not arrived, `none`, `unreadable`); each ED's parts, the ILKs whose `works_for` names it (its
conscious, its channels, its capabilities' doors, agents and connectors), with their role, node and
status; and each ED's deployments (its executive's, each connection's and each capability's), with
their package, version, state, each node's role and work role, each agent's assets, each IO's
credential key names, a connection's `connection` `{family, address}`, and a failed one's
`failure` `{step, error_code}`.

Each ED's `email` comes from the founding deployment of its grouping, as `cd_get` shows it.
When the founder is gone or has no email the field is absent. It takes no identity lookup
or node status read.

## What it reads on the motherbee

The identity SHM (the SDK's reader, `list_ilks_from_hive_id` and `tenant_status_in_hive_id`; no
address is read there); the hive registry (`/var/lib/fluxbee/hives`) and the router's link state
(`/jsr-lsa-motherbee`) for the workers' room; the runtimes manifest for each runtime's `current`;
`<blob>/agent-assets/` and `<blob>/people/`, `<blob>` being hive.yaml's `blob.path`
(`/var/lib/fluxbee/blob` by default).
Everything else goes through SY.admin, whose row for `SY.deploy@motherbee` admits a node's whole
life (`run_node`, `start_node`, `restart_node`, `kill_node` plain or retiring, `get_node_status`,
`get_node_config`, `set_node_config`, `node_control_config_set`), a WF's
(`wf_rules_compile_apply`, `wf_rules_delete`, `wf_rules_get_workflow`, `wf_rules_get_status`), a
deployment's people (`create_virtual_person`, `set_person_document`, `set_ilk_works_for`,
`set_ilk_definition`, `delete_ilk`, `restore_ilk`), a capability's door's document
(`set_capability_document`, its alone) and its tenant's keys (`vault_list`, `vault_assign`), and
nothing else.

## Operations

- Logs: `journalctl -u sy-deploy`; each order answered is one line (`order answered`, its action,
  status and code); each deployment's forgetting one more (`a removed deployment was forgotten`,
  its id, grouping and who), and its copy's end (`a package copy went with the last record that
  names it`); each failure names its deployment, step and code.
- The catalog's ERRORs: a withdrawals' file that does not read (`SY.deploy offers no package until
  it reads`), a version whose content is not its copy's (`a change is a new version, and this one
  is left out of the catalog`), and a copy a record names that is missing (`that deployment cannot
  converge`). A package that does not pass its check is one WARN per content, with why.
- A package upgrade stops it with SY.admin (`deb-prerm`), so a deployment under way resumes when it
  starts again.
- A connection's check is logged with what it read (`a connection's check is recorded`, its
  deployment and state).
- An upgrade or a going back taken logs its operation, package and version (`an order in place is
  taken`); a node its version drops, its retire (`a node its version drops is retired`); a run that
  ends well, its version (`a deployment is active`).
- A deployment that takes back the ILK of one that holds nothing logs each node (`a deployment
  takes back the retired ILK a node of one that holds nothing left`, its node, ILK and that
  deployment); one whose ILK was purged logs it (`a retired ILK to revive was purged`) and takes a
  new one.
- Left for later: a group update of the deployments of one package version, in waves after a
  pilot, and its undoing (docs/deployment-versions-v1.md §3.3, Release 2); a node's config checked
  against its runtime's config types (§3.6, Release 3); and (stage 3 §10) relations for the agents and
  connectors of a capability of every ED, a WF's definition checked before the order is taken (it
  is checked by SY.wf-rules at its step), the sections for routes, VPN rules and the user policy,
  and SY.deploy's bounds in SY.admin.
