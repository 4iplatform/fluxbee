# SY.vault

SY.vault is the hive's secret store. It keeps every credential the mesh uses (the
PostgreSQL URL, AI provider keys, IO channel tokens, edge bearers and TLS material) encrypted on
the motherbee's disk, decides which node may read each one, and tells the mesh when one changes.
No node keeps a secret in its own config (Model D'): nodes ask SY.vault at run time.

Source: `src/bin/sy_vault.rs` (the node) and `crates/fluxbee_sdk/src/vault.rs` (wire types,
`VaultClient`, key rules).

| | |
| --- | --- |
| Binary | `/usr/bin/sy-vault` (`packaging/build-deb.sh`, `RUST_BINS` entry `sy-vault:sy_vault`) |
| Node name | `SY.vault@<hive_id>`, in practice `SY.vault@motherbee` |
| Role | motherbee only |
| systemd unit | `sy-vault.service` (`Restart=always`, `RestartSec=5`, from `gen_unit` in `packaging/build-deb.sh`) |
| Listens on | the local router socket only; no TCP port |
| State | `/var/lib/fluxbee/vault.db`, `/etc/fluxbee/vault.master.key`, lock `/var/run/fluxbee/sy-vault.lock` |

## Where it runs

- Only on the motherbee. The release's lists (`json_router::release_settings`) put `SY.vault` in
  the motherbee's only, and their tests (`check_system_nodes`) refuse a list that puts it in
  another role's or leaves it out of the motherbee's.
- Spokes never receive the binary: `core_component_names_from_section` ships a spoke only
  `rt-gateway`, the SY services of its role's list and `sy-orchestrator`.
- Every client addresses the motherbee's vault. `VaultClient::for_primary` targets
  `SY.vault@<PRIMARY_HIVE_ID>`, and `PRIMARY_HIVE_ID` is `"motherbee"`
  (`crates/fluxbee_sdk/src/protocol.rs`).
- SY.admin sends vault actions to `SY.vault@motherbee` (`handle_vault_command` in
  `src/bin/sy_admin.rs`). A route that names another hive, `/hives/worker1/vault/...` for
  example, is refused with `400 INVALID_REQUEST` before anything is sent.

## How it starts

`main` in `src/bin/sy_vault.rs`, in order:

1. Exits on non-Linux targets. Log level comes from `JSR_LOG_LEVEL` (default `info`).
2. Reads `hive_id` from `/etc/fluxbee` (`fluxbee_sdk::load_hive_id`).
3. Computes its own ILK with `deterministic_system_ilk_id("SY.vault@<hive>")`. It does not wait
   for the identity SHM.
4. Computes two ILK sets, also without the SHM:
   - the administrative set: the deterministic ILKs of `SY.admin@<hive>` and
     `SY.architect@<hive>`;
   - the system set (`compute_well_known_system_ilks`): its own ILK, the administrative set, and
     the deterministic ILK of every SY node the release runs on its role
     (`json_router::release_settings`; the role from `/etc/fluxbee/hive.yaml`, the motherbee when
     it names none). A `system_nodes` key still in hive.yaml is ignored.
5. Takes an exclusive `flock` on `/var/run/fluxbee/sy-vault.lock` (`acquire_lock`). A second
   instance fails with `lock unavailable`.
6. Loads `/etc/fluxbee/vault.master.key` (`load_or_create_master_key`). If the file does not
   exist it writes 32 random bytes with mode 0600. If it exists, it must be exactly 32 bytes and
   have no group/other permission bits, or the process exits.
7. Opens `/var/lib/fluxbee/vault.db` (`VaultStore::open`): SQLite in WAL mode, the DB and its
   `-wal`/`-shm` files set to 0600, tables created if missing.
8. Connects to the router (`RouterDispatcher::connect_with_retry`, retry every 1 s) with a
   persistent node UUID under `/var/lib/fluxbee/state/nodes`.
9. Sends the bootstrap broadcasts (next section), then serves requests.

### Why SY.vault starts last

The release's list for the motherbee (`json_router::release_settings`) is the start order, and its
tests (`check_system_nodes`) hold two rules: the list starts with `SY.config.routes`, and every
vault consumer (`SY.admin`, `SY.architect`, `SY.storage`, `SY.identity`, `SY.cognition`,
`SY.frontdesk.gov`) comes before `SY.vault`.

The reason is the startup announcement. `emit_bootstrap_secret_broadcasts` sends one
`VAULT_SECRET_CHANGED` (`op=put`) per stored secret, marked with `meta.action = "bootstrap"`
(`VAULT_BOOTSTRAP_ACTION`), and the same notice to the edge that owns the secret, if one does
(see [VAULT_SECRET_CHANGED](#vault_secret_changed)). A router broadcast reaches only the nodes
registered at that moment, so the consumers must already be on the router. A consumer that boots
without its secret reacts to that announcement.

Details that follow from the code:

- The announcement covers every secret, the most recently written first, each once, in one read
  of the table (`VaultStore::matching`, FINDINGS A-200; before 0.1.127 it covered the 200
  newest). It sends notices, not an answer, so it takes no page: a `VAULT_LIST` page reads the
  whole table each time, so paging the boot would cost about N²/200 row reads before the vault
  serves anything.
- Consumers do not depend only on the broadcast. `VaultClient::resolve_resource_awaiting_vault`
  asks again, every 750 ms for up to the caller's budget, while the vault gives no verdict (no
  route, no answer in time, or one that says it could not do its job: [Error codes](#error-codes));
  `VAULT_BOOT_WAIT` is 60 s.
- A node that asks at each use, as an agent at each turn, goes on with the last secret the vault
  gave it while the vault gives no verdict, as with the motherbee down; only with none yet does it
  ask again as above (`VaultClient::resolve_resource_or_last`, since 0.1.195, FINDINGS A-466). So
  do ai.generic, SY.frontdesk.gov and SY.cognition, which ask at their start too. The last one is in
  the node's memory alone: its restart forgets it. The vault's word is always taken: another secret
  takes its place, and none, or a refusal, forgets it.
- SY.storage and SY.identity take a new postgres secret only by restarting. Until 0.1.188 they
  restarted once more whenever the announcement landed, about 5 s after their own start in every
  release (FINDINGS A-420). Now, while their pool runs with a secret, they ask the vault once
  (`VaultClient::still_resolves_to`) and restart only when it answers another; without one, they
  restart, the rescue the announcement exists for (`handle_vault_secret_changed` in
  `src/bin/sy_storage.rs` and `src/bin/sy_identity.rs`). A patch, not the fix: the mechanism is to
  be reviewed (FINDINGS A-437).

## Data model

- **Key.** One namespace for the whole hive (`key` is the primary key of the `secrets` table).
  Charset `[a-z0-9:_-]`, first character `[a-z0-9]`, 1 to 256 bytes (`vault_key_is_valid` in the
  SDK, `validate_key` in the node).
- **Value.** Any JSON, at most 1 MiB once serialized (`MAX_SECRET_VALUE_BYTES`).
- **Metadata** (`VaultMetadata`): `tenant_id` (required, `tnt:<uuid>`), `resource_type`
  (required, e.g. `postgres`, `openai`, `slack`), `ilk` (the owner, optional), `assigned_ilks`,
  `description`, `tags`, and `created_by`/`created_at`/`updated_at` stamped by the vault. The
  legacy `owner_ilk` field is still read (`secret_owner_ilk`).
- **Three kinds of secret**, by metadata:
  - owned: `ilk` is set (a node, or a person whose secret it is);
  - assigned: `assigned_ilks` lists nodes that use it besides the owner;
  - general: no owner and no assigned node (`is_general_secret`). Every node of its tenant reads it.
- **A key reserved for its node** (FINDINGS A-424; docs/digital-executive-v1-cloud-asks.md §2.3):
  - A `VAULT_ASSIGN` that names a `resource_type` makes a key that does not exist yet. It is made
    in the request's tenant, for the nodes it names, of that type, with no value: version 0 and no
    ciphertext (`RESERVED_VERSION`, `VaultStore::reserve`, `reserve_key`).
  - It needs a node, so it is never general. SY.deploy reserves a connection's credential this
    way, so the order may come before Cloud gives it.
  - Its node reads it as no value (`has_value: false`), and an IO on the skeleton waits
    (`waiting_credential`).
  - A put of its type gives it its first value, version 1, with nothing to roll back to. The put
    keeps its nodes and tells them, so the node connects by itself.
  - A put of another type answers `RESOURCE_TYPE_MISMATCH`. Once it has a value, a put behaves as
    for any key.
  - It is never rotated (it has no value), and it is deleted like any secret.
- **Versions.** The current value and one previous value. Rotate and put move current to
  previous; rollback swaps them. A reserved key's first put leaves no previous value.
- **Encryption.** AES-256-GCM with the master key, a fresh random 12-byte nonce per write
  (`encrypt_value`).

### Every secret has a tenant

`validate_metadata` refuses a put without a `tnt:` tenant or without a `resource_type`. SY.admin
fills the tenant in when the caller leaves it out: `normalize_vault_put_payload` sets
`metadata.tenant_id` to the root tenant `tnt:00000000-0000-0000-0000-000000000001`
(`DEFAULT_ROOT_TENANT_ID`), and `default_vault_request_tenant` does the same for delete, rotate,
rollback and assign. Infrastructure secrets live in the root tenant; for example
`fluxbee-firstboot` stores `storage_postgres_url` there with `resource_type: postgres`.

## Who is the caller

Every request is tied to the node that sent it (`resolve_caller`, `check_caller_binding`;
FINDINGS A-65 in the code comment):

- The caller's name is the router-stamped `routing.src_l2_name`. The claimed ILK is
  `meta.src_ilk`.
- A request that claims an ILK without a stamped name is refused (`UNAUTHORIZED`).
- A `SY.*` name whose deterministic ILK equals the claimed ILK is accepted without the SHM.
- Any other claimed ILK must be in the identity SHM with `handler_node` equal to the stamped
  name. Another node's ILK is refused (`UNAUTHORIZED`); an ILK the SHM does not hold yet gets
  `IDENTITY_UNAVAILABLE` (retryable).
- A request with no ILK goes on unresolved: it can list and read metadata, but reads no value.
- Refusals are answered and written to the audit log, never dropped.

The code comment states the limit of this check: across hives the stamped name is authenticated
by the WAN router; on one host it is the name the process declared when it connected.

## Who may read a secret

`authorize_read` decides who reads a secret's value (`VAULT_GET`), in this order:

1. The caller owns the secret (`metadata.ilk` equals the caller's ILK).
2. The caller is in `assigned_ilks`.
3. The secret is general, the caller is not an edge, and:
   - it is in the root tenant and the caller's ILK is in the system set computed at the start
     (above), or the identity SHM types the caller as `system`. A `SY.*` node the SHM does not
     hold yet (for example a worker's SY node while the motherbee's identity restarts) gets
     `IDENTITY_UNAVAILABLE`, not a refusal;
   - or the caller's tenant (from the SHM) is the secret's tenant.
4. Anything else is `UNAUTHORIZED`. There is no administrator bypass: SY.admin cannot read the
   value of a secret owned by or assigned to another node, nor of a non-root tenant's general
   secret.

An edge (stamped name `SY.edge@<hive>`, `caller_is_an_edge`) runs in the DMZ and reads only the
secrets it owns or is assigned: its certificate, its channel secrets. A general secret is
`UNAUTHORIZED` for it, whatever the SHM says of it
([acme-edge-certificates-v1.md](../acme-edge-certificates-v1.md) §5). Before this rule a root
tenant's general secret was kept from it only because its ILK does not resolve on the motherbee,
with a retryable `IDENTITY_UNAVAILABLE`.

For `VAULT_GET` the value goes out only while the secret's tenant is active
(`ensure_tenant_active`, `tenant_check`): the root tenant always counts as active; otherwise the
tenant's status is read from the identity SHM. `active` passes; any other status is
`UNAUTHORIZED` with the status in the message; a tenant absent from the SHM (deleted, or identity
not loaded) is `IDENTITY_UNAVAILABLE`. Each successful `VAULT_GET` bumps `access_count` and
`last_accessed_at`.

`VAULT_GET_METADATA` follows the list rule instead (`handle_get`): whoever may list reads the
metadata of any key, as `VAULT_LIST` already shows it. Neither rule above applies, and the answer
never carries the value.

Consumers use `VaultClient::resolve_resource(resource_type, my_tenant)`: an owned secret first,
then one assigned to it, then its own tenant's general secret, never another tenant's. Each step
lists up to 10 (newest `updated_at` first) and gets the first that holds a value. A key reserved
for the node with no value yet is passed over with a WARN, so the node uses its tenant's general
key meanwhile instead of failing. It comes back to its own key once a put gives it its value: the
put's notice names the node (`matches_interest`), and ai.generic resolves its key at each model
call.

## Who may write

| Action | Allowed callers (`src/bin/sy_vault.rs`) |
| --- | --- |
| `VAULT_PUT`, `VAULT_ASSIGN` | SY.admin and SY.architect of this hive (`Caller::is_well_known_admin`) |
| `VAULT_DELETE`, `VAULT_ROTATE`, `VAULT_ROLLBACK` | SY.admin, SY.architect, or the secret's owner |
| `VAULT_LIST`, `VAULT_GET_METADATA` | anyone; metadata only (comment "Model D': list is open" in `VaultStore::list`; `handle_get`) |

Operators and Fluxbee Cloud write through SY.admin, which adds its own gates in
`src/bin/sy_admin.rs`: the SY.cloud relay may only put, list, assign and delete inside the
tenant it claims, never the root tenant, never a reserved key, never set `metadata.ilk`,
`owner_ilk` or `owner_l2`, and never reserve a key: its assign names no `resource_type`
(`enforce_cloud_relay_content`); no admin-API caller, the operator
included, touches an `acme_account*` key (see [Reserved keys](#reserved-keys)). When a node is
purged, its hive's `SY.orchestrator` asks SY.admin for `teardown_node`, which lists the secrets
dedicated to the node's ILK and deletes each in its own tenant once it has checked the ILK is the
node's; no orchestrator calls the vault actions itself (the A-62 table in `authorize_mesh_caller`).

## Messages

All requests are `SYSTEM` messages sent to `SY.vault@motherbee`; each answer goes back to the
sender with the same `trace_id` (`send_system_response`). The node ignores every other action
except `NODE_STATUS_GET`.

| Request → response | Payload | Result |
| --- | --- | --- |
| `VAULT_PUT` → `VAULT_PUT_RESPONSE` | `{key, value, metadata}` | `{status, key, version, changed}`. Same value as stored: `changed: false`, no broadcast. Updating a key keeps its owner and assigned nodes unless the put names an owner or assigned nodes. A reserved key takes its first value (version 1) of its type only, else `RESOURCE_TYPE_MISMATCH`. |
| `VAULT_GET` → `VAULT_GET_RESPONSE` | `{key}` | `{status, key, value, metadata, version, has_value, last_accessed_at, access_count}`. A reserved key: `has_value: false` and no `value`, under the same read rules, and no access counted. |
| `VAULT_GET_METADATA` → `VAULT_GET_METADATA_RESPONSE` | `{key}` | as `VAULT_GET` without `value` |
| `VAULT_LIST` → `VAULT_LIST_RESPONSE` | `{filter?, cursor?}`: `filter.prefix`, `tenant_id`, `resource_type`, `ilk` (`""` = general only), `assigned_ilk`, `tags`, `limit` (default 200, 1..1000); `cursor`, the `next_cursor` of the page before | `{status, count, secrets[], total, next_cursor?}`, newest `updated_at` first: at most `limit` secrets and at most 96 KiB of them ([Pages](#pages)) |
| `VAULT_DELETE` → `VAULT_DELETE_RESPONSE` | `{key, tenant_id}` | `{status, key, deleted: true}` |
| `VAULT_ROTATE` → `VAULT_ROTATE_RESPONSE` | `{key, tenant_id, value}` | `{status, key, rotated_at, current_version, previous_version}`. A reserved key: `INVALID_REQUEST` (a put gives it its first value). |
| `VAULT_ROLLBACK` → `VAULT_ROLLBACK_RESPONSE` | `{key, tenant_id}` | `{status, key, current_version, previous_version}`; `NO_PREVIOUS_VERSION` if there is none |
| `VAULT_ASSIGN` → `VAULT_ASSIGN_RESPONSE` | `{key, tenant_id, assigned_ilks, resource_type?}` | `{status, key, assigned_ilks, general, changed, has_value}`; value and version unchanged. With `resource_type`: a key that does not exist is reserved (`INVALID_REQUEST` with no node), and one that exists must be of that type (`RESOURCE_TYPE_MISMATCH`). Without it, a key that does not exist answers `KEY_NOT_FOUND`. |

### KEY_TAKEN and KEY_NOT_FOUND

- A put of a key that already belongs to another tenant fails with `KEY_TAKEN`. The check runs
  before the same-value shortcut, so it never answers `ok` (`VaultStore::put`).
- Delete, rotate, rollback and assign of a key that belongs to another tenant fail with
  `KEY_NOT_FOUND` and the same message as a missing key (`ensure_in_tenant`,
  `VaultError::KeyNotFoundInTenant`), so naming another tenant's key reveals nothing. Only the
  audit row differs: `denied` instead of `error` (`audit_result_for_error`).
- Get and get-metadata take no tenant: the key is looked up hive-wide; the read rules above
  decide the value, and get-metadata answers whoever may list.

### Pages

`VAULT_LIST` answers within one mesh frame (FINDINGS A-198, `VaultStore::list_page`):

- A page holds at most the filter's `limit` secrets and at most 96 KiB of them
  (`VAULT_LIST_PAGE_MAX_BYTES`): what would not fit the frame goes in the next page. A caller whose
  limit fits gets all of it, as before the pages.
- `next_cursor`, while secrets follow, names the page's last secret by its place in the order
  (`updated_at`, `created_at` and `key`, hex-encoded: `VaultListPlace`). Passed back as `cursor`,
  beside the filter, it lists the secrets after that place, so a secret deleted since keeps the
  place. A secret written while its caller pages moves to the front, and a later page does not
  list it again. A cursor this vault did not write answers `INVALID_CURSOR`
  (`VaultError::InvalidCursor`), never an empty page.
- `total` is how many secrets the filter matches in all; `count`, how many this page holds.
- Each secret's `has_value` says whether it holds a value: `false` for a reserved key (version 0).
- SY.admin's `vault_list` asks page after page up to its caller's limit, and SY.admin's own reads
  (the provider keys a reader may read, the secrets that block a tenant's purge) follow every page
  ([SY.admin](sy-admin.md#pages)). A caller that reads `VAULT_LIST` itself, without pages, gets the
  first page: at most its `limit` and 96 KiB.

### Error codes

`VaultError::code`: `INVALID_REQUEST`, `INVALID_CURSOR`, `UNAUTHORIZED`, `KEY_NOT_FOUND`,
`KEY_TAKEN`, `RESOURCE_TYPE_MISMATCH` (a reserved key's put, or a reserving assign, of another
type), `NO_PREVIOUS_VERSION`, `IDENTITY_UNAVAILABLE`, `STORAGE_ERROR`, `ENCRYPTION_ERROR`,
`MASTER_KEY_NOT_AVAILABLE`, `IO_ERROR`, `INVALID_VALUE`, `NODE_ERROR`. An error answer is
`{status: "error", error_code, message}`.

**What a failed read says of the secret** has one rule, the SDK's `vault_gave_no_verdict`:

- **A verdict:** `KEY_NOT_FOUND`, `UNAUTHORIZED`, `INVALID_REQUEST`, `INVALID_VALUE` and
  `REPLY_TOO_LARGE` (below). Asked again, the vault answers the same.
- **No verdict:** no answer, one that does not parse, or any other code: the vault could not do its
  job just then. Who holds the secret keeps it, and asks again. `IDENTITY_UNAVAILABLE` is the usual
  one: the identity SHM does not hold the node that asks, or could not be read. So it is after a
  reboot of the motherbee, until SY.identity writes it; and so it was up to 0.1.193 at each start of
  SY.identity, for up to 0.8 s (FINDINGS A-467). An IO took it then as a credential that is gone, and
  cut its mailbox (FINDINGS A-465).

An answer too large for one frame, a value too large for it, goes as `REPLY_TOO_LARGE` in its
place, `{status: "error", error_code, message, size, max, outcome, rows}`, `outcome` being the
answer's status, error code and ids (`key`, `version`), never its value, and `rows` the secrets a
listing held; a write's notices still go out (`send_system_response`, FINDINGS A-198). Each answer
is measured serialized against the frame less the router's 1 KiB reserve (`max`).

### Reserved keys

`CLOUD_RESERVED_VAULT_KEY_PREFIXES` in `crates/fluxbee_sdk/src/vault.rs`: `edge_channel_secret:`,
`edge_tls`, `ssh:`, `edge_door_`, `acme_account`, `web_exposure_key:` (prefix match,
case-insensitive, `is_cloud_reserved_vault_key`). These are not vault rules: SY.vault checks none
of them. SY.admin enforces them in its admin API (`src/bin/sy_admin.rs`):

- The SY.cloud relay may not put, assign or delete any of these keys
  (`enforce_cloud_relay_content`). SY.admin itself stores `edge_channel_secret:<ich>`, owned by
  the edge node, and a shared door's two entries.
- `edge_door_key:<channel>:<edge hive>` and `edge_door_token:<channel>:<edge hive>` are a channel's
  shared door ([edge-ingress-spec-v6](../edge-ingress-spec-v6.md) §18): its key, owned by SY.admin,
  and its greeting token, owned by the edge. They are named by the channel and never by the key,
  since VAULT_SECRET_CHANGED names a key to every node (FINDINGS A-567). `externalize` writes
  them and `unexternalize` deletes them; no admin-API caller, the operator included, may read the
  value of one, put, assign, rotate or roll one back: `403 RESERVED_KEY` before anything reaches
  SY.vault (`doors::refuse_door_secret_access`). Their metadata stays readable, and the operator
  still deletes one a removed edge left behind.
- `acme_account*` holds SY.admin's ACME accounts, owned by SY.admin, one per directory URL:
  `acme_account:<16 hex of SHA-256(directory_url)>`
  ([acme-edge-certificates-v1.md](../acme-edge-certificates-v1.md) §3). No admin-API caller, the
  operator included, may put, rotate, roll back, delete, assign or read the value of one: each is
  refused with `403 RESERVED_KEY` before anything reaches SY.vault. Only SY.admin's own ACME client
  writes and reads them.
- `edge_channel_secret:*` and `edge_tls*` are each owned by an edge, which
  alone reads them. No admin-API caller, the operator included, reads the value of one
  (`vault_get`) or assigns one to a node (`vault_assign`): each is refused with
  `403 RESERVED_KEY` before anything reaches SY.vault (`refuse_node_secret_read_back`, FINDINGS
  A-316, since 0.1.139), since an assign naming SY.admin's own ILK let a read through SY.admin
  return the bearer. Their metadata stays readable; the operator still puts, rotates, rolls back
  and deletes them.
- `web_exposure_key:<exposure uuid>:<a|b>` is the namespace of SY.web's session keys, two per
  exposure ([io.web stage 2.1](../io-web-v2-stage-2-1.md) §3.1; `web_exposure_vault_key` names
  them; SY.admin deletes both at the exposure's unpublish, from 0.1.184, FINDINGS A-426): SY.admin
  puts one at each enable, `resource_type: web_session_key`, in the root tenant,
  owned by SY.web's system ILK (`deterministic_system_ilk_id` of `SY.web@motherbee`), and SY.web
  alone reads it ([SY.web](sy-web.md)). No admin-API caller, the operator included, reads the
  value of one or assigns one: `403 RESERVED_KEY` (`refuse_node_secret_read_back`, stage 2.1
  §5.6).

## VAULT_SECRET_CHANGED

After a mutation that changed something (a put with `changed: true`, rotate, delete, rollback,
an assign with `changed: true`), SY.vault broadcasts `VAULT_SECRET_CHANGED`
(`secret_changed_notices`, `send_secret_changed_notice`): `Destination::Broadcast`, scope
`global`, a new trace id. The payload (`VaultSecretChangedPayload` in
`crates/fluxbee_sdk/src/protocol.rs`) carries metadata only, never the value: `op`
(`put|rotate|delete|rollback|assign`), `resource_type`, `tenant_id`, `ilk`, `assigned_ilks`
(current and previous, plus a previous owner the change removed), `general` (now or before the
change), `version` (`0` on delete), `key`, `hive_id`, `at_ms` (`build_secret_changed_payload`). A
secret without `resource_type` is never announced.

**The edge gets its own notices addressed to it (A-78).** The broadcast names every stored key,
its tenant and its owners, so the router never lets it reach an `SY.edge` in the DMZ
(`vpn_allows_broadcast_between` in `src/router/mod.rs`). When the secret's owner, as the read
rules see it (`ilk`, else the legacy `owner_ilk`: `secret_owner_ilk`), is an edge, SY.vault also
sends the same notice, without the global scope, as a unicast to that edge by
name: on every change above and in the boot re-announcement (marked `bootstrap` like the
broadcast). The vault keeps the owner as an ILK, so it matches it against the deterministic ILK of
`SY.edge@<hive>` for its own hive and for every hive in SY.orchestrator's registry
(`/var/lib/fluxbee/hives/<hive_id>/`, read at each change; `edge_nodes`, `edge_owner`). An edge
the secret is only assigned to, or one of a hive the registry does not list, gets nothing. The
router admits the unicast only from `SY.vault@motherbee` to an `SY.edge`
([routing-and-policy.md](../reference/routing-and-policy.md) §8.2).

Consumers filter with `VaultSecretChangedPayload::matches_interest`, which mirrors the read
rules. What they do:

- SY.storage and SY.identity exit with status 0 so systemd restarts them with the new value,
  and only when the event comes from `SY.vault@<own hive>` (`handle_vault_secret_changed` in
  `src/bin/sy_storage.rs`).
- SY.edge acts on the unicast above: it re-resolves its channel secrets, and a notice about its
  certificate's key reaches its TLS handling (`src/bin/sy_edge.rs`, [SY.edge](sy-edge.md)).
- SY.admin and SY.cognition re-resolve their AI key (`handle_vault_secret_changed_admin` in
  `src/bin/sy_admin.rs`; the handler in `src/bin/sy_cognition.rs`).
- The AI nodes answer nothing (the AI SDK's `is_vault_secret_changed`): SY.frontdesk.gov re-resolves
  its AI key, and ai.generic, which asks SY.vault for its key at each turn, leaves it alone
  (since 0.1.142, FINDINGS A-325; before, ai.generic answered each one, the bootstrap's included,
  with an `unknown_system_msg` error that SY.vault drops).
- SY.timer answers each one with a `TIMER_UNKNOWN_VERB` error, which SY.vault drops too (A-325's
  sibling, recorded there; SY.timer's next change).

## Model D': no secrets in node config

Nodes name a resource type, not a secret. SY nodes refuse secret-bearing `CONFIG_SET` fields,
for example `config.database.postgres_url` on SY.storage and
`config.secrets.openai.api_key` on SY.cognition (`reject_cognition_secret_fields`), and resolve
the secret from SY.vault by `resource_type`. SY.admin normalizes `resource_type` on a put
(`normalize_resource_type`: lowercase, runs of other characters become `_`, at most 64
characters, at least one letter) and resolves `metadata.owner_node` to the owner ILK from the
identity SHM, or deterministically for a `SY.*` name. It rejects the legacy `metadata.owner_ilk`.

## Config

SY.vault has no `CONFIG_SET`. Its inputs are `/etc/fluxbee/hive.yaml` (`hive_id`, `role`), the
release's list of SY nodes for that role (`json_router::release_settings`), the hive registry's
directory names (`/var/lib/fluxbee/hives`, to name the edges) and `JSR_LOG_LEVEL`. Paths are constants: `DEFAULT_DB_PATH`,
`DEFAULT_MASTER_KEY_PATH`, `DEFAULT_LOCK_PATH`.

## State on disk

- `/var/lib/fluxbee/vault.db` (0600): table `secrets` (key, metadata JSON, version, current and
  previous nonce and ciphertext, previous version, created/updated/last-accessed times, access
  count; a reserved key's row has version 0 and an empty nonce and ciphertext), table
  `audit_log` (timestamp, operation, key, caller name, caller ILK, caller tenant, result
  `success|noop|denied|error`, `reserved` for a reservation and `no_value` for a reserved key's
  read, error code), table `schema_version`.
- `/etc/fluxbee/vault.master.key` (32 bytes, 0600). If the file is missing at start, a new
  random key is written, and every secret stored under the old key then fails to decrypt
  (`ENCRYPTION_ERROR`). `fluxbee-factory-reset` keeps the master key and the infrastructure keys
  `storage_postgres_url`, `edge_channel_secret:*` and `edge_tls*` (`INFRA_KEYS`,
  `INFRA_PREFIXES` in `packaging/fluxbee-factory-reset`).

## Failure behavior

- Startup errors (lock held, bad master key file, DB open failure) end the process; systemd
  restarts it every 5 s.
- If the router channel closes, the main loop returns and the process exits; systemd restarts it.
- With the identity SHM unavailable, non-SY callers get `IDENTITY_UNAVAILABLE` and SY callers of
  this hive still read the root tenant's general secrets (the boot path).
- A failed notice, broadcast or unicast to an edge, is logged (`failed to emit
  VAULT_SECRET_CHANGED`); the answer to the caller was already sent.

## Health

- `systemctl status sy-vault` and `journalctl -u sy-vault`. Startup logs `sy.vault started` and
  then `sy.vault bootstrap broadcast complete` with `secrets`, `emitted`, `skipped` and
  `edge_notices` (or `vault.db is empty, nothing to announce`). Each change logs
  `vault secret changed broadcast sent`, and
  `vault secret changed notice sent to the edge that owns the secret` with the edge's name.
- The node answers `NODE_STATUS_GET` with the SDK default handler
  (`try_handle_default_node_status` in `crates/fluxbee_sdk/src/status.rs`).
- `curl -s 127.0.0.1:8080/hives/motherbee/vault/secrets` on the motherbee lists metadata; an
  answer proves the admin → vault round trip.

## SY.admin HTTP routes

Served by SY.admin on the motherbee (`127.0.0.1:8080`, route table in `src/bin/sy_admin.rs`):

| Route | Admin action |
| --- | --- |
| `GET /hives/{hive}/vault/secrets?prefix=&tenant_id=&resource_type=&ilk=&tags=&limit=&cursor=` | `vault_list`, in pages |
| `POST /hives/{hive}/vault/secrets` body `{key, value, metadata}` | `vault_put` |
| `GET /hives/{hive}/vault/secrets/{key}/metadata` | `vault_get_metadata` |
| `GET /hives/{hive}/vault/secrets/{key}` | `vault_get` |
| `DELETE /hives/{hive}/vault/secrets/{key}?tenant_id=` | `vault_delete` |
| `PUT /hives/{hive}/vault/secrets/{key}/assigned` body `{tenant_id?, assigned_nodes?, assigned_ilks?, resource_type?}` | `vault_assign` |
| `POST /hives/{hive}/vault/secrets/{key}/rotate?tenant_id=` body `{value}` | `vault_rotate` |
| `POST /hives/{hive}/vault/secrets/{key}/rollback?tenant_id=` | `vault_rollback` |

The put metadata accepts `owner_node` (resolved to `ilk`) and `assigned_nodes` (resolved to
`assigned_ilks`). The assign's `resource_type` is normalized as a put's.

The metadata route answers for every key, owned, assigned and other tenants' secrets included
(the list rule above); the value route still follows the read rules.

## Links

- [SY.identity](sy-identity.md): the SHM SY.vault reads for callers and tenants.
- [SY.storage](sy-storage.md): the main consumer of `storage_postgres_url`.
- [Operations](../reference/operations.md): first boot, where the postgres secret is loaded.
- `docs/ilk-tenant-model-v1.md` §2.2: the tenant and secret model the code cites.
