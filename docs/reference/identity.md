# Identity (SY.identity): reference

**Status:** the live contract as built in 0.1.83 (2026-10-22).
**Audience:** developers of IO, AI, SY nodes, the router and Fluxbee Cloud.

This page describes what the code does today. Every statement names the code that backs it.
It takes over the contract parts of `docs/history/10-identity-v2.md`,
`docs/identity-v2.1-agent-definition-addendum.md` and `docs/ilk-tenant-model-v1.md` §0–2.
Those documents keep the history and the operator's decisions; where they disagree with this
page, the code and this page win.

The main source is `src/bin/sy_identity.rs` (store, handlers, database, sync); a function or type
named without a path lives there. The SHM is in `src/shm/mod.rs` and its reader in
`crates/fluxbee_sdk/src/identity.rs`.

---

## 1. The model in short

- **ILK** (`ilk:<uuid>`): one actor. A person, a node, a system service.
- **Tenant** (`tnt:<uuid>`): a cost center, a record of who pays. Every ILK is charged to exactly
  one tenant (`IlkRecord.tenant_id`). A tenant is never a company inside Fluxbee; Cloud maps
  companies to tenants.
- **ICH** (`ich:<uuid>`): a channel an ILK is reached on: a type and an address (a phone, a
  Slack user id, an email). It lives inside the ILK record (`IlkRecord.channels`).
- **Alias**: an old ILK id that points to the ILK it was merged into, for a limited time.

Ids are always prefixed strings in messages and JSON, in one spelling: the prefix, a colon, and
the uuid lowercase and hyphenated, with nothing around it. `parse_prefixed_uuid` refuses anything
else with `INVALID_REQUEST`, whatever field carries it, and a replica's frame with such an id is
refused whole (§5.4). The store keys records by the string, while PostgreSQL stores `UUID`
columns, so another spelling (uppercase, no hyphens, braces, spaces) would name a second record in
memory and an existing row in the database. The SHM stores the raw 16 bytes.

Where identity lives:

- **Primary:** `SY.identity@motherbee`. It owns the PostgreSQL database `fluxbee_identity` and
  takes every write (§5).
- **Replicas:** `SY.identity@<worker>`. No database. They copy the primary over TCP port 9100 and
  answer reads (§5).
- **SHM:** every SY.identity writes `/jsr-identity-<hive>` on its own hive. Local nodes read it
  without a round trip (§6).

---

## 2. ILK

### 2.1 The record

`IlkRecord` in `src/bin/sy_identity.rs`:

| Field | Meaning |
| --- | --- |
| `ilk_id` | `ilk:<uuid>`. Never changes. |
| `ilk_type` | `human`, `agent` or `system` (§2.2). |
| `registration_status` | `temporary` or `complete` (§2.3). |
| `tenant_id` | The tenant it is charged to. |
| `identification` | Free JSON. The keys the code reads: `node_name`, `email` (an email the channel vouches for, §2.7, or the email that identifies a Digital Executive, §2.10), `display_name`. A person's `claimed_email`, an email they only typed, is stored and returned but never read as a key. |
| `definition` | An agent's cognitive definition (§4). `{}` for any other type. |
| `channels` | Its ICHs (`ChannelRecord`, §2.5). |
| `deleted_at_ms`, `deleted_reason` | The delete mark (§2.8). The reason is `direct` for a delete, and `retired: node` or `retired: hive` for a retired system ILK (§2.9); the column holds 16 characters. |
| `virtual` | A virtual person, a Digital Executive (§2.10). On the wire only when true. |
| `works_for`, `work_role` | Whom a node's ILK works for (a person's `ilk:<uuid>`) and its role to that person: `conscious`, `channel`, `agent`, `connector` or `capability` (§2.10); a `capability` with no `works_for` is one of every ED of its tenant. On the wire only when set. |
| `document`, `document_hash` | A person's document, a capability's door's, or a legal entity's structure, a JSON object, and the SHA-256 of its canonical bytes, 64 hex (§2.10, §2.11). On the wire only when set. |

Two identification keys are unique, and the database enforces both
(`ensure_primary_schema`):

- `node_name`: unique among unmarked ILKs, across the whole installation
  (`idx_identity_ilks_node_name`).
- `email`: unique per tenant among unmarked ILKs (`idx_identity_ilks_email` on
  `(email, tenant_id)`).

`claimed_email` is neither: it has no column and no index, and lives only in the
`identification` JSONB (`upsert_ilk_rows`).

### 2.2 Types

| Type | Who creates it | How |
| --- | --- | --- |
| `system` | SY.identity itself, at boot | One per SY node the release runs on the hive (`ensure_system_ilks_from_hive`; the lists in `src/release_settings.rs`). |
| `agent` | SY.orchestrator | Every node it launches: AI, IO, WF and managed RT nodes (`derive_ilk_type_for_node` always answers `agent`). |
| `agent` | An IO node | `ILK_PROVISION` with `ilk_type: "agent"`, when the counterpart is an agent. |
| `human` | An IO node, then SY.frontdesk.gov | `ILK_PROVISION` creates it (the default type); `ILK_REGISTER` completes it (§2.6). |
| `legal_entity` | SY.identity, on Fluxbee Cloud's word | `LEGAL_ENTITY_SET`, one per tenant (§2.11). |

Rules:

- `ILK_REGISTER` and `ILK_PROVISION` accept only `human` and `agent` (`validate_ilk_type`,
  `validate_provision_ilk_type`). Only SY.identity mints `system`.
- A system ILK's id is deterministic: `deterministic_system_ilk_id` in
  `crates/fluxbee_sdk/src/identity.rs` hashes `"fluxbee:identity:system-ilk:v1:" + node_name`
  with SHA-256 and shapes the first 16 bytes as a UUID. SY nodes compute their own ILK this way
  at boot; they never wait for the SHM.
- A system ILK is charged to the root tenant, is `complete`, and carries
  `identification.source = "hive.system_nodes"` (`is_well_known_system_ilk`), the name these
  records were first written with, when the lists came from hive.yaml. Nothing else may name that
  source (FINDINGS A-386): `ILK_REGISTER` refuses it (`INVALID_REQUEST`, naming the field, never
  the value), and a replica's frame that carries any ILK but its hive's system ILKs in the seed's
  shape is refused whole (§5.4).
- A system ILK cannot be registered over (`SYSTEM_ILK_PROTECTED` in `register_ilk`), nor deleted,
  restored or purged by a caller (`check_ilk_markable`). It is retired instead, and only a retired
  one is purged, by the operator (§2.9).
- A legal entity's id is fixed by its tenant: `legal_entity_ilk_id` in the same file hashes
  `"fluxbee:identity:legal-entity:v1:" + tenant_id` the same way (§2.11).
- In the SHM the type is a byte: 0 human, 1 agent, 2 system, 3 legal entity (`SHM_ILK_TYPE_*`). An unknown
  string is written as `human`, the least privileged (`parse_ilk_type_for_shm`). The router shows
  an unknown byte to OPA as `"unknown"` (`inject_identity_data` in `src/router/mod.rs`).

### 2.3 Registration status

- `temporary`: created by `ILK_PROVISION` (`provision_temporary_ilk`). The person wrote in, and
  nobody has registered them yet.
- `complete`: set by `ILK_REGISTER` (`register_ilk`), and by the seeding of system ILKs.
- The SHM also has a code for `partial` (`SHM_REG_STATUS_PARTIAL`), but nothing in
  `sy_identity.rs` writes that value.

The router reads this status: a message to `Destination::Resolve` whose `src_ilk` is missing or
`temporary` goes to the frontdesk (§2.6, step 3).

### 2.4 Who owns which node identity

- **SY nodes:** the deterministic system ILK (§2.2).
- **Every node the orchestrator launches:** `ensure_node_identity_registered` in
  `src/bin/sy_orchestrator.rs` sends `ILK_REGISTER` to `SY.identity@motherbee` with
  `identification.node_name`, `display_name`, `runtime` and `runtime_version`, and the tenant
  from the request (`payload.tenant_id`, then `payload.config.tenant_id`). There is no default
  tenant: a request that names none registers nothing and is refused (`IDENTITY_REGISTER_FAILED`),
  and one whose two fields name different tenants is refused before it registers anything
  (`INVALID_REQUEST`). A node name that already has an active ILK keeps it (`register_ilk` looks
  the name up first).
- An orchestrator registers, updates, marks and purges only its own hive's nodes (§7.1). A launch
  on another hive is forwarded to that hive's orchestrator, which registers the node itself.
- The orchestrator injects the result into the node's unit as `FLUXBEE_NODE_ILK_ID` and
  `FLUXBEE_NODE_TENANT_ID` (`ENV_SELF_ILK_ID`, `ENV_SELF_TENANT_ID` in the SDK).
- If the launch fails after a new registration, the orchestrator marks and purges that ILK
  (`delete_node_ilk_for_spawn_rollback`).
- The SHM writes `identification.node_name` as the ILK's `handler_node` (`ilk_entry_from_record`).
  That is how SY.cognition, SY.storage and SY.admin find a node's ILK from its name
  (`find_ilk_by_handler_node_from_hive_id` and `_from_hive_config` in the SDK).

### 2.5 Channels (ICH)

`ChannelRecord`: `ich_id`, `channel_type`, `address`, `owner_l2_name`, `enabled`, `scope`.

**The lookup key** is `(channel_type, address, scope)`, trimmed and lowercased (`channel_key`,
`canonical_ich_key`). It never uses the ILK's current tenant, so charging an ILK to another
tenant moves no key.

**The scope** is the namespace the address lives in. It is fixed when the channel is created
(`resolve_channel_scope`):

- `ILK_PROVISION`: the request's `scope`, else the request's tenant.
- `ILK_ADD_CHANNEL`: the channel's `scope`, else the target ILK's tenant. To a virtual person,
  always the installation-wide scope (§2.10).
