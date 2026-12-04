# SY.deploy

SY.deploy is the CD node: it deploys solutions from their packages into groupings, step by step
through SY.admin, and records what it did. It only deploys solutions: its catalog is what Archi
publishes to it (`cd_publish`), the packages Fluxbee ships (the plain Digital Executive,
`plain-ed`) and the ones Archi makes. A package is of one of four kinds: an `executive`, whose
deployment is an ED's birth, the ED born with its email and no connector; a `capability`, agents
behind an ED with a WF at its door; an `infrastructure`, general for a tenant's EDs; a
`connection`, one IO that is an ED's channel (its mailbox, its WhatsApp number), always a later
order into the ED's grouping. It keeps no ED data: what an ED is lives in identity (each part's
`works_for`, the ED's channels, the person's document); SY.deploy's records are its deployments.

Design: [digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md) §2 to §5 and §9,
[digital-executive-v1-stage-3](../digital-executive-v1-stage-3.md) §1 to §4,
[digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §2, §5 and §6,
[digital-executive-v1](../digital-executive-v1.md) §61 (an ED born with its email and no
connector), and [digital-executive-v1-design](../digital-executive-v1-design.md) §5. Source:
`src/bin/sy_deploy.rs` and `src/bin/sy_deploy/` (the module of each part is named below). The
package format, its checks and its templates are the core library's: `src/solution_package.rs`.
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
state (`Deployer::open`, `service.rs`): it reads every record, refreshes its catalog from its own
copies and their publications (below), and queues every deployment it left `deploying` or
`removing`, which its runner resumes. It reads no package from the .deb itself: Archi publishes
them at its start. On a new installation it holds none until then, and answers `cd_deploy` with
`CATALOG_NOT_READY`; after a restart its copies are its catalog.

## The orders

SY.admin forwards each `cd_*` action to `SY.deploy@motherbee` (`send_l2_action_request`): a write
as a `command`, a read as a `query`, and waits 10 s. SY.deploy takes orders from
`SY.admin@motherbee` alone (the router stamps the sender); any other node is answered
`UNAUTHORIZED`. Every order is answered before any step: the writes one at a time, in the order
they come, and each read in a task of its own. The answers are SY.wf-rules' envelope:
`{"status":"ok", ...}` or `{"status":"error","error_code":"...","message":"..."}`, with
`retryable: true` on `BUSY`, `HIVE_UNAVAILABLE` and `CATALOG_NOT_READY`.

| Action | Kind | Fields | What it answers |
| --- | --- | --- | --- |
| `cd_deploy` | command | `tenant_id`, `request_key`, `source` `{id, version?}`, `grouping` `{kind, id?}`, `blanks`, `hive?` | `{"accepted": true, "deployment_id", "grouping": {kind, id, short_id, conscious?}, "source": {id, version, hash}, "state": "deploying"}`, which SY.admin answers 202; an ED's birth adds its `email` |
| `cd_remove` | command | exactly one of `deployment_id`, `grouping_id` (an ED's ILK, a tenant's id, or a grouping's short id); `tenant_id?` | `{"accepted": true, "deployment_id", "deployment_ids", "grouping", "state": "removing"}` |
| `cd_publish` | command | `package` (the package's JSON object) | `{"kept": "new"\|"already", "id", "version", "hash"}` |
| `cd_unpublish` | command | `id`, `version` | `{"id", "version", "published": false, "deployments"}` (how many deployments still run it) |
| `cd_get` | query | `deployment_id`, `tenant_id?` | `{"deployment": <the record, each node with its status, and the last try's steps in progress>}` |
| `cd_list` | query | `tenant_id?`, `grouping_kind?`, `grouping_id?`, `limit?` (100, at most 200), `cursor?` | `{"deployments": [...], "count", "next_cursor"?}`, newest first, each node with its status |
| `cd_catalog` | query | `tenant_id?`, `kind?`, `grouping_id?` | `{"sources": [{id, kind, origin, offered_to, deploys_into, title, description, founds, newest, blanks, versions: [{version, hash, blanks, parts, deployments}]}]}`; a connection's, and each of its versions, with its `family`, `address`, `credential` and `reports_connection` |
| `cd_tree` | query | `tenant_id` | the tenant's tree (below) |

- **Who asked:** SY.admin adds `_caller` `{by, tenant_id}` to every order; no caller may send it.
  `by` goes into the record's history. With `_caller.tenant_id` set (Fluxbee Cloud's claim),
  nothing of another tenant is found: `cd_get`, `cd_remove`, `cd_tree` and `cd_deploy` answer
  `NOT_FOUND` for another tenant, also when the order's own `tenant_id` names another than the
  claimed one; `cd_list` and `cd_catalog` list only for the claimed tenant, and nothing when the
  order names another. A publish and a withdraw are Archi's and the operator's: with a claimed
  tenant they are refused (`INVALID_REQUEST`); SY.admin never forwards them from Cloud.
- **A null is an absent field,** at every depth (SY.admin drops the top-level ones).
- **A field an order does not take** is refused (`INVALID_REQUEST`), never dropped.
- **Each node's `status`** (`cd_get`, `cd_list`, `cd_tree`'s parts) is what `get_node_status`
  says of it: `lifecycle_state`, `health_state`, `runtime_version`, and its `extensions`,
  `last_error` and `launched_by` when it says them. A node its hive holds no instance of, as the
  runs read it ([below](#a-retry-converges-it-does-not-replay)), shows `{"lifecycle_state":
  "NOT_FOUND"}`: SY.deploy's word, which no orchestrator answers. A read that failed, or did not
  come within the answer's time, shows `lifecycle_state` null and its error. A removed
  deployment's nodes show none, nor does a node a later deployment took back from one that holds
  nothing (a connection that did not connect, sent again, FINDINGS A-393): its status shows under
  the deployment that holds it.
- **The codes:** `NOT_FOUND`, `REQUEST_KEY_REUSED`, `SOURCE_NOT_FOUND`, `INVALID_REQUEST`,
  `BLANK_INVALID`, `AI_KEY_MISSING`, `CREDENTIAL_MISSING`, `CREDENTIAL_IN_USE` (below),
  `NUMBER_TAKEN`, `HIVE_UNAVAILABLE`
  (retryable), `BUSY` (retryable), `DEPLOYMENT_NOT_REMOVABLE`, `CATALOG_NOT_READY` (retryable);
  an address's and a connection's `ADDRESS_TAKEN`, `ONE_EMAIL_PER_ED`, `ADDRESS_NOT_THE_EDS` and
  `CONNECTION_FAILED` (below); and a publish's `PACKAGE_INVALID`, `PACKAGE_CHANGED`,
  `PACKAGE_TOO_LARGE`. A refusal names what is wrong, never a value.

## The package

One format for every solution (stage 3 §2), read and checked by the core library
(`src/solution_package.rs`, `parse_package`), which SY.deploy reads every copy and every publish
through. Its sections:

- `schema` (1), `id` and `version` (each 1 to 64 of `[a-z0-9._-]`), `title`, `description`;
- `kind`: `executive`, `capability`, `infrastructure` or `connection` (`ed`, stage 2's name of an
  executive, is read only in a copy SY.deploy kept before stage 3, below);
- `origin`: `system` (ships with Fluxbee), `catalog` (Archi's, for every tenant) or `custom`
  (Archi's, for one tenant); `offered_to`: `{"tenants": "all"}` or `{"tenants": ["tnt:..."]}` (a
  custom package names exactly one tenant), and for a capability `"eds": "all"` (the default) or
  `"eds": ["<short_id>", ...]`;
- `blanks`, each with a name, a type that carries its check, its `description` (Cloud's help) and
  `optional` (false by default): `name` (with `max_bytes`, 128 without it), `personality`,
  `whatsapp_channel` and `vault_key` (each with its `resource_type`), `tenant_ilk`, `value`, and
  since stage 4 `email` (one `@`, a local part of at most 64 bytes, a domain with a dot, at most 254
  bytes, no white space or bracket), `host` (an IP address, or a host name of letters, digits and
  hyphens in labels), `port` (a JSON number from 1 to 65535), `choice` (one of its `options`,
  which only a choice names) and `fingerprint` (64 lowercase hex). An optional blank may be left
  out of an order; every `$blank` that names it is optional too (the package is refused
  otherwise), so its key drops;
- `founds` (an executive only, and every executive): the person it founds, its names and its
  `email`, and its document. The person's `email` is exactly `{"$blank": "<blank>"}` of a blank of
  type `email` that is not optional (docs/digital-executive-v1.md §61): an ED is born with its
  email. A publish names it; the copies SY.deploy kept of plain-ed 1 and 2, whose person has none,
  still read, and found no new ED ([below](#the-catalog-archis-publishes));
- a connection's own sections (a connection only, and every connection, stage 4 §2.1):
  - `family`: a token, `email` or `whatsapp` (more with more IOs);
  - `address`: exactly `{"$blank": "<blank>[.<field>]"}`, the blank that holds the connection's
    address, a blank that is not optional; for the family email a blank of type `email`, whole;
  - `credential`: `{kind: password | token | oauth, resource_type, fields?, provider?, scopes?}`,
    what Cloud asks for and the vault key's `resource_type` it writes it under: a password and a
    token name their value's `fields` (`[{name, description}]`, each name once), an oauth its
    `provider` and optionally its `scopes`, and no fields. A `vault` entry gives the connection's
    IO the key of its credential blank (a blank of that `resource_type`);
  - `reports_connection`: whether its IO's status says its connection's state
    (`extensions.connection`), which SY.deploy waits for
    (below): `true` for io.imap; `false` for io.wapp, which keeps no connection of its own (Meta
    calls its webhook);
- `nodes`, each with its `role` (its name in the package), its `kind` (`AI`, `IO` or `WF`), its
  `middle` name part, its `work_role`, and:
  - an `AI` or an `IO`: its `runtime` and its `config`; an agent (`AI`) also its `provider` and,
    optionally, its `definition`'s assets (`role`, `skills`, `handbooks`, `personality`);
  - a `WF`: its `definition` alone, the WF definition; a `runtime` or a `config` refuses the
    package (SY.deploy deploys a WF with `wf_rules_compile_apply`, and SY.wf-rules runs it on
    `wf.engine`);
- `vault`: which blank's key goes to which node (an `AI` or an `IO`), each entry
  `{"key": {"$blank": ...}, "resource_type", "to": "<role>"}` (FINDINGS A-400..A-402):
  - its key is exactly a blank's: `{"$blank": "<a vault_key blank>"}`, or
    `{"$blank": "<a whatsapp_channel blank>.credential_key"}`; never a literal or a `$ref`, since
    a package deploys more than once and each order names its own key;
  - its `resource_type` is its blank's, the one SY.deploy checks the key by
    (`CREDENTIAL_MISSING`), and never an AI provider's (`anthropic`, `openai`): every agent reads
    its tenant's general key of its provider, which the assignment would make one node's;
  - a blank goes to one entry: SY.vault keeps one list of the nodes that read a key.

  Anything else refuses the package (`PACKAGE_INVALID`), a copy SY.deploy kept too.

What its kind allows:

| Kind | Its nodes' work roles | Deployed into |
| --- | --- | --- |
| `executive` | exactly one `conscious` (an `AI`), and `channel`s (`IO`) | a new ED grouping |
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
  `io.take_since`, where the mailbox's history ends for the ED;
- each node's: `nodes.<role>.node_name`, and `nodes.<role>.ilk_id` of an `AI` or an `IO` (a WF's
  ILK is the orchestrator's, known only once it runs);
- each agent's assets: `assets.<role>.role|personality`.

A `$ref` the package does not have refuses it. **In a WF definition,** which uses `$ref` itself
(`{"$ref": "input.number"}`, `event.*`, `state.*`, `vars.*`), SY.deploy fills the `$blank`s and
only the `$ref`s whose path starts with `grouping.`, `deployment.`, `nodes.` or `assets.`; every
other `$ref` stays exactly as written, for the WF engine, and so do a JSON Schema's `$` keys
(`$schema`, `$defs`).

## The catalog: Archi's publishes

`cd_publish` takes a released package (stage 3 §3): Archi publishes every package it has, the
shipped ones and its own, one by one at its start, through SY.admin (Archi alone on the mesh, and
the operator's HTTP, never Cloud).

- **The checks:** a package is at most 128 KiB (`PACKAGE_TOO_LARGE`); it reads and passes every
  check above (`PACKAGE_INVALID`, its message the reason).
- **Its copy:** a version new to SY.deploy is kept, written once (`kept: "new"`); the same content
  again is `kept: "already"`; the same id and version with another content is refused
  (`PACKAGE_CHANGED`): a change is a new version. The answer's `hash` is the copy's, `sha256:` of
  its canonical bytes, the one a deployment pins.
- **Its publication:** each publish writes the version's offer (`origin`, `offered_to`) and marks
  it published; `cd_unpublish` marks it not published. A version not published is not in the
  catalog and is deployed no more (`SOURCE_NOT_FOUND`); the deployments that run it keep it, and
  converge and are removed with it as before. A publish of it again offers it again.
- **Ready:** SY.deploy takes deployments while it holds a published version: until then
  `cd_deploy` answers `CATALOG_NOT_READY`, retryable.
- **A copy kept before stage 3** (8.x's `sources/plain-ed/1.json`, kind `ed`, no offer): it reads
  and serves the deployments that run it. A publish of the same content (kind `executive`, and its
  offer added) was `kept: "already"`, with the copy's hash, and gave it its offer; since plain-ed 3
  (0.1.179) no publish of plain-ed 1 is taken: its person names no email (below).
- **The versions that founded an ED with no email** (plain-ed 1 and 2, before 0.1.179;
  docs/digital-executive-v1.md §61): their copies read as copies SY.deploy kept, serve the EDs
  that run them (an ED of plain-ed 2 keeps the email its record holds, its birth's mailbox's), and
  are removed with them as any other. A publish of them is refused (`PACKAGE_INVALID`). A
  publication they had before still lists them, but an order of one is refused before anything
  (`INVALID_REQUEST`), naming the newest version the tenant is offered whose person names its
  email: `plain-ed 2 founds an ED with no email: deploy a version whose person names its email, as
  plain-ed 4`.
- **What `cd_catalog` lists:** the published versions the caller's tenant is offered (`system` and
  `catalog` packages to the tenants their `offered_to` names, every one for `all`; a `custom` one to
  its tenant), by `kind` (`ed` read as `executive`); with a `grouping_id` (an ED's ILK or short id),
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
by the .deb at `/usr/share/fluxbee/solutions/<id>/<version>.json` and published by Archi at its
start. A new version is a Fluxbee release. A test of the core library reads every file there
(`every_shipped_package_reads_and_lives_in_its_place`).

### The plain ED (`plain-ed`)

**Version 4** (docs/digital-executive-v1.md §61, docs/digital-executive-v1-cloud-asks.md §1), the
one a new ED is born from: an executive born with its email and no connector. Each of its channels
is a connection added later into its grouping, an email connection with the ED's email.

- **Its blanks:** `display_name` and `company_name` (names, at most 128 bytes); `email` (`email`,
  not optional: the ED's email, which no one else in the installation may hold; Fluxbee Cloud
  proves the user holds it before the order, and SY.deploy trusts the order); `personality`
  (`timezone`, a zone as the IANA database names it, `BLANK_INVALID` otherwise; `country_code`,
  `primary_language`, and optionally `region_code`, `description`, `biographical`, `narrative`).
- **What it founds:** a virtual person with the two names and its email (`founds.person.email`,
  `{"$blank": "email"}`), and its document (`schema` 1, `display_name`, `company_name`,
  `short_id`, `personality` with its asset's `sha256:` hash and the ED's settings: `timezone`,
  `country_code`, `region_code` and `primary_language`), which lists no channels: identity holds
  them, each with the IO that carries it (stage 4 §2.7). The settings are in the document alone:
  the conscious reads them there, and an edit changes them there.
- **Its conscious** (`conscious`): `AI`, `ai.generic`, `work_role` `conscious`, provider
  `anthropic`, config `{"behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"},
  "speaks_as": <the ED>}`; its definition: the native role ("Digital executive") and handbook
  ("Working with people on messaging channels"), the operator's texts, and the personality made
  from its blank under the ED's name, with no settings: its name, description, biography and
  narrative.
- **Its vault:** none.

**Versions 1 to 3** are no longer shipped. Version 3 is version 4 with the settings in its
personality asset too, and an optional `additional_languages`. Versions 1 and 2's person names no
email, so they found no new ED ([above](#the-catalog-archis-publishes)). The EDs born on them run on
the copies SY.deploy kept. Version 2 is version 3 with no `email` blank (its EDs were born with their birth's email
connection's address). Version 1 is version 2 plus its blank `whatsapp` (`phone_number_id`,
digits; `waba_id`; `credential_key`, a key of `resource_type` `whatsapp` in the tenant), its
document's `channels` `[{type: "whatsapp", address: <phone_number_id>, io_node}]`, its own channel
(`channel`: `IO`, middle part `wapp`, `io.wapp`, `work_role` `channel`, config `{"wapp": {"auth":
{"type": "vault_ref", "resource_type": "whatsapp", "key": <credential_key>}}, "io":
{"phone_number_id", "waba_id", "dst_node": <the conscious>, "person_ilk": <the ED>}}`), and its
vault (the credential key, to the channel).

### The connections

Since 0.1.179 Fluxbee ships no connection: the channel IOs were set aside
(docs/io/io-skeleton-v1.md), and each new channel IO brings its own connection package. SY.deploy's
tests add connections to an ED with copies of the two it shipped before (`src/fixtures/packages/`),
which show a connection's shape:

**The mailbox (`email-imap` version 1).** A `connection` of the family `email`: one `io.imap` per
mailbox.

- **Its credential:** `{kind: password, resource_type: imap, fields: [{name: password}]}`: Cloud
  writes `{password}` to the tenant's vault, under the key the blank `credential_key` names.
- **Its address:** the blank `address`, the ED's email. `reports_connection`: `true`.
- **Its sheet:** `address` (`email`), `imap_host` (`host`), `imap_port` (`port`, optional),
  `imap_security` (`choice` of `tls` and `starttls`, optional), `smtp_host`, `smtp_port` and
  `smtp_security` (the same), `username` (a `name` of at most 254 bytes, optional),
  `tls_fingerprint` (`fingerprint`, optional), `credential_key` (`vault_key` of `resource_type`
  `imap`).
- **Its IO** (`mailbox`): `IO`, middle part `imap`, `io.imap`, `work_role` `channel`, config
  `{"io": {"address", "dst_node": <the conscious>, "person_ilk": <the ED>, "take_since":
  <deployment.created_at>}, "imap": {"host", "port"?, "security"?, "username"?, "auth":
  {"type": "vault_ref", "resource_type": "imap", "key": <credential_key>}}, "smtp": {"host",
  "port"?, "security"?}, "tls_fingerprint"?}`, an optional blank left out dropping its key (io.imap
  then takes its defaults).
- **Its vault:** the credential key, to the IO.

**WhatsApp (`whatsapp` version 1).** A `connection` of the family `whatsapp`: io.wapp's node and
config as plain-ed 1 has them, its `dst_node` the ED's conscious (`grouping.conscious`).

- **Its credential:** `{kind: token, resource_type: whatsapp, fields: [access_token, app_secret,
  verify_token]}`. **Its address:** `whatsapp.phone_number_id`. `reports_connection`: `false`:
  io.wapp keeps no connection of its own (Meta calls its webhook), so its run is not waited for.
- **Its sheet:** `whatsapp` (`whatsapp_channel`, `resource_type` `whatsapp`).
- **Its IO** (`channel`): `IO`, middle part `wapp`, `io.wapp`, `work_role` `channel`; its vault,
  the credential key, to the IO.

## A deployment: the checks, then the steps

`cd_deploy` checks, in this order, with no AI and before it records anything:

1. the tenant: a user tenant (never the root one), active in the identity SHM;
2. the request key: 1 to 64 of `[A-Za-z0-9._:-]`, new in the tenant, or the same order as before
   (its tenant, package, grouping, blanks and hive, a null read as absent at every depth): the
   same deployment comes back; a `failed` one resumes where it stopped (a removal that failed
   answers `INVALID_REQUEST`: remove it again; one that failed at its connection answers
   `CONNECTION_FAILED`, below); another order under the key is `REQUEST_KEY_REUSED`;
3. the catalog: a published version at all (`CATALOG_NOT_READY`);
4. the package: published, offered to the tenant, at the version named or the newest
   (`SOURCE_NOT_FOUND`);
5. the grouping, of the kind the package deploys into (`grouping.kind`, else `INVALID_REQUEST`):
   - an executive: a new ED grouping, named by no id. A version whose person names no email (a
     copy kept of plain-ed 1 or 2) is refused (`INVALID_REQUEST`, naming the newest version the
     tenant is offered whose person names its email). An order carries no connection: a
     `connections` field is refused as any field an order does not take (`INVALID_REQUEST`), and
     every connection is a later order into the ED's grouping (docs/digital-executive-v1.md §61);
   - a capability of one ED, or a connection: the ED's (`grouping.id`, its ILK or its short id),
     founded by an active deployment of the tenant (`NOT_FOUND`; `INVALID_REQUEST` while it is not
     active), offered to that ED by its `eds` (`SOURCE_NOT_FOUND`), on the ED's hive; an email
     connection into an ED that holds one (not removed, and not failed at its connection) is
     `ONE_EMAIL_PER_ED`;
   - an infrastructure or a capability of every ED: the tenant's (an id, when given, its tenant's
     id or its short id), or a new one;
   - a grouping with a run under way is `BUSY`; one that runs the package already, in a
     deployment that holds what its blanks gave it (not removed, and not failed at its
     connection), is `INVALID_REQUEST`;
6. the blanks: exactly the package's, each by its type, an optional one left out
   (`BLANK_INVALID`, naming the blank); a WhatsApp number no other deployment that holds one (not
   removed, and not failed at its connection) holds (`NUMBER_TAKEN`); each credential key the
   blanks give a node (every vault entry's key: a `vault_key` blank, a `whatsapp_channel`'s
   `credential_key`) the node's alone (`CREDENTIAL_IN_USE`, FINDINGS A-395,
   [below](#one-key-one-node));
7. the hive: the grouping's, or for a new one the one named or the live worker with the most room:
   connected in the hive registry, its router's link state fresh, and room for the order's nodes
   under the router's 1024 and the installation's 1024 remote nodes, counting the deployments
   under way (`HIVE_UNAVAILABLE`); each `AI`'s and `IO`'s runtime at the version its package
   names, a `current` one unless it names one (`RUNTIME_NOT_AVAILABLE`), never pinned: a release
   removes the old version of a runtime the .deb brings (FINDINGS A-417);
8. the keys, through SY.admin's `vault_list` (metadata only): for each agent, a general key (no
   owner, no assignment) of its provider in the tenant (`AI_KEY_MISSING`); each credential the
   blanks name, a connection's among them, of its type, in the tenant (`CREDENTIAL_MISSING`);
9. the address (stage 4 §2.4, docs/digital-executive-v1.md §61), letter case not counting: an
   executive's, the email its ED is born with (the blank of type email its person names); a
   connection's, its address. One rule for both:
   - an email connection into an ED born with its email carries that email
     (`ADDRESS_NOT_THE_EDS`);
   - no other deployment that holds one has the address in the same family, nor another ED as its
     email (`ADDRESS_TAKEN`);
   - an email is held by no other ILK in identity's shared memory, as a channel of type `email` in
     any scope (another ED's address, in the installation's scope; a person's, in a tenant's) nor
     as a Fluxbee Cloud login (the `cloud` channel in the installation's scope) (`ADDRESS_TAKEN`,
     naming the form). The ED a connection is for is no other: an ED's own email channel is its
     own. What the shared memory does not show (a marked ILK, a person's vouched email) identity
     refuses at the ED's creation (below);
10. the ids: a new grouping's short id (and an ED's ILK), the deployment's id, one ILK id for each
    `AI` and `IO`, none held by an SHM entry or a record, nor the node names; in a grouping that
    is there already the names are fixed: one that is taken refuses the order
    (`INVALID_REQUEST`), by a node of a deployment that holds its names (not removed, and not
    failed at its connection: any other failed one holds them until it is removed) or by an ILK
    the identity SHM holds active; one that only deployments of the grouping that hold nothing
    left (removed ones, and ones that failed at their connection) takes back the ILK of the newest
    one's node (FINDINGS A-373, A-393, [below](#a-removed-deployments-nodes-taken-back)).

Then it writes the record (`deploying`) and the journal's first line (the ids), answers
*accepted*, and the runner takes the steps. For a deployment of the plain ED's version 1 recorded
before stage 4 (no email, its own WhatsApp channel), from nothing:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `create_virtual_person` | `create_virtual_person` (motherbee) `{tenant_id, display_name, company_name, ilk_id}` |
| 2 | `set_person_document` | `set_person_document` (motherbee) `{ilk_id, document}` |
| 3 | `write_assets:conscious` | none: the role, the handbook and the personality, written into `<blob>/agent-assets/<hash>.json` as Archi writes them |
| 4 | `run_node:conscious` | `run_node` (the hive) `{node_name: AI.<short_id>@<hive>, runtime: ai.generic, runtime_version, tenant_id, ilk_id, config}` |
| 5 | `set_ilk_works_for:conscious` | `set_ilk_works_for` (motherbee) `{ilk_id, works_for: <the ED>, work_role: conscious}` |
| 6 | `set_ilk_definition:conscious` | `set_ilk_definition` (motherbee) `{ilk_id, definition: {role_hash, skill_hashes: [], handbook_hashes, personality_hash}}` |
| 7 | `run_node:channel` | `run_node` (the hive) `{node_name: IO.wapp.<short_id>@<hive>, runtime: io.wapp, ...}` |
| 8 | `set_ilk_works_for:channel` | `set_ilk_works_for` (motherbee) `{ilk_id, works_for: <the ED>, work_role: channel}` |
| 9 | `vault_assign:channel` | `vault_assign` (motherbee) `{key, tenant_id, assigned_ilks: [<the IO's ILK>]}` |
| 10 | `check_person:channel` | `get_node_status` (the hive), every 2 s, until `node_status.extensions.person_ilk` says `confirmed` for the ED ([the person's check](#the-persons-check)) |
| 11 | `record_active` | none: the record goes `active` |

Each call waits 40 s (`kill_node` 190 s, `wf_rules_compile_apply` and `wf_rules_delete` 90 s),
longer than SY.admin's own wait on the orchestrator, on SY.identity and on SY.wf-rules (75 s), so
SY.deploy never gives up while SY.admin's call still runs.

### An ED's birth

The order (docs/digital-executive-v1.md §61), through Cloud or the operator's
`POST /cd/deployments`, once Cloud proved the user holds the email:

```json
{
  "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
  "request_key": "ed-laura-1",
  "source": {"id": "plain-ed", "version": "4"},
  "grouping": {"kind": "ed"},
  "blanks": {"display_name": "Laura", "company_name": "Acme", "email": "laura@acme.example",
             "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR", "primary_language": "es"}}
}
```

One record in a new grouping, `ed4qm7k2xa`: the executive's `dp7xk3m2qa`, founding, with `email`
`laura@acme.example` (lowercased), checked free before anything (step 9 of the checks). Its run:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `create_virtual_person` | `create_virtual_person` (motherbee) `{tenant_id, display_name, company_name, ilk_id, email: laura@acme.example}` |
| 2 | `set_person_document` | `{ilk_id, document}`, a document with no channels |
| 3 | `write_assets:conscious` | none: the conscious's assets |
| 4 | `run_node:conscious` | `run_node` `{node_name: AI.ed4qm7k2xa@worker1, ...}` |
| 5 | `set_ilk_works_for:conscious` | `{ilk_id, works_for: <the ED>, work_role: conscious}` |
| 6 | `set_ilk_definition:conscious` | its definition's hashes |
| 7 | `record_active` | none |

Identity keeps the ED's email as its `email` channel in the installation's scope, with no IO as its
owner yet, and as its `identification.email` (stage 4 §1.1). Then the executive's own vault
entries, if its package has any (plain-ed 4 has none), before the record. **What the shared memory
does not show** (a marked ED's email, kept until it is purged; a person's vouched email) is
identity's to refuse, at step 1 (`ADDRESS_TAKEN`, `ILK_DELETED`): the birth fails there, its person
not made; `cd_remove` ends it. A birth that fails at any other step resumes with the same order.

### A connection added later

Every connection, the email's too, is a later order into an ED's grouping (`{kind: ed, id}`), the
ED's founding deployment active, as a capability of one ED (stage 4 §2.4). The ED's mailbox, the
ED's email in its `address`, into `ed4qm7k2xa`:

```json
{
  "tenant_id": "tnt:43d576a3-d712-4d91-9245-5d5463dd693e",
  "request_key": "ed-laura-1-mail",
  "source": {"id": "email-imap", "version": "1"},
  "grouping": {"kind": "ed", "id": "ed4qm7k2xa"},
  "blanks": {"address": "laura@acme.example", "imap_host": "mail.acme.example", "imap_port": 993,
             "smtp_host": "mail.acme.example", "smtp_port": 465, "credential_key": "imap-laura"}
}
```

Its record, `dp5ccccccc`, holds its `connection` `{family: email, address}` and its grouping's
`conscious`, the ED's. Its run:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `run_node:mailbox` | `run_node` (the hive) `{node_name: IO.imap.ed4qm7k2xa@worker1, runtime: io.imap, runtime_version, tenant_id, ilk_id, config}`, the config with `io.person_ilk` the ED, `io.dst_node` `AI.ed4qm7k2xa@worker1` and `io.take_since` its record's `deployment.created_at` |
| 2 | `vault_assign:mailbox` | `vault_assign` (motherbee) `{key: imap-laura, tenant_id, assigned_ilks: [<the IO's ILK>]}` |
| 3 | `check_connection:mailbox` | `get_node_status` (the hive), every 2 s, until `node_status.extensions.connection.state` answers (below); only for an IO that reports its connection (not io.wapp's) |
| 4 | `set_ilk_works_for:mailbox` | `{ilk_id: <the IO's>, works_for: <the ED>, work_role: channel}` |
| 5 | `check_person:mailbox` | `get_node_status` (the hive), every 2 s, until `node_status.extensions.person_ilk` says `confirmed` for the ED ([below](#the-persons-check)) |
| 6 | `record_active` | none |

Within 10 s of step 4 the IO confirms its person (step 5 waits for its status to say so), registers
its address on the ED (taking over the email channel identity made at the ED's birth) and starts
taking mail since `io.take_since`. WhatsApp's goes the same way, with no check (io.wapp reports no
connection).

**The check** (step 3) reads the IO's status until its connection's state answers, within 90 s:

- `connected`: the run goes on.
- `auth_failed`, `untrusted_certificate` or `unreachable`, or nothing but `connecting` (or no
  status) within the 90 s, which is `unreachable`: the connection did not connect. Its IO is
  retired as a removal retires it (`kill_node` with `retire_instance`, its ILK marked by SY.deploy
  when the retire did not mark it), and the deployment fails with `CONNECTION_FAILED`, at
  `check_connection:mailbox`, and what the IO said: `failure.connection` `{state, detail?,
  fingerprint?, subject?, issuer?}`. The ED is as it was.
- An IO its hive holds no instance of (absent, as a try reads it,
  [below](#a-retry-converges-it-does-not-replay)) is no connection that failed: the step is tried
  again at once (`NODE_ABSENT`), the next try launching the IO, and nothing is retired.
- It stands until it passes or the IO works for the ED: a retry or a restart after that never
  checks again, and an IO launched again goes on to its relation. An IO that takes back a retired
  ILK works for the ED from its restore on, so for it only the pass counts.
- Its pass is written into the connection's record (`connection_checked_at_ms`).

An ED holds one email connection (`ONE_EMAIL_PER_ED`), and an email connection carries the ED's
email (`ADDRESS_NOT_THE_EDS`). The same package added again, its mail server changed for one,
takes back its removed IO's ILK ([below](#a-removed-deployments-nodes-taken-back)).

#### The person's check

Before the record goes active (FINDINGS A-382), each IO that carries a person, an `IO` in the work
role `channel` that works for its ED (a connection's, plain-ed 1's own channel), has its status
read (`get_node_status`) every 2 s until its
`node_status.extensions.person_ilk` (io-common's `{ilk, confirmed, reason?}`) says `confirmed` for
the ED, within 30 s (`check_person:<role>`). The IO checks its person every 10 s against its hive's
identity SHM, and until it does its messages name no `dst_ilk`: io.wapp forwards them so, and
io.imap takes nothing.

- An IO whose status said so when the try began is not read again; no other node (a conscious,
  an agent, a connector, a door) is read for a person.
- Past the 30 s the step is tried again, as any step is (`PERSON_NOT_CONFIRMED`, with what the
  status last said); after the last try the run fails with it, at `check_person:<role>`, its IO
  running and working for the ED, and the same order resumes it.
- An IO read absent is not waited for: the step is tried again at once (`NODE_ABSENT`), and the
  next try launches it.

A connection that did not connect (`failure.error_code` `CONNECTION_FAILED`):

```json
{
  "operation": "deploy", "step": "check_connection:mailbox", "error_code": "CONNECTION_FAILED",
  "error_detail": "the connection answered untrusted_certificate (IMAP: the certificate is signed by no public authority): its IO was retired, and the ED is as it was",
  "connection": {"state": "untrusted_certificate", "detail": "IMAP: the certificate is signed by no public authority",
                 "fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
                 "subject": "CN=mail.acme.example", "issuer": "CN=Acme Mail CA"},
  "at_ms": 1795874531000
}
```

It holds nothing (FINDINGS A-393): no address, no number, no credential key, no node name, and its
grouping does not run its package. It never resumes: the same order again answers
`CONNECTION_FAILED` with its `failure`. Sent again under a new request key (a new password written
to the same key with `put_token`, or the certificate's fingerprint in `tls_fingerprint` once the
user accepts it, stage 4 §2.6), it is taken at once and runs as the same package added again: its
IO takes back the failed deployment's IO's ILK (`restore_ilk`, then `run_node` on it), an email
connection still carries the ED's email (`ADDRESS_NOT_THE_EDS`), and its connection is checked
again. The failed record stays `failed` beside the new one, and `cd_list` and `cd_tree` show both,
the IO's status under the new one. Removed later, it retires nothing: its IO is the new
deployment's ([its removal](#the-end-cd_remove)).

### One key, one node

A credential key the blanks give a node is that node's alone (FINDINGS A-395): SY.vault's
`vault_assign` names the nodes that read the key and replaces the ones before, so a second
deployment given the same key would take it from the first, whose IO could no longer read its
password or token. `cd_deploy` refuses, before anything is recorded or sent
(`CREDENTIAL_IN_USE`, a `409` through SY.admin):

- a key a vault entry gives a node (always a blank's: a `vault_key` blank, a `whatsapp_channel`'s
  `credential_key`) that another deployment of the tenant holds: one whose record's `vault` names
  it and that holds what its blanks gave it (not removed, and not failed at its connection);
- a key two blanks of the order name (two blanks of its package).

Not refused: the order's own replay (the same `request_key`); a key of a removed deployment, or
of one that failed at its connection (a connection added again after its removal, and one that
did not connect sent again, take their key back). The tenant's general AI key is never given:
no vault entry is of an AI provider's `resource_type` (the package's check, FINDINGS A-402). The answer names the blank by its place in the order (`blank`) and the deployment that
holds the key (`held_by`) or the order's other blank (`same_key_as`), never the key:

```json
{"status": "error", "error_code": "CREDENTIAL_IN_USE",
 "message": "the blank 'credential_key' names a key the deployment dp5ccccccc holds: a key goes to one node, so this credential needs a key of its own",
 "blank": "blanks.credential_key", "held_by": "dp5ccccccc"}
```

It guards the key's assignment, not its value: Cloud writes a credential with `put_token` before
its order, so by the refusal a key another connection holds has its value replaced already. Each
connection's credential goes under a key of its own.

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
| 10 | `vault_assign:crm` | the connector's key |
| 11 | `record_active` | none |

Its WF definition goes with its blanks and SY.deploy's refs in place: `start_from` the ED's
conscious (`AI.ed4qm7k2xa@worker1`), the agent's and the connector's names where it sends. The read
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
only deployments of the grouping that hold nothing left (removed ones, FINDINGS A-373; a
connection's that did not connect, its IO retired at its check, A-393) takes back their nodes'
ILKs: each node of the new record takes the ILK of the newest such deployment's node of its name,
retired by its removal or its failed check and still holding the name, and `revived_from` names
that deployment. Identity refuses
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
  step), a connection's check, its relation, its definition, the person's check, the record. The
  try that restores the ILK made its plan before it saw the ILK again, so it sends the relation and
  the definition as for a new node, the same values; a later try, which sees the ILK restored with
  what it kept, sends only what differs. A connection's check runs either way: its IO works for the
  ED from its restore on, so the check stands until its pass is recorded.
- **Its answers:** `ILK_NOT_DELETED` (an earlier try restored it) is done. `ILK_NOT_FOUND` is an ILK
  the operator purged: the record's node takes a new one, as a deployment from nothing mints it (a
  WF's left to the orchestrator), `revived_from` goes, the journal says `minted` `{role, ilk_id,
  purged, revived_from}` and the history `ilk_minted`, and the plan is made again within the try.
  SY.deploy cannot tell a purged ILK from a marked one before that step: the identity SHM shows
  neither, and its row has no `get_ilk`. Whatever marked it (the retire's `node_retired`, or
  SY.deploy's own `delete_ilk` after a retire whose mark failed), the restore takes it back.
- **What still refuses** (`INVALID_REQUEST`): a name a deployment that holds its names holds (not
  removed, and not failed at its connection), and a name, or a taken-back ILK, the identity SHM
  holds active (restored by hand: its node might run; or a failed connection's IO whose retire did
  not end, which `cd_remove` of that deployment ends).
- **Convergence:** each try reads first: an ILK the SHM holds active is not restored again, and a
  node that runs is not launched again; a restart between the restore and the launch launches it
  once. The removed or failed record stays as it was; the new record is a new deployment.

The ED's mailbox added again on another mail server, into `ed4qm7k2xa`:

| # | Step | SY.admin action and arguments |
| --- | --- | --- |
| 1 | `restore_ilk:mailbox` | `restore_ilk` (motherbee) `{ilk_id: <the removed IO's ILK>, tenant_id}` |
| 2 | `run_node:mailbox` | `run_node` (the hive) `{node_name: IO.imap.ed4qm7k2xa@worker1, ..., ilk_id: <the same ILK>, config}`, the config with the new blanks |
| 3 | `check_connection:mailbox` | `get_node_status`, until its connection answers |
| 4 | `set_ilk_works_for:mailbox` | `{ilk_id: <the same ILK>, works_for: <the ED>, work_role: channel}`, the relation it kept |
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

## The end: `cd_remove`

- **A grouping** (`grouping_id`): its deployments that are not removed, the newest first (an ED's
  capabilities and connections before its executive, which founded it first); each one's nodes in
  the package's reverse order (a capability's door first, so nothing more comes in; plain-ed 1's
  IO before its conscious); a `WF` by `wf_rules_delete` `{workflow_name, force: true, retire:
  true}` on its hive (its running instances go with it; SY.wf-rules removes its node with the
  orchestrator's retire, its ILK marked `node_retired`, never purged; `WORKFLOW_NOT_FOUND` is
  done), any other node by `kill_node` `{node_name, retire_instance: true}`; then, for an ED,
  `delete_ilk` `{ilk_id, tenant_id}` on the ED, which marks it; then the records go `removed`. A
  tenant's grouping is named by the tenant's id or its short id, and has no person to mark.
- **One deployment** (`deployment_id`): its nodes alone. The founding deployment alone is refused
  while the grouping has others, its connections among them (`DEPLOYMENT_NOT_REMOVABLE`);
  alone in its grouping, it ends the grouping as above. A connection's removal retires its IO: the
  ED keeps its email in identity, and its founding deployment stays active.
- **A node a later deployment took back** (a connection that did not connect, sent again since,
  FINDINGS A-393): the later deployment of the grouping that holds its name now, not removed with
  it, keeps it. The removal neither retires nor marks it, and journals it `left` `{role,
  node_name, ilk_id, to}`; its record goes `removed` all the same.
- **A node's mark:** the orchestrator removes a node's map entry before it marks its ILK, so a
  retire whose answer says the mark failed or is unknown (`ilk_retired` not `true`) is followed by
  SY.deploy's own `delete_ilk` on the ILK it recorded. A node already gone (`NODE_NOT_FOUND`), and a
  WF after its workflow's delete, have their ILK marked the same way while the SHM still holds it
  as active; an ILK already marked or gone (`ILK_NOT_FOUND`) is done.
- A removal is `BUSY` while its grouping has a run under way. One that fails leaves its records
  `failed` (`operation: remove`), and `cd_remove` again resumes it.
- **What stays:** the ILKs, marked, with their relations; the ED's document; the ED's email, held
  by its marked ILK until it is purged; the credentials, for Cloud to delete; pages until their
  expiry; the removed deployments' records, with their nodes' names and ILKs, which a later
  deployment of the same names into the grouping takes back
  ([above](#a-removed-deployments-nodes-taken-back)). Purging stays the operator's.

## Its state

Under `/var/lib/fluxbee/state/sy-deploy/` (`store.rs`), with no secret in any file, only key names:

- `deployments/<deployment_id>.json`: the record, written to a temporary file, synced and renamed:
  `deployment_id`, `grouping` `{kind, id, short_id, conscious?}`, `tenant_id`, `request_key`,
  `source` `{id, version, hash}`, `founding`, a founding deployment's `email` (its ED's, its
  executive's blank of type email, lowercased), a connection's `connection` `{family, address}`
  and `connection_checked_at_ms` (when its check passed), `blanks`, `hive`, `nodes` (`role`,
  `node_name`, `ilk_id`, `runtime`, `work_role`; a WF's ILK empty until
  learned, its runtime `wf.<workflow>`; `revived_from`, the deployment that holds nothing, removed
  or failed at its connection, whose node's ILK it took back), `assets` (each agent's hashes),
  `vault` (`key`, `resource_type`, `assigned_to`, the keys it gives its nodes, which no other
  deployment of the tenant that holds one may name, [above](#one-key-one-node)),
  `state`, `failure` (`operation`, `step`, `error_code`, `error_detail`, `at_ms`, and
  `connection` for a `CONNECTION_FAILED`), `removal`, `requested_by`, the times and the `history`
  (`at_ms`, `what`, `by`; `ilk_minted` when an ILK to take back was purged). A record of before
  stage 4 reads with none of the new fields; one written while a birth carried its connections
  (0.1.167 to 0.1.178) reads too, its `connections`, `birth` and a failure's `deployment_id` left
  out.
- `journal/<deployment_id>.jsonl`, appended and synced: `accepted` (with the ids, before step 1);
  each run (`run`, with its plan; `continues: true` on a read again or a plan made again within a
  try); each step's `start` (its action, target and arguments) and its end (`done`, `retry` or
  `failed`, with `duration_ms`; a connection that did not connect with its `connection`; a
  restore that found the ILK purged with `ilk_purged`); a WF's ILK `learned` (at its read, or at
  its removal when its record had none); a purged ILK's new one `minted`; a node a removal
  leaves to the deployment that took it back, `left` (with that deployment, `to`); each state.
  `cd_get`'s `progress` is the last try's steps from it, the gate's timings.
- `sources/<id>/<version>.json`: each package's copy, its canonical bytes, written once.
- `published/<id>/<version>.json`: each kept version's publication: `published`, `origin`,
  `offered_to`, `by`, `updated_at_ms`.
- At each start, after each publish and after each removal, SY.deploy keeps the last three
  versions of each package and every version a deployment that is not removed runs (§3.3), and
  removes the copies beyond them with their publications.

The motherbee's snapshot is the backup. The factory reset removes `deployments/` and `journal/`
with SY.deploy held down, and keeps `sources/` and `published/`, the installation's catalog, as it
keeps the system packages the .deb installs.

## Ids and names

- A grouping's short id: its kind's two letters (`ed` for an ED's, `tn` for a tenant's; `ts` kept
  for test), a digit from 2 to 7, and 7 of `[a-z2-7]`: `ed4qm7k2xa`, `tn5aaaaaaa`. A deployment's
  id: `dp` and the same form.
- Node names: `<KIND>.<middle.>?<short_id>@<hive>`: `AI.ed4qm7k2xa@worker1`,
  `IO.wapp.ed4qm7k2xa@worker1` (io.wapp's fan-out pattern `IO.wapp.*@<hive>`),
  `IO.imap.ed4qm7k2xa@worker1`, `AI.billing.ed4qm7k2xa@worker1`. No two nodes of one package have
  one name. A WF's workflow is `<middle>.<short_id>`, unique per grouping (`billing.ed4qm7k2xa`,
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

## What it reads on the motherbee

The identity SHM (the SDK's reader, `list_ilks_from_hive_id`, `tenant_status_in_hive_id`, and
`list_ich_options_from_hive_id` for the holders of a connection's address); the
hive registry (`/var/lib/fluxbee/hives`) and the router's link state (`/jsr-lsa-motherbee`) for the
workers' room; the runtimes manifest for each runtime's `current`; `<blob>/agent-assets/` and
`<blob>/people/`, `<blob>` being hive.yaml's `blob.path` (`/var/lib/fluxbee/blob` by default).
Everything else goes through SY.admin, whose row for `SY.deploy@motherbee` admits a node's whole
life (`run_node`, `start_node`, `restart_node`, `kill_node` plain or retiring, `get_node_status`,
`get_node_config`, `set_node_config`, `node_control_config_set`), a WF's
(`wf_rules_compile_apply`, `wf_rules_delete`, `wf_rules_get_workflow`, `wf_rules_get_status`), a
deployment's people (`create_virtual_person`, `set_person_document`, `set_ilk_works_for`,
`set_ilk_definition`, `delete_ilk`, `restore_ilk`) and its tenant's keys (`vault_list`,
`vault_assign`), and nothing else.

## Operations

- Logs: `journalctl -u sy-deploy`; each order answered is one line (`order answered`, its action,
  status and code); each publish and withdraw one more (`a package was published`, its id, version,
  `kept` and who); each failure names its deployment, step and code.
- A package upgrade stops it with SY.admin (`deb-prerm`), so a deployment under way resumes when it
  starts again.
- A connection that did not connect is logged (`a connection did not connect`, its deployment and
  state) before its deployment fails.
- A deployment that takes back the ILK of one that holds nothing logs each node (`a deployment
  takes back the retired ILK a node of one that holds nothing left`, its node, ILK and that
  deployment); one whose ILK was purged logs it (`a retired ILK to revive was purged`) and takes a
  new one. A removal that leaves a node to the deployment that took it back logs it (`a removal
  leaves a node to the deployment that took it back`, its node and that deployment).
- Left for later (stage 3 §10): upgrades of packages and waves, relations for the agents and
  connectors of a capability of every ED, a WF's definition checked before the order is taken (it
  is checked by SY.wf-rules at its step), the sections for routes, VPN rules and the user policy,
  and SY.deploy's bounds in SY.admin.