- `ILK_UPDATE` (the orchestrator adding a node's own channels): always the ILK's tenant; another
  scope answers `INVALID_SCOPE`. A virtual person takes none this way (`ILK_VIRTUAL`).
- The **installation-wide scope** is the root tenant's id (`INSTALLATION_SCOPE`). Only the Cloud
  relay (`SY.cloud@motherbee`, `CLOUD_DOOR_NODE`) may name it, and only for channel type `cloud`.
  The other channels there are a Digital Executive's addresses, of any type (§2.10), and SY.cloud's
  own door channel, `(cloud, door)` on its system ILK, whose tenant's scope it is.
- A `cloud` channel from any other caller answers `CLOUD_CHANNEL_RESERVED`. `ILK_UPDATE` never
  takes one.
- Any other requested scope answers `INVALID_SCOPE`.
- Every record a peer sends carries each channel's scope: one without it does not parse. A
  replica's frame carries no channel at all (§5.4). Until 0.1.125 a record from a peer older than
  0.1.64 took its ILK's tenant on arrival (FINDINGS A-210).

**Other rules:**

- A channel key names one ILK, and nothing takes it over (`check_channel_free`). `ILK_UPDATE` and
  `ILK_ADD_CHANNEL` answer `ICH_CONFLICT` for a key another active ILK holds
  (in any letter case), and `ILK_DELETED` for one a marked ILK keeps reserved. The ILKs a request
  joins may hold it already: its target, and the temporary an `ILK_ADD_CHANNEL` merges. Provisioning
  answers the ILK that holds the key, as always. A node respawned after its ILK was purged takes its
  channels again. A Digital Executive's address is the one key an IO takes over, as its owner, and
  only its own ED's (§2.10); one key keeps one record.
- A new channel's `ich_id` must be nobody else's (`check_ich_id_free`, `ICH_ID_CONFLICT`). IO
  nodes derive it from the channel type, the address and the scope (the tenant when no scope is
  named) with `stable_ich_id` (`crates/fluxbee_sdk/src/identity.rs`,
  `nodes/io/skeleton/src/inbound.rs`).
- A new channel starts with `enabled: false`; a Digital Executive's identifying email starts enabled
  (§2.10).
- `ICH_SET_ENABLED` turns it on or off. An IO caller may only change a channel whose
  `owner_l2_name` is itself (`authorize_ich_enabled_mutation`, `UNAUTHORIZED` otherwise).
- In the SHM, each channel entry carries its scope in its `tenant_id` field
  (`ich_entries_from_ilk_record`). The ILK entry carries the tenant it is charged to.

### 2.6 How a new person arrives

1. **An IO node sees an unknown sender.** The IO skeleton's inbound (`Inbound::writer_ilk`,
   `nodes/io/skeleton/src/inbound.rs`) charges the sender to the node's tenant. It looks
   `(channel, address, tenant)` up in its hive's identity SHM first (`resolve_ilk_from_hive_id`).
   On a miss it sends `ILK_PROVISION` to `SY.identity@motherbee` (`IDENTITY_TARGET`).
2. **SY.identity provisions** (`provision_temporary_ilk`), looking the sender up in this order
   ([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.3). Every provision
   does, but the Cloud relay's of an account (a `cloud` channel in the installation-wide scope),
   which keeps the path of Fluxbee Cloud's `register_human` below.
   1. **An ED's address,** of any type: the key `(type, address, installation scope)` that a
      virtual person holds (`installation_holder_of`), whatever tenant the ED is charged to.
   2. **For an `email`, a Fluxbee Cloud login:** the `cloud` key with that address, held by a
      person, a complete account or a pending signup. A marked holder of either key answers
      `ILK_DELETED`. Any other holder of such a key (a temporary a root-tenant IO provisioned, a
      node's own `cloud` channel) is neither, and the lookup goes on.
   3. **The key in the request's scope:** it answers that ILK, as before.
   4. **For an `email`, a vouched email of the tenant:** the active person of the request's tenant
      whose `identification.email` it is, in any letter case (`vouched_email_holder`).
   5. **Otherwise someone new.** A marked ILK holding the key answers `ILK_DELETED`, and nothing
      new is minted. Else a new `temporary` ILK, `human` unless the request says `agent`, charged
      to the request's tenant, its channel in the request's scope. With no tenant in the request it
      is the root tenant.

   An ILK the lookup found is answered as it is, with `created: false`, its own status and tenant:
   nothing is written and nobody moves between tenants (only the relay's account provision
   recharges an abandoned signup). A marked tenant answers `TENANT_DELETED` first. A pending or
   suspended tenant is not refused here. The answer is `{ilk_id, registration_status, tenant_id,
   created}`.
3. **The router sends the person to the frontdesk.** On `Destination::Resolve`,
   `resolve_target_with_identity` (`src/router/mod.rs`) forces the frontdesk (`hive.yaml`
   `government.identity_frontdesk`, read in `src/config/mod.rs`) when the message has no
   `src_ilk`, or when its `src_ilk` (after alias resolution) is `temporary`. The decision is the
   system route policy (`route_to_frontdesk` in `src/router/system_policy.rs`).
4. **SY.frontdesk.gov registers the person** with `ILK_REGISTER`
   (`nodes/gov/ai-frontdesk-gov/src/bin/ai_node_runner.rs`):
   - The tenant is the case's: the one SY.identity holds for the ILK, read from the identity SHM
     (`identity_shm_ilk_tenant`). The frontdesk never creates a tenant. A registration reads it
     through `case_tenant_to_register` and `read_ilk_tenant`: the SHM read again while it cannot
     be read, or holds nothing SY.identity wrote yet, then `IDENTITY_UNAVAILABLE`, which may pass,
     never the final `TENANT_UNRESOLVED` (since 0.1.139, FINDINGS A-303;
     [sy-frontdesk-gov](../nodes/sy-frontdesk-gov.md#case-tenant-rules)). The root-tenant check and
     the usage account read it once (`case_tenant_of`).
   - Two methods. A structured `frontdesk_handoff` runs deterministically, with no model call. A
     person chatting is the conversational method, driven by the frontdesk's LLM.
   - A handoff is taken only from an IO node: the router-stamped `src_l2_name` must start with
     `IO.` (`frontdesk_handoff_sender_allowed` in `nodes/gov/common/src/frontdesk_contract.rs`).
   - Its `subject.email` is vouched (the IO node answers for it) and goes in
     `identification.email`. An email the person typed in the conversation is a claim and goes in
     `identification.claimed_email`, also when a later handoff brings no email
     (`person_identification`).
   - A case of the root tenant is answered at once: nobody registers there
     (`TENANT_ROOT_NOT_REGISTRABLE`), and the ILK stays temporary.
5. **SY.identity registers** (`register_ilk`):
   - The tenant must exist and not be marked (`INVALID_TENANT`, `TENANT_DELETED`).
   - It must be active (`TENANT_PENDING`, `TENANT_SUSPENDED`).
   - No person registers into the root tenant (`TENANT_ROOT_NOT_REGISTRABLE`). Node ILKs
     (`agent`) still do.
   - A registration never changes an existing ILK's tenant (`INVALID_TENANT_TRANSITION`).
   - A `node_name` or an email that a marked ILK holds answers `ILK_DELETED`.
   - Registering an existing ILK replaces its `identification` whole and sets it `complete`.
   - Only a person's registration carries an email: a non-`human` one with `email` or
     `claimed_email` answers `INVALID_IDENTIFICATION`, so a node can neither hold an address nor
     learn which addresses are taken.
   - An `identification.source` of `hive.system_nodes`, padded or not, answers `INVALID_REQUEST`
     before anything changes, a merge's included (FINDINGS A-386): the seed's source is the
     seeded system ILKs' alone, and a record under it reads as one (§2.2), which a delete, a
     restore, a purge and its tenant's purge refuse. The detail names the field, never the value.
   - An `identification.email` that a Digital Executive holds, as its `email` channel or its
     vouched email, answers `ADDRESS_TAKEN` in any tenant, the ED's own included, in any letter
     case, for a temporary and for a new ILK alike; a marked ED's answers `ILK_DELETED`
     (`check_email_not_an_eds`, FINDINGS A-376). The detail names the form, never the address,
     and nothing merges into the ED (§2.10). A person's email is unique within its tenant only.
   - An `identification.email` another person of the same tenant already holds triggers a merge
     (§2.7). A `claimed_email` never does: the registration completes, with the same answer
     whether or not someone holds that email, an ED included.

**Fluxbee Cloud's `register_human`** (`handle_register_human` in `nodes/sy/cloud/src/main.rs`)
runs the same steps without a conversation:

1. SY.cloud provisions the person's `cloud` channel (the email) in the installation-wide scope,
   charged to the requesting tenant (`provision_ilk_in_scope`). One email is one account.
   - **A Digital Executive's email is refused first** (`check_email_not_an_eds`, FINDINGS A-378):
     the mailbox is read by the ED's conscious, where Cloud's proof code would go. An ED that
     holds it, as its `email` channel or its vouched email, in any tenant and any letter case,
     answers `ADDRESS_TAKEN`, whose detail names the form, never the address; a marked ED,
     `ILK_DELETED` until it is purged. A signup that already holds the key is not answered either.
     Nothing is made, and SY.cloud gives Cloud the code (`provision_error_reply`), with no
     handoff to the frontdesk. A person's vouched email, in any tenant, is no ED's: it signs up.
2. A complete account that already holds the email answers `existing: true`, and nothing is
   created (`existing_account_reply`).
3. A temporary from an abandoned signup in another tenant is charged to the requesting tenant,
   with a history row (`provision_temporary_ilk`, `TenantChange`).
4. SY.cloud unicasts the handoff to `SY.frontdesk.gov@motherbee` (`DEFAULT_FRONTDESK_TARGET` in
   `nodes/sy/common/src/frontdesk_contract.rs`) and relays its structured verdict.

A `cloud` channel held by a node answers `CLOUD_CHANNEL_RESERVED`. An email the scope migration
left ambiguous answers `ACCOUNT_AMBIGUOUS` (`ambiguous_account_emails`, `report_account_scopes`).

### 2.7 Merge by email

Only an email the channel vouches for joins two ILKs, and only within one tenant
([control-path hardening](../control-path-hardening-v1.md) §7, A-42).

- **Vouched or claimed.** A vouched email is `identification.email`: the IO node's handoff
  (io.api, whose integrator holds the bearer; SY.cloud, for the login Fluxbee Cloud
  authenticated). An email a person typed is `identification.claimed_email`. A claim is stored and
  shown, never indexed, looked up or merged: a typed email can neither take over a registered
  person nor reserve an address for a later merge. If the claimant is the same person, joining
  the two ILKs is the operator's explicit step; SY.admin has no merge action yet.
- **`ILK_REGISTER` with a known email** (`merge_registration`): when another active `human` ILK
  of the same tenant holds the email, the temporary being registered merges into it. An ED's
  email never gets here: the registration is refused first (`ADDRESS_TAKEN`, §2.6). Conditions:
  - the request says `human`;
  - the source is `temporary` and charged to the same tenant;
  - the holder is `human`.

  The holder only gains the identification fields it had empty (`fill_missing_identification`).
  Any other case answers `DUPLICATE_EMAIL` and changes nothing. The answer carries
  `merged: true` and `merged_from_ilk_id`.
- **`ILK_ADD_CHANNEL` with `merge_from_ilk_id`** (`add_channel`): the same merge, asked
  explicitly by an IO node or the frontdesk. A tenant's IO node cannot merge away a temporary
  that holds a `cloud` channel (`CLOUD_CHANNEL_RESERVED`).
- **What a merge does** (`merge_temporary_ilk`):
  - The source's channels move to the target, and their lookups follow.
  - The source stays as an alias of the target for `identity.merge_alias_ttl_secs` (default
    3600 s, `DEFAULT_MERGE_ALIAS_TTL_SECS`).
  - Every 30 s the alias GC (`run_alias_gc`) drops expired aliases and marks their source
    deleted, if it is still temporary (`gc_expired_aliases`).
- `check_merge_source` refuses a source and a target charged to different tenants
  (`ILK_TENANT_MISMATCH`). Across tenants nothing joins: the same person in two tenants stays two
  ILKs.
- An alias resolves in reads (`get_ilk_payload` answers `alias_resolved`) and in the router,
  which rewrites a message's `src_ilk` to the canonical ILK (`apply_identity_pre_resolve`).
- A source is no identity of its own while its alias lasts: `ILK_LIST` leaves it out, the marked
  ones asked for too, and so does SY.cloud's `list_ilks`, which reads the SHM's alias region
  (`list_ilk_aliases_from_hive_id`; FINDINGS A-507).

### 2.8 Delete, restore, purge

Delete is a reversible mark. Purge is a separate, final step.

**`ILK_DELETE`** (`delete_ilk`): marks the ILK (`deleted_at_ms`, reason `direct`).

- `reason: "node_retired"` marks it `node_retired` instead: the orchestrator's retire mode, for the
  ILK of a node it took down ([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md)
  §9). Only a `SY.orchestrator@<hive>` may name `reason` (`authorize_delete_reason`), and only with
  that value (`delete_ilk`); anything else answers `INVALID_REQUEST`. `ILK_RESTORE` and `ILK_PURGE`
  take no reason. The mark is the same as any other: the ILK keeps holding its node's name, and the
  mark replicates as an `IlkUpsert`. No replica changes it: a replica publishes its hive's system
  ILKs alone (§5.4, FINDINGS A-384, A-385).

- The ILK leaves the lookup and the SHM at once (`mark_ilk_unchecked`; `sync_identity_shm_mappings`
  skips marked ILKs).
- Its rows stay, so its keys stay reserved. A channel answers `ILK_DELETED` on provision and add;
  a `node_name` or email answers it on register.
- An ILK already marked answers `ok` with `already_deleted: true`.
- System ILKs answer `SYSTEM_ILK_PROTECTED`.

**`ILK_RESTORE`** (`restore_ilk`): removes the mark.

- A person comes back even while their tenant is marked. Any other ILK waits for its tenant
  (`TENANT_DELETED`).
- **A Digital Executive's addresses are checked first**, as its birth and its IOs' adds check them
  (`check_ilk_restorable`, `check_address_free`, FINDINGS A-377): its email and each of its
  channels must be its alone in the installation, in every form an address takes (§2.10). One
  that another ILK of any tenant holds answers `ADDRESS_TAKEN`, whose detail names the form,
  never the address; one that another marked ILK keeps, `ILK_DELETED`. The ED stays marked.
- A key an active ILK holds now answers `ILK_KEY_CONFLICT` (`check_ilk_restorable`). A person's
  email counts only within its tenant.
- A restored person whose `cloud` channel stayed in an old scope moves it to the
  installation-wide scope when that key is free (`move_account_to_installation_scope`).
- System ILKs answer `SYSTEM_ILK_PROTECTED`, a retired one included (§2.9).

**`ILK_PURGE`** (`purge_ilk`): only a marked ILK (`ILK_NOT_DELETED` otherwise). It removes the
ILK, its lookups and every alias that names it (`remove_ilk_physically`), and, from 0.1.184, a
person's documents from the people folder (§2.10, `ILK_SET_DOCUMENT`'s file; FINDINGS A-425).
Public pages of the
ILK's node never refuse it (FINDINGS A-242): they stay up until they expire, and SY.admin's ok
answer names them (`pages_left_up`; SY.admin reads the ILK's node with `ILK_GET` before the purge
while some page is up, [SY.admin](../nodes/sy-admin.md#publications-and-the-audit-log)). A system
ILK only once it is retired, and only from SY.admin (§2.9).

All three take two optional guards (`IlkDeleteRequest`, `check_ilk_tenant_scope`):

- `tenant_id`: the ILK must be charged there (`ILK_TENANT_MISMATCH`);
- `ilk_type`: the ILK must be that type (`ILK_TYPE_MISMATCH`).

Every lifecycle op validates before it changes anything. `run_lifecycle_op` snapshots the
store, writes the changes in one database transaction (`persist_lifecycle_in_db`), and restores
the snapshot on any error.

### 2.9 Retired system ILKs

A system ILK names a node, and what a node did names its ILK: it is never deleted on its own
(FINDINGS A-191, the operator's call of 2026-11-11). Once its node is gone it is **retired**: marked
as a delete marks (§2.8), with a reason that starts with `retired:` (`RETIRED_REASON_PREFIX`). It
leaves every lookup and the SHM, its row stays, and its node name stays reserved.

- **A node the release no longer runs on a hive** (`retire_dropped_system_ilks`, reason
  `retired: node`): at each start, after the seed, SY.identity marks each system ILK seeded for its
  own hive (`seeded_system_node`: its `identification.hive_id` and the hive of its node name are
  that hive, its id the name's deterministic one) whose `system_node` the release's list for that hive
  (`system_nodes_for_hive`, by the hive's role alone) no longer names. A list that is empty or lacks
  SY.identity retires nothing, with a warning. The primary writes the marks to its database; a
  replica publishes them with its hive's other system ILKs, and the primary takes them (§5.4).
  SY.policy's, which 0.1.79 dropped, are the first.
- **A removed hive** (`ILK_RETIRE_HIVE {hive_id}`, `retire_hive_system_ilks`, reason
  `retired: hive`): SY.admin sends it after a successful `remove_hive`, and for its
  `retire_hive_ilks`, which refuses the motherbee and a hive the registry still lists. SY.identity
  takes it from `SY.admin@motherbee` alone, on the primary, refuses its own hive
  (`HIVE_NOT_REMOVED`), and marks each well-known system ILK whose `identification.hive_id` and node
  name are that hive's. It answers `{hive_id, count, ilk_ids, already_retired}`: the ILKs it
  marked now, and how many were marked before. The removed hive's own SY.identity, still up after
  the removal, cannot take the marks off: the primary drops every publish of a hive the registry no
  longer lists (`replica_system_ilks_to_take`, §5.4).
- **Only the seed un-marks one:** a release that runs the node again, or the hive joined again
  under the same name, whose replica seeds its ILKs at its start and after every delta of the
  primary's (`apply_primary_delta`), then publishes them, which the primary takes once the
  registry lists the hive again. `ILK_DELETE` and `ILK_RESTORE` refuse a system ILK.
- **Only the operator purges one, and only a retired one** (`check_ilk_purgeable`,
  `refuse_system_ilk_purge`): `ILK_PURGE` from SY.admin; an orchestrator's purge of a system ILK,
  of its own hive or not, and the purge of an unmarked system ILK or of one marked for another
  reason answer `SYSTEM_ILK_PROTECTED`. The operator purges one that made no history (no LLM usage
  of its node, no message from or to it, no conversation SY.cognition keeps under it); one that
  made history stays retired.
- **The purge reaches every replica:** its `IlkDelete` removes a replica's retired copy, while an
  unmarked system ILK stays protected from any `IlkDelete`. A replica cut off at the purge
  publishes its stale copy in vain (the primary takes no retired system ILK it does not hold, and
  the rest of the frame as ever), and drops it at its next full snapshot.

### 2.10 A Digital Executive's identity

A Digital Executive (ED) is a virtual person; the nodes that make it up name it, and its document
holds what it is inside Fluxbee ([digital-executive-v1-stage-2](../digital-executive-v1-stage-2.md)
§1). Three messages write it, each from exactly `SY.admin@motherbee` (no prefix, no other hive's
SY.admin, never Archi or SY.deploy directly), on the primary. SY.admin's actions
`create_virtual_person`, `set_ilk_works_for` and `set_person_document` send them, for SY.deploy, the
operator and Archi, and `set_person_document`'s settings mode for Fluxbee Cloud too (SY.cloud's
`set_ed_settings`, for an ED of its tenant, checked by SY.admin). Each write is persisted in one transaction (`commit_ilk_changes`), sent to the
replicas as an `IlkUpsert` and applied to the SHM before the answer; the same request again
changes nothing and sends no delta. A refusal's detail names what the request takes, never a value
it sent (FINDINGS A-232). The IOs that work for the ED take its email over and add its other
addresses themselves (`ILK_ADD_CHANNEL`, last below).

**`ILK_CREATE_VIRTUAL {tenant_id, display_name, company_name?, ilk_id?, email?}`**
(`create_virtual_person`):

- A `human`, `complete` ILK with the `virtual` flag (`ILK_FLAG_VIRTUAL` in the SHM), charged to an
  active tenant that is not the root one, born with its names (128 bytes each at most) and no
  channel but its email. No merge joins it, in or out (`ILK_VIRTUAL`).
- **`email`** is the email that identifies the ED
  ([digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.1). SY.deploy always sends
  it; the verb keeps it optional.
  - Trimmed and lowercased, it must be one address: a local part, one `@` and a domain with a dot
    inside it, no spaces or control characters, at most 256 bytes (`identifying_email`);
    `INVALID_REQUEST` otherwise.
  - It is the ED's alone in the installation (`check_address_free`). `ADDRESS_TAKEN` when any
    other ILK holds it, in any letter case: as an ED's address (the key in the installation-wide
    scope), as a Fluxbee Cloud login (the `cloud` channel there), as a vouched email
    (`identification.email`) in any tenant, or as an `email` channel in any tenant's scope. The
    detail names the form, never the address. A marked ILK that holds it keeps it reserved until
    it is purged (`ILK_DELETED`).
  - It is kept twice: as the ED's `identification.email`; and as its `email` channel in the
    installation-wide scope, enabled, owned by no IO until the IO that works for it takes it over
    (below). The channel's id is the one an IO derives for it:
    `stable_ich_id("email", email, <the root tenant's id>)`.
  - It stays the ED's alone (FINDINGS A-376..A-378, A-383): neither a Fluxbee Cloud signup, nor a
    person's registration in any tenant, nor an `ILK_ADD_CHANNEL` that gives a person an `email`
    channel or a Fluxbee Cloud login takes it (`ADDRESS_TAKEN`, §2.6), so nothing merges into the
    ED; a person holding it (data from before these checks) is not restored (`ILK_KEY_CONFLICT`);
    and the ED comes back from a mark only while no other ILK holds one of its addresses (§2.8). A
    marked ED keeps them reserved (`ILK_DELETED`) until it is purged.
- With `ilk_id` (`ilk:<uuid>`, canonical) it is born with that id, and the call is idempotent: an
  active virtual person with that id, of the same tenant, with the same names (trimmed, a blank
  company being none) and the same email (none being the same as none) answers the same and
  changes nothing. Any other holder of the id answers `ILK_ID_TAKEN`: a virtual person of another
  tenant, with other names or another email, a person who is not virtual, a node, a system ILK, a
  marked ILK, or an id an alias of a merge still names.
- Answers `{ilk_id, tenant_id, virtual: true}`, with `email` when one was given.

**`ILK_SET_WORKS_FOR {ilk_id, works_for, work_role, change_reason?}`** (`set_ilk_works_for`):

- Whom a node's ILK works for, and its role. `works_for` and `work_role` are always named: an
  `ilk:<uuid>` and `conscious`, `channel`, `agent`, `connector` (an IO to an external system) or
  `capability` (a capability's entry WF) set it, two nulls clear it. `null` and `capability` make
  the ILK a capability of every ED of its tenant
  ([digital-executive-v1-stage-3](../digital-executive-v1-stage-3.md) §2): the one role that names
  no person. A request that leaves either out is refused (`INVALID_REQUEST`), so nothing clears a
  relation by omission.
- The ILK is an active `agent`, a node's (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`). The person is an
  active `human`, real or virtual (`PERSON_NOT_FOUND`, `INVALID_ILK_TYPE`), of the ILK's own tenant
  (`TENANT_MISMATCH`). A person without a role, a role without a person (but `capability`) and an
  unknown role are `INVALID_REQUEST`.
- `change_reason` goes to the log with the change (`identity set whom an ILK works for`).
- Answers `{ilk_id, works_for, work_role}`. The SHM entry gets the person's 16 bytes and the role's
  byte, all zeros and the role's byte for a capability of every ED
  (`apply_work_relation_to_ilk_entry`, §6).
- No replica changes it: a replica publishes its hive's system ILKs alone (§5.4).

**`ILK_SET_DOCUMENT {ilk_id, document}`, `{ilk_id, settings}` or `{ilk_id, capability}`**
(`prepare_person_document`, `commit_person_document`): a person's document, whole, or only its
settings; or a capability's door's:

- Exactly one of `document`, `settings` and `capability` (a `null` one is absent); anything else,
  or another field, `INVALID_REQUEST`.
- A person's two modes: the ILK is an active `human`, real or virtual (`ILK_NOT_FOUND`,
  `INVALID_ILK_TYPE`).
- **A capability's door's document** (`capability`, `docs/digital-executive-v1-layer-3.md` §14
  step 4; SY.admin's `set_capability_document`, which only SY.deploy calls): the ILK is an active
  `agent` whose `work_role` is `capability` (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`). The document
  (`check_capability_document`, each refusal `INVALID_REQUEST`) has exactly the keys `schema` (1),
  `capability` and `version` (its package's id and version, each 1 to 64 of `[a-z0-9._-]`) and
  `responsibilities`: at most 16, each exactly `{id, text, limits}`, checked as a position's
  responsibility (§2.11: its id of the structure's form, unique in the document, its text at most
  2048 bytes, its limits at most 2048 or `""`, each kept trimmed); at most 64 KiB in its canonical
  bytes. Its file is `capability-<uuid>_<hash16>.json`, beside the people's, written, kept and
  purged as a person's; its record, its SHM entry and the replicas take it as a person's. Only
  the ED the capability works for reads it, from its file by the SHM's hash: `ILK_GET` names its
  hash alone.
- The document (`check_person_document`, each refusal `INVALID_REQUEST`): a JSON object, with
  `"schema": 1`; top-level keys only from `schema`, `display_name`, `company_name`, `short_id`,
  `personality`, `position`, `reports_to`, `responsibilities` and `public` (layer 2,
  the profile's room and layer 1's); its `personality.timezone`, when it names one, a zone as the
  IANA database spells it (`EdZone::is_iana_name`: `Europe/Madrid`, `UTC`, an old name kept as a
  link such as `America/Buenos_Aires`; its case, no white space around it); at most 64 KiB in its
  canonical bytes.
- **The settings** (`document_with_settings`, `docs/digital-executive-v1-cloud-asks.md` §1.4): an
  object of at least one of `timezone`, `country_code`, `region_code`, `primary_language` (each at
  most 64 bytes) and `deals_with` (what an ED deals with, at most 1,024), nothing else, each text,
  not empty, with no control character; a `null` removes `region_code` and `deals_with`. They are
  written into the `personality` of the document the
  person holds, every other field as it was; the result is checked as a whole document. A person
  with no document yet, or whose document has no `personality`, has none to change
  (`INVALID_REQUEST`). Identity takes one message at a time, so two edits never lose each other.
- **Its canonical bytes:** serde_json's compact serialization (`to_vec`) of the document with every
  object's keys sorted by their bytes, at every depth (`canonical_json`, which keeps the order
  whether or not serde_json's `preserve_order` feature is on). Its `document_hash` is their
  SHA-256, 64 lowercase hex; the same document with its keys in another order is the same version.
- **The record** keeps the document and the hash (`identity_ilks.document` JSONB, `document_hash`
  TEXT); **the SHM entry** the hash's first 8 bytes, all zeros for none
  (`apply_document_hash_to_ilk_entry`). After a restart the document comes back from Postgres's
  JSONB, which keeps its values but not their spelling: the hash stays the record's, never
  computed again from what the database returns.
- **The file:** `<blob_root>/people/person-<uuid>_<hash16>.json` (the uuid without `ilk:`, the
  hash's 16-hex prefix), exactly the canonical bytes. The blob root is `hive.yaml`'s `blob.path`,
  `/var/lib/fluxbee/blob` when absent (`configured_blob_root`, as the orchestrator and SY.admin read
  it). The primary writes it before the record changes, as a temp file in the blob root, synced,
  mode 0644, renamed in whole into `people/`, which it creates when missing
  (`write_person_document_file`): the record never names a missing file, and a file that cannot be
  written answers `DOCUMENT_WRITE_FAILED` and changes nothing. Each person keeps its newest three
  files, by modification time, the current one always (`prune_person_documents`); nothing else in
  the folder is touched. A purge, the ILK's or its tenant's, removes every file of the people it
  purged once the database holds it, from 0.1.184 (`remove_people_documents`, FINDINGS A-425): the
  purge stands if one cannot be removed, which a WARN names for the operator. Replicas never write files: the orchestrator's Syncthing folder
  `fluxbee-dist-people` carries the folder to the workers, and on another hive the SHM may name a
  file that has not arrived yet (A-338).
- The same document again is no new version; its file is written again only when it is missing.
- Answers `{ilk_id, document_hash, file}`. `ILK_GET` returns a person's document and its hash
  with the record; of an `agent` ILK, whose only document is a capability's door's, the hash
  alone, the door marked or its relation cleared too (`get_ilk_payload`, as of a legal entity,
  §2.11). An `ILK_LIST` row carries `document_hash` only, for an ILK that has one.
- No replica changes it: a replica publishes its hive's system ILKs alone (§5.4).

**`ILK_ADD_CHANNEL` to a virtual person** (`add_virtual_channel`,
[digital-executive-v1-stage-4](../digital-executive-v1-stage-4.md) §1.2): an address an IO carries
for its ED. A request with `merge_from_ilk_id` is a merge, refused as before (`ILK_VIRTUAL`). Each
refusal comes before anything changes:

- The caller is one of the ED's channel IOs: its own ILK, found by the router-stamped
  `src_l2_name` as its `identification.node_name`, works for the ED with the role `channel`. Any
  other caller answers `NOT_ITS_CHANNEL`, the frontdesk and the Cloud relay included: an ED takes
  no channel in a tenant's scope.
- The scope is the installation-wide one, which a request that names none means; another answers
  `INVALID_SCOPE`. A `cloud` channel answers `CLOUD_CHANNEL_RESERVED`: an ED holds no Fluxbee Cloud
  account.
- The address is the ED's alone, as its identifying email is (`ADDRESS_TAKEN`, `ILK_DELETED`).
- **The key the ED already holds** (its identifying email, or the IO's own call again) is taken
  over: its owner becomes the caller and its id the request's (`ICH_ID_CONFLICT` for an id another
  channel holds), and it stays enabled or not as it was. No second record is made. From then on
  its owner switches it with `ICH_SET_ENABLED`.
- **Another address**, of any type, is a new channel in the installation-wide scope, owned by the
  caller and disabled until its IO enables it, as every channel added is.
- Answers `{ilk_id, ich_id, owner_l2_name, enabled, change_reason}`, the record's values.
- Persisting a taken-over channel whose id changed removes its row under the old id first
  (`upsert_ilk_rows`), which the key's unique index would otherwise refuse.

### 2.11 A tenant's legal entity

The operational part of the company a tenant is ([layer 3](../digital-executive-v1-layer-3.md)
§3, §4, §14 step 1): its name and its structure, the positions its needs create, filled or not.
Fluxbee Cloud is its master and writes it through SY.admin, which stamps the tenant Cloud claims;
the operator and Archi only read it. There is no relation between a person and the legal entity
outside its structure.

- **The ILK:** type `legal_entity`, `complete`, charged to its tenant, its id fixed by the tenant
  (`fluxbee_sdk::legal_entity_ilk_id`), so a second naming renames it and never makes another. Its
  `identification` holds its `display_name`, its name, which the SHM shows. It has no channel and
  never writes. It is neither deleted nor restored on its own (`check_ilk_markable`:
  `INVALID_ILK_TYPE`); a tenant's purge removes it with its file, and it counts as none of the
  tenant's people or nodes (§3.6).
- **Its document, the structure:** `{"schema": 1, "name": …, "positions": [...]}`, the positions
  sorted by id, at most 1 MiB in its canonical bytes (`LEGAL_ENTITY_DOCUMENT_MAX_BYTES`). Its file
  in the people folder is `legal-<uuid>_<hash16>.json`, beside the people's, kept the same way
  (the newest three, written whole, synced by Syncthing; §2.10). A position:

  ```json
  {"id": "sales-assistant", "name": "Sales assistant", "reports_to": "sales-manager",
   "holder": {"ilk": "ilk:…", "contact_channels": ["email"]},
   "responsibilities": [{"id": "sales", "text": "Sales: clients, quotes and orders",
                         "limits": "Discounts up to 5%", "approver": null}]}
  ```

  Ids are Cloud's own, 1 to 64 lower case letters, digits and hyphens; `reports_to` and `holder`
  are always named, `null` for a top and for a vacant position; `approver` is a position, `null`
  for the one above; `contact_channels` some of `email` and `phone`. Names are at most 128 bytes,
  a responsibility's text and limits at most 2048, texts trimmed.
- **`LEGAL_ENTITY_SET {tenant_id, name}`** (`prepare_legal_entity_name`): creates the legal entity
  with an empty structure, or renames it. The tenant is known, not marked, not the root one.
  Answers `{legal_entity, tenant_id, name, created, document_hash}`.
- **`LEGAL_ENTITY_SET_POSITION {tenant_id, position}`** (`prepare_position_write`): one position,
  whole, created or replaced by its id. Identity applies it to the structure and checks the whole
  (`structure_failures`); a refusal names every rule it breaks, `CODE: detail`, and the first
  rule's code is the answer's:
  - `INVALID_POSITION`: a field missing, unknown or out of its form;
  - `REPORTS_TO_UNKNOWN`, `APPROVER_UNKNOWN`: a position named that does not exist;
  - `REPORTS_IN_A_CYCLE`: a position that would answer to itself;
  - `RESPONSIBILITY_ID_TAKEN`: a responsibility id another responsibility has;
  - `HOLDER_NOT_A_MEMBER`: the written position's holder is no member: an active registered person
    of the tenant, a human with an email or an ED, never an agent, a contact or another tenant's
    (`is_structure_member`);
  - `ED_WITHOUT_BOSS`: an ED with no position held by a member above it, the written position's,
    or one that had one before the change (`eds_without_boss`);
  - `LEGAL_ENTITY_TOO_LARGE`: the whole past 1 MiB.

  Answers `{legal_entity, position, created, document_hash}`.
- **`LEGAL_ENTITY_REMOVE_POSITION {tenant_id, id}`** (`prepare_position_removal`):
  `POSITION_NOT_FOUND`; `POSITION_HAS_REPORTS` while another position reports to it or one of its
  responsibilities names it as approver, which are moved first.
- **A holder who is gone** (marked, purged, merged into another, charged elsewhere) reads as
  nobody: nothing refuses an ED's removal or a person's deletion, the position reads vacant, and a
  write of another position does not count it. Written again, the gone holder is refused.
- **`LEGAL_ENTITY_GET {tenant_id, limit?, cursor?}`** (`legal_entity_page`): always in pages of at
  most `LIST_PAGE_MAX_BYTES` of positions, by id, with `next_cursor` while positions follow and
  `total`; a position whose holder is gone reads `"holder": null, "holder_gone": "ilk:…"`.
  `document_hash` names the version a page is of. `ILK_GET` of the legal entity names its
  `document_hash` and leaves its document out, which may pass a frame.
- **`ILK_UPDATE_PERSON {tenant_id, ilk_id, display_name?, phones?, emails?}`** (`update_person`):
  a person's informative data, any of them, each list whole (at most 5, `[]` removes them all),
  all checked before anything changes. The person is an active human of the claimed tenant
  (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`, `ILK_TENANT_MISMATCH`), registered, never an ED, whose
  name, surname and email are born once (`PERSON_IS_AN_ED`). A phone is a channel `phone` of the
  tenant's scope; another person's of the tenant answers `ADDRESS_TAKEN`.
  - **The other emails** (FINDINGS A-503) are channels `email` of the tenant's scope, where the
    provision's third step finds them, so a mail from one reaches the tenant's nodes as the person.
    Never the account's email, the `cloud` login or the vouched one (`INVALID_REQUEST`): it is the
    key of the person's account and never changes. `ADDRESS_TAKEN` for what an earlier step of the
    provision finds first (an ED's address, another person's login, a pending signup's included),
    another person's vouched email of the tenant, or the key another person holds; `ILK_DELETED`
    while a marked ILK keeps it. A temporary person of the tenant who holds the key (a contact who
    wrote first) merges into the person, as a registration merges one, and stays an alias.
  - Answers `{ilk_id, display_name, phones, emails}`, and `merged_from` when a contact merged.
  - A channel the person no longer holds leaves no row in the database (FINDINGS A-505): before
    0.1.217 a removed phone came back at SY.identity's next start.

---

## 3. Tenant

### 3.1 What a tenant is

A tenant is a cost center. It records who pays for what a node spends; it is not a company and
not a permission boundary. Reads by id are not tenant-filtered for Cloud
(`enforce_cloud_relay_content`: `get_ilk` has no tenant rule), and a person is charged to another
tenant explicitly (§3.5). What a tenant gates is spending: its status decides whether its nodes
get secrets and start (§3.4). LLM usage is recorded per tenant (`llm_usage`, `docs/reference/storage.md`).

### 3.2 The record

`TenantRecord`: `tenant_id`, `name`, `domain`, `status`, `settings`, `sponsor_tenant_id`,
`deleted_at_ms`.

- **Status:** `pending`, `active` or `suspended`. `create_tenant` and `update_tenant` refuse any
  other value with `INVALID_REQUEST`.
- **Default status:** `TNT_CREATE` without a status creates `pending`. SY.cloud sends `active`
  unless Cloud asks otherwise (`translate_cloud_op`, `create_tenant`).
- **Create is idempotent** (`create_tenant`, `find_tenant_by_hint`): a tenant with the same
  domain, then the same name (trimmed, lowercased), is returned with `created: false` and
  `matched_by`. A marked one answers `TENANT_DELETED`.
- **Update** (`update_tenant`) refuses a name or domain another tenant holds, marked or not
  (`TENANT_NAME_TAKEN`, `TENANT_DOMAIN_TAKEN`). Every field is checked before anything changes.
- **Tenants become active** through create or `update_tenant`; there is no separate approval
  (`TNT_APPROVE`, which no node sent, was removed in 0.1.128, FINDINGS A-218).
- `settings.max_ilks` is copied into the SHM tenant entry (`tenant_entry_from_record`). Nothing in
  SY.identity enforces it.

### 3.3 The root tenant

- Fixed id `tnt:00000000-0000-0000-0000-000000000001`, name `fluxbee`
  (`DEFAULT_ROOT_TENANT_ID`, `DEFAULT_DEFAULT_TENANT_NAME`).
- SY.identity rewrites it at every boot: active, no domain, no settings, no sponsor
  (`ensure_default_root_tenant`).
- `TNT_UPDATE`, `TNT_DELETE`, `TNT_RESTORE` and `TNT_PURGE` on it answer `TENANT_ROOT_PROTECTED`
  (`update_tenant`, `tenant_record_for_lifecycle`).
- No person registers into it (§2.6). `ILK_SET_TENANT` cannot target it (`TENANT_ROOT_PROTECTED`).
- **Only the core runs there:** the `SY.*` and `RT.*` names. The orchestrator refuses any other
  node in the root tenant with `TENANT_ROOT_NOT_ALLOWED` (`genesis_refusal`, `is_core_node` in
  `src/bin/sy_orchestrator.rs`).
- SY.vault treats it as always active (`ensure_tenant_active`).

### 3.4 What a tenant that is not active cannot do

"Not active" is pending, suspended, or marked deleted. A marked tenant is left out of the SHM
(`sync_identity_shm_mappings`).

- **No secrets.** SY.vault hands out a secret only while its tenant is active in the identity SHM
  (`ensure_tenant_active`, `tenant_check` in `src/bin/sy_vault.rs`):
  - pending or suspended: `UNAUTHORIZED`;
  - not in the SHM (deleted, or identity not loaded yet): `IDENTITY_UNAVAILABLE`, which is
    retryable.
- **No new nodes.** The orchestrator refuses `run_node`, start and restart with
  `TENANT_NOT_ACTIVE` (`tenant_gate`, `tenant_gate_refusal`). The boot and periodic relaunches
  skip the tenant's nodes.
  - When the hive cannot read the status (identity not up, tenant not synced), the launch goes on
    and the orchestrator logs it.
  - A node that already runs is not stopped.
- **No registrations.** `ILK_REGISTER` answers `TENANT_PENDING`, `TENANT_SUSPENDED` or
  `TENANT_DELETED` (§2.6).
- **No new charges.** `ILK_SET_TENANT` refuses a target that is not active (`TENANT_NOT_ACTIVE`)
  or is marked (`TENANT_DELETED`).

### 3.5 Charging a person to another tenant: `ILK_SET_TENANT`

`set_ilk_tenant` in `src/bin/sy_identity.rs`. It runs on the primary; the callers are `SY.admin@`
and `SY.architect@` of the same hive, and Cloud through SY.admin.

- Only an unmarked `human` ILK moves (`ILK_TYPE_MISMATCH` otherwise). A node is born and dies
  in its tenant.
- **The target** must exist, be active, not be marked, and not be the root tenant.
- **A temporary** moves only out of a marked tenant (`INVALID_TENANT_TRANSITION`). That is how a
  marked tenant is emptied before its purge.
- **An email** another ILK holds in the target, marked or not, refuses the move
  (`DUPLICATE_EMAIL`).
- **Channels keep their scope.** No lookup key moves.
- **History:** one row in `identity_ilk_tenant_history` (ILK, from, to, `changed_by`), in the
  same transaction (`commit_ilk_changes_with_history`). `changed_by` is the router-stamped caller,
  plus `for <on_behalf_of>` when SY.admin relays one.
- Already charged there: `changed: false`, and nothing is written.

### 3.6 Delete, restore, purge of a tenant

**`TNT_DELETE`** (`delete_tenant`) marks the tenant. It marks no ILK.

- Refused while it sponsors unmarked tenants (`TENANT_HAS_CHILDREN`).
- Refused while node identities remain in it (`TENANT_HAS_NODES`, from `tenant_node_ilks`: system
  ILKs or any ILK with a `node_name`).
- Its people stay usable and can be charged elsewhere. The answer counts them
  (`people_charged`).
- Repeating it answers `already_deleted: true`.

**`TNT_RESTORE`** (`restore_tenant`) removes the mark. Its sponsor must not be marked
(`TENANT_DELETED`). Nobody in it was touched, so it comes back as it was.

**`TNT_PURGE`** (`purge_tenant`) is final, and only for a marked tenant (`TENANT_NOT_DELETED`).
It is refused while:

- it sponsors any tenant, marked or not (`TENANT_HAS_CHILDREN`);
- node identities remain (`TENANT_HAS_NODES`);
- people are charged to it (`TENANT_HAS_PEOPLE`, the first 20 listed). People are charged
  elsewhere first, never removed with it. A temporary merged into another ILK does not count
  (`tenant_people` skips aliases);
- SY.vault holds secrets of the tenant (`TENANT_HAS_SECRETS`). SY.admin checks this before it
  forwards the purge, and refuses when the vault cannot be listed (`VAULT_CHECK_FAILED`,
  `purge_tenant_vault_block` in `src/bin/sy_admin.rs`).

Public pages of the tenant never refuse it (FINDINGS A-242): they stay up until they expire,
and SY.admin's ok answer names those up, the pages whose ledger row names the tenant (its
publisher's when it published), in `pages_left_up`. `POST /artifacts/unpublish` takes one down
sooner.

When it goes through, it removes every ILK charged to the tenant (people already marked on their
own included), and drops the channels other ILKs still hold in its scope
(`drop_channels_in_scope`, `dropped_channels` in the answer).

### 3.7 Sponsor

- One optional sponsor per tenant (`sponsor_tenant_id`).
- `validate_sponsor_assignment` refuses itself and cycles (`INVALID_SPONSOR_RELATION`), and an
  unknown sponsor (`INVALID_SPONSOR_TENANT`). A marked sponsor answers `TENANT_DELETED`.
- `TNT_SET_SPONSOR` sets or clears it (`null` clears); `TNT_UPDATE` takes it too.
- SY.identity uses it for counts (`child_count`, `is_sponsor`) and for the delete and purge
  guards. SY.vault and SY.orchestrator do not read it.

---

## 4. An agent's definition

An `agent` ILK may carry a cognitive definition: hashes of assets, not the assets.

**`ILK_SET_DEFINITION`** (`set_ilk_definition`, `normalize_agent_definition`):

- Only on an unmarked `agent` ILK (`INVALID_ILK_TYPE`, `ILK_NOT_FOUND`).
- `definition` takes four keys only; any other answers `INVALID_DEFINITION`:
  - `role_hash`: one hash, optional;
  - `skill_hashes`: at most 16 (`IDENTITY_DEFINITION_MAX_SKILLS`);
  - `handbook_hashes`: at most 8 (`IDENTITY_DEFINITION_MAX_HANDBOOKS`);
  - `personality_hash`: one hash, optional.
- Each hash is 64 hex characters, stored lowercase (`INVALID_DEFINITION_HASH`). Too many
  answers `DEFINITION_TOO_LARGE`.
- A definition with nothing in it clears the definition (`{}`).
- Callers: `SY.admin@` and `SY.architect@` of the same hive, and `SY.identity@<hive>` itself.
- The operator's route: `POST /hives/{hive}/identity/ilks/{ilk_id}/definition`.
- SY.identity never checks that an asset exists.

**Where the hashes go:**

- The SHM `IlkEntry` carries `role_hash`, `skill_hashes` with `skill_count`, `handbook_hashes`
  with `handbook_count`, and `personality_hash` (`apply_definition_to_ilk_entry`).
- The router exposes them to OPA under `data.identity[<ilk>]` (`inject_identity_data`).

**The assets** are JSON files named by their hash, in `blob://agent-assets/<hash>.json`:

- SY.architect writes, lists, reads and deletes them (its tools and `/api/agent-assets` in
  `src/bin/sy_architect.rs`). Writing one never applies it to an ILK.
- ai.generic finds its ILK in the identity SHM by its node name
  (`find_ilk_by_handler_node_from_hive_config`). It reads each asset from the local disk:
  `<blob_root>/agent-assets/<hash>.json` (`load_cognitive_asset`,
  `nodes/ai/ai-generic/src/bin/ai_node_runner.rs`).

**On the workers:** since 0.1.81 (FINDINGS A-72) the Syncthing folder `fluxbee-dist-agent-assets`
(send-only on the motherbee, receive-only on every worker) brings `blob/agent-assets` to the
workers, so an agent with a definition runs on a worker too.

---

## 5. Primary and replicas

### 5.1 Roles

`main` reads `hive.yaml`. `role: motherbee` is the primary and requires `hive_id: motherbee`
(`PRIMARY_HIVE_ID`); `role: worker` is a replica and may not use that id. Any other role exits.

### 5.2 The primary's database

- **The URL:** from SY.vault, resource type `postgres` in the root tenant's pool
  (`resolve_database_url`, which waits for the vault up to `VAULT_BOOT_WAIT`, 60 s).
  The secret carries host and credentials. SY.identity adds the database name
  `fluxbee_identity` (`IDENTITY_DB_NAME`) and creates the database if it is missing.
- **The schema** (`ensure_primary_schema`): numbered migrations under a PostgreSQL advisory lock,
  recorded in `identity_schema_migrations`:
  - v1, baseline: `identity_tenants`, `identity_ilks`, `identity_ilk_aliases`, `identity_ichs`;
  - v2: the lifecycle mark;
  - v3: the channel scope and `identity_ilk_tenant_history`;
  - v4: un-marks the people an old tenant delete had marked;
  - v5: drops `identity_vocabulary`, which nothing wrote or read, and `identity_tenants.approved_by`,
    which nothing wrote (FINDINGS A-218). The identity SHM keeps its vocabulary region, empty (§6);
  - v6: `identity_ilks.is_virtual`, the virtual person (a Digital Executive), false for every row;
  - v7: `identity_ilks.works_for` and `work_role`, whom an ILK works for and its role, NULL for
    every row;
  - v8: `identity_ilks.document` (JSONB) and `document_hash` (TEXT), a person's document and its
    hash (§2.10), NULL for every row.
- `identity_ichs.tenant_id` stores the channel's scope; `UNIQUE(channel_type, address,
  tenant_id)` makes the key unique.
- **At boot** the primary loads the whole store from the database
  (`load_identity_store_from_db`), re-seeds the root tenant and the system ILKs, and logs the
  ambiguous account emails (`report_account_scopes`).
- **Without a database** the primary still starts. Every write then answers `DB_NOT_READY`.
- **A new secret:** on a `VAULT_SECRET_CHANGED` for `postgres` from its own hive's SY.vault, the
  primary exits with code 0 and systemd starts it again (`handle_vault_secret_changed`).
- **Every write** goes to the database before the answer: the store is snapshotted, the change is
  written in one transaction, and a database error restores the snapshot and answers the error
  (`commit_ilk_changes`, `run_lifecycle_op`).

### 5.3 Writes go to the primary

`action_requires_primary` lists every write:

- the ILK writes: `ILK_PROVISION`, `ILK_REGISTER`, `ILK_SET_TENANT`, `ILK_ADD_CHANNEL`,
  `ILK_UPDATE`, `ILK_SET_DEFINITION`, and the Digital Executive's `ILK_CREATE_VIRTUAL`,
  `ILK_SET_WORKS_FOR` and `ILK_SET_DOCUMENT` (§2.10), and `ILK_UPDATE_PERSON` (§2.11);
- the legal entity's writes: `LEGAL_ENTITY_SET`, `LEGAL_ENTITY_SET_POSITION`,
  `LEGAL_ENTITY_REMOVE_POSITION` (§2.11);
- the channel switch `ICH_SET_ENABLED`;
- the tenant writes: `TNT_CREATE`, `TNT_UPDATE`, `TNT_SET_SPONSOR`;
- the lifecycle: delete, restore and purge, of ILKs and of tenants, and a removed hive's
  `ILK_RETIRE_HIVE` (§2.9).

A replica answers them with `NOT_PRIMARY`; it does not forward them. The callers target
`SY.identity@motherbee` directly (`IDENTITY_TARGET` in `nodes/io/skeleton/src/inbound.rs`,
`IdentityProvisionConfig` in `nodes/sy/common/src/provision.rs`;
`resolve_identity_primary_hive_id` in the orchestrator). A replica answers the reads
(`ILK_LIST`, `ILK_GET`, `TNT_LIST`, `TNT_GET`, `LEGAL_ENTITY_GET`) from its copy, to its own hive's callers: it takes
no admin request from another hive's SY.admin (F-07). So SY.admin sends every identity action,
reads included, to the primary, whatever hive the path names (`identity_command_hive`, A-143 and
2026-11-07); every replica holds the primary's identities.

### 5.4 Sync on port 9100

TCP, one JSON line per frame, port `identity.sync.port` (default 9100,
`DEFAULT_IDENTITY_SYNC_PORT`). The primary listens on `0.0.0.0:<port>`. A replica connects to
`identity.sync.upstream`, which `add_hive` writes into the worker's `hive.yaml` with
`auth: required` (`src/bin/sy_orchestrator.rs`).

**Primary → replicas:**

- **Full sync:** the whole store in chunks of 256 records, an ILK chunk closing earlier at 4 MiB
  of records (`build_full_sync_chunks`, `IDENTITY_FULL_SYNC_CHUNK_ITEMS`,
  `IDENTITY_FULL_SYNC_CHUNK_BYTES`), so documents of 64 KiB and a legal entity's of 1 MiB never
  pass the line's 16 MiB. A replica takes one at boot (`fetch_full_sync_from_primary`)
  and one at the start of every delta subscription.
- **Deltas** (`IdentityDelta`, tagged by `type` in snake case): `tenant_upsert`, `tenant_delete`,
  `ilk_upsert`, `ilk_delete`, `alias_upsert`, `alias_delete`.
  - Each delta has a sequence number, and the replica acks it.
  - A gap makes the replica drop the stream and resubscribe from a full snapshot
    (`read_delta_stream`).
  - The primary registers every waiting subscriber before it builds a snapshot, so no delta falls
    between the snapshot and the stream.
- **Liveness:** the primary writes a heartbeat after 20 s without a frame
  (`IDENTITY_SYNC_HEARTBEAT_SECS`). A replica that hears nothing for 60 s resubscribes
  (`IDENTITY_SYNC_READ_IDLE_SECS`).
- **Bounds:**
  - 64 concurrent sync connections (`MAX_CONCURRENT_SYNC_CONNS`);
  - 256 subscribers, each with a queue of 1024 (`MAX_DELTA_SUBSCRIBERS`,
    `IDENTITY_SUBSCRIBER_CHANNEL_CAP`); a slow subscriber is dropped and resyncs;
  - 16 MiB per frame (`MAX_SYNC_LINE_BYTES`).

**Replica → primary (publish): its hive's system ILKs alone** (FINDINGS A-385, since 0.1.171). A
replica writes no ILK but its hive's SY nodes' system ILKs, which it seeds (§2.9): every write
answers `NOT_PRIMARY` on a replica (§5.3), so the rest of its store is the primary's, and its echo
of it could only be as new or older. So that is all it sends, and all the primary takes from it.

- **The stream:** the replica opens it with `IDENTITY_DELTA_PUBLISH {hive_id}`, its own hive,
  the one it authenticated as (`AUTH_MISMATCH` otherwise); the primary answers
  `IDENTITY_DELTA_PUBLISH_OK`. Every 30 s (`IDENTITY_PUBLISH_SYSTEM_ILKS_SECS`) the replica sends
  one `IDENTITY_PUBLISH_SYSTEM_ILKS {seq, ilks}` frame, acked as a delta is, and only once it has
  a baseline from the primary (`replica_has_baseline`). The publish task keeps the latest set only,
  so a stream that was down sends the newest set, never a backlog. The primary ends the stream at
  any other frame before its main loop sees it.
- **The frame** (`seeded_system_ilks`): the replica's hive's SY nodes' system ILKs, active and
  retired, each exactly as the seed writes it (`is_seed_record`): type `system`, `complete`, the
  root tenant, the seed's identification (`node_name` `<SY node>@<hive>`, `system_node`,
  `service`, `hive_id`, `source`), its id the node name's deterministic one, no definition,
  channel, `virtual` flag, relation or document, and no mark or a retirement (`retired: node`,
  `retired: hive`). A system ILK of its hive in another shape (a channel another node gave it on
  the primary) stays out, as the primary holds it. Its alias GC stays local: the primary runs its
  own on the same expiry.
- **What the primary takes** (`replica_system_ilks_to_take`). It drops a frame whole when it
  claims the primary's own hive, when its hive is no longer in the motherbee's registry
  (`HiveRegistry::lists`): a removed hive, whose SY.identity can outlive the removal (until the
  hive's cleanup stops it, or, when the cleanup did not reach it, until its sessions end: at once
  when the removal deleted its key, within a recheck when it could not, below; with
  `identity.sync.auth` off, for good) and seeds its hive's system ILKs again after each of the
  primary's deltas, so its frame would take the removal's retire marks off them (§2.9); and when
  any record in it is not one of that hive's system ILKs in the seed's shape, as above: so no
  node's ILK ever comes from a replica, nor one under the seed's source (FINDINGS A-386). The
  registry lists a hive from the moment its join is accepted.
- Of a frame it keeps, the primary takes each record that differs from the one it holds, but one
  whose id it holds as anything other than that hive's system ILK (`is_system_ilk_of_hive`), and
  a retired one it does not hold: a purge the replica missed (§2.9). It removes nothing because of
  a frame. It writes what it takes to its database first (on a failure it takes none, and the
  next frame offers them again), then updates its SHM and broadcasts them to its delta subscribers
  as `IlkUpsert`. So a worker's first frame brings its system ILKs, a release that runs a node
  there no more retires that node's ILK, and a release that runs it again, or the hive joined
  again under its name, takes the mark off (§2.9).
- A replica seeds its hive's system ILKs again after each full snapshot and each delta of the
  primary's, so the ILKs of the SY nodes it runs are never left marked (`apply_primary_delta`). It
  applies the `IlkDelete` of a well-known system ILK only to a copy it holds retired, the
  operator's purge. Every other ILK, a node's mark included, reaches it as the primary's
  `IlkUpsert` and with every full snapshot, and no replica ever changes one.
- **Until 0.1.171** a replica pushed every ILK of its hive (`node_name` ending in `@<hive>`)
  every 30 s (`IDENTITY_PUBLISH_SNAPSHOT`), and its local deltas, and the primary reconciled the
  hive to the snapshot: it took each record, keeping only whom it works for, a document and
  (since 0.1.170, FINDINGS A-384) a node's mark, and removed the hive's ILKs the snapshot lacked.
  A stale snapshot removed a node's ILK registered after it was taken, brought back one the
  primary had purged, and undid the primary's other writes (FINDINGS A-385).
- **Mixed versions apply nothing:** the stream keeps its 0.1.170 name and the frame has a new
  one. A primary of 0.1.171 ends the stream at a 0.1.170 replica's frames
  (`IDENTITY_PUBLISH_SNAPSHOT`, `IDENTITY_DELTA`), before its main loop sees them; it already
  holds that hive's system ILKs. A primary of 0.1.170 (a motherbee rolled back alone) ends it at
  a 0.1.171 replica's frame the same way, applies none, and so removes none of that worker's node
  ILKs; that worker's system ILKs' changes wait until both run one release. Either way each
  frame is refused once (`identity publish reader ended`, `unsupported publish frame operation`),
  every 30 s, and the replica dials again a second later.

**Authentication: a per-hive HMAC.**

- Each hive's key is `/var/lib/fluxbee/identity/keys/<hive>.key` (`KEYS_DIR`, `key_path` in
  `src/mesh_hmac.rs`).
- The handshake is a mutual challenge and response (`server_auth_handshake`,
  `client_auth_handshake`).
- The primary admits only a hive the motherbee's registry lists (FINDINGS A-277, `SyncAdmission`,
  since 0.1.137). Its handshake refuses any other before it looks for a key, with the
  `IDENTITY_AUTH_ERROR` "authentication failed" every refusal gets; only its log says why. It
  checks again when the request arrives: a hive removed since its handshake is served nothing,
  and its connection closes unanswered. A hive's open delta subscription and publish stream end
  when its hive leaves the registry, within one recheck (10 s, `IDENTITY_REGISTRY_RECHECK_SECS`),
  and its reconnects are refused. Until 0.1.137 the key alone was enough, so a removed hive whose
  key the removal could not delete kept reading the store until the orchestrator's next start
  swept the key. A join is listed from its accept, before its bootstrap creates the key, so its
  first handshake passes.
- When the removal deleted the key of a hive its cleanup did not reach, the orchestrator restarts
  sy-identity (`identity_restart`), which ends that hive's sessions at once; the recheck ends them
  when the key could not be deleted. The restart stays needed: the recheck reads the registry,
  not the key, so a session opened with a deleted key would outlive a join of the same hive again
  within one recheck.
- A join under a removed hive's name: since 0.1.139 a fresh join's accept deletes a key that
  survived the removal, and its bootstrap generates a new one, so a removed box still running with
  the old key is never admitted again; an accept that cannot delete it refuses the join,
  `IO_ERROR` (FINDINGS A-301). Before, the join kept the key (`ensure_local_identity_key`) and the
  box was admitted again from the accept. A session that box opened before the accept stays open
  (the recheck reads the registry, which lists the hive again): after a removal whose key could not
  be deleted, add the hive again only after one recheck, 10 s.
- `identity.sync.auth` is fail-closed (`auth_mode_required`). Absent, empty or unknown means
  `required`. Only `disabled`, `off` or `none` turn it off, with a warning; then no handshake names
  a hive, and the registry is checked only on a publish.
- A replica that requires auth and has no key file refuses to start.

---

## 6. The identity SHM

- **Name:** `/jsr-identity-<hive>` (`identity_shm_name`); magic `JSID`, version 7
  (`IDENTITY_MAGIC`, `IDENTITY_VERSION` in `src/shm/mod.rs`).
- **One writer:** the SY.identity of that hive (`IdentityRegionWriter`). The primary writes the
  motherbee's region; each replica writes its own hive's region from what it synced.
- **What it holds** (`sync_identity_shm_mappings`):
  - tenants not marked, with their real status;
  - ILKs not marked, with tenant, type, status, display name, `handler_node`, definition
    hashes, the virtual flag, and whom the ILK works for and its role (`works_for`,
    `work_role`, empty for an ILK that works for nobody; `ILK_SET_WORKS_FOR` sets them, §2.10),
    and a person's, a capability's door's or a legal entity's document's hash prefix
    (`document_hash`, the first 8 bytes of its SHA-256, all zeros for none; `ILK_SET_DOCUMENT` sets
    a person's and a door's, §2.10, and the legal entity's writes its, §2.11);
  - channels with their scope, and the `(type, address, scope)` mappings;
  - aliases;
  - the vocabulary region, which nothing fills: it is always empty, and the layout keeps it.
- **Sizes** (`identity_region_limits`), from `hive.yaml` `identity`:
  - `max_ilks` 8192 (`DEFAULT_IDENTITY_SHM_MAX_ILKS`), `max_tenants` 1024, `max_vocabulary` 4096;
  - `max_ilk_aliases` defaults to `max_ilks`;
  - channels are 4 × `max_ilks`, mappings 2 × channels (`IdentityRegionLimits`);
  - when the limits change, SY.identity creates the region again at its next start, since readers
    lay it out from the limits in its header; limits below what the store holds stop the start
    instead ([shared-memory.md](shared-memory.md) §7).
- **Updates:**
  - each write applies its deltas incrementally (`apply_identity_shm_deltas`); a lifecycle change,
    and on a replica whatever the primary sends, rebuilds the whole region in one write, which clears
    only the slots in use ([sy-identity.md](../nodes/sy-identity.md), FINDINGS A-467);
  - an SHM failure is logged and does not block the answer nor the replication;
  - the heartbeat is refreshed every 5 s. The header `seq` changes on every write; SY.cognition
    uses it to know when its cached agent ILKs are stale (`identity_shm_seq_from_hive_id`).
- **On the motherbee the SHM is written before the answer.** A node that receives
  `ILK_PROVISION_RESPONSE` can read the new ILK at once.

**Readers:**

| Reader | What for |
| --- | --- |
| Router (`src/router/mod.rs`) | `data.identity` for OPA (`inject_identity_data`); the frontdesk pre-resolve and alias rewrite (`resolve_target_with_identity`). |
| SY.vault | A tenant's status before it hands out a secret (`ensure_tenant_active`). |
| SY.orchestrator | A node's tenant status before a launch (`tenant_gate`); a node's ILK by name. |
| SY.cognition | An agent node's ILK and tenant (`agent_identity_of`). |
| SY.storage | The tenant a usage record is charged to (`identity_tenant`, the motherbee's region). |
| SY.frontdesk.gov | The tenant of a case (`identity_shm_ilk_tenant`), read again while the region cannot be read or lacks SY.identity's own ILK (FINDINGS A-303). |
| SY.admin | A caller's ILK by name; channel owners (`list_ich_options_from_hive_config`). |
| IO nodes | A sender's ILK before provisioning (`resolve_ilk_from_hive_id`); with `io.person_ilk` set, their own ILK's `works_for` and `work_role` and the person's tenant (`person_rule`, `nodes/io/skeleton/src/inbound.rs`). |
| SY.cloud | Its fast `get_ilk` and `list_ilks` reads (`CLOUD_LOCAL_OPS` in `crates/fluxbee_sdk/src/cloud.rs`). |
| ai.generic | Its own ILK and definition hashes. |
| AI SDK runtime | With `RuntimeConfig.speaks_as` set, its own ILK's `works_for` and `work_role`, every 10 s (`crates/fluxbee_ai_sdk/src/speaks_as.rs`); the ED's capabilities, the ILKs whose `work_role` is `capability` for the ED or for nobody of its node's tenant, for `ask_capability` and for a capability's result (`crates/fluxbee_ai_sdk/src/capabilities.rs`, [digital-executive-v1-stage-3](../digital-executive-v1-stage-3.md) §2, §6). |
| Go SDK | `go/fluxbee-go-sdk/identity_shm.go`: an ILK's facts by its id (`LookupIlk`) or its node's name (`LookupIlkByNode`), its tenant among them, and whether a node is a person's conscious (`IsConsciousOf`), which a capability's door checks. |

---

## 7. Surfaces

### 7.1 Protocol messages and who may send them

All are system messages to `SY.identity@<hive>`. SY.identity checks the router-stamped
`src_l2_name` (`IdentityRuntime::is_authorized`); a refused caller gets
`UNAUTHORIZED_REGISTRAR`. Prefixes marked "same hive" must come from SY.identity's own hive
(`SAME_HIVE_ONLY_PREFIXES`: `SY.admin@`, `SY.architect@`, `SY.frontdesk.gov@`).

| Message | Allowed callers |
| --- | --- |
| `ILK_PROVISION` | `IO.*`, any hive; `SY.cloud@motherbee` |
| `ILK_REGISTER` | `SY.frontdesk.gov@` (same hive), `SY.orchestrator@` (its own hive's nodes), the configured frontdesk, `SY.identity@<hive>` |
| `ILK_ADD_CHANNEL` | `IO.*`, `SY.frontdesk.gov@` (same hive), the configured frontdesk; `SY.cloud@motherbee`, to its own ILK only, with no merge (its door channel) |
| `ILK_UPDATE` | `SY.orchestrator@` (its own hive's nodes), `SY.identity@<hive>` |
| `ILK_SET_DEFINITION` | `SY.admin@`, `SY.architect@` (same hive), `SY.identity@<hive>` |
| `ILK_SET_TENANT` | `SY.admin@`, `SY.architect@` (same hive) |
| `ILK_DELETE` | `SY.admin@` (same hive), `SY.orchestrator@` (its own hive's nodes), `SY.identity@<hive>` |
| `ILK_RESTORE` | `SY.admin@` (same hive) |
| `ILK_PURGE` | `SY.admin@` (same hive), `SY.orchestrator@` (its own hive's nodes, never a system ILK) |
| `ILK_RETIRE_HIVE` | `SY.admin@motherbee` only |
| `ILK_CREATE_VIRTUAL`, `ILK_SET_WORKS_FOR`, `ILK_SET_DOCUMENT` | `SY.admin@motherbee` only (§2.10) |
| `LEGAL_ENTITY_SET`, `LEGAL_ENTITY_SET_POSITION`, `LEGAL_ENTITY_REMOVE_POSITION`, `ILK_UPDATE_PERSON` | `SY.admin@motherbee` only (§2.11) |
| `LEGAL_ENTITY_GET` | `SY.admin@` (same hive) |
| `ICH_SET_ENABLED` | `IO.*` and `SY.cloud@motherbee` (its own channel only), `SY.admin@`, `SY.architect@`, `SY.frontdesk.gov@` (same hive), the configured frontdesk |
| `ILK_LIST`, `ILK_GET`, `TNT_LIST`, `TNT_GET` | `SY.admin@` (same hive) |
| `TNT_CREATE`, `TNT_UPDATE`, `TNT_SET_SPONSOR` | `SY.admin@`, `SY.architect@` (same hive) |
| `TNT_DELETE`, `TNT_RESTORE`, `TNT_PURGE` | `SY.admin@` (same hive) |
| `CONFIG_GET`, `CONFIG_SET` | `SY.admin@` (same hive) |
| `IDENTITY_METRICS`, `PING`, `STATUS` | anyone |

The configured frontdesk is `hive.yaml` `government.identity_frontdesk`, made a full L2 name
(`configured_identity_frontdesk_node_name`). Each answer is `<MESSAGE>_RESPONSE`
(`response_name`); an error carries `status: "error"`, `error_code` and `message`.

**An orchestrator acts only on its own hive's nodes** (`authorize_orchestrator_ilk_scope`,
[control-path hardening](../control-path-hardening-v1.md) §4). The table admits
`SY.orchestrator@` from any hive; then, from `SY.orchestrator@H`:

- `ILK_REGISTER` is accepted only for a node of `H`: `identification.node_name` ends in `@H`,
  the type is not `human`, and the ILK it lands on (the node name's active holder, else the
  requested `ilk_id`), when it exists, is a node of `H`. So it takes no person's ILK and no other
  hive's.
- `ILK_UPDATE`, `ILK_DELETE` and `ILK_PURGE` are accepted only on an ILK whose `node_name` ends
  in `@H`.
- Anything else answers `UNAUTHORIZED`, with the warning `identity refused an orchestrator outside
  its own hive's nodes`. An ILK that does not exist answers as before (`ILK_NOT_FOUND`).
- `ILK_PURGE` of a system ILK, `@H` included, answers `SYSTEM_ILK_PROTECTED`: only the operator,
  through SY.admin, purges one, once it is retired (§2.9).

### 7.2 SY.admin (the operator)

`src/bin/sy_admin.rs` relays each route to `SY.identity@{hive}` (`handle_identity_command`,
`handle_identity_query`). SY.identity takes `SY.admin@` only from its own hive, and SY.admin runs
on the motherbee, so `{hive}` is `motherbee` in practice.

| Route | Action → message |
| --- | --- |
| `GET /hives/{hive}/identity/ilks[?include_deleted=true][&pending_signup=true]` | `list_ilks` → `ILK_LIST` |
| `GET /hives/{hive}/identity/ilks/{ilk_id}` | `get_ilk` → `ILK_GET` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/definition` | `set_ilk_definition` → `ILK_SET_DEFINITION` |
| `PUT /hives/{hive}/identity/ilks/{ilk_id}/tenant` | `set_ilk_tenant` → `ILK_SET_TENANT` |
| `DELETE /hives/{hive}/identity/ilks/{ilk_id}` | `delete_ilk` → `ILK_DELETE` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/restore` | `restore_ilk` → `ILK_RESTORE` |
| `POST /hives/{hive}/identity/ilks/{ilk_id}/purge` | `purge_ilk` → `ILK_PURGE` |
| `GET /hives/{hive}/identity/tenants[?include_deleted=true]` | `list_tenants` → `TNT_LIST` |
| `POST /hives/{hive}/identity/tenants` | `create_tenant` → `TNT_CREATE` |
| `GET /hives/{hive}/identity/tenants/{tenant_id}` | `get_tenant` → `TNT_GET` |
| `PUT /hives/{hive}/identity/tenants/{tenant_id}` | `update_tenant` → `TNT_UPDATE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/sponsor` | `set_tenant_sponsor` → `TNT_SET_SPONSOR` |
| `DELETE /hives/{hive}/identity/tenants/{tenant_id}` | `delete_tenant` → `TNT_DELETE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/restore` | `restore_tenant` → `TNT_RESTORE` |
| `POST /hives/{hive}/identity/tenants/{tenant_id}/purge` | `purge_tenant` → `TNT_PURGE`, after the vault check; its ok answer names the pages left up (`pages_left_up`) |
| `GET /hives/{hive}/identity/tenants/{tenant_id}/nodes` | `list_tenant_nodes` |
| `GET /hives/{hive}/identity/tenants/{tenant_id}/legal-entity[?limit=&cursor=]` | `get_legal_entity` → `LEGAL_ENTITY_GET`, always in pages (§2.11); its writes (`set_legal_entity`, `set_position`, `remove_position`) and `update_person` have no route: Fluxbee Cloud's alone, through SY.cloud |
| `POST /hives/{hive_id}/system-ilks/retire` (the removed hive) | `retire_hive_ilks` → `ILK_RETIRE_HIVE`, refused for the motherbee and a hive the registry lists (§2.9); `remove_hive` sends it too once the hive is gone |

- `pending_signup` keeps only the temporary people who hold a Cloud account key, wherever they
  are charged (`is_pending_signup`).
- A tenant read answers `people_count` and `node_count` besides the record
  (`get_tenant_payload`).

### 7.3 Fluxbee Cloud

The contract is `docs/io-cloud-api.md`. Cloud reaches identity through SY.cloud:

- **Relayed to SY.admin** (`CLOUD_OP_ACTIONS` in `crates/fluxbee_sdk/src/cloud.rs`):
  - `get_ilk_details` → `get_ilk`;
  - `delete_ilk`, `restore_ilk`, `set_ilk_tenant`;
  - `create_tenant`, `update_tenant`, `get_tenant`, `list_tenants`, `delete_tenant`,
    `restore_tenant`;
  - `list_nodes` → `list_tenant_nodes`;
  - `set_legal_entity`, `set_position`, `remove_position`, `get_legal_entity` and `update_person`,
    each to the action of its name, for the claimed tenant (§2.11).
- **Local to SY.cloud** (`CLOUD_LOCAL_OPS`): `register_human` (§2.6), and the fast `get_ilk` and
  `list_ilks` reads from the identity SHM (`shm_read_answer` in `nodes/sy/cloud/src/main.rs`).
  - Their summary of an ILK carries `virtual`, the SHM's flag: `true` for an ED, `false` for anyone
    else, always present (FINDINGS A-396).
  - `get_ilk` by email looks for an ED's email first: an `email` channel in the installation-wide
    scope held by a virtual person, whatever tenant the ED is charged to (`ed_by_email`). Then it
    looks for the Fluxbee Cloud account: the `cloud` channel in the installation-wide scope
    (`account_by_email`); else nothing. It answers one identity at most, `{exists, ilk}` (FINDINGS
    A-399): a tenant at the envelope is checked as every op's and changes nothing. So Cloud can ask
    before it sends a signup's proof code to an address (FINDINGS A-394).
    Should an email ever be both an ED's and a login, which SY.identity refuses both ways (§2.6,
    §2.10), the ED answers alone.
  - `get_ilk_details` by email still names an account only.

SY.admin re-checks every relayed request (`enforce_cloud_relay_content`, `stamp_relay_facts`):

- An action on an existing tenant names the tenant Cloud claims, never the root tenant
  (`cloud_claimed_tenant`). `create_tenant` has no tenant yet.
- `delete_ilk` and `restore_ilk` must carry `ilk_type: "human"`: Cloud deletes and restores
  people only.
- `update_tenant` may set the status to `active` or `suspended` only; `pending` stays the
  operator's.
- `list_tenants` from Cloud leaves out the root tenant and shows the marked ones.
- `set_ilk_tenant` gets `on_behalf_of` from SY.admin, never from the relay.
- Purges are not in Cloud's list: they are the operator's.

### 7.4 Common error codes

| Code | Meaning |
| --- | --- |
| `INVALID_REQUEST` | A malformed id or payload, or an id in another spelling than its canonical one (§1); unknown fields are refused (`deny_unknown_fields`). A registration that names the seed's source (§2.6). |
| `INVALID_IDENTIFICATION` | A non-`human` registration carries `email` or `claimed_email` (§2.6). |
| `NOT_PRIMARY` | A write sent to a replica. |
| `DB_NOT_READY` | A write on a primary without a database. |
| `UNAUTHORIZED_REGISTRAR` | The caller may not send this message. |
| `UNAUTHORIZED` | The caller may send this message, but not for that object: an IO node's channel it does not own (§2.5), or an ILK outside an orchestrator's own hive's nodes (§7.1). |
| `ILK_NOT_FOUND`, `NOT_FOUND`, `TENANT_NOT_FOUND` | Not found (a marked ILK counts as not found for most writes). |
| `ILK_DELETED` | A marked ILK holds that key. |
| `TENANT_DELETED`, `TENANT_PENDING`, `TENANT_SUSPENDED`, `TENANT_NOT_ACTIVE` | The tenant's state refuses the operation. |
| `TENANT_ROOT_PROTECTED`, `TENANT_ROOT_NOT_REGISTRABLE` | The root tenant is not editable, and takes no person. |
| `SYSTEM_ILK_PROTECTED` | A system ILK: never deleted or restored, and purged only once retired, by SY.admin (§2.9). |
| `HIVE_NOT_REMOVED` | `ILK_RETIRE_HIVE` of the primary's own hive; from SY.admin's `retire_hive_ilks`, the motherbee or a hive the registry still lists (§2.9). |
| `INVALID_ILK_TYPE` | The ILK is not of the type the message writes: a definition or a relation on an ILK that is not a node's, a document on one that is not a person's, or a relation that names no person (§4, §2.10). |
| `ILK_ID_TAKEN` | `ILK_CREATE_VIRTUAL` with an `ilk_id` another ILK holds or an alias names, or a virtual person's of another tenant, with other names or another email (§2.10). |
| `ADDRESS_TAKEN` | A Digital Executive's address (its email at `ILK_CREATE_VIRTUAL`, one its IO adds, or one of its addresses at `ILK_RESTORE`) that another ILK holds: an ED's address, a Fluxbee Cloud login, a vouched email or a channel of any tenant; or an ED's email that a Fluxbee Cloud signup or a person's `ILK_REGISTER`, in any tenant, asks for. The detail names the form, never the address (§2.6, §2.8, §2.10). |
| `NOT_ITS_CHANNEL` | `ILK_ADD_CHANNEL` to a virtual person from a caller whose ILK does not work for it as its `channel` (§2.10). |
| `PERSON_NOT_FOUND`, `TENANT_MISMATCH` | `ILK_SET_WORKS_FOR` naming no active person, or one of another tenant than the ILK's (§2.10). |
| `DOCUMENT_WRITE_FAILED` | `ILK_SET_DOCUMENT`, or a write of the legal entity, could not write the file to the people folder; nothing changed (§2.10, §2.11). |
| `LEGAL_ENTITY_NOT_FOUND`, `INVALID_POSITION`, `REPORTS_TO_UNKNOWN`, `REPORTS_IN_A_CYCLE`, `HOLDER_NOT_A_MEMBER`, `ED_WITHOUT_BOSS`, `RESPONSIBILITY_ID_TAKEN`, `APPROVER_UNKNOWN`, `POSITION_NOT_FOUND`, `POSITION_HAS_REPORTS`, `LEGAL_ENTITY_TOO_LARGE` | A write of the legal entity's structure refused; the message names every rule it breaks (§2.11). |
| `PERSON_IS_AN_ED` | `ILK_UPDATE_PERSON` of an ED (§2.11). |
| `ILK_VIRTUAL` | A virtual person refuses the action: a merge, in or out, a registration of it, or a channel through `ILK_UPDATE`; the detail names the action. |
| `DUPLICATE_EMAIL` | The vouched email (`identification.email`) is taken in that tenant and no merge applies. A `claimed_email` never answers it. |
| `CLOUD_CHANNEL_RESERVED`, `INVALID_SCOPE`, `ICH_ID_CONFLICT`, `ICH_CONFLICT`, `ACCOUNT_AMBIGUOUS` | Channel and scope rules (§2.5, §2.6). `ICH_CONFLICT`: another ILK holds the channel. |
| `TENANT_HAS_CHILDREN`, `TENANT_HAS_NODES`, `TENANT_HAS_PEOPLE`, `TENANT_HAS_SECRETS` | A tenant lifecycle guard (§3.6). |

Database errors map to their own codes (`map_db_write_error_code`). Their message never echoes
the row's values (`db_error_summary`).

---

## 8. Known gaps

Unused today: the `partial` status (§2.3) and the SHM's vocabulary region, always empty (§6).
A-72, agent assets missing on the workers, is fixed since 0.1.81 (§4).
