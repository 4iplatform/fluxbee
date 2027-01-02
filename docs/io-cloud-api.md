# SY.cloud — API for Fluxbee Cloud

> **For the Fluxbee Cloud developers.** You do not need to know fluxbee's internals.
>
> Contract as of **fluxbee 0.1.243** (2027-01-02). Read from the code,
> operation by operation; §10 lists what was also checked live on the PROD hive. §9 lists what
> changed for Cloud in each release. The model
> behind it: `docs/ilk-tenant-model-v1.md`
> (an identity is the actor and is never duplicated; a tenant is a cost center, a workspace of the
> system, never a company).
>
> **Tenant, not company.** Fluxbee sees tenants only. Cloud associates each of its companies with
> a tenant (today one to one); companies, members and billing are Cloud's.

---

## 1. What SY.cloud is

A fluxbee **hive** is a private installation. Its services (the vault, the identity registry, the
node launcher) talk over an internal network with no HTTP door. Fluxbee Cloud still has to manage
its customers inside a hive: create a tenant, store its credentials, list them, launch a node.

**SY.cloud is the one door for that, and it is narrow on purpose.** It is a service of the hive
itself, on its motherbee. It publishes **one HTTPS endpoint** and knows a fixed list of operations
(§5). It is not a general API with an allowlist on top: an operation it does not know does not
exist as a path. Behind it, the hive's admin checks every request again (§3), in case SY.cloud
itself were compromised. Up to 0.1.181 the same door was a node named IO.cloud (§9).

---

## 2. Connecting

```text
  Fluxbee Cloud
        │  POST https://<hive public host>/e/<ich>
        │  Authorization: Bearer <token>
        │  Content-Type: application/json
        ▼
  SY.edge (the only piece on the internet)
    0. is Host the hive's name?     no → 404 (two Host headers → 400)
    1. is <ich> published?          no → 404
    2. is the method POST?          no → 405
    3. does the bearer match?       no → 401
    4. does the body fit in 64 KiB? no → 413
    5. is it whole within 30 s?     no → 408
    → removes Authorization: it never travels inside
        ▼  (the hive's internal network)
  SY.cloud   translates {op, tenant_id, params} into one hive action
        ▼
  SY.admin   checks the request again and runs it
```

**The URL** is `https://<hive public host>/e/<ich>`. The operator gives it to you (§7). The door
answers that host only: another name for the same server (an alias, a domain that points to it)
answers 404.

**The ICH is not a secret.** It is the id of SY.cloud's channel, made from the channel's type
(`cloud`) and its name (`door`), so it is the same on every installation:
`ich:ce77906d-1dab-5fdf-a00a-28f621ab4e3e` (§9). **The only protection of the endpoint is the
bearer.**

**The bearer** is one static token for the whole installation, for every operation and every
tenant:

- accepted prefixes are exactly `"Bearer "` and `"bearer "`; `BEARER <token>` answers **401**;
- compared in constant time; an empty secret never authorizes;
- minted by the hive's admin when the operator publishes the endpoint, stored in the hive's vault,
  and shown **once**. Nobody can read it back afterwards: if it is lost, it is rotated (§7);
- after a rotation on the same edge the **previous token keeps working for 10 minutes**, so a
  request in flight is not refused at the switch. It is a safety net, not a migration window. The
  grace lives only in the edge's memory, and the edge keeps one previous token: an edge restart or
  another rotation within those 10 minutes ends it. A door moved to another edge keeps none: the
  old door closes at once (0.1.139, §7).

**The certificate** on PROD comes from Let's Encrypt, and the hive renews it before it expires.
Validate it against the system's CAs; never pin it.

PROD:

```text
Host   https://hive-k3m9x7q2.fluxbee.ai
URL    https://hive-k3m9x7q2.fluxbee.ai/e/ich:ce77906d-1dab-5fdf-a00a-28f621ab4e3e
Token  given by the operator, never published here
```

---

## 3. The envelope and the three rules

Every request is one JSON object:

```jsonc
{
  "op":         "list_tokens",       // required, exact and case-sensitive (no trim)
  "tenant_id":  "tnt:<uuid>",        // the tenant the op acts on; see rule 3
  "params":     { },                 // per op (§5); absent = {}
  "request_id": "<your uuid>"        // optional, strongly recommended: it is the trace key
}
```

Extra fields at the root are ignored. The body limit is 64 KiB, applied to the raw body and again to
the internal envelope, so the useful budget is somewhat less.

**Rule 1 — each op takes the params listed for it.** SY.cloud rebuilds the hive request from those
fields. Other fields are ignored, except where an op refuses them (it says so).

**Rule 2 — `result` is the hive service's reply, untouched.** SY.cloud does not rewrite results.
An error of the service comes back as `status:"error"` with the service's `error_code`.

**Rule 3 — the tenant is at the envelope root.**

- `tenant_id` goes **at the root, next to `op`**. A `tenant_id` inside `params` is **refused**
  (`INVALID_REQUEST`), not ignored.
- It must be canonical (`tnt:` + a hyphenated, lowercase UUID) and it is **never the root tenant**
  (`tnt:00000000-0000-0000-0000-000000000001`, which holds the system and its nodes): that answers
  `TENANT_ROOT_PROTECTED` (`register_human`: `TENANT_ROOT_NOT_REGISTRABLE`).
- **A tenant is a cost center: what a person or a node is charged to.** It is not a permission and
  not a boundary.
- **Ops that act on a tenant act on that one:** its credentials, its name, the people and nodes
  charged to it, its own lifecycle, its legal entity (§5.11). Something of another tenant answers exactly like something
  that does not exist (`exists:false`, `KEY_NOT_FOUND`). A credential key another tenant holds
  answers `KEY_TAKEN` on `put_token`, because keys share one namespace.
- **A person is not owned by a tenant, only charged to one.** Reading a person by id, reading their
  details, and deleting or restoring their account take no tenant. `set_ilk_tenant` charges them to
  another tenant.
- **Ops with no tenant:** `create_tenant` (the tenant does not exist yet), `list_tenants`,
  `list_cloud_actions`, `get_ilk` and `get_ilk_details`, and `delete_ilk` and `restore_ilk`.
- **The exposure ops refuse one** (§5.8): an exposure is the installation's, not a tenant's, so any
  envelope `tenant_id` but `null` answers `INVALID_REQUEST` there (`null` reads as absent).
  `list_hives` refuses one the same way (§5.10): the hives are the installation's.

The hive's admin checks rule 3 again on its side for every relayed op, and the vault and the
identity registry refuse anything of another tenant themselves.

**The tenant is trusted as sent.** The bearer is a platform credential: whoever holds it can name
any tenant. Choosing the right tenant for the person in the session is Cloud's job (§8).

---

## 4. Responses and errors

### 4.1 Two error shapes

| shape | who | how to tell |
|---|---|---|
| `{"ok":false,"error_code":"…","message":"…"}` with a real HTTP status | **the edge** answered: a 4xx, a 503 or a 502 `HANDLER_UNREACHABLE` never reached SY.cloud; a 504 or another 5xx may have (unknown, §6) | has `ok`, no `status` |
| `{"status":"error","error_code":"…","error_detail":…}` with **HTTP 200** | **SY.cloud or the hive**: it arrived and failed | has `status`, no `ok` |

**A business error comes back with HTTP 200.** Checking `r.ok` is not enough:

```js
const r = await fetch(url, { method: 'POST', headers, body });
if (r.status !== 200) {               // the edge: 400 401 404 405 408 413 500 502 503 504
  const e = await r.json().catch(() => ({}));
  throw new EdgeError(r.status, e.error_code, e.message);
}
const body = await r.json();
if (body.status !== 'ok') throw new HiveError(body.error_code, body.error_detail, body.request_id);
return body.result;
```

### 4.2 Fields of every SY.cloud reply

| field | when | what |
|---|---|---|
| `status` | always | `"ok"` or `"error"` |
| `op` | always (when the request named one) | the op |
| `handled_by` | always | e.g. `"SY.cloud@motherbee"` |
| `ich` | always | echo of the channel |
| `request_id` | always when you sent one | send one per attempt: it is how the operator finds the trace |
| `result` | `ok` (`register_human` answers flat, §5.2) | the service's reply |
| `error_code` | **every error** | match on this, never on the text |
| `error_detail` | errors | text; an object when the service gave no text |

### 4.3 Codes SY.cloud itself writes

| `error_code` | meaning |
|---|---|
| `INVALID_REQUEST` | a missing or malformed field, an unknown op, a `tenant_id` inside `params`, a reserved key, an envelope `tenant_id` on an exposure op (§5.8), a param a `cd_*` op does not take (§5.9) |
| `TENANT_ROOT_PROTECTED` | the op named the root tenant |
| `UNAUTHORIZED` | the hive's admin refused the request (its own re-check of §3). Seeing it means a bug, not a client error |
| `ADMIN_UNAVAILABLE` | SY.cloud reached no answer from the hive in time (§6): **the outcome is unknown** |
| `IDENTITY_SHM_UNAVAILABLE` | a fast identity read could not read the registry; retry |

The service codes of each op are in §5.

### 4.4 An answer too large for one frame: `REPLY_TOO_LARGE`

The hive's answer reaches SY.cloud in one mesh frame, at most 128 KiB, less 1 KiB the router keeps
for itself. When an answer does not fit, the hive sends `error_code: "REPLY_TOO_LARGE"` in its
place (HTTP 200, like every hive error), at once, never a silent timeout. Its `error_detail` is an
object:

| field | what |
|---|---|
| `message`, `action` | what was too large |
| `size`, `max` | the answer's bytes and the most an answer may take |
| `paging` | for a list: the params to page (`params`), the field naming the next page (`next`) and the one holding the rows (`rows`), in the hive's own names: for `list_tokens` it says `filter.limit`, which you send as `params.limit` |
| `suggested_limit` | for a list: about how many rows fit half a frame |
| `read_only` | `true` when the action only reads, so asking again changes nothing |
| `outcome` | the action's own `status`, `error_code` and ids |
| `action_ran` | `true` for an action that changed something: **it ran**; read its effect back, never send it again to see its answer |
| `source` | the hive service's own text, when its answer did not fit its hop to the admin |

It never names one of the hive's own HTTP routes: Cloud reaches the hive only through SY.cloud.
For `list_tenants`, `list_tokens` and `list_nodes`, send the op again with `params.limit` set to
`suggested_limit` and follow `next_cursor`. Another op's answer has no smaller form. `get_usage`
pages already (§5.5), and so does `get_legal_entity` (§5.11).

A `params.cursor` that is not a `next_cursor` of the same op is refused with
`INVALID_CURSOR`. A `params.limit` that is not a whole number from 1 is refused with
`INVALID_REQUEST` by SY.cloud, before the hive is asked. A list the hive gathers page by page is no
snapshot: a row written or removed meanwhile may be in it or not, though never twice.

---

## 5. Operations

| op | kind | tenant | what |
|---|---|---|---|
| `create_tenant` | relay | none | create (or find) a tenant |
| `update_tenant` | relay | yes | edit your tenant: name, domain, status (suspend, reactivate), settings, sponsor |
| `get_tenant` | relay | yes | your tenant's whole record, and how many people and nodes are charged to it |
| `list_tenants` | relay | none | every tenant but the genesis one, deleted ones included |
| `delete_tenant` / `restore_tenant` | relay | yes | mark your tenant deleted / undo it |
| `register_human` | local | yes | a person's account, charged to your tenant |
| `set_ilk_tenant` | relay | yes | charge a person to your tenant |
| `get_ilk` | local | none | fast existence + summary of an identity |
| `list_ilks` | local | yes | the identities charged to your tenant |
| `get_ilk_details` | relay | none | everything about one identity |
| `delete_ilk` / `restore_ilk` | relay | none | delete a person's account / undo it |
| `put_token` | relay | yes | store a credential, and say which nodes use it |
| `assign_token` | relay | yes | change which nodes use a credential |
| `list_tokens` | relay | yes | your credentials: metadata, who uses them and use, never the value |
| `delete_token` | relay | yes | delete one credential |
| `provision_node` | relay | yes | launch an `IO.*` node |
| `list_nodes` | relay | yes | your tenant's nodes on every hive, with their state |
| `get_node_status` | relay | yes | one node's status |
| `start_node` / `stop_node` / `delete_node` | relay | yes | start, stop (it stays stopped) or delete a node you launched |
| `get_usage` | relay | yes | your tenant's model calls, one record each: by period, or as they arrive |
| `list_cloud_actions` | local | none | this list, from the hive itself |
| `publish_exposure` | relay | refused | publish a web host of the hive that leads to one upstream (from 0.1.148, §5.8) |
| `enable_exposure` | relay | refused | open an exposure for a while, or renew it |
| `disable_exposure` | relay | refused | close an exposure: its links and sessions end |
| `unpublish_exposure` | relay | refused | remove an exposure and its host |
| `issue_exposure_link` | relay | refused | a one-time link that lets a person into an open exposure |
| `list_exposures` | relay | refused | the exposures and their states |
| `cd_deploy` | relay | yes | deploy a package into a grouping: a new Digital Executive with its email, or a connection or a capability of one (§5.9) |
| `cd_upgrade` | relay | yes | take one deployment, in place, to another version of its package, or to its version with other blanks (from 0.1.186, §5.9) |
| `cd_rollback` | relay | yes | take one deployment back, in place, to one of its last three versions (from 0.1.186, §5.9) |
| `cd_get` | relay | yes | one deployment, its state, its versions, its nodes and their status; from 0.1.241, the door of a connection whose channel is called in |
| `cd_list` | relay | yes | your tenant's deployments |
| `cd_remove` | relay | yes | remove a deployment (a connection, a capability), or a whole Digital Executive |
| `cd_catalog` | relay | yes | the packages your tenant is offered, with their forms and a connection's sheet |
| `cd_tree` | relay | yes | your tenant's Digital Executives, their parts, connections and deployments |
| `set_ed_settings` | relay | yes | change one of your EDs' settings: its zone, country, region and default language (from 0.1.184, §5.9) |
| `list_hives` | relay | refused | the installation's hives: what each is and whether it runs now (from 0.1.204, §5.10) |
| `set_legal_entity` | relay | yes | name your tenant's legal entity: the first call creates it, any other renames it (from 0.1.211, §5.11) |
| `set_position` | relay | yes | write one position of your legal entity, whole: created or replaced (from 0.1.211, §5.11) |
| `remove_position` | relay | yes | remove one position of your legal entity (from 0.1.211, §5.11) |
| `get_legal_entity` | relay | yes | your legal entity: its name and a page of its positions (from 0.1.211, §5.11) |
| `update_person` | relay | yes | change a person's name, phones or other emails, never the account's email (from 0.1.211, §5.11; `phones` from 0.1.212, `emails` from 0.1.217) |

*relay* = SY.cloud turns it into a hive admin action; *local* = SY.cloud answers it itself, the fast
identity reads straight from the hive's registry in memory. *refused*: the op takes no tenant and
refuses one (§3). Examples use:

```bash
URL="https://hive-k3m9x7q2.fluxbee.ai/e/ich:ce77906d-1dab-5fdf-a00a-28f621ab4e3e"
TOK="<the token>"
post() { curl -sS -m 35 -X POST "$URL" -H "Authorization: Bearer $TOK" \
              -H 'Content-Type: application/json' -d "$1"; echo; }
```

### 5.1 Tenants

#### `create_tenant`

| field | | |
|---|---|---|
| `tenant_id` (root) | ignored | the tenant does not exist yet |
| `params.name` | required | non-empty |
| `params.domain` | recommended | **the dedup key** (lowercased) |
| `params.status` | optional | `pending` \| `active` \| `suspended`; SY.cloud defaults it to `active` |
| `params.settings` | optional | JSON object |
| `params.sponsor_tenant_id` | optional | `tnt:<uuid>` of an existing tenant |

```json
{"status":"ok","op":"create_tenant","result":{"status":"ok","tenant_id":"tnt:94cd37b8-…",
 "created":true,"matched_by":null,"sponsor_tenant_id":null}}
```

**Idempotent, by finding an existing tenant:** first by `domain`, then by `name` (trimmed,
lowercase). A match returns that tenant with `created:false` and `matched_by:"domain"|"name"` and
**changes nothing in it**. The match is global to the hive, so always send `domain`, and always
read `created` and `matched_by` before assuming the tenant is yours.

Errors: `INVALID_REQUEST` (bad `status`, a non-string field), `INVALID_SPONSOR_TENANT`. For this op
`error_detail` is always the constant `"failed to create tenant"`: the information is in the code.

#### `update_tenant`

| field | | |
|---|---|---|
| `tenant_id` (root) | required | the tenant you edit |
| `params.name` | optional | non-empty |
| `params.domain` | optional | lowercased; `""` or `null` clears it |
| `params.status` | optional | `active` or `suspended` |
| `params.settings` | optional | a JSON object; replaces the settings |
| `params.sponsor_tenant_id` | optional | another tenant (`tnt:<uuid>`, never the genesis one), or `null` to clear it |

At least one. **Any other field is refused**, and so is `pending`, which stays the operator's.

- **Suspending a tenant:** its nodes get no credentials (they drop the ones they hold) and no node of
  it starts (`TENANT_NOT_ACTIVE`). The nodes that run keep running. **Reactivating it:** they get
  their credentials back, and the ones that died are relaunched within a minute.
- The genesis tenant is never edited (`TENANT_ROOT_PROTECTED`).

```json
{"status":"ok","op":"update_tenant","result":{"status":"ok","tenant_id":"tnt:94cd37b8-…","sponsor_tenant_id":null}}
```

It does not return the tenant: read it again with `get_tenant`.

| `error_code` | when |
|---|---|
| `TENANT_NAME_TAKEN` | another tenant has that name (case and spaces ignored), including one marked deleted |
| `TENANT_DOMAIN_TAKEN` | the same for the domain |
| `TENANT_NOT_FOUND` / `TENANT_DELETED` | |
| `INVALID_SPONSOR_TENANT` / `INVALID_SPONSOR_RELATION` | the sponsor does not exist / it is the tenant itself or makes a cycle |
| `INVALID_REQUEST` | nothing to change, an empty name, `pending`, a bad value, another field |

A refused update changes nothing. Keeping the tenant's current name or domain is not a conflict.

#### `get_tenant`

`tenant_id` at the root. The whole record, from the hive's identity store:

```json
{"status":"ok","op":"get_tenant","result":{"status":"ok","tenant_id":"tnt:…",
 "tenant":{"tenant_id":"tnt:…","name":"Acme","domain":"acme.com","status":"active","settings":{},
           "sponsor_tenant_id":null,"deleted_at_ms":null},
 "sponsor":null,"children":[],"child_count":0,"ilk_count":4,"people_count":2,"node_count":2,
 "is_root":true,"is_sponsor":false}}
```

- `people_count`: the people charged to it (accounts, contacts, pending signups; not the deleted
  ones). `node_count`: the node identities charged to it. `ilk_count`: every identity.
- A deleted tenant answers with `deleted_at_ms` set.
- `is_root` means it has no sponsor; the genesis tenant itself is refused (`TENANT_ROOT_PROTECTED`).

#### `list_tenants`

No tenant. Every tenant but the genesis one, deleted ones included (with
`deleted_at_ms`, so you can restore them): `result: {"status":"ok","count":2,"total":2,"tenants":[{tenant_id,
name, domain, status, settings, sponsor_tenant_id, child_count, ilk_count, people_count, node_count,
is_root, is_sponsor, deleted_at_ms}, …]}`, in the order of their ids.

| field | | |
|---|---|---|
| `params.limit` | optional | at most this many tenants, a whole number from 1 (SY.cloud refuses anything else with `INVALID_REQUEST`); without it, every one, as before |
| `params.cursor` | optional | the `next_cursor` of the page before, a string (anything else is refused) |

With `limit`, `result.next_cursor` is there while more tenants follow: send the same op with
`params.cursor` set to it, until a page has none. `total` is how many there are in all. See
§4.4 for an answer too large for one frame.

#### `delete_tenant` / `restore_tenant`

`tenant_id` at the root, no params. Delete **disables** the tenant: it is marked deleted,
reversibly, and its name and domain stay reserved. **No person is marked**, whatever they are: an
account, a contact known through a channel (a Slack user, a phone that wrote in), a signup never
completed. They keep their identity, their emails and their phones, and `set_ilk_tenant` charges
them to another tenant. Restore brings the tenant back as it was. Only the operator purges, and
only once nobody is charged to it.

While it is deleted, like while it is suspended, its nodes do not start and its credentials are not
handed out (§5.3, §5.4). The pages its nodes published stay up until they expire (§5.7).

- delete: `{"status":"ok","tenant_id":…,"state":"deleted","already_deleted":false,"people_charged":3}`;
  idempotent (`already_deleted:true`). `people_charged` counts the people still charged to it.
- restore: `{"status":"ok","tenant_id":…,"state":"active","people_charged":3}`.
- Errors:
  - `TENANT_HAS_NODES`: node identities live in it (kill its nodes first).
  - `TENANT_HAS_CHILDREN`: it sponsors other tenants.
  - `TENANT_NOT_DELETED` (restore), `TENANT_NOT_FOUND`.
  - `TENANT_DELETED` (restore): its sponsor is marked deleted; restore the sponsor first.

### 5.2 People (identities, "ilk")

#### `register_human` (local)

`tenant_id` at the root; **`params` is a `frontdesk_handoff`**:

| field | | |
|---|---|---|
| `params.type` | required | `"frontdesk_handoff"` |
| `params.schema_version` | required | `1` (a number) |
| `params.operation` | required | `"complete_registration"` |
| `params.subject.display_name` | required | the person's name, a string with text |
| `params.subject.email` | required | a real address; the person's account key, in the whole hive |
| `params.subject.phone` | optional | a string; the person's phone, kept as one of their phones (from 0.1.212): 6 to 15 digits, with a `+` first if it has one, and only spaces, dots, hyphens or brackets between |
| `params.subject.company_name`, `.attributes` | optional | stored on the identity; a string, and an object |

A required field missing or empty, or a field of another type, is refused with `INVALID_REQUEST`
before anything is created; `error_detail` names the field (0.1.137 for `display_name` and the
types of `phone`, `company_name` and `attributes`, which went on to the frontdesk before). From
0.1.212 a registration adds its phone to the person's and never removes one (`update_person`
writes the whole list). From 0.1.213 a `phone` that is no phone is refused with `INVALID_REQUEST`
(`error_detail` names `params.subject.phone`), before anything is created. From 0.1.220 a phone
someone else of your tenant already has refuses nothing: the person is registered, the phone
stays with who had it, and the person keeps it as what they typed, in
`identification.claimed_phone` (`get_ilk_details` shows it), which never identifies or joins
anyone. `update_person` with that phone is what joins a contact who wrote from it (§5.11). (From
0.1.213 to 0.1.219 it was refused with `ADDRESS_TAKEN`.)

**One email is one account, in the whole hive.** The person is charged to the tenant at the root;
their email, the account's, belongs to no tenant: it names the person in the whole installation.

**The email is vouched.** The hive takes the email Cloud sends as the person's own, and keeps it
as their `email` identifier (`get_ilk_details` shows it in `identifiers`, with
`source: "registration"`). An email someone only typed in a conversation is kept as
`identification.claimed_email` (`get_ilk_details` shows it), and it never identifies or joins
anyone. Send only emails Cloud has verified.

- **A new email:** SY.cloud creates the person, hands them to the hive's frontdesk, and answers
  **flat** (no `result`):

  ```json
  {"status":"ok","op":"register_human","ilk_id":"ilk:…","registration_status":"complete",
   "success":true,"merged":false,"human_message":"…"}
  ```

- **An email that already has an account:** nothing is created and nothing is handed to the
  frontdesk. The answer names the account and the tenant it is charged to:

  ```json
  {"status":"ok","op":"register_human","ilk_id":"ilk:…","registration_status":"complete",
   "tenant_id":"tnt:…","existing":true,"success":true,"merged":false}
  ```

  To charge it to your tenant, call `set_ilk_tenant`.
- **A signup that was never completed** (from any tenant) is picked up by the next
  `register_human` of that email, charged to the new tenant.
- **An email someone already wrote from to an ED of your tenant** (a contact, who never
  registered): the registration completes that same identity (from 0.1.220). `ilk_id` is the
  contact's own, so what the ED kept for them, their cases and their conversations, stays theirs;
  the answer is the new email's, `merged: false`.
- **The same email in other tenants.** Once the account is registered, every contact who wrote
  from that email to an ED of another tenant is joined to the account: their old id answers as
  the account from then on, with no end.
- **An email a person charged to your tenant already holds** as their vouched email, with no
  account yet (registered through another door, such as `IO.api`): the new identity merges into
  that person. The answer has `merged: true`, `ilk_id` the person's, and `merged_from_ilk_id` the
  identity SY.cloud created for the request.
- Errors:
  - `TENANT_DELETED`: your tenant is marked deleted.
  - `ADDRESS_TAKEN`: the email is a Digital Executive's (§5.9), the mailbox its conscious reads,
    where a proof code would reach it. Nothing is created and nothing is handed to the frontdesk.
    It is final: the person signs up with another email. A removed Digital Executive's email
    answers `ILK_DELETED` until the operator purges it. This answer comes after Cloud's own proof
    of the email, whose code would already have reached the ED: **ask `get_ilk` by that email
    first** (from 0.1.172): an ED's email answers its summary with `virtual: true`, whatever tenant
    the ED is charged to, and Cloud sends no code to it. An answer without `virtual` comes from a
    hive older than 0.1.172: treat it as unknown.
  - `TENANT_ROOT_NOT_REGISTRABLE`, `ILK_DELETED` (that account is marked deleted: restore it).
  - `INVALID_REQUEST`: the handoff's shape, or an email that is not one address: a local part, one
    `@` and a domain with a dot, with no spaces, at most 256 bytes (`error_detail` says what an
    email takes, never the email). Nothing is created.
  - `IDENTITY_UNAVAILABLE`: the identity registry did not answer; send it again (below).
  - On a frontdesk refusal, `success:false` with its code, and the identity stays temporary. The
    frontdesk's codes are lowercase. `identity_unavailable` (the identity registry did not answer
    in time, or (0.1.139) the frontdesk could not read it for the moment; the frontdesk keeps the
    case open): send it again (below). `missing_required_fields` and `invalid_request`: fix the
    request. Any other (`tenant_unresolved`, `tenant_not_registrable`, `register_failed`,
    `in_conversation`, `unknown`) is final: give the operator the `request_id`.
    `tenant_unresolved` says the frontdesk's copy of the registry (the hive's shared memory, which
    it reads) does not hold the identity SY.cloud created for the request. The identity may still
    exist in the registry: the `request_id` lets the operator find out.
- **When the frontdesk gives no verdict**, the answer is one of these codes. When the frontdesk
  sent an error, the answer also names the person (`ilk_id`), and (0.1.137) `error_detail` starts
  with the frontdesk's own code when it gave one (`"ai_runtime_error: …"`).

  | `error_code` | what happened | what Cloud does |
  |---|---|---|
  | `FRONTDESK_UNAVAILABLE` | the frontdesk could not be reached (at once), did not answer within 20 s (§6), or (0.1.137) answered with an error that says sending the request again may pass. Today's frontdesk sends no such error for a registration: it runs up to 8 at once and drops one that finds no place unanswered, which is the 20 s wait | send it again after a few seconds, a few times at most (below) |
  | `FRONTDESK_REJECTED` | the frontdesk answered with an error that does not say so: it failed on this registration, and may have done part of it | do not resend it in a loop: read the person (`get_ilk` by email: its `registration_status`) and give the operator the `request_id` |
  | `INVALID_FRONTDESK_RESPONSE` | the frontdesk answered something that is neither its verdict nor an error: a fault on the hive's side | as `FRONTDESK_REJECTED` |

  **Sending `register_human` again is safe**, and on the codes above that say so, or a 504 from
  the edge, it is what to do: the same params with a new `request_id`, about 3 times at most,
  waiting longer each time; then stop and give the operator the last `request_id`. Each try the
  frontdesk does not answer holds SY.cloud, which serves one request at a time (§6), for 20 s.
  One email is one account, so a retry takes over the temporary identity an earlier attempt
  left, or answers `existing: true` when that attempt completed after all.

#### `set_ilk_tenant`

`tenant_id` at the root (the tenant to charge the person to) + `params.ilk_id`. A tenant is a cost
center, so this grants and revokes nothing; the person keeps their identifiers (their emails,
their phones), each in the scope it was written in (`get_ilk_details`).

```json
{"status":"ok","op":"set_ilk_tenant","result":{"status":"ok","ilk_id":"ilk:…","tenant_id":"tnt:…",
 "previous_tenant_id":"tnt:…","changed":true}}
```

- Already charged there: `changed:false`.
- Any person: an account from anywhere; a contact that never registered (a temporary) only out of
  a deleted tenant, which is how a deleted tenant is emptied. A contact of an active tenant
  stays: that tenant registers it. Every change is recorded in the hive.
- Errors:
  - `DUPLICATE_EMAIL`: another registered person of that tenant, deleted or not, already holds
    the email this person registered with.
  - `TENANT_NOT_ACTIVE` (pending or suspended), `TENANT_DELETED`, `TENANT_NOT_FOUND`,
    `TENANT_ROOT_PROTECTED`.
  - `INVALID_TENANT_TRANSITION` (a contact of a tenant that is not deleted),
    `ILK_TYPE_MISMATCH` (not a person), `ILK_NOT_FOUND` (or deleted).
  - `ILK_VIRTUAL`: the identity is a Digital Executive (§5.9), which stays in its tenant (since
    0.1.153). `IDENTITY_UNAVAILABLE`: the hive could not tell whether it is one; nothing changed,
    send it again.

#### `get_ilk` (local, fast)

Exactly one selector: `params.ilk_id` (`ilk:<uuid>`) or `params.email` (an account's or a Digital
Executive's email; ASCII case-insensitive, surrounding spaces ignored). No tenant needed.

| request | answer |
|---|---|
| `ilk_id` | `{"exists":true,"ilk":{…summary…}}`, whatever tenant it is charged to |
| `email` | the Digital Executive or the Fluxbee Cloud account that email names, whatever tenant it is charged to: `{"exists":true,"ilk":{…}}`; nobody: `{"exists":false,"ilk":null}` |

The summary is `{ilk_id, ilk_type, registration_status, tenant_id, display_name, pending_signup,
virtual}`; `registration_status` is `temporary`, `partial`, `complete` or, from 0.1.227, `registering`
(a temporary person the frontdesk is registering: not registered yet, §9); `tenant_id` is what the
person is charged to, and `pending_signup` is `true` for a signup
nobody finished: a temporary person holding an account's email. The next `register_human` of that
email takes it over. `virtual` (from 0.1.172, always present) is `true` for a Digital Executive
(§5.9), a `human` whose mailbox its AI conscious reads, and `false` for anyone else: before
sending a signup's proof code, ask `get_ilk` by its email, and send none to an ED (`register_human`
refuses its email anyway, `ADDRESS_TAKEN`). A removed ED is not found (`exists: false`), while
`register_human` answers its email `ILK_DELETED` until the operator purges it.

**By email, one identity at most** (from 0.1.182, FINDINGS A-399): the one identity that email
names for the whole installation, whatever tenant it is charged to: the ED whose email it is, or
the Fluxbee Cloud account's person. Otherwise nothing. The answer has no `matches`:

```json
{"result":{"exists":true,"ilk":{…}}}        // the ED, or the account (the usual case)
{"result":{"exists":false,"ilk":null}}      // first time: register_human
```

By email, an envelope `tenant_id` is optional. One is checked as rule 3 says (canonical, never the
root tenant) and changes nothing in the answer. An email only one tenant knows someone by (a
contact who wrote in from it, a person's other email, a person registered with no account) names
no account and is not found. An email is never both an ED's and an account's: the hive refuses
each to the other.

#### `list_ilks` (local, fast)

`tenant_id` at the root: the identities charged to it.
`result: {"tenant_id":…,"count":2,"ilks":[{ilk_id, ilk_type, registration_status, tenant_id, display_name, pending_signup, virtual}]}`.
A Digital Executive (§5.9) is among them as a `human` with `virtual: true` (from 0.1.172), and its
nodes' identities too; `cd_tree` says which parts are each ED's.

A contact merged into a person (a registration's merge, `update_person`'s `emails` or `phones`)
leaves the list as it merges (from 0.1.218, FINDINGS A-507). From 0.1.220 its old id answers as the
person it merged into, with no end: `get_ilk` gives that person, under the person's own `ilk_id`,
and `get_ilk_details` too (`alias_resolved: true`). An id Cloud kept for the contact still names
the person; compare by the `ilk_id` an answer carries.

#### `get_ilk_details` (relay)

`params.ilk_id` **or** `params.email` (the account). No tenant needed; by email, an envelope
`tenant_id` is checked and changes nothing, as for `get_ilk`. The full record from the registry's
database:

```jsonc
{"status":"ok","op":"get_ilk_details","result":{
  "status":"ok","ilk_id":"ilk:…","canonical_ilk_id":"ilk:…","alias_resolved":false,
  "ilk":{"ilk_id":"ilk:…","ilk_type":"human","registration_status":"complete","tenant_id":"tnt:…",
         "identification":{"display_name":"…","company_name":"…","attributes":{}},
         "channels":[],
         "identifiers":[
           {"type":"email","identifier":"juan@acme.example","scope":"installation",
            "source":"registration","written_by":"SY.frontdesk.gov@motherbee","written_at_ms":1797033604000},
           {"type":"phone","identifier":"+541155550100","scope":"tnt:…",
            "source":"registration","written_by":"SY.frontdesk.gov@motherbee","written_at_ms":1797033604000}]},
  "tenant":{"tenant_id":"tnt:…","name":"…","domain":"…","status":"active",…}}}
```

- The name field is **`identification.display_name`**. `identification` holds no `email` and no
  `phone`: they are in `identifiers`.
- **`identifiers`** is what the identity is known by outside: a person's emails and phones, and
  how a medium named them when they wrote in. Each is `{type, identifier, scope, source,
  written_by, written_at_ms}`:
  - `type`: the medium, `email` or `phone` for a person's own data;
  - `scope`: `installation` for the one the whole installation knows them by (a Fluxbee Cloud
    account's email, an ED's own email), or the id of the tenant that knows them by it (a phone,
    another email, an address a contact wrote from);
  - `source`: `registration` (a registration vouched it: `register_human`'s email and phone, an
    ED's email at its birth), `edit` (`update_person` added it) or `io` (an IO wrote it);
  - `written_by` and `written_at_ms`: the node that wrote it, and when.
- **`channels`** is the channels a node connects for the identity, each `{ich_id, channel_type,
  node}`: the channel's id, its medium and the node that operates it. A channel holds no address
  and no switch: it is there while its node connects it, and goes when that node is retired. A
  person has none; an ED has one for each connection whose IO connected (its mailbox).
- `ilk.tenant_id` and the `tenant` block are what the person is charged to.
- An identity that does not exist answers `NOT_FOUND` (by email too).

#### `delete_ilk` / `restore_ilk`

`params.ilk_id`. No tenant needed. **People only**: node identities belong to the hive's orchestrator.
Delete **marks** a person's account (reversible; its identifiers, its email among them, stay
reserved until the operator purges). Idempotent.

- delete: `{"status":"ok","ilk_id":…,"state":"deleted","already_deleted":false}`;
  restore: `{"status":"ok","ilk_id":…,"state":"active"}`.
- A person also comes back while the tenant they are charged to is deleted, still charged to it;
  `set_ilk_tenant` then moves them.
- Errors: `ILK_NOT_FOUND`, `ILK_TYPE_MISMATCH` (not a person), `ILK_NOT_DELETED` (restore),
  `ILK_KEY_CONFLICT` (restore: an identifier of theirs, their account's email above all, is now
  another identity's, another person charged to the same tenant has the email they registered
  with, or, from 0.1.181, one of their emails is a Digital Executive's, FINDINGS A-383),
  `ILK_VIRTUAL` (a Digital Executive, since 0.1.153: it ends with `cd_remove`, §5.9),
  `IDENTITY_UNAVAILABLE` (the hive could not tell whether it is one: send it again).

### 5.3 Credentials (the hive's vault)

**Keys share one namespace for the whole hive.** A key belongs to the tenant that wrote it. Name
yours `<provider>:<tenant_id>:<identifier>`, which also makes them easy to filter.

**Who uses a credential** (`docs/ilk-tenant-model-v1.md` §2.2). The tenant is who pays for its use;
it is not a permission. A credential is used by:
- **one node that owns it** (`owner_node`);
- **the nodes it is assigned to** (`nodes` in `put_token`, then `assign_token`): one or several, each
  charged to your tenant. Read them from `list_ilks` (the non-`human` identities);
- **every node of your tenant**, when it has neither: a *general* credential, the simple choice for
  a tenant's AI key in tests or a small setup.

A node uses one it owns, else one assigned to it, else its tenant's general one. The hive hands the
value out only while the tenant is active: a suspended tenant's nodes are refused it (and drop it);
while the hive cannot tell (its identity registry still loading), they keep what they have and retry.

#### `put_token`

| field | | |
|---|---|---|
| `tenant_id` (root) | required | the credential's tenant |
| `params.key` | required | 1–256 bytes of `[a-z0-9:_-]`, starting with `[a-z0-9]` |
| `params.value` | required | any JSON but `null`, ≤ 1 MiB serialized |
| `params.resource_type` | required (or in `params.metadata`) | normalized: lowercase, anything else → `_` (`"Google Calendar"` → `google_calendar`) |
| `params.owner_node` | optional | an `IO.*` node **that already exists**: it owns the credential and uses it |
| `params.nodes` | optional | the nodes it is assigned to: node names (`IO.slack.sales@motherbee`) or identity ids (`ilk:…`), each **existing and charged to your tenant**, never a person |
| (neither) | | a general credential: every node of your tenant uses it |
| `params.metadata` | optional | `description` (string) and `tags` (string array) |

```json
{"status":"ok","op":"put_token","result":{"status":"ok","key":"gmail:tnt:94cd37b8-…:sales","version":1,"changed":true}}
```

- **The same value again does nothing**: `changed:false`, the version stays, **and the metadata is
  not updated either**. To change `description` or `tags`, change the value; to change who uses it,
  `assign_token`.
- **A new value keeps who uses it**: refreshing an existing credential without `owner_node` or
  `nodes` leaves its owner and nodes as they are (it never becomes general by accident). Naming
  either replaces both.
- **A key reserved for its connection** (from 0.1.189; `list_tokens`: `has_value: false`,
  `version: 0`):
  - A connection's order reserves its credential's key for the connection's IO, with no value, so
    the order may come first.
  - Your `put_token` of the key's `resource_type` gives it its value (version 1) and keeps the IO.
    The IO is told and connects by itself.
  - A `put_token` of another type answers `RESOURCE_TYPE_MISMATCH`.
- **Metadata is a fixed schema.** Only `description` and `tags` are yours; the vault sets
  `tenant_id`, `resource_type`, `created_by` (the hive-side writer, never your user), `created_at`
  and `updated_at`. Other fields are dropped; a wrong type fails the write with `INVALID_VALUE`. Your
  provenance (who connected it, which account) goes in `tags`, e.g. `source:cloud`, `by:<ilk>`.
- **Order:** `provision_node` **before** a `put_token` with `owner_node` or `nodes` (a node must
  exist to own or use it). A credential the node needs at its first start is general, or assigned
  right after the node exists.
- The value's shape is not checked anywhere: a wrong shape fails when the node uses it. Shapes the
  hive's nodes expect today: `openai`/`anthropic` → `{"api_key":…}`; `postgres` →
  `{"postgres_url":"postgresql://user:pass@host:5432"}` (no database name); a Digital Executive's
  connections (§5.9, whose sheet names the fields): `imap` → `{"password":…}`.
- It does not check that the tenant exists.

| `error_code` | when |
|---|---|
| `KEY_TAKEN` | the key belongs to another tenant. It never moves |
| `RESOURCE_TYPE_MISMATCH` (409, from 0.1.189) | the key is reserved for a connection of another `resource_type`: put it with the key's own |
| `INVALID_REQUEST` | key charset/length, value over 1 MiB, missing field, `owner_node` not `IO.*` or not registered, a node in `nodes` that does not exist, is charged to another tenant or is a person, a reserved infrastructure key (`edge_channel_secret:*`, `edge_tls*`, `ssh:*`, `edge_door_*`, `acme_account*`, `web_exposure_key:*`) |
| `INVALID_VALUE` | metadata of the wrong type |
| `STORAGE_ERROR`, `ENCRYPTION_ERROR`, `MASTER_KEY_NOT_AVAILABLE` | the vault |

#### `list_tokens`

| field | | |
|---|---|---|
| `tenant_id` (root) | required | lists **only** that tenant's credentials |
| `params.resource_type` | optional | exact, in its normalized form |
| `params.prefix` | optional | key prefix |
| `params.limit` | optional | 1–1000; the vault's default is 200 |
| `params.cursor` | optional | the `next_cursor` of the page before |

The newest-written credentials come first, `params.limit` of them (200 without it), never every
credential at once. While more follow, `result.next_cursor` is there: send the same op with
`params.cursor` set to it (and the same filter) until a page has none. `result.total` is how many
credentials the filter matches. A page too large for one mesh frame comes back as
`REPLY_TOO_LARGE` (§4.4): send it again with `params.limit` set to its `suggested_limit`. A
credential written while you page moves to the front, so the pages are no snapshot.

**Never the value.** `result` is the vault's reply:

```json
{"status":"ok","op":"list_tokens","result":{"status":"ok","count":1,"secrets":[{
  "key":"gmail:tnt:94cd37b8-…:sales","version":1,"has_value":true,"access_count":0,"last_accessed_at":null,
  "metadata":{"tenant_id":"tnt:94cd37b8-…","resource_type":"gmail","created_by":"ilk:…",
              "created_at":"2026-10-13T17:57:39Z","updated_at":"2026-10-13T17:57:39Z",
              "description":"Sales Gmail","tags":["source:cloud"]}}]}}
```

- `access_count` / `last_accessed_at` move when a node reads the **value**, which nodes do when they
  load, not on every use: "a node took it", not "it was used". The vault does not know whether a
  credential works.
- `metadata.ilk` appears only for a credential with an owner (`owner_node`): its identity.
- `metadata.assigned_ilks` lists the identities of the nodes it is assigned to. A credential with
  neither `ilk` nor `assigned_ilks` is general.
- `has_value` (from 0.1.189): `false`, with `version: 0`, for a key reserved for its connection by
  the connection's order, still with no value. The connection waits (`waiting_credential`) for your `put_token`.
- A tenant with no credentials, or one that does not exist: `count:0`.

#### `assign_token`

`tenant_id` at the root + `params.key` + `params.nodes`: the nodes the credential is assigned to from
now on (names or `ilk:` ids, each existing and charged to your tenant, never a person). It replaces
the list; `[]` leaves it with none, so a credential with no owner becomes general again. The value
does not change.

```json
{"status":"ok","op":"assign_token","result":{"status":"ok","key":"slack:tnt:94cd37b8-…:bot",
 "assigned_ilks":["ilk:…","ilk:…"],"general":false,"changed":true}}
```

- `params.nodes` must be a list; `[]` is the explicit "no node".
- Every node that had it or has it now is told and reloads it; a node it was taken from stops using
  it. A node that loads its credential only when it starts (today `io.linkedhelper`) stops at its next
  restart or configuration.
- The same list again: `changed:false`, nobody is told.
- A node that is deleted stays listed in `assigned_ilks` (it reads nothing, and the credential does
  not become general because of it). To clean it, send `assign_token` with the nodes that exist, as
  `list_ilks` shows them: an id that no longer exists answers `INVALID_REQUEST`.
- It never reserves a key. On a key reserved for its connection (`has_value: false`, from
  0.1.189), `[]` leaves
  it with no node and no value, and a `put_token` after that makes it general.

| `error_code` | when |
|---|---|
| `KEY_NOT_FOUND` | the key does not exist or belongs to another tenant |
| `INVALID_REQUEST` | `params.nodes` missing or not a list; a node that does not exist, is charged to another tenant or is a person; a reserved infrastructure key |

#### `delete_token`

`tenant_id` at the root + `params.key`.

```json
{"status":"ok","op":"delete_token","result":{"status":"ok","key":"gmail:tnt:94cd37b8-…:sales","deleted":true}}
```

| `error_code` | when |
|---|---|
| `KEY_NOT_FOUND` | the key does not exist **or belongs to another tenant**: same code and same text, on purpose |
| `INVALID_REQUEST` | missing key, a reserved infrastructure key |

The hive announces the deletion to its nodes. A node that already loaded the value may keep using it
until it reloads; revoking the credential at the provider is what makes it useless.

### 5.4 Nodes

#### `provision_node`

| field | | |
|---|---|---|
| `tenant_id` (root) | required | the node's tenant |
| `params.node_name` | required | **must start with `IO.`**; a `@hive` suffix picks the server (omit it if unsure) |
| `params.runtime` | send it | what to run (e.g. `io.api`). Omitted, it is derived from the name's first two segments, which rarely exists |
| `params.runtime_version` | optional | default `"current"`, or a version to pin the node to. What a new version of the runtime does to the node is below the error table |
| `params.config` | optional | object; SY.cloud overwrites `config.tenant_id` with the envelope's `tenant_id` |

SY.cloud passes on these params and nothing else: any other is ignored. A node's channel is
written by the node itself, when it connects.

```json
{"status":"ok","op":"provision_node","result":{"status":"ok","node_name":"IO.acme@motherbee",
 "runtime":"io.api","version":"…","hive":"motherbee","identity":{"register":{"ilk_id":"ilk:…"}},
 "config":{"created":true,"config_version":1}}}
```

**Not idempotent:** a second call with the same name always fails with `NODE_ALREADY_EXISTS`.

| `error_code` | when |
|---|---|
| `NODE_ALREADY_EXISTS` | a node with that name exists |
| `TENANT_NOT_ACTIVE` | the tenant is pending or suspended: it starts no node |
| `RUNTIME_NOT_AVAILABLE` | the runtime or version cannot be resolved |
| `RUNTIME_NOT_PRESENT` | that version has not reached the node's hive yet: retry later |
| `INVALID_REQUEST` | not `IO.*`, runtime not derivable, bad version; a `params.config` with a `_system` or `config` key at its top (the config is the node's own keys, since 0.1.144) |
| `SERVICE_FAILED` | the hive's systemd did not answer whether the node runs: nothing was launched. Since 0.1.133 nothing of the node stays either: send it again (in 0.1.132 a retry answers `NODE_ALREADY_EXISTS`: ask the operator) |
| `IDENTITY_REGISTER_FAILED`, `CONFIG_WRITE_FAILED`, `SPAWN_FAILED` | the hive could not launch it; for a deleted tenant, `IDENTITY_REGISTER_FAILED` with `TENANT_DELETED` in the detail |

The hive records that you launched it (`launched_by: "cloud"`): only those nodes can you start, stop
or delete. Nodes launched before 0.1.68 carry no `launched_by`: `list_nodes` shows them
(`launched_by: null`), and start, stop and delete answer `NODE_NOT_FOUND`; the operator handles
them. A Digital Executive's nodes read `launched_by: "SY.deploy@motherbee"`: SY.deploy runs them
(§5.9). Configuring a node after it is launched, routing it or wiring it into a solution is the
operator's work, through Archi.

**A new version of the node's runtime** is the operator's to roll out:

- when the operator makes another version current, the hive relaunches a running node on
  `current` on it within a minute of the version reaching the node's hive, and leaves a pinned
  node as it is;
- a publish through Archi that makes the new version current does nothing more (0.1.137): the hive
  moves a running node on `current` in place, as the point above says, with its identity, its
  credentials, its config and its `launched_by`, and leaves a pinned or stopped node as it is. Up
  to 0.1.136 such a publish did more, to every node of that runtime on the motherbee, yours
  included, running or stopped, pinned or not: it deleted the node and launched it again under the
  same name, on `current`. The node came back with a new identity (a credential assigned to the old
  one no longer reaches it), without the credentials it owned, with the runtime's default config
  unless the operator kept its own, and with `launched_by: "archi"`, so `start_node`, `stop_node`
  and `delete_node` answer `NODE_NOT_FOUND` for it. If a node of yours answers so after such a
  publish, give the operator its name.

#### `list_nodes`

`tenant_id` at the root. Every node charged to your tenant, on every hive: the ones you launched
and the ones the operator launched, in the order of their hive, then their name.

| field | | |
|---|---|---|
| `params.limit` | optional | at most this many nodes, a whole number from 1; without it, every one, as before |
| `params.cursor` | optional | the `next_cursor` of the page before |

With `limit`, `result.next_cursor` is there while more nodes follow: send the same op with
`params.cursor` set to it, until a page has none. `result.total` is how many there are in all. See
§4.4 for an answer too large for one frame.

```json
{"status":"ok","op":"list_nodes","result":{"status":"ok","tenant_id":"tnt:…","count":1,
 "nodes":[{"node_name":"IO.slack.acme@motherbee","hive":"motherbee","kind":"IO",
           "runtime":{"name":"io.slack","version":"0.1.68"},
           "lifecycle_state":"RUNNING","health_state":"HEALTHY",
           "identity":{"ilk_id":"ilk:…","tenant_id":"tnt:…"},"config_version":1,
           "launched_by":"cloud","relaunch_on_boot":true}],
 "unreachable_hives":[]}}
```

You see a node's state, not how the hive runs it: no process, unit or host paths.

- `lifecycle_state`: `RUNNING`, `STARTING`, `STOPPED` or `FAILED`, from the hive itself, for every
  node; `UNKNOWN` while the hive cannot tell (its systemd did not answer for the node), never a
  `STOPPED` it did not see (0.1.133). Read it again.
- `health_state`: in this list, the hive's own reading of the node, not the node's answer:
  `HEALTHY` while it runs with its config in place, `ERROR` when that config is missing or invalid,
  `UNKNOWN` when it is not running. `get_node_status` asks the IO node itself (`health_source`); IO
  nodes are not all at the same stage, and an older one may answer `UNKNOWN`. An AI node of your
  tenant reads here as the hive reads it: the load it reports since 0.1.142 (`DEGRADED` while it
  turns messages away) reaches only the operator's own status read, never this API.
- `identity.ilk_id` is what `list_tokens` shows in `assigned_ilks`.
- `relaunch_on_boot: false` means it was stopped and stays stopped until `start_node`.
- A hive whose nodes are missing from `nodes` is listed in `unreachable_hives`, never left out in
  silence. Each entry is `{hive_id, error_code, message}`: `HIVE_NOT_CONNECTED` (it is not
  connected), `NODE_LIST_FAILED` (it did not answer within 10 s), `HIVE_OUTDATED` (its core predates
  0.1.68: the operator updates it), or the hive's own code.
- A node appears once it really exists, so after `provision_node` read it here, not from your own
  records.

#### `get_node_status`

`tenant_id` at the root + `params.node_name` (`IO.…@hive`). The same view as `list_nodes`, for one
node (`launched_by` and `relaunch_on_boot` included), plus when the hive looked (`observed_at`),
where the health came from (`health_source`) and the node's last error when it reported one:

```json
{"status":"ok","op":"get_node_status","result":{"status":"ok","node_status":{
 "node_name":"IO.slack.acme@motherbee","hive":"motherbee","lifecycle_state":"RUNNING",
 "health_state":"HEALTHY","health_source":"NODE_REPORTED","observed_at":"…",
 "runtime":{"name":"io.slack","version":"0.1.68"},"identity":{"ilk_id":"ilk:…","tenant_id":"tnt:…"},
 "config_version":1, …}}}
```

A node of another tenant, or one that does not exist, answers `NODE_NOT_FOUND`, and so does a node
whose hive cannot be reached (`list_nodes` names that hive in `unreachable_hives`). When the node's
hive does not answer the status read, the answer is `NODE_STATUS_GET_FAILED`: read it again.

#### `start_node` / `stop_node` / `delete_node`

`tenant_id` at the root + `params.node_name`. **Only the IO nodes you launched in your tenant**: any
other node answers `NODE_NOT_FOUND`, exactly as one that does not exist.

| op | what it does |
|---|---|
| `start_node` | starts it; `state: "started"`, or `"already_running"`. Refused with `TENANT_NOT_ACTIVE` while the tenant is pending or suspended |
| `stop_node` | stops it, and it **stays stopped**: the hive does not bring it back, not even after a reboot, until `start_node`. Its config, identity and credentials stay. A node that dies on its own is relaunched; one you stopped is not |
| `delete_node` | stops it and removes it: its timers, the credentials it **owns** and its identity go, and its name is free again. Credentials only **assigned** to it stay (they are the tenant's). Final |

```json
{"status":"ok","op":"stop_node","result":{"status":"ok","state":"stopped",
 "node_name":"IO.slack.acme@motherbee","hive":"motherbee","unit_was_active":true,
 "relaunch_on_boot":false}}
```

The answer says what happened (`state`: `started`, `already_running`, `stopped`, `deleted`), never
how: no unit, signal or host path.

`delete_node` answers `{status, state: "deleted", node_name, hive, unit_was_active,
instance_purged}`. An ok does not prove that the node's identity and the credentials it owned went:
the hive logs a teardown that left them behind and still answers ok. `list_tokens` shows a
credential that stayed.

A node may have published public pages (§5.7). `delete_node` is not refused for them, and each
stays up until its fixed expiry: 24 h after it was published by default, 30 days at most, never
renewed. The answer does not name them.

| `error_code` | when |
|---|---|
| `NODE_NOT_FOUND` | not an IO node you launched in this tenant, or no such node, or the node's hive cannot be reached (`list_nodes` then names that hive in `unreachable_hives`) |
| `TENANT_NOT_ACTIVE` | `start_node` while the tenant is pending or suspended |
| `RUNTIME_NOT_AVAILABLE` / `RUNTIME_NOT_PRESENT` | `start_node`: the node's runtime version cannot be resolved / has not reached its hive yet (retry later) |
| `SERVICE_FAILED` | the hive's systemd did not answer whether the node runs: nothing was started, stopped or removed. Send it again (`start_node` answers it since 0.1.133) |
| `START_FAILED` / `KILL_FAILED` | the start or the stop failed on the node's hive, or that hive did not answer in time: read `list_nodes`. A start that failed on the hive stays wanted: the hive tries it again every minute until `stop_node` |
| `TIMER_PURGE_FAILED` | `delete_node` stopped the node (it stays stopped), but its timers could not be removed, and nothing else was: send `delete_node` again |
| `NODE_INSTANCE_PURGE_FAILED`, `ILK_MAPPING_REMOVE_FAILED` | `delete_node` stopped the node, but its removal stopped partway on its hive: give the operator the `request_id` |

SY.cloud passes the hive's text as `error_detail`, with no retry flag: match on the code.

To cut a node's access without stopping it, take its credential away (`assign_token`) or delete
the credential (`delete_token`); to cut a whole tenant, suspend it (`update_tenant`).

### 5.5 Model usage

The hive records **every call its nodes make to a model**: one record per call, charged to a
tenant. Your tenant's records are the calls of its nodes and the calls the hive makes for them: its
memory of a conversation is charged to the tenant of the agent in it (with no agent, to the tenant
of the person who wrote each turn), its frontdesk to the case's tenant. **The hive's own spending
(Archi, the admin) is charged to the root tenant, which no op reads.** Pricing is yours, record by
record.

#### `get_usage`

`tenant_id` at the root: **that tenant's records only.** Two ways to ask:

- **a period**, by the time of each call: grouped (`group_by`), or record by record;
- **since a cursor**, by the time each record was stored: to sync as the records arrive.

| field | | |
|---|---|---|
| `params.from`, `params.to` | a period | RFC 3339 instants, at most 92 days apart: from `from`, included, to `to`, not included |
| `params.group_by` | optional, with a period | `day`, `model` or `node`; without it, the records themselves |
| `params.since` | instead of a period | an RFC 3339 instant to start, then the `next` of each answer. Records only |
| `params.after` | optional | the `next` of the previous answer: the next page of the same period |
| `params.limit` | optional | rows per page, 1–1000; every page also stays under 64 KB |

**Any other field is refused**, and so is a period with `since`.

A period, grouped (`"group_by":"model"`):

```json
{"status":"ok","op":"get_usage","result":{"status":"ok","next":null,"groups":[
 {"key":"claude-sonnet-5-5","calls":412,"uncached_input":381220,"cache_read":95000,
  "cache_write":12000,"output":40310,"reasoning":0}]}}
```

`key` is the day (`YYYY-MM-DD`, UTC), the model or the node; `calls` counts the calls, and the other
five are the sums of their counts (below). Groups come sorted by `key`.

Record by record (a period without `group_by`, or `since`):

```json
{"status":"ok","op":"get_usage","result":{"status":"ok","next":"…","records":[{
 "record_id":"8b6b3c1e-…","provider_response_id":"msg_01…",
 "ts":"2026-10-17T12:00:00Z","stored_at":"2026-10-17T12:00:03Z","verified":true,
 "hive":"motherbee","node_name":"AI.sales@motherbee","node_ilk":"ilk:…",
 "tenant_id":"tnt:…","tenant_source":"node","counterpart_ilk":"ilk:…",
 "provider":"anthropic","model":"claude-sonnet-5-5","served_model":"claude-sonnet-5-5",
 "kind":"function_turn","outcome":"ok",
 "uncached_input":1200,"cache_read":0,"cache_write":0,"output":80,
 "raw_usage":{"input_tokens":1200,"output_tokens":80},"trace_id":"…","thread_id":"…"}]}}
```

| field | what |
|---|---|
| `record_id` | the call; unique |
| `provider_response_id` | the provider's id of the answer, when it gave one: one answer is stored once |
| `ts` | when the answer arrived (or the node gave up), RFC 3339 UTC, by the node's clock. Periods go by it |
| `stored_at` | when the hive stored the record. `since` goes by it |
| `hive`, `node_name`, `node_ilk` | the node that made the call |
| `tenant_id` | the tenant charged |
| `tenant_source` | why: `node` (your node), `agent` (the hive's memory, for your agent's conversation), `writer` (the hive's memory of a conversation with no agent, such as people talking through a workflow: the tenant of the person who wrote the turn), `case` (the frontdesk, for your case) |
| `claimed_tenant_id` | the tenant the node's record named. It differs from `tenant_id` when the hive charged the node's own tenant instead |
| `verified` | `false` when the hive could not check the tenant against its identity registry and kept the one the record named |
| `counterpart_ilk` | who the call was for: the person your agent answered; your agent, for the hive's memory; the person who wrote the turn, for `writer` |
| `provider`, `model`, `served_model`, `service_tier` | the provider, the model asked for, the model that answered, and OpenAI's service tier |
| `kind` | `generate` (one answer) or `function_turn` (one turn of a tool loop) |
| `outcome` | `ok`; `truncated` (cut at the output limit); `refused` (the model refused); `unreadable` (an answer paid for whose counts could not be read); `abandoned` (the node stopped waiting: maybe paid for) |
| `uncached_input`, `cache_read`, `cache_write`, `output`, `reasoning` | the counts (below); none for `unreadable` and `abandoned` |
| `raw_usage` | the provider's own usage object, up to 2 KB |
| `trace_id`, `thread_id` | the message and the conversation, when there is one |
| `work` | what the work belongs to, for the hive's own tools; yours have none |

**The counts are the same for every provider:** `uncached_input` + `cache_read` + `cache_write` is
every input token, and `output` includes the reasoning. `reasoning` is the part of `output` the
provider reports as such (OpenAI), absent otherwise. Anthropic's split of cache writes by lifetime
(5 minutes, 1 hour) stays in `raw_usage`.

**Pricing is per record:** by its `model` (`served_model` says what actually answered), its
`service_tier` and its counts; `raw_usage` holds anything else a price needs. An `unreadable` or
`abandoned` record has no counts: it says a call happened that may have been paid for.

**Records arrive late, by design.** A record travels through its hive's stream, which holds it up
to 2 minutes while the store is busy or out of reach, and the store retries one it cannot check yet
for up to 10 minutes. So a period is final only about 12 minutes after it ends. To bill, sync
rather than re-read periods:

1. `{"op":"get_usage","tenant_id":…,"params":{"since":"2026-10-01T00:00:00Z"}}`;
2. keep the answer's `next` and ask again with `"since"` set to it, until an answer brings no
   records;
3. later, ask again from the last `next` you kept. An answer without records comes with
   `next: null`: keep yours.

Records can still be missing: a call in flight when its node is killed, or records held past the
stream's 2 minutes while the motherbee is down. The hive counts what it loses; the operator sees it.

**Paging a period:** send the same question with `params.after` set to the answer's `next`;
`next: null` means there are no more pages.

| `error_code` | when |
|---|---|
| `INVALID_REQUEST` | a field outside the list or of the wrong type, a bad instant, a period over 92 days or with `to` not after `from`, a period or `after` with `since`, a `limit` outside 1–1000, a cursor that is not a `next` the hive gave |
| `TENANT_ROOT_PROTECTED` | the root tenant |
| `USAGE_UNAVAILABLE` | the store did not answer in time or could not run the question (the detail says why): retry later |

### 5.6 `list_cloud_actions` (local)

No tenant, no params. `result: {"actions":[{"op":…,"category":"relay"|"local","summary":…}, …]}`:
every op of §5 with a one-line summary, from the hive itself. Where a summary says less than §5,
§5 governs.

### 5.7 Published pages

A tenant's nodes can publish pages on the edge: a report an AI agent wrote for the person it talks
to, for example. No op of this list reads them or takes them down.

- **Who publishes:** the hive lets `AI.*`, `IO.*` and `WF.*` nodes publish a page, and charges it to
  the tenant the node is charged to when it publishes. Today only the AI agents do, so a tenant's
  pages come from the agents the operator runs in it; no IO runtime publishes one yet.
- **The link** is `https://<hive public host>/public/<key>`, on the host of `/e/`. Whoever has the
  link opens the page: the key is its only protection.
- **Its life is fixed when it is published:** 24 h by default, which is what an agent's page gets,
  and 30 days at most, never renewed. At its expiry the link answers 404 at once.
- **No removal waits for a page** (0.1.131). After `delete_node`, `delete_tenant` or a suspension,
  the pages stay up until they expire, and no answer Cloud gets names them. Sooner, only the node
  that published a page, or the operator, can take it down.
- **Cloud can neither list them nor take them down.** Listing and taking down your tenant's pages
  through SY.cloud is planned with the Cloud track, not scheduled yet.
- **Each publisher takes down its own pages, and only its own** (0.1.137): an `IO.*` or `WF.*` node
  can take down a page it published, as an agent can, and is refused another's. Up to 0.1.136 only
  the agents could. Cloud gets no op for pages with it.

### 5.8 Exposures

An **exposure** is a web host of the hive, `<label>.<hive public host>`, that leads to one fixed
upstream. Cloud publishes it, opens it for a while, and lets a person in with a one-time link; the
person then browses that host with a session the hive keeps in a cookie on that host alone. Only
Cloud publishes, opens, closes and removes exposures, and only Cloud asks for links.

- **The operator's brake** (from 0.1.182). The hive's operator can close every enabled exposure at
  once (an incident): each one's links and sessions fail at the next request, and each stays
  published, `state: closed`, as after a `disable_exposure`. Nothing is sent to Cloud:
  `list_exposures` shows them closed, and Cloud reopens one with `enable_exposure`. The door never
  offers this close.

- **Reachable from 0.1.148.** Up to 0.1.146 the door answers these ops `INVALID_REQUEST` (an
  unknown op); in 0.1.147 it knows them, and the hive answers `UNAUTHORIZED`.
  `list_cloud_actions` lists them from 0.1.148.
- **No tenant.** An exposure is the installation's, not a tenant's: any envelope `tenant_id` but
  `null` is refused with `INVALID_REQUEST`, not ignored (§3). Each op takes the params listed for
  it; other fields are ignored (§3, rule 1).
- **What a person sees:** from 0.1.151, with a session, the exposure's upstream itself, Archi or
  another system, through a transparent proxy: every request its page makes, uploads, answers that
  take minutes, live streams and WebSockets, as on the upstream's own port (up to 0.1.150, the
  hive's placeholder page). Paths under `/.fluxbee/` belong to the hive on every exposure host, and
  never reach the upstream.

**The flow:** `publish_exposure` → `list_exposures` until the host's `certificate.state` is
`covered` → `enable_exposure` for the time you need → `issue_exposure_link` → open the link → before
`enabled_until`, `enable_exposure` again to renew → `disable_exposure` when done.

| op | params | `result` |
|---|---|---|
| `publish_exposure` | `label`, `upstream` | `{exposure, created}` |
| `enable_exposure` | `exposure_id`, `duration_s` | `{exposure, renewed}` |
| `disable_exposure` | `exposure_id` | `{exposure, was_enabled, persisted}` |
| `unpublish_exposure` | `exposure_id` | `{exposure_id, host, removed: true, route, io_web, persisted}` |
| `issue_exposure_link` | `exposure_id` | `{exposure_id, url, expires_at, link_id}` |
| `list_exposures` | none | `{exposures, count, max: 16}` |

`exposure_id` is `exp:<uuid>`, as `publish_exposure` answered it: SY.cloud refuses another spelling
(`INVALID_REQUEST`), which would name no exposure.

#### The exposure's view

`exposure` in the answers of `publish_exposure`, `enable_exposure` and `disable_exposure`, and each
entry of `list_exposures`' `exposures`:

```json
{"exposure_id":"exp:6f1c…","label":"shop","host":"shop.hive-k3m9x7q2.fluxbee.ai",
 "url":"https://shop.hive-k3m9x7q2.fluxbee.ai/",
 "upstream":{"kind":"hive","hive":"worker1","port":8080},
 "state":"enabled","enabled_until":"2026-11-14T18:00:00Z","published_at":"2026-11-14T10:00:00Z",
 "certificate":{"state":"covered","detail":null,"retry_at":null},
 "route":{"state":"acknowledged"},"io_web":{"state":"acknowledged"}}
```

| field | what |
|---|---|
| `host`, `url` | the host and its address. Without a session it answers the hive's 401 page: a person enters with a link |
| `state` | `closed`, or `enabled` until `enabled_until` (RFC 3339, UTC), when it closes by itself |
| `certificate` | whether browsers accept the host: below |
| `route.state` | `acknowledged`: the hive's door serves the host. `pending`: not confirmed yet, and the hive tells the door again every minute. `no_edge`: the hive has no door for it: the operator's |
| `io_web.state` | SY.web, the hive's web node, checks the links and sessions. `acknowledged`: it holds the hive's current set of exposures. `pending`: it has not acknowledged the current set (it is stopped, restarting or slow), and the hive tells it again every minute |

| `certificate.state` | what it means |
|---|---|
| `covered` | the hive's certificate names the host: send people in |
| `pending` | the hive is getting it: read `list_exposures` again |
| `waiting_dns` | the host's name does not lead to the hive yet; the hive looks again every 5 minutes. The operator's DNS |
| `failed` | the last try did not get it, and `detail` says why: give the operator the host |
| `held` | the hive spent its tries for now and tries again at `retry_at`; the operator can force it sooner |
| `off` | the hive does not get certificates by itself: the operator's |

#### `publish_exposure`

| field | | |
|---|---|---|
| `params.label` | required | one DNS label, taken as given (below) |
| `params.upstream` | required | an object: where the host leads (below) |

```json
{"status":"ok","op":"publish_exposure","result":{"exposure":{…the view…},"created":true}}
```

- **The label:** lowercase ASCII letters, digits and hyphens, 1 to 63 characters, starting and
  ending with a letter or a digit, and never with two hyphens as its 3rd and 4th characters
  (`my--shop`, `xn--...`: the certificate authority refuses such a name). It is taken as given: an
  uppercase label is refused, never lowered. You name no domain: the host is always the label
  under the hive's public host.
- **Every host is public:** its name lands in the public Certificate Transparency logs, so a label
  never names a customer.
- **One label, one exposure.** The same label with the same upstream again answers that exposure,
  `created: false`; with another upstream, `EXPOSURE_EXISTS`. At most 16 exposures, and at most one
  with upstream `archi`.
- A new exposure is `closed`. A new host's certificate takes a while: read `list_exposures` until
  its `certificate.state` is `covered` before you let anyone in.

| `upstream.kind` | fields | accepted when |
|---|---|---|
| `archi` | none | the hive's Archi |
| `hive` | `hive`, `port` | `hive` is a worker of this installation, by its hive id (`worker1`): never the motherbee, an ingress or an egress. From 0.1.152, the address the hive records for that worker must also be within the `address` kind's ranges (private: never loopback, link-local or one of the hive's own addresses); a name is resolved, and passes when one of its addresses does. Else `HIVE_ADDRESS_REFUSED`. The same label and upstream already published answers `created: false` without this check |
| `address` | `address`, `port` | an IP literal, never a name, in 10/8, 172.16/12, 192.168/16 or fc00::/7: never loopback, link-local, unspecified, multicast or broadcast, and never the address of a hive of this installation (name the hive instead) |

Fluxbee's own ports are refused for every kind: 22, 80, 443, 3000, 8080, 8384, 9000, 9100, 9200,
21027 and 22000. Each kind takes only its own fields.

#### `enable_exposure`

| field | | |
|---|---|---|
| `params.exposure_id` | required | `exp:<uuid>` |
| `params.duration_s` | required | a whole number of seconds, from 60 to 28 800 (8 hours) |

```json
{"status":"ok","op":"enable_exposure","result":{"exposure":{…,"state":"enabled","enabled_until":"…"},"renewed":false}}
```

- It opens the exposure until `enabled_until`; then the exposure closes by itself. Each enable
  makes a new enablement with a new secret, which never leaves the hive: Cloud holds nothing secret
  of an exposure.
- The answer says whether SY.web has taken it: `exposure.io_web.state` `acknowledged`, or
  `pending`, and the hive tells it again every minute. Until SY.web holds the new secret, a link
  answers `IO_WEB_UNAVAILABLE`: ask again shortly.
- **A renewal** is another `enable_exposure` before `enabled_until`: `renewed: true`, and the
  exposure stays open with no gap. From 0.1.151 a renewal interrupts nobody: a person's session
  moves to the new enablement at its next request, and what they have open stays open (up to
  0.1.150, the sessions taken before the renewal ended at the previous `enabled_until`). New links
  come from the new enablement only.
- **Two enablements at most** stay live, the newest and the one it renewed: another renewal ends
  the oldest at once. Renew each enablement once, well before its `enabled_until`.
- **A session** lasts while the person is active, 30 minutes idle at most, and never past the end
  of its enablement.

#### `issue_exposure_link`

`params.exposure_id`. A one-time link into an enabled exposure:

```json
{"status":"ok","op":"issue_exposure_link","result":{"exposure_id":"exp:6f1c…",
 "url":"https://shop.hive-k3m9x7q2.fluxbee.ai/.fluxbee/enter?code=…",
 "expires_at":"2026-11-14T10:02:00Z","link_id":"9f2c…"}}
```

**The `url` lets one person in, once, for about 120 s**, until `expires_at` (RFC 3339, UTC, like
the view's times):

- **open it once, within 120 s, as the `src` of Cloud's iframe** (from 0.1.151, see "Inside
  Cloud's iframe" below) **or top-level in Cloud's own tab.** The person's browser goes to it; the
  hive sets its session cookie on the host and moves on to the host's page;
- never fetch it from your server or from a script, and never let it be prefetched or previewed:
  the first request spends it, and the session goes to whoever made that request;
- **never log it, and never store it:** whoever holds it within its 120 s gets in. `link_id` names
  the link in the hive's logs; log that instead.

A link used or expired answers the hive's 401 page: ask for another. Asking again leaves an unused
link to expire. Only an enabled exposure gives links (`EXPOSURE_CLOSED` otherwise), and only from
its newest enablement.

#### `disable_exposure` / `unpublish_exposure`

`params.exposure_id`.

| op | what it does |
|---|---|
| `disable_exposure` | closes it: every link and session of it stops working, and from 0.1.151 what is open is cut at once (a page's live stream, a request still waiting, a WebSocket). It stays published, and can be enabled again |
| `unpublish_exposure` | removes it: closed, and its host answers 404. The label can be published again, as a new exposure with a new id. From 0.1.184 its two session keys leave the hive's vault with it; the answer is the same |

- Both take effect at SY.web as soon as it answers: `io_web` `acknowledged` in the answer. With
  `pending`, the hive tells it again every minute, and the enablement's own end closes it in any
  case.
- `disable_exposure` of a closed exposure answers ok with `was_enabled: false`.
- `persisted: false`: it took effect, but the hive could not record it yet; it records it again
  every minute.

#### `list_exposures`

No params. `result: {"exposures":[…views…],"count":2,"max":16}`: every published exposure, the closed
ones included.

#### Inside Cloud's iframe (from 0.1.151)

Archi, and any exposure, works inside Cloud's page: the iframe's `src` is the link's `url`. What it
needs, and what Cloud must keep:

- **The hive frames only the origins its operator named:** `cloud_origins` in
  `publish_cloud_endpoint`, the operator's action that opens Cloud's door (§7), for example
  `["https://cloud.fluxbee.ai"]`. Tell the operator the origin of the page that holds the iframe.
  Without one, nobody may frame an exposure, which then works in its own tab only. Naming or
  changing the origins runs that action again, which rotates Cloud's token, as every run does.
- **One domain:** Cloud's page and the hive's hosts must share the domain (`*.fluxbee.ai`).
  Otherwise the browser treats the iframe as a third party, and the session cookie does not travel
  in it (Cloud on `localhost` during development included: test on the real domain).
- **Cloud's own credentials must be host-only `__Host-` cookies.** Every `*.fluxbee.ai` host is one
  site for the browser: a cookie Cloud set with `Domain=fluxbee.ai` would reach every exposure,
  and so every upstream behind it. A `__Host-` cookie also cannot be overwritten by one that another
  host of the site plants.
- **Writes come from the exposure's own page.** A request that writes (anything but GET, HEAD and
  OPTIONS) or opens a WebSocket on an exposure host is answered 403 when it comes from another
  origin, Cloud's page included: Cloud frames the exposure and never calls into it.
- **Nothing to time on Cloud's side:** an exposure answers as its upstream does (a chat turn that
  takes minutes, a stream that stays open). A renewal interrupts nobody; a disable, an unpublish
  or the enablement's end cuts what is open at once, and the frame shows the hive's 401 page.

#### Errors

| `error_code` | op | when | what to do |
|---|---|---|---|
| `INVALID_REQUEST` | any | a missing or malformed field, a label or an upstream the rules above refuse, `duration_s` outside 60 to 28 800, an envelope `tenant_id`, an `exposure_id` that is not `exp:<uuid>` | fix the request |
| `UNAUTHORIZED` | any | the hive's own re-check refused it: a bug, never a client error. Before 0.1.148, the hive does not let Cloud reach these ops | give the operator the `request_id` |
| `EXPOSURE_NOT_FOUND` | all but publish and list | no such exposure. After an unpublish you sent again, it means done | |
| `EXPOSURE_EXISTS` | publish | the label is published with another upstream, or another exposure has upstream `archi` | |
| `EXPOSURE_LIMIT` | publish | 16 are published | unpublish one |
| `NO_MAIN_HOST` | publish | the hive has no public host to put the label under | the operator |
| `HIVE_ADDRESS_REFUSED` | publish | from 0.1.152: the upstream `hive` is a worker the hive records at an address it never leads an exposure to (public, loopback, link-local, the hive's own, none, or a name that does not resolve now); `error_detail` names the worker, the address and the rule. Before 0.1.152 such an exposure was published and answered 502 | the operator. When the worker is recorded by a name that did not resolve, or not in time (DNS, as `error_detail` says), sending it again later may pass; another send of a lasting refusal answers the same code, and changes nothing |
| `EXPOSURE_CLOSED` | link | the exposure is not enabled | enable it first |
| `BUSY` | publish, enable, disable, unpublish | another of these four is running. Only they answer it: `issue_exposure_link` and `list_exposures` never do | send it again |
| `VAULT_UNAVAILABLE` | enable | the new secret could not be stored: nothing changed | send it again |
| `RECORD_FAILED` | publish, enable, disable, unpublish | the hive could not record it: nothing was opened | send it again; if it stays, the operator's |
| `IO_WEB_UNAVAILABLE` | link | SY.web did not answer, or does not hold the secret yet | send it again |

Match on the code: SY.cloud passes the hive's text as `error_detail`, with no retry flag (§5.4).

**Sending one again after `ADMIN_UNAVAILABLE`** (§6), when the first may have completed:

- `publish_exposure` answers the same exposure, `created: false`;
- `enable_exposure` makes one more enablement (`renewed: true` if the first one completed). **That
  is not harmless when the first one was a renewal:** the hive keeps two live enablements at most,
  so the second one ends, at once, the enablement the first one renewed, and its sessions with it.
  The people in it need a new link. Send an enable again only after `ADMIN_UNAVAILABLE` (or a code
  that says nothing was done), never just to be sure, and renew well before `enabled_until`;
- `disable_exposure` answers `was_enabled: false`;
- `unpublish_exposure` answers `EXPOSURE_NOT_FOUND`, which then means done;
- `issue_exposure_link` gives a new link, and the unused one expires;
- `list_exposures` is a read.

While the first one still runs, a write sent again may answer `BUSY`: send it again shortly.

### 5.9 Digital Executives

A **Digital Executive** (an ED) is a virtual person of your tenant: an identity with a name, a
personality and an email of its own, which people write to as they would to a colleague. Nodes
work for it:

- its **conscious**, an AI agent that speaks as the ED: it answers in the first person, with the
  ED's name and manner;
- its **connections**, each one IO node with one credential, which carries the ED's messages on
  one channel: its mailbox.

An ED is born with a mailbox of its own on Fluxbee's mail server (from 0.1.224,
[ed-system-mailbox-v1](ed-system-mailbox-v1.md)): Cloud gives the name before the `@`, made as
Cloud chooses, and the hive makes `<name>@ed.fluxbee.ai` as the birth's first step, puts its
password in your tenant's vault, and launches the node that reads it. That address is the ED's
email, the ED's alone in the whole installation; nobody proves it with a code, since it is the
system's by construction. A customer's own mailbox is a connection, an order of its own added later
into the ED, with its own address. Up to 0.1.223 an ED was born with an email Cloud proved and no
mailbox; up to 0.1.179 a birth carried exactly one email connection, whose address became the ED's
email. The hive's deployer, SY.deploy, makes all of it from the
**packages** of its catalog and your **blanks** (what the user fills in Cloud's forms), and keeps a
record of each **deployment**. An ED is one **grouping** of deployments: the executive's, which
founds it, and one for each connection (and each capability) it has. Its `grouping.id` is the ED's
own `ilk_id`.

- **Reachable from 0.1.160**, the connections from 0.1.168, the birth with no connection from
  0.1.180 (§9). Before 0.1.160 the door answers
  these ops `INVALID_REQUEST` (an unknown op).
- **Your tenant, always.** Each op takes the envelope `tenant_id` (rule 3) and acts on that tenant
  alone: a deployment or an ED of another tenant answers `NOT_FOUND` (`ILK_NOT_FOUND` for
  `set_ed_settings`), `cd_list` and `cd_tree` list only yours, and `cd_catalog` what your tenant is
  offered.
- **Each op takes only the params listed for it:** any other param is refused with
  `INVALID_REQUEST`, not ignored as rule 1 says for the other ops. A `null` reads as absent, inside
  `blanks` too; in `set_ed_settings`' `settings`, a `null` removes `region_code` or
  `deals_with`.
- **No secret travels.** A credential is stored with `put_token`; an order and every answer carry
  its key's name only.
- **An ED's nodes are SY.deploy's.** `list_nodes` shows them, `launched_by:
  "SY.deploy@motherbee"`; `start_node`, `stop_node` and `delete_node` answer `NODE_NOT_FOUND` for
  them, and `get_node_status` shows none of a connection's state (read `cd_get`). `delete_ilk`,
  `restore_ilk` and `set_ilk_tenant` on an ED answer `ILK_VIRTUAL` (§5.2): an ED ends with
  `cd_remove`.
- **`list_ilks` lists an ED** among your tenant's people, as a `human` (`registration_status:
  complete`), and its nodes' identities among the other identities; `cd_tree` says which are EDs.

| op | params | `result` |
|---|---|---|
| `cd_catalog` | `kind`, `grouping_id`: both optional filters | `{status, sources}`: the packages your tenant is offered, each with its form, a connection's with its sheet |
| `cd_deploy` | `request_key`, `source`, `grouping`, `blanks`, `hive` (optional) | `{status, accepted: true, deployment_id, grouping, source, state: "deploying"}`; a birth's also `email` |
| `cd_upgrade` | `deployment_id`, `version`, `request_key`, `blanks` (optional: the ones that change) (from 0.1.186) | `{status, accepted: true, deployment_id, grouping, source, state: "upgrading", current, target}` |
| `cd_rollback` | `deployment_id`, `request_key`, `to` (optional: a version's number) (from 0.1.186) | the same, its `target` with `how: "rollback"` and `back_to`; a `warning` when that version is no longer offered |
| `cd_get` | `deployment_id` | `{status, deployment}`: its state, its versions, its nodes with their status (from 0.1.241, a node's `door`), its steps, its failure |
| `cd_list` | Optional filters `grouping_kind`, `grouping_id`, paging with `limit`, `cursor` (from 0.1.179), optional `node_status` (default `true`) | `{status, count, deployments, next_cursor?}`, the newest first |
| `cd_remove` | exactly one of `deployment_id` and `grouping_id` | `{status, accepted: true, deployment_id, deployment_ids, grouping, state: "removing"}` |
| `cd_tree` | Optional `node_status` (default `true`) | `{status, tenant_id, infra, eds}` |
| `set_ed_settings` | `ilk_id`, `settings` (from 0.1.184) | `{status, ilk_id, document_hash, file}` |

**Reading without live node status** (from 0.1.237). Send `"params": {"node_status": false}` to
`cd_list` or `cd_tree` when you only need deployment records or credential keys. The hive skips
the live reads and omits `deployments[].nodes[].status` from the list or `eds[].parts[].status`
from the tree. The reply's `status`, each deployment's `state`, the list's recorded
`connection_check` and paging stay the same. To display a connection's current state, leave
`node_status` out or set it to `true`. The option does not apply to `cd_get`.

#### The catalog: Cloud's forms

`cd_catalog` answers `{"status": "ok", "sources": [...]}`, one entry per package your tenant is
offered. The entry is the data Cloud draws its forms from, so nothing in Cloud is written per
package or per IO node. A connection's, abridged:

```jsonc
{"id": "email-imap", "kind": "connection", "origin": "system", "offered_to": {"tenants": "all"},
 "deploys_into": "ed", "founds": false,
 "title": "Email on a mail server (IMAP and SMTP)", "description": "…",
 "newest": "2",
 "blanks": [
   {"name": "address", "type": "email", "optional": false, "description": "…"},
   {"name": "imap_security", "type": "choice", "options": ["tls", "starttls"], "optional": true,
    "description": "…"},
   {"name": "credential_key", "type": "vault_key", "resource_type": "imap", "optional": false,
    "description": "…"}],                                   // …and the other seven
 "family": "email", "address": "address",
 "credential": {"kind": "password", "resource_type": "imap",
                "fields": [{"name": "password", "description": "The mailbox's password, for IMAP and SMTP."}]},
 "reports_connection": true,
 "versions": [{"version": "2", "hash": "sha256:…", "blanks": […],
               "parts": [{"role": "mailbox", "kind": "IO", "middle": "imap", "runtime": "io.email.imap",
                          "work_role": "channel"}],
               "deployments": 3,
               "family": "email", "address": "address", "credential": {…}, "reports_connection": true}]}
```

| field | what |
|---|---|
| `id` | what `source.id` names |
| `kind` | `executive`: the base of a new ED, its person, its document and its conscious. `connection`: one IO, a channel of an ED. `capability`: agents behind an ED, with a door its conscious asks. `infrastructure`: for all of your EDs |
| `origin` | `system` (ships with Fluxbee), `catalog` (Archi's, for every tenant) or `custom` (Archi made it for your tenant alone) |
| `offered_to` | `{"tenants": "all"}` or a list of tenants; a capability's also `eds`: `"all"` or the short ids of the EDs it is offered to |
| `deploys_into` | the grouping `kind` its `cd_deploy` names: `ed` (an executive founds a new one; a connection and a capability of one ED go into that ED's) or `tenant` (an infrastructure, a capability for every ED) |
| `founds` | `true` for an executive: it makes the ED |
| `title`, `description` | to show |
| `newest` | the version `cd_deploy` takes when `source` names none |
| `blanks` | the newest version's form (below) |
| `versions` | every version offered, the newest first, each with its own `blanks`, its `parts` (its nodes) and how many deployments that are not removed run it (`deployments`) |
| `family`, `address`, `credential`, `reports_connection` | a connection's sheet (below): the newest version's at the top, and each version's in it |

**What ships today**, `system` and offered to every tenant. No capability and no infrastructure
ships; capabilities Archi releases (`catalog` or `custom`) are listed beside them.

| package | kind | versions | what |
|---|---|---|---|
| `plain-ed` | `executive` | `7` | the ED: its names, its system mailbox's name and its personality (below). From 0.1.224 in place of `6`: an order of an older version answers `SOURCE_NOT_FOUND` |
| `email-imap` | `connection` | `2` | from 0.1.189: a customer's mailbox on a mail server, IMAP in and SMTP out, one `io.email.imap` per mailbox (a cPanel mailbox, or Gmail with an app password). Version `1` went with io.imap in 0.1.180 |
| `chat-slack` | `connection` | `2` | from 0.1.241, in place of `1`: an ED as a member of a Slack workspace, with a Slack account of its own. One Slack app serves the workspace, every ED of it authorizes that app, and one `io.chat.slack` runs for each ED ("A Slack connection", below). It takes the messages of the account's DMs, and from 0.1.243 of the group DMs it is in, and writes the ED's answers; channels and threads are not in yet. Not to offer yet: a release will say when. An order of version `1` answers `SOURCE_NOT_FOUND` |

**The channel IOs come back one by one** (from 0.1.189), each on one skeleton with its own
connection package: the email's first, and Slack's from 0.1.219 (from 0.1.241 the ED is a member
of its workspace). The others of
0.1.168–0.1.179 (io.wapp, io.api) are still being written again.

`plain-ed` 7's blanks:

| blank | type | optional | what |
|---|---|---|---|
| `display_name` | `name`, at most 128 bytes | no | the ED's name, as the people who write to it see it |
| `company_name` | `name`, at most 128 bytes | no | the ED's company |
| `mailbox_name` | `mailbox_name` | no | the name of the ED's system mailbox, before the `@`: 1 to 64 of `[a-z0-9._-]`, starting with a letter or a digit, no `..`, not ending in `.`. Taken as given: `pepita` makes `pepita@ed.fluxbee.ai`. Its address is the ED's email |
| `personality` | `personality` | no | `timezone`, `country_code`, `primary_language`, and optionally `region_code`, `deals_with`, `description`, `biographical`, `narrative`. The first five are the ED's settings, kept in its document: `set_ed_settings` changes them later; the last three are its personality, set at its birth, which no version changes |

**A blank** is `{name, type, description, optional, max_bytes?, resource_type?, options?}`:

- `name`: its key in `params.blanks`;
- `type`: what it holds, and how it is checked (below);
- `description`: the help to show beside the field (the shipped ones name an optional blank's
  default);
- `optional`: `true` when it may be left out (absent or `null`);
- `max_bytes`: a `name`'s most bytes (128 without it);
- `resource_type`: a `vault_key`'s: the `resource_type` of the credential its key names;
- `options`: a `choice`'s values.

`params.blanks` takes exactly a package's blanks: each one that is not optional, and nothing else.
The first one wrong answers `BLANK_INVALID`, its `error_detail` naming it and why.

| `type` | value | accepted |
|---|---|---|
| `name` | string | text, at most `max_bytes` bytes (128 without it), no control character (no line break) |
| `personality` | object | `timezone`, `country_code` and `primary_language`, each a string of at most 64 bytes, the `timezone` a zone as the IANA database spells it, its case included (`America/Argentina/Buenos_Aires`; an old name the database keeps as a link, such as `America/Buenos_Aires`, passes); optionally `region_code` (a string, at most 64 bytes), `deals_with` (from 0.1.192: what the ED deals with, one paragraph of at most 1,024 bytes), `description` (one line of at most 4,096 bytes), `biographical` and `narrative` (objects); nothing else (from 0.1.184 no `additional_languages`: an ED has its default language alone) |
| `email` | string | `local@domain`: one `@`, a local part of at most 64 bytes, a domain with a dot, at most 254 bytes in all, and no white space, control character or any of `< > , ; " ( ) [ ] \` |
| `host` | string | a host name (labels of letters, digits and hyphens, joined by dots, at most 253 bytes) or an IP address |
| `port` | number | a whole number from 1 to 65535, a JSON number (`"993"` is refused) |
| `choice` | string | one of `options` |
| `fingerprint` | string | 64 lowercase hex characters: the SHA-256 of a certificate's DER, as a connection's check names it |
| `mailbox_name` | string | from 0.1.224: an ED's system mailbox's name before the `@`, 1 to 64 of `[a-z0-9._-]`, starting with a letter or a digit, no `..`, not ending in `.` |
| `vault_key` | string | the name of a credential of your tenant of the blank's `resource_type`, as `put_token` takes a key |

The format has two more types, which no shipped package uses: `tenant_ilk` (an `ilk:<uuid>`) and
`value` (any JSON).

**A connection's sheet:**

| field | what |
|---|---|
| `family` | its channel, `email` for a mailbox. From 0.1.224 an ED holds as many `email` connections as mailboxes, one per address |
| `address` | the blank, or the blank's field, that holds the connection's address: `address`, the customer's mailbox, in `email-imap`. No other deployment may hold the same address |
| `credential` | what Cloud asks the user for, and how it stores it: `kind` (`password`, `token` or `oauth`), `resource_type` (the one `put_token` takes) and, for a password or a token, the value's `fields`, each `{name, description}`; for `oauth`, its `provider` and its `scopes` (none ships yet) |
| `reports_connection` | `true`: the IO says its connection's state, and the deployment records the first one past `connecting` (`connection_check`, `email-imap`). `false`: nothing is checked at deploy, for a channel whose IO opens no connection of its own |

**The two forms, from the sheet:**

1. **The connection's form:** a field per blank, with its type, its help, whether it is optional
   and a choice's options.
2. **The credential's form:** a secret field per entry of `credential.fields`. Store them with
   `put_token`: the value is one JSON object, each field by its name (`{"password": "…"}`), the
   `resource_type` is `credential.resource_type`, and the key is yours to name, one per connection
   (`imap:tnt:…:laura`, §5.3). From 0.1.189 it may come after the order (below).
3. **The key's name** goes in the blank of type `vault_key` of that `resource_type`.

A connection without TLS is never made.


#### Creating an ED, step by step

1. **The mailbox's name, Cloud's:** made as Cloud chooses (`pepita`, `psosa`); the address is that
   name `@ed.fluxbee.ai`. The mail server decides whether it is free: one it holds already fails
   the birth at its first step, `ed_mailbox_make`, with `MAILBOX_TAKEN`, and nothing is made. One
   another deployment of the installation holds is refused at once (`ADDRESS_TAKEN`). **One a
   removed ED had is free again, from 0.1.225:** `cd_remove` of an ED frees its name, and a new ED
   is born with it as with any other, with a new and empty mailbox and no purge. The hive holds no
   name for the tenant that had it: a freed name is given to whichever of your tenants orders it
   first, so **whom a name goes to is your rule**. Mail people still send to that address reaches
   the ED that takes it: if a name that was one company's must not go to another's, do not order
   it for the other. (Up to 0.1.224 such a birth failed at its second step, `create_virtual_person`,
   with `ILK_DELETED`, until the operator purged the removed ED's identity.)
2. **Your tenant's AI key**, once: the ED's conscious (`plain-ed`'s, provider `anthropic`) uses a
   *general* credential of your tenant: `put_token` with `resource_type: "anthropic"`, the value
   `{"api_key": "…"}`, and neither `owner_node` nor `nodes`. Without one, `cd_deploy` answers
   `AI_KEY_MISSING`.
3. **`cd_deploy`** of `plain-ed` into `{"kind": "ed"}`, with a new `request_key` and the ED's
   blanks, its mailbox's name among them. No connection goes in this order.
4. **`cd_get`** of the answered `deployment_id`, every few seconds, until `state` is `active` or
   `failed`. On PROD a birth takes about 5 s.
5. **Its connections**, each an order of its own (below, in "An ED's connections").

```json
{"op": "cd_deploy", "tenant_id": "tnt:94cd37b8-…", "request_id": "…",
 "params": {
   "request_key": "cloud-ed-laura-1",
   "source": {"id": "plain-ed", "version": "7"},
   "grouping": {"kind": "ed"},
   "blanks": {"display_name": "Laura Gómez", "company_name": "Acme",
              "mailbox_name": "laura",
              "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR",
                              "primary_language": "es", "deals_with": "Invoices and payments.",
                              "description": "…"}}}}
```

```json
{"status": "ok", "op": "cd_deploy", "result": {
  "status": "ok", "accepted": true, "deployment_id": "dp7xk3m2qa",
  "grouping": {"kind": "ed", "id": "ilk:…", "short_id": "ed4qm7k2xa"},
  "source": {"id": "plain-ed", "version": "7", "hash": "sha256:…"},
  "state": "deploying", "email": "laura@ed.fluxbee.ai"}}
```

One deployment, the executive's, which founds the ED. `grouping.id` is the ED's `ilk_id`, and
`email` its system mailbox's address.

**What the hive does**, as `cd_get`'s `progress` shows it:

| steps | what |
|---|---|
| `ed_mailbox_make` | its system mailbox on the mail server, its password in your tenant's vault under `ed_mailbox:<short_id>`, assigned to its node. A name the server holds fails the birth here, nothing made (`MAILBOX_TAKEN`) |
| `create_virtual_person`, `set_person_document` | the ED, with its email (identity keeps it as the ED's, unique in the installation) and its document. An email another identity holds fails the birth here (`ADDRESS_TAKEN`, `ILK_DELETED`: `cd_deploy`, below) |
| `write_assets:conscious`, `run_node:conscious`, `set_ilk_works_for:conscious`, `set_ilk_definition:conscious` | its conscious |
| `run_node:mailbox`, `set_ilk_works_for:mailbox`, `vault_assign:mailbox`, `check_person:mailbox` | its mailbox's node, named by its address, `IO.imap.<short_id>.<name>_<domain>@<hive>` (`IO.imap.ed4qm7k2xa.pepita_ed.fluxbee.ai@worker1`), which logs in and takes the ED's mail |
| `record_active` | the deployment goes `active` |

The ED is then `active`, with its system mailbox as its channel: people write to its email from
the first minute. A birth that fails after its first step resumes with the same order and makes no
second mailbox; `cd_remove` of the ED deletes the mailbox and, from 0.1.225, its key with it: it is
the one secret of your tenant the hive deletes on its own, since the hive made it. The
`ed_mailbox:` keys are the hive's: `put_token` and `delete_token` refuse them; `list_tokens` lists
them, as any key, by name, while their ED is there.

#### A certificate the hive does not trust

An email connection's IO checks the server's certificate as a browser does, before the password
goes: it must chain to a public authority and name the host. A server with a certificate of its own
(self-signed, or signed by a private authority) is not trusted: from 0.1.189 the connection's check
records it, the deployment goes `active`, and the IO sends nothing to that server until the user
accepts its certificate. `cd_get` of the connection's deployment:

```json
"connection_check": {"state": "untrusted_certificate",
  "detail": "IMAP mail.acme.example:993: no public authority signed its certificate",
  "fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
  "subject": "CN=mail.acme.example", "issuer": "CN=Acme Mail CA", "at_ms": 1795874531000}
```

Its `detail` names the server (`IMAP` or `SMTP`, its host and port) and why: no public authority,
out of date, or the names it carries. A certificate a public authority signed for another name
heals better by its host than by a pin, which would break at its next renewal: its `detail` names
the host to set (`its certificate is for mail.hosting.example, not mail.acme.example: set the host
to mail.hosting.example`), for a `cd_upgrade` with it.

**The pin:**

1. Show the user the `fingerprint`, with the `subject`, the `issuer` and why it was refused
   (`detail`), and ask whether it is their server's certificate (best compared with the fingerprint
   their mail provider gives).
2. If they confirm, `cd_upgrade` the connection's deployment to the version it runs, with
   `"tls_fingerprint": "<the fingerprint>"` in its `blanks`, under a new `request_key` (below). Its
   IO takes the pin live, and the run checks its connection again.
3. Follow it with `cd_get` until `active`, and read `connection_check` again.

**The pin takes exactly that certificate,** as it is, with no name or date checked, for IMAP and
SMTP alike; the check is never turned off:

- a certificate a public authority signs for the host is taken too, pinned or not, so a server
  that moves to a public certificate goes on working;
- a server whose IMAP and SMTP present two different certificates of their own cannot be pinned for
  both: the second answers `untrusted_certificate` with its own fingerprint;
- when the server's own certificate changes, the connection stops: its live state turns
  `untrusted_certificate` with the new fingerprint. Pin the new one the same way.

Before 0.1.189 an untrusted certificate failed the deployment (`CONNECTION_FAILED`, its IO retired)
and the pin went in a new order; from 0.1.189 nothing fails, and the pin is an upgrade.

#### An ED's connections

**Adding one** (the email's, `email-imap` 2, from 0.1.189): `cd_deploy` of the connection's package
into the ED's grouping, `{"kind": "ed", "id": "<its grouping.id>"}` (its short id works too), with
a `request_key` of its own and, in the blank `credential_key`, the key of its credential:
`{"password": …}` with `resource_type: "imap"`, which you `put_token` before the order or after it
(below). Its address is the customer's own, never the ED's system mailbox (`ADDRESS_TAKEN`); with
it, the ED writes first by this mailbox. Its IO comes first, then
its key and its check (`run_node:mailbox`, `vault_assign:mailbox`, `check_connection:mailbox`, for
up to 90 s); then it works for the ED, and the mailbox is the ED's channel:

```json
{"op": "cd_deploy", "tenant_id": "tnt:94cd37b8-…",
 "params": {"request_key": "cloud-ed-laura-mail-1",
            "source": {"id": "email-imap", "version": "2"},
            "grouping": {"kind": "ed", "id": "ilk:…"},
            "blanks": {"address": "laura@acme.example", "imap_host": "imap.acme.example",
                       "smtp_host": "smtp.acme.example",
                       "credential_key": "imap:tnt:94cd37b8-…:laura"}}}
```

The answer is one deployment's, its `grouping` naming the ED's conscious (`conscious`). Its steps:
`run_node:mailbox`, `vault_assign:mailbox`, `check_connection:mailbox`,
`set_ilk_works_for:mailbox`, `check_person:mailbox` and `record_active`.

- The ED's founding deployment must be `active` (`INVALID_REQUEST` while it is not), with no other
  run of the ED under way (`BUSY`).
- **One connection of each package per ED:** the same package again, while the ED runs it, answers
  `INVALID_REQUEST`, naming the deployment that runs it; but a connection whose order carries its
  address (`email-imap`) runs again with another address, one per mailbox, as many as the ED has
  (from 0.1.224). Each mailbox's node is named by its address,
  `IO.imap.<short_id>.<local part>_<domain>@<hive>`: in lowercase, each character a node name does
  not take turned into `-`. The same address twice, or two addresses that give one node name
  (`ventas+ed@` and `ventas-ed@` of one domain), answer `ADDRESS_TAKEN`; an address whose node name
  passes 128 bytes answers `BLANK_INVALID`. A Slack connection (`chat-slack`) carries no address in
  its order: one per ED, its node `IO.slack.<short_id>@<hive>`.
- **One credential key per connection:** SY.deploy gives a key to its connection's IO alone (the
  assignment replaces who uses it). From 0.1.172 an order whose blanks name a key another
  deployment of your tenant holds, or one key twice, answers `CREDENTIAL_IN_USE` before anything
  is done; its `error_detail` names the blank and the deployment that holds the key, or the other
  blank, never the key. It guards who reads the key, not its value: a
  `put_token` on a key another connection uses replaces that connection's secret at once, before
  any order. So store each connection's credential under a key of its own. The key of a removed
  deployment is free again: adding a connection again may name its key.

**Its password, before the order or after it** (from 0.1.189):

- **Before:** `put_token` it, then the order: the IO logs in at its start.
- **After:** the order names a key your tenant does not hold yet. The hive reserves it for the
  connection's IO, with no value (`list_tokens`: `has_value: false`, `version: 0`, its
  `assigned_ilks` the IO, §5.3), the IO waits for it (`waiting_credential`), and the deployment
  goes `active`. Your `put_token` of that key, `resource_type: "imap"`, gives it its value and keeps
  the IO, which is told and logs in by itself.
- **A key of that name you hold with another `resource_type`** answers `RESOURCE_TYPE_MISMATCH`,
  its `error_detail` naming the blank, never the key; nothing is done. Any other node's credential,
  a capability's, is still required with a value (`CREDENTIAL_MISSING`).

**Its check** (from 0.1.189): `check_connection:mailbox` reads the IO's status until it says a
state that is not `connecting`, within 90 s, and records it as the deployment's `connection_check`
`{state, detail?, fingerprint?, subject?, issuer?, at_ms}` (`cd_get`). The deployment goes
`active` whatever the state, and no state retires the IO: each heals by itself or by an order.
It is read once a run; the node's own status (`health_state`, `last_error`) says what it is now.

**`connected` means it works, from 0.1.225.** An IO says `connected` only once its server took its
login **and** the identity registry holds its channel on the ED, so a `connection_check` of
`connected` is a mailbox that takes and sends. A channel the registry refuses reads
`address_refused`, never `connected` first. In the run's steps the check now comes after the IO's
relation to its ED (`set_ilk_works_for:mailbox`, then `check_connection:mailbox`). And the IO
writes nothing in the registry before its login: an order with a wrong password reads
`auth_failed` and takes no address. (Up to 0.1.224 an IO said `connected` at its login, a moment
before the registry could refuse its channel, and the check could record that; and a mailbox's
address was written as soon as its IO started.)

| `connection_check.state` | what | how it heals |
|---|---|---|
| `connected` | IMAP and SMTP both took the login, and the identity registry holds the mailbox's channel on the ED | |
| `waiting_credential` | the credential's key holds no value yet | `put_token` on that key: the IO logs in |
| `auth_failed` | IMAP or SMTP refused the login; nothing of the mailbox is written in the identity registry | ask the user for the password again and `put_token` it on the same key: with a new value the IO logs in again by itself. It never tries a refused password again, so it feeds no server's lockout. The same password put again changes nothing and tells the IO nothing: when it was the right one all along (the account was locked, say), send **the order to try again** (below) |
| `untrusted_certificate` | the certificate is not trusted; `detail` says why | the pin or the host, by `cd_upgrade` (above) |
| `unreachable` | the server's name does not resolve, or it refuses, does not answer or answers something the IO cannot use | itself: the IO tries again, from 5 s to a minute apart; a wrong host, port or security, by `cd_upgrade` |
| `address_refused` | its server took the login and the identity registry refused the IO's channel: another identity or another node holds its address; `detail` names the registry's code. The IO takes and sends nothing | once the other holder is gone, send **the order to try again** (below): the IO logs in once more and writes its channel. The same value of its key put again does not try again |
| `connecting` | the IO was still connecting when the 90 s ended | read its live state (below) |
| `unknown` | the IO's status said nothing of its connection within the 90 s (the hive's word: no IO says it) | read its live state (below) |

`connection_check` is what the run read, once; the connection's live state is its IO's status
(below). An upgrade and a going back check it again. Before 0.1.189 every state but `connected`
failed the deployment (`CONNECTION_FAILED`) and retired its IO; that is gone.

**The order to try again** (from 0.1.225): "try again" is an order of yours, never a side effect of
saving a credential. It is `cd_upgrade` of the connection's deployment to the version it runs, with
no blanks:

```json
{"op": "cd_upgrade", "tenant_id": "tnt:94cd37b8-…",
 "params": {"deployment_id": "dp5ccccccc", "version": "2", "request_key": "cloud-mail-retry-1"}}
```

- The IO is given the config it holds once more: a new instance of its channel, which logs in
  **once** and, when the server takes it, writes its channel in the identity registry again.
- The run checks the connection again: follow it with `cd_get` to `active`, and read its new
  `connection_check`.
- It is how `auth_failed` heals when the credential in the vault is already the right one, and how
  `address_refused` heals once its address is free. Offer it as a "Retry" button on a connection in
  either state; with a wrong password still in the vault it reads `auth_failed` again, having
  tried that password once more.
- A new `request_key` each time: the same key asked again answers what it did and tries nothing.
  For any deployment that is not a connection, an upgrade that changes nothing is still
  `INVALID_REQUEST`.
- Each try ends as a new version of the deployment, with the same content (`versions`,
  `current`). `cd_rollback` goes back among the last three versions, the one it runs counted, to one
  of another content: after two tries in a row there is none, and the way back to earlier values is
  a `cd_upgrade` with them.
- The ED's own system mailbox has no such order: it is the hive's.

**Listing them:**

- `cd_tree`, each ED's `deployments`: a connection's carries `connection` `{family, address}`, the
  birth's email connection also `birth` (its founding deployment), and a failed one `failure`
  `{step, error_code}`; removed ones stay, with `state: "removed"`. Each ED's `parts` are the
  identities that work for it now, with their `work_role` (`conscious`, `channel`, …), their node
  and its status.
- `cd_list` with `grouping_id`, the ED: its deployments, the newest first, with the same
  `connection` and `birth` and each node's status.

An ED's connections are its deployments that carry `connection` and are not `removed`.

**A connection's live state** is its IO's status, in `cd_get` of the connection's deployment
(`deployment.nodes[0].status`), in `cd_list`, and in `cd_tree`'s `parts`:

```json
"status": {"lifecycle_state": "RUNNING", "health_state": "HEALTHY", "runtime_version": "0.1.189",
  "launched_by": "SY.deploy@motherbee",
  "extensions": {
    "connection": {"state": "connected"},
    "person_ilk": {"ilk": "ilk:…", "confirmed": true},
    "ich": "ich:…",
    "sends": {"state": "ok", "sent": 12, "failed": 0, "sent_in_a_row": 12, "failed_in_a_row": 0,
              "last_sent_ms_ago": 52000, "last_failed_ms_ago": null, "last_failure": null},
    "arrivals": {"state": "ok", "taken": 9, "refused": 0, "taken_in_a_row": 9, "refused_in_a_row": 0,
                 "last_taken_ms_ago": 81000, "last_refused_ms_ago": null, "last_refusal": null}}}
```

- `extensions.connection`: its live state, as in the table above (`connecting` while it
  connects), with its `detail`, and a certificate's `fingerprint`, `subject` and `issuer`.
- `extensions.person_ilk`: whether identity confirms the ED the IO works for, `{ilk, confirmed}`
  and, while it does not, a `reason`; it takes no mail until it does. An IO that waits for its
  credential says nothing of it until it runs.
- `extensions.ich`: the IO's channel, `ich:<uuid>`, once the identity registry holds it; none
  until then. It is the one `get_ilk_details` of the ED lists in `channels`, and it never names
  the address.
- `extensions.sends` (from 0.1.189): how its sends go, the ED's answers and its notices: `state`
  `ok` or `failing`; `sent` and `failed` since it started, and in a row; how long ago the last of
  each; and `last_failure` `{reason, trace_id}`, the server's words on one line.
- `extensions.arrivals` (from 0.1.189): how the mails it takes go, in the same shape: `state` `ok`
  or `refusing`; `taken` and `refused`; and `last_refusal` `{reason, id}`, never the mail's text.
- `health_state`: `HEALTHY` while it runs with its config, connected, its sends not failing and its
  arrivals not refused; otherwise `DEGRADED`, and `last_error` `{code, message}` says why: its
  connection's state (`connecting`, `unreachable`, `untrusted_certificate`) with its detail;
  `missing_secret` while it waits for its credential; `auth_failed` (the server's detail, and that
  it is "not tried again until a new credential comes or its config is given again", which the
  order to try again does);
  `address_refused` (the identity registry refused its channel, with the registry's code);
  `sends_failing` (three sends in a row failed: how many, how long ago, why); or
  `arrivals_refused` (three mails in a row refused for good). Three in a row that go well, or a
  new credential or config, clear a mark; the IO keeps working while marked.
- A status not read in time is `{"lifecycle_state": null, "error": "not read within the answer's
  time"}`; an IO its hive does not hold is `{"lifecycle_state": "NOT_FOUND"}`.

**A connection whose channel is called in** (from 0.1.241). Its provider calls the installation at
one public address, the channel's shared door, where a mailbox's IO dials its server. The IO asks
for that door by itself each time it starts; you open nothing.

- Its status says the door in `extensions.door`: `{open, last_refusal, calls}`.
  - `open`: whether the door is open for the channel.
  - `last_refusal` `{code, message}`: why the IO's last ask was refused, while it is not open;
    the IO asks again by itself.
  - `calls` `{reached, passed, last_passed_ms_ago}`: how many of the provider's calls reached this
    IO, how many passed its check (the provider's signature), and how long ago the last one did.
  - It never carries the address.
- Until its door is open the IO says `connecting`, with the refusal's words, and reads `DEGRADED`.
- The door's address is in `cd_get` alone, in the node's `door`, beside its `status`:

```json
"nodes": [{"role": "…", "node_name": "IO.slack.<short id>@worker1", "status": {"…": "…"},
  "door": {"channel": "slack", "open": true, "url": "/e/<key>",
           "public_url": "https://<the installation's public name>/e/<key>"}}]
```

- `public_url` is the address you give the channel's provider as the one it calls. An
  installation has one door for a channel: every connection of that channel shows the same
  address.
- `open: false`, with `url` and `public_url` null: the edge holds no door for the channel yet.
  Read `extensions.door.last_refusal`, and `cd_get` again.
- `open: null` with an `error`, and an `error_code` when the read was refused: the door was not
  read this time (it has up to 3 s after the statuses). Read `cd_get` again.
- The address's last part is the door's key, unguessable on purpose. It is no credential: every
  IO drops a call that does not carry the provider's signature, so whoever learns the address can
  only send calls that are dropped, within the edge's load limits. Do not publish it; nothing
  more is asked. The hive keeps the key in its vault and the address in no record of the
  deployment.
- `cd_list` and `cd_tree` show the status's `extensions.door` and no address.

**A Slack connection** (`chat-slack` 2, from 0.1.241). The ED is a member of the customer's Slack
workspace, with a Slack account of its own, and people write to it as to anyone there. One Slack
app serves the workspace: every ED of it authorizes the same app. The hive builds no page for
Slack: making the app, the authorization and its return are yours.

- **Its credential:** `{"user_token": "xoxp-…", "signing_secret": "…"}` with
  `resource_type: "slack"`, under a key of its own, which you `put_token` before the order or after
  it, as a mailbox's password.
  - `user_token`: the token Slack gives the ED's own Slack account when it authorizes the app.
  - `signing_secret`: the app's Signing Secret, the same for every ED of the workspace.
  - The app's client secret stays with you: the hive never asks for it.
- **Its order:** `cd_deploy` of `{"id": "chat-slack", "version": "2"}` into the ED's grouping, with
  the blank `credential_key` and no address. Its steps carry its node's role, `member`
  (`run_node:member`, `check_connection:member`, …).
- **What you do, in this order:**
  1. Send the order. The IO starts, asks for the channel's door by itself and waits for its
     credential (`waiting_credential`).
  2. Read `cd_get`: the door's `public_url` (above) and, in the node's status,
     `extensions.connection.setup`: `manifest`, the app's definition (its name, its user
     permissions, its four `message.*` user events), and `steps`, the same in words.
  3. Once in a workspace, make the Slack app from that definition, with `public_url` as its
     events' Request URL and a redirect URL of your own. Slack greets the address when it is saved
     and the installation answers it, so the door must be open (`door.open: true`). An app the
     workspace has for its EDs is used as it is: every Slack connection of an installation shows
     the same address.
  4. Have the ED's own Slack account authorize the app, with the definition's user permissions;
     take Slack's return on your page, trade its code, and check that the account that authorized
     is the ED's and that the app Slack names in its answer (`app_id`) is the one whose Request URL
     is the door: two apps of one name in a workspace are told apart by that alone. Only the ED's
     account authorizes the app; a person who writes to the ED authorizes nothing.
  5. `put_token` the two fields on the connection's key. The IO logs in by itself, in one to two
     seconds; an order sent with the credential already there reads `connected` about ten seconds
     after it.
- **Its states** are a connection's (the table above), with Slack's meaning:

| state | what | how it heals |
|---|---|---|
| `connected` | Slack took the token, the identity registry holds the ED's Slack account as its channel, and the channel's door is open | |
| `waiting_credential` | the key holds no value yet | `put_token` on that key |
| `auth_failed` | `detail` says which, in words: a field is missing; `user_token` is no member's token (a bot's or an app-level one is said by its kind); the token lacks permissions of the definition, which it names; or Slack refused the token (the authorization was revoked, the account deactivated) | have the account authorize the app again with the definition's permissions, and `put_token` the new value on the same key |
| `connecting` | the login passed and the door is not open yet: the status's `extensions.door.last_refusal` says why | itself: the IO asks for its door again |
| `unreachable` | Slack did not answer | itself |

- **A revoked authorization shows at the IO's next call to Slack, within 15 minutes at the most:**
  Slack tells the app nothing of it. The IO asks Slack who it is every 15 minutes, and from 0.1.242
  at once when Slack refuses its token in any call (a message to read, an answer to write); it
  then reads `auth_failed`, its `detail` saying the authorization was revoked. A valid token put
  on the key heals it by itself. Nothing written to the ED meanwhile is lost: the IO reads each DM
  from where it left.
- **Calls that come and none that passes** (`extensions.door.calls`: `reached` grows, `passed`
  stays): the `signing_secret` is not the app's, or the hive's clock is more than five minutes off.
- **No call comes** (`connected`, and `reached` does not grow after a person wrote to the ED):
  Slack is not calling the door. The app still runs on Socket Mode, its Request URL was not saved,
  or the ED's account authorized another app than the door's. The ED still answers, late: its IO
  reads the account's DMs at its start and once an hour. From 0.1.242 its status says how long ago
  it last read them all: `extensions.channel.read_whole_ms_ago` (null until the first reading
  after a start).
- **One door for the workspace's EDs:** a call reaches every Slack connection of the installation
  and passes the check in each; the one whose account it is takes it. So `reached` and `passed`
  grow on every ED's connection when anyone writes to one of them.
- **What it does today:** the DMs of the ED's account, and from 0.1.243 the group DMs it is in. It
  takes a person's messages and files, writes the ED's answers, and the ED may write first to a
  member of the workspace, in a DM. In a group DM every message reaches the ED, whoever of the
  group wrote it, and the ED reads who else is in it; it does not write first in one. Channels and
  threads are not in yet.
- **Its status counts its conversations:** `extensions.channel.conversations`, the DMs and group
  DMs it took a message of, and from 0.1.243 `extensions.channel.group_dms`, how many of them are
  group DMs.

**Removing one:** `cd_remove` with the connection's `deployment_id`. Its IO is retired, its identity
kept, marked; its channel ends, and the address it wrote on the ED goes with it: the mailbox is free
for another connection, of this ED or of another. The ED keeps its own email (its system mailbox is
no connection: it goes with the ED alone) and its founding deployment stays `active`. An ED born of
`plain-ed` 6 was born with its mailbox's address as its email, and keeps it when that connection
goes. Mail that reaches the mailbox while no connection takes it is never taken: a connection added
later takes the mail from its own creation on. The credential stays, yours to delete once no
connection names it.

**Adding it again** (from 0.1.170): the same package into the same ED, under a new `request_key`.
The hive takes back the removed IO's identity (`restore_ilk:mailbox`, then `run_node:mailbox` on
it) and runs its steps again, its check included.

#### A new password, another server

- **A new password** (the user changed it at their provider, or the server refused it): `put_token`
  on the same key, in the same tenant, `resource_type: "imap"`, the value `{"password": "…"}`, with
  neither `owner_node` nor `nodes`, so the key stays the IO's. The IO reads it again as soon as the
  vault tells it (and every 15 minutes in any case), and logs in with it: nothing to deploy. Its
  `connection.state` reads `connected` again, or `auth_failed` if the server refuses the new one.
- **Other settings** (the server, a port, the security, the user, the pin): from 0.1.186,
  `cd_upgrade` of the connection's deployment to the version it runs, with the blanks that change,
  under a new `request_key` (below). Its IO keeps its identity and takes its new config live, with
  no restart. From 0.1.189 the run checks its connection again and records it in
  `connection_check` (up to 0.1.188 it did not).
- **The address never changes:** from 0.1.189 a version that changes it answers `BLANK_INVALID`
  (letter case does not count). A connection's channel is the one of its address, so a new address
  is a new connection: remove this one, and add another. Up to 0.1.185 no op edited a deployment:
  the connection was removed and added again.

#### `cd_deploy`

| field | | |
|---|---|---|
| `params.request_key` | required | your id for this order, at most 64 characters of `[A-Za-z0-9._:-]`, unique in your tenant: one per ED, per connection, per capability |
| `params.source` | required | `{id, version}`, a package `cd_catalog` lists; without a `version`, the newest. The answer and the record name the exact version and its hash |
| `params.grouping` | required | its `kind` is the package's `deploys_into`: `{"kind": "ed"}` for a new ED (an executive, no `id`); `{"kind": "ed", "id": …}` for a connection or a capability of one ED, its `grouping.id` or its short id; `{"kind": "tenant"}` for an infrastructure or a capability for every ED |
| `params.blanks` | required | exactly the package's blanks, as `cd_catalog` lists them, each checked by its type |
| `params.hive` | optional | the worker of a new ED; without it, the live worker with the most room. A connection or a capability goes to its ED's hive (another one is `INVALID_REQUEST`) |

The hive checks everything before any step, in this order: your tenant (active), the request key,
the catalog, the package, the grouping, the blanks, a worker with room, the
keys in your tenant (the AI key and each credential the blanks name, each with a value; a
connection's own credential may come later, above), the ED's email or the
connection's address, and the nodes' names. Then it records the deployment and answers at once, `accepted: true`. Read
`cd_get` until `active` or `failed`.

**The address check**, of a new ED's email and of a connection's address, before anything is made:
no other deployment may hold the address (a connection's, or another ED's email): `ADDRESS_TAKEN`.
The order checks the deployments alone. Who else holds an address is the identity registry's to
say, later:

- **A new ED's email** another identity holds (a Fluxbee Cloud account `register_human` made, or
  a signup not finished; a person's email in any tenant; an address a contact wrote in from; a
  removed person's email, until the operator purges it): the order is accepted, and the
  birth fails at `create_virtual_person` (below). A removed ED's email is not one, from 0.1.225:
  `cd_remove` of an ED frees it.
- **A connection's address** another identity or another node holds: the registry refuses the
  channel when the connection's IO writes it, and the IO's status says `address_refused` (above).
  A mailbox a connection held is free once that connection, or its ED, is removed: the address
  goes with the node that wrote it (seen on 0.1.224). The mailbox that was the email of an ED
  born of `plain-ed` 6 is free too once that ED is removed on 0.1.225 or later: the removal frees
  every address the ED was born with. One removed on 0.1.224 or before keeps it (`ILK_DELETED` in
  the status's `detail`) until the operator purges its identity.

**The same `request_key` again**, with the same content:

| the deployment | the answer |
|---|---|
| `deploying` | the same accepted answer |
| `active`, `removing`, `removed` | its answer again, with `accepted: false` |
| `failed` | it resumes where it stopped: `accepted: true` |
| `failed` at its removal | `INVALID_REQUEST`: `cd_remove` again |

With other content the key answers `REQUEST_KEY_REUSED`.

**A deployment's states:** `deploying`, then `active` or `failed`; `active`, or `failed` by an
upgrade or a going back, then `upgrading`, then `active` on its next version or `failed` (from
0.1.186); `active` or `failed`, then `removing`, then `removed`. A failed one stays `failed` with
its `failure`: `{operation, step, error_code, error_detail, at_ms}`, where `operation` is `deploy`,
`upgrade`, `rollback` or `remove` (up to 0.1.188 also `connection`, what the IO of a connection
that did not connect said). Nothing is undone by itself. Two ways out: `cd_deploy` again with the
same `request_key` resumes it, and `cd_remove` ends what it made. A connection's state never fails
it (from 0.1.189): read its `connection_check`.

| `failure.error_code` | step | what happened | what to do |
|---|---|---|---|
| `PERSON_NOT_CONFIRMED` | `check_person:<role>` | the IO did not confirm its ED within 30 s on each of the run's four tries, about 3 minutes; it runs and works for the ED | the same order again resumes it |
| `ADDRESS_TAKEN`, `ILK_DELETED` | `create_virtual_person` | another identity holds the email: a Fluxbee Cloud account, a signup not finished, a person or a contact of any tenant (`ADDRESS_TAKEN`), or a removed person, or an ED removed on 0.1.224 or before (`ILK_DELETED`, until the operator purges it; an ED removed from 0.1.225 on holds none). No ED was made; its mailbox was, and `cd_remove` deletes it | `cd_remove` the deployment, and another mailbox name |
| `SOURCE_NOT_FOUND` | `desired_state` | the hive holds no copy of the package the deployment runs | give the operator the `deployment_id` |
| `DESIRED_STATE_INVALID` | `desired_state` | the package and the deployment's values make no state to run: a value the package's own checks refuse (from 0.1.216; before, `SOURCE_NOT_FOUND`). The order's checks refuse a bad value first (`BLANK_INVALID`), so a run meets it rarely | give the operator the `deployment_id` |
| any other | any | a step the hive refused, or did not answer, after its tries | the same order again resumes it; if it fails the same way, give the operator the `deployment_id` |

#### `cd_get` / `cd_list`

`cd_get` answers `{"status": "ok", "deployment": {…}}`, its fields:

- `deployment_id`, `grouping` `{kind, id, short_id, conscious?}`, `tenant_id`, `request_key`,
  `source` `{id, version, hash}`, `hive`, `state`, `created_at_ms`, `updated_at_ms`;
- `founding` (`true` for the executive's), and the founding deployment's `email`; a connection's
  `connection` `{family, address}` (up to 0.1.179 a birth's deployments also named each other:
  `connections` and `birth`), and from 0.1.189 its `connection_check` `{state, detail?,
  fingerprint?, subject?, issuer?, at_ms}`, what its run's check read (above), none while an
  upgrade or a going back runs until its check;
- `blanks`, as sent (key names, no secret);
- `nodes`, each `{role, node_name, ilk_id, runtime, work_role}` and its `status` (above), not read
  for a removed one: its `status.runtime_version` is the version it runs (up to 0.1.182 each node
  also named the `runtime_version` SY.deploy pinned it to, FINDINGS A-417); from 0.1.241, the IO
  of a connection whose channel is called in also carries its channel's `door` (above);
- `assets` (each agent's), `vault` (the keys it gave, `{key, resource_type, assigned_to}`);
- `failure` and `removal` when there is one, `requested_by`, and `history`, each
  `{at_ms, what, by, detail?}`;
- `progress`: the last try's steps, each `{step, outcome, at_ms, duration_ms}` (`outcome`: `done`,
  `retry` or `failed`);
- from 0.1.186, its versions (below): `versions`, oldest first, each `{n, hash, package {id,
  version, hash}, blanks, how, back_to?, at_ms, by, request_key}`; `current`, the number of the
  version it runs (`source` and `blanks` are that one's); `target` `{package, how, back_to?, by,
  at_ms}` while an upgrade or a going back runs, or after it failed; and `rollback_to`, the
  versions `cd_rollback` takes, newest first (from 0.1.187, none with the content it runs). Each
  node also says what it was last given
  (`config`), and a node a version dropped shows `retired: true` and no status.

`cd_list` answers `{"status": "ok", "count", "deployments": [...]}`, the newest first, removed ones
included, each `{deployment_id, grouping, tenant_id, source, state, hive, nodes, current,
versions, created_at_ms, updated_at_ms, target?, failure?, connection?, connection_check?}`, its nodes
with their status by default, each version `{n, hash, package, how, back_to?, at_ms, by}`, with no blanks (from 0.1.186). Its
filters: `grouping_kind` (`ed` or `tenant`) and `grouping_id` (an ED's `grouping.id` or short id).
**It pages** (from 0.1.179, FINDINGS A-391): `params.limit`, the rows of one page, from 1 to 200
(100 without it), and `params.cursor`, the `next_cursor` of the page before. While more follow,
the answer names a `next_cursor`: send the same op, with the same filters, and that cursor. A
cursor that is no deployment of that list answers `INVALID_REQUEST`. Up to 0.1.178 this door took
no `limit` or `cursor`, and the answer gave the 100 newest. A page too large for one frame answers
`REPLY_TOO_LARGE` (§4.4): ask again with a smaller `limit`, or narrow it with `grouping_id`.

#### `cd_remove`

Exactly one of `params.deployment_id` (one deployment) and `params.grouping_id` (a whole ED: its
`grouping.id` or its short id). It answers `accepted` at once, `{status, accepted: true,
deployment_id, deployment_ids, grouping, state: "removing"}`; read `cd_get` until `removed`. One
removed already answers `accepted: false` and `state: "removed"`.

- **An ED:** its deployments newest first (its connections and capabilities before its executive),
  each node retired (an IO before the conscious, so that nothing more comes in), and then the ED is
  marked deleted and, from 0.1.225, every address it was born with is freed; last, its system
  mailbox is deleted with its mail, and its `ed_mailbox:` key with it.
- **One connection or capability:** its nodes alone; the ED stays as it is, its email included.
- **The founding deployment alone,** while its ED has others, answers `DEPLOYMENT_NOT_REMOVABLE`:
  remove the ED with `grouping_id`.
- While another run of the ED is under way it answers `BUSY`. A removal that fails leaves its
  deployments `failed` (`operation: remove`), and `cd_remove` again resumes it.

What stays: the identities, marked, with their history; the ED's document; the credentials you
stored, for you to delete (`delete_token`); published pages until they expire; the deployments'
records, `removed`, until the operator forgets them.

What goes, from 0.1.225: **the ED's addresses.** Its email (its mailbox's name) is free at once
for a new ED of any of your tenants, with no purge, and whom it goes to is your rule (above, step
1); its connections' addresses went with their nodes, as before. And **its mailbox's key**
(`ed_mailbox:<short id>`), which the hive made and deletes; `list_tokens` lists it no more. An ED
removed on 0.1.224 or before keeps its email held by its marked identity until the operator purges
it (`register_human` with it answers `ILK_DELETED`, and a new ED with it fails at
`create_virtual_person`), and its key stays in your vault.

**A removed deployment forgotten** (from 0.1.184): Archi and the operator, never Cloud, may forget
a `removed` deployment once its whole ED is removed (SY.deploy's `cd_forget`). Its record goes:
`cd_get` answers `NOT_FOUND`, it leaves `cd_list` and `cd_tree`, and its `request_key` is free
again, so an old order sent again under it would make a new deployment: never send one again.
Read a `NOT_FOUND` for a deployment you kept as `removed` as forgotten, and drop it.

#### `cd_upgrade` / `cd_rollback`

From 0.1.186 (docs/deployment-versions-v1.md). A deployment has **versions**: its package and its
blanks' values, each with a hash of both. Only a run that ends well makes one: the `cd_deploy`'s
makes version 1, and each upgrade or going back that ends well the next. A failed one makes none.
An upgrade and a going back work **in place**: the same deployment, its nodes and their
identities, never a new deployment.

**`cd_upgrade`**, one deployment of your tenant:

| field | | |
|---|---|---|
| `params.deployment_id` | required | the deployment |
| `params.version` | required | a version of its package `cd_catalog` offers it, or the version it runs, to change its blanks alone (offered or not). A connection's, the version it runs with no blank sent, is the order to try again (from 0.1.225, above) |
| `params.blanks` | optional | the blanks that change; a blank not sent keeps its value. A blank the version adds must be sent, unless it is optional |
| `params.request_key` | required | your id for this order, unique in your tenant across every order (births, upgrades, goings back) |

```json
{"op": "cd_upgrade", "tenant_id": "tnt:94cd37b8-…",
 "params": {"deployment_id": "dp7xk3m2qa", "version": "2",
            "blanks": {"erp_key": "acme-erp"}, "request_key": "cloud-billing-up-2"}}
```

- **An ED's own blanks do not change this way:** a blank that goes into the ED's person (its
  names, its email, its zone, country, region and language) answers `BLANK_INVALID`; its settings
  change with `set_ed_settings`. Nor does its personality (from 0.1.219): a changed
  `description`, `biographical` or `narrative` answers `BLANK_INVALID`, and a version that would
  build the ED's personality otherwise answers `INVALID_REQUEST`.
- **A version keeps each node:** a version that would change a node's name or runtime answers
  `INVALID_REQUEST`. Each node takes its new config live, or with a restart where its runtime reads
  the change only at its start; a node the version adds is launched, one it drops retired (its
  identity kept, marked).
- **A connection keeps its address** (from 0.1.189): a version that changes it answers
  `BLANK_INVALID` (letter case does not count); a new address is a new connection. Its run checks
  the connection again, and `connection_check` says what it read.
- **Checked before anything moves,** as a new order is: `NOT_FOUND`, `SOURCE_NOT_FOUND` (a version
  not offered), `BLANK_INVALID`, `CREDENTIAL_MISSING`, `CREDENTIAL_IN_USE`, `RESOURCE_TYPE_MISMATCH`,
  `AI_KEY_MISSING`, `RUNTIME_NOT_AVAILABLE`, `ADDRESS_TAKEN`, `REQUEST_KEY_REUSED`;
  `INVALID_REQUEST` for an order that changes nothing (but a connection's, from 0.1.225: the
  order to try again), or a deployment that is neither `active`
  nor `failed` by an upgrade or a going back (a failed birth resumes with its own `cd_deploy`);
  `BUSY` while another run of its ED is under way.

**`cd_rollback`**, one deployment of your tenant back to one of its last three versions, other
than the one it runs and, from 0.1.187, those with its content (going back to one would change
nothing):

| field | | |
|---|---|---|
| `params.deployment_id` | required | the deployment |
| `params.to` | optional | a version's number, one of `cd_get`'s `rollback_to`; the previous one without it |
| `params.request_key` | required | your id for this order, as above |

- **A new version with that one's content:** its package and its blanks, its number the next and
  its `back_to` the one it took. A history reads 1 (A), 2 (B), 3 (A).
- **Whatever the catalog says:** a version withdrawn, or no longer offered, is gone back to all
  the same, and the answer carries a `warning` that says so.
- **Checked as an upgrade is:** a credential its blanks name that is no longer in your vault
  answers `CREDENTIAL_MISSING`, and nothing moves (a connection's own credential is waited for, its
  key reserved again, from 0.1.189). A deployment that ran one version, a `to` that
  is not among the three, and a going back to the content it runs answer `INVALID_REQUEST`.

**Both** answer at once, `{status, accepted: true, deployment_id, grouping, source, state:
"upgrading", current, target}`; read `cd_get` until `active` (its `current` the new version) or
`failed`. A failed one keeps the version it ran as `current`, its nodes as the run left them, and
its `failure` names `operation` `upgrade` or `rollback`, the step and the code. Then: the same
order again, with its `request_key`, resumes it where it stopped; or another upgrade, or a going
back. To leave it on the content it ran, `cd_upgrade` to the version it runs, no blank changed: the
next version, with that content (a deployment that ran one version has none to go back to).
Nothing goes back by itself. The same order again after it ended well answers `accepted: false`.

#### `cd_catalog` / `cd_tree`

`cd_catalog` lists the packages ready to deploy that your tenant is offered, each as "The
catalog" above describes it: the ones Fluxbee ships and Archi's (origin `system` and `catalog`,
offered to every tenant), and those Archi made for your tenant alone (`custom`). It is read when
you ask (from 0.1.185, docs/package-catalog-one-store-v1.md), so a change shows at once:

- a version the operator withdraws, or one of Archi's the operator deletes, leaves it, and an
  order of it answers `SOURCE_NOT_FOUND`; a withdrawn version offered again comes back;
- a version Fluxbee stops shipping leaves it with the update that stops shipping it;
- a version Archi releases is in it from that moment;
- the deployments that run a version that left keep running, each on its own copy: `cd_get` and
  `cd_tree` show them as before, and `cd_remove` removes them.

An empty catalog (no `sources`) is the operator's to look at, as is a package you expected and
do not see: on an installation, the packages Fluxbee ships are there from its install. Its two
params, both optional filters:

- `params.kind`: `executive`, `connection`, `capability` or `infrastructure`;
- `params.grouping_id`: one of your EDs (its `grouping.id` or short id; `NOT_FOUND` for any other):
  a capability offered to named EDs only is listed only for one of them, and every other package
  as without the filter.

`cd_tree` answers your tenant's tree, read when you ask: `{"status": "ok", "tenant_id", "infra",
"eds"}`. Never a secret.

- `infra`: the deployments of your tenant's own grouping (an infrastructure, a capability for every
  ED); none until one is deployed.
- `eds`: your tenant's EDs, the virtual persons identity holds, each `{ilk_id, display_name,
  short_id, email?, document_state, document, parts, deployments}`:
  - `email` (from 0.1.237): the address the ED was born with, the same as `deployment.email` in
    `cd_get` of its founding deployment. The field is absent if the tree has no such address.
    Each customer's mailbox keeps its own `connection.address` in `deployments`.
  - `document`: the ED's document (`schema`, `display_name`, `company_name`, `short_id`, and
    `personality`, its settings among its fields), and `document_state`: `ok`, `not_yet` (its file has not arrived
    yet), `none` or `unreadable`;
  - `parts`: the identities that work for it, each `{ilk_id, work_role, node_name, status?}`;
  - `deployments`: its grouping's, each `{deployment_id, source, state, hive, nodes, assets,
    credentials, created_at_ms, updated_at_ms, connection?, birth?, failure?}`, `credentials` the
    key names `{key, resource_type, assigned_to}`.

A removed ED leaves `eds` (its deployments stay in `cd_list`), and a birth that failed before its
ED was made never shows there.

#### `set_ed_settings`

From 0.1.184. It changes an ED's settings, never who it is: its name, company, email, short id and
persona stay as it was born with them. `tenant_id` at the root, and two params, nothing else:

| field | | |
|---|---|---|
| `params.ilk_id` | required | the ED's `ilk_id`, as `cd_tree` lists it (its `grouping.id`) |
| `params.settings` | required | an object of at least one of the five below, and nothing else |

| setting | what |
|---|---|
| `timezone` | the ED's zone, as the IANA database spells it, its case included: `Europe/Madrid`, `America/Argentina/Buenos_Aires`, `UTC`. An old name the database keeps as a link, such as `America/Buenos_Aires`, passes |
| `country_code` | the country where the ED works |
| `region_code` | a region of it, optional: `null` removes it |
| `primary_language` | the language the ED speaks by default, such as `es` |
| `deals_with` | from 0.1.192, optional: what the ED deals with, in one paragraph (below). `null` removes it |

Each is text, not empty, with no control character (no line break), of at most 64 bytes, and
`deals_with` of at most 1,024.

**What an ED deals with.** Written as its people would say it, in their language: *"Invoices and
payments of Acme's suppliers: their state, their dates and their claims."* The ED answers that, what its
capabilities do and the reminders people ask it for.

- A mail that others got too, about something else: it sends nothing. When part of it is its own, it
  answers that part.
- Something else asked of it alone: a short answer that says it does not deal with that, and what it
  deals with.
- With no `deals_with`, it answers whatever it is asked, as before 0.1.192.

The hive writes a new version of the ED's document, those settings changed and every other field
as it was, in one step: two edits never lose each other.

```json
{"status":"ok","op":"set_ed_settings","result":{"status":"ok","ilk_id":"ilk:…",
 "document_hash":"<64 hex>","file":"person-<uuid>_<16 hex>.json"}}
```

- **`cd_tree`** shows the new values in the ED's `document`. The deployment's `blanks` (`cd_get`)
  stay what the birth was ordered with: its history, never the ED's state.
- **The ED takes them within about 20 s,** with no restart (the new document reaches the ED's hive
  in about 10 s, and the ED reads it within the next 10 s): its prompt names the new zone, and a
  "tomorrow at 9" is the new zone's 9. Its pending tasks keep their instants, shown in the new
  zone: one set for Friday 09:00 in Buenos Aires shows as Friday 13:00 in Madrid. Its memory does
  not change.
- **The same settings again** change nothing and answer the same `document_hash`: after an answer
  whose outcome is unknown (`ADMIN_UNAVAILABLE`, §6), send them again.

| `error_code` | when | what to do |
|---|---|---|
| `INVALID_REQUEST` | a param or a setting it does not take, none, or one that is not text as above; a zone the IANA database does not spell so; an ED whose birth has not written its document yet | fix the request; `error_detail` says what |
| `ILK_NOT_FOUND` | the ILK is no ED of your tenant: another tenant's ED, a person's account, a node's identity, or none at all | |
| `DOCUMENT_WRITE_FAILED`, `DB_NOT_READY`, `IDENTITY_UNAVAILABLE` | the hive could not write it, or could not tell whether the ILK is an ED of yours, just then: nothing changed | send it again |

#### Errors

| `error_code` | op | when | what to do |
|---|---|---|---|
| `INVALID_REQUEST` | any | a missing or malformed field, or a param the op does not take; a `cd_remove` with both ids or neither; your tenant not `active` (a pending or suspended one); a grouping of another kind than the package's; `connections` in any order (from 0.1.180 an ED is born with no connection); an ED whose founding deployment is not `active`; a package the ED runs already; another hive than the ED's; a node name the ED's grouping holds | fix the request; `error_detail` says what |
| `NOT_FOUND` | any | no such deployment, ED or grouping in your tenant (another tenant's included), or a tenant the hive does not know | |
| `BLANK_INVALID` | deploy | a blank missing, one the package does not have, or one its type refuses; `error_detail` names it, and its connection. From 0.1.189 also an upgrade or a going back that changes a connection's address | fix the blank; a new address is a new connection |
| `SOURCE_NOT_FOUND` | deploy | no such package or version offered to your tenant (a connection's included), or a capability not offered to that ED | read `cd_catalog` |
| `REQUEST_KEY_REUSED` | deploy | the `request_key` was given before with other content | a new key, or the same content |
| `ADDRESS_TAKEN` | deploy | another deployment holds the ED's email or the connection's address (from 0.1.224 the same ED's other mailboxes too), a connection names its ED's system mailbox, or (from 0.1.224) the address gives the node name another of the ED's mailboxes holds. An email another identity holds is not refused here: the birth fails when the ED is made (`cd_deploy`, the address check) | another name or address |
| `MAILBOX_NOT_CONFIGURED` | deploy | from 0.1.224: the installation names no mail server for the EDs' mailboxes, so no ED is born. Nothing was done | tell the operator |
| `AI_KEY_MISSING` | deploy | no general credential of the conscious's provider in your tenant (`anthropic` for `plain-ed`): one with an owner or with nodes does not count, nor, from 0.1.189, one with no value | `put_token` a general one |
| `CREDENTIAL_MISSING` | deploy | a key the blanks name is not in your tenant with the blank's `resource_type` and, from 0.1.189, a value. Never for a connection's own credential, which may come after its order | `put_token` it first |
| `RESOURCE_TYPE_MISMATCH` | deploy | from 0.1.189: a connection's credential key you hold with another `resource_type` than the connection's credential; `error_detail` names the blank, never the key. Nothing was done | another key, or the key with that type |
| `RUNTIME_NOT_AVAILABLE` | deploy | from 0.1.181 (FINDINGS A-414): a node of the package runs a runtime this installation has no current version of (one the package no longer brings). Nothing was done; up to 0.1.180 it answered `HIVE_UNAVAILABLE`, retryable | do not retry: the package cannot be deployed here; tell the operator |
| `CREDENTIAL_IN_USE` | deploy | from 0.1.172: a credential key the blanks name is held by another deployment of your tenant, or two blanks of the order name one key; `error_detail` names the blank and the holder, never the key. Nothing was done | a key of its own for each connection |
| `HIVE_UNAVAILABLE` | deploy | no live worker with room, the one named is not live, or a runtime cannot be resolved now: nothing was done | send it again later with the same `request_key` |
| `BUSY` | deploy, remove | another run of the same ED is under way, or the hive could not read its identity registry or your credentials just then: nothing was done | send it again shortly |
| `DEPLOYMENT_NOT_REMOVABLE` | remove | the founding deployment while its ED has others | remove the ED (`grouping_id`) |
| `DEPLOY_UNAVAILABLE` | any | SY.deploy did not answer the hive within 10 s: unknown, as `ADMIN_UNAVAILABLE` is | a `cd_deploy` again with the same `request_key`; read `cd_get` before a `cd_remove` again |
| `REPLY_TOO_LARGE` | list, tree | the answer does not fit one frame (§4.4) | `cd_list` with a smaller `limit`, or with `grouping_id` |

`TENANT_ROOT_PROTECTED`, `UNAUTHORIZED` and `ADMIN_UNAVAILABLE` are SY.cloud's (§4.3). Match on the
code: SY.cloud passes the hive's text as `error_detail` (§5.4), never the rest of the hive's answer.

#### What is not there yet

- **Google mail:** `email-gmail`, a connection with an `oauth` credential (provider `google`),
  does not ship yet: it waits for Fluxbee Cloud's OAuth credentials in the hive's vault. Its sheet
  will say `credential.kind: "oauth"` with its `provider` and `scopes`; Cloud runs the provider's
  login, stores what it gives with `put_token`, and the order names that key, as for a password.
- **Infrastructure packages:** none ships, and `cd_tree`'s `infra` stays empty until one, or a
  capability for every ED, is deployed.
- **No edit of who an ED is:** its names and email stay; its settings change with
  `set_ed_settings` (from 0.1.184), and the rest of a deployment's blanks with `cd_upgrade` (from
  0.1.186). A connection keeps its address and its ED: remove it, and add another.
- **The other channel IOs:** from 0.1.189 the email's ships again (io.email.imap, `email-imap` 2),
  and Slack's (io.chat.slack; from 0.1.241 `chat-slack` 2, the ED as a member of its workspace,
  by DM); io.wapp and io.api are still being written again on the IO skeleton, each to come with
  its own connection package. `provision_node` with one of their old runtimes (io.imap among them)
  answers `RUNTIME_NOT_AVAILABLE` from 0.1.180 (FINDINGS A-413; `RUNTIME_NOT_PRESENT` in 0.1.179):
  do not retry it, the runtime is not there. Every Fluxbee release says when a channel IO ships.

### 5.10 Hives

`list_hives` (from 0.1.204): the installation's hives, what each is, and whether it runs now. It
is the installation's, not a tenant's: no envelope `tenant_id` (one is refused, §3) and no params.

```bash
post '{"op":"list_hives"}'
```

```json
{"status": "ok", "op": "list_hives", "request_id": "…",
 "result": {"status": "ok", "count": 4, "hives": [
   {"hive_id": "egress1",   "role": "egress",    "alive": true},
   {"hive_id": "ingress1",  "role": "ingress",   "alive": true},
   {"hive_id": "motherbee", "role": "motherbee", "alive": true},
   {"hive_id": "worker1",   "role": "worker",    "alive": true}]}}
```

| Field | Meaning |
|---|---|
| `hive_id` | the hive's name, the one `cd_deploy`'s `params.hive` takes |
| `role` | `motherbee` (the main machine), `worker` (where nodes and EDs run), `ingress` or `egress` (the installation's ways in and out). `null` while a new hive's join is being accepted |
| `alive` | `true` while the hive runs and the main machine reaches it; `false` when it does not (stopped, cut off, or its link older than the hive allows); `null` when the main machine cannot tell now (read it again) |

**Where an ED can go:** a `worker` that is `alive`. Without `params.hive`, `cd_deploy` takes the
live worker with the most room; one that is not alive answers `HIVE_UNAVAILABLE`.

Never in the answer: how a hive is reached (its address, its SSH user, its Syncthing device, its
join's details). A read; never `BUSY`.

### 5.11 The legal entity

From 0.1.211. The company your tenant is, as Fluxbee needs it to place its people and its EDs: its
name and its **positions**, filled or not, each with who it reports to, who holds it and what it is
responsible for. Fluxbee keeps it in the hive's identity registry and gives it to every hive. In
the coming releases an ED reads its place in it: who it answers to, who answers to it, and where a
problem it does not own goes.

**Cloud alone writes it.** The operator and Archi only read it, so Fluxbee's copy says what Cloud
says.

Every op of this section takes `tenant_id` at the root (§3: your tenant, never the root one) and
the params listed for it, **nothing else**: another param is refused with `INVALID_REQUEST`, which
names it. One legal entity per tenant.

**The order of a company's set-up:**

1. Register its people (`register_human`, §5.2).
2. Name the legal entity (`set_legal_entity`).
3. Write its positions from the top down (`set_position`): a position reports to one that exists.
4. Deploy an ED (`cd_deploy`, §5.9).
5. Write its position again, with the ED as its holder.

#### `set_legal_entity`

| field | | |
|---|---|---|
| `params.name` | required | the legal entity's name: text of at most 128 bytes, not blank, with no control character (no line break); trimmed |

```bash
post '{"op":"set_legal_entity","tenant_id":"tnt:…","params":{"name":"Papeles del Sur S.A."}}'
```

```json
{"status":"ok","op":"set_legal_entity","result":{"status":"ok","legal_entity":"ilk:…",
 "tenant_id":"tnt:…","name":"Papeles del Sur S.A.","created":true,"document_hash":"<64 hex>"}}
```

The first call creates the legal entity, with no position. Its `ilk_id` is fixed by the tenant, so
any other call renames it (`created: false`) and never makes a second one. The same name again
changes nothing.

#### `set_position`

One position, whole: created, or replaced when its `id` exists.

```json
{
  "position": {
    "id": "sales-assistant",
    "name": "Sales assistant",
    "reports_to": "sales-manager",
    "holder": {"ilk": "ilk:2b7c…", "contact_channels": ["email"]},
    "responsibilities": [
      {
        "id": "sales",
        "text": "Sales: clients, quotes and orders",
        "limits": "Discounts up to 5%; delivery dates within the stock",
        "approver": null
      }
    ]
  }
}
```

That object is the request's `params`. `params.position` takes these five keys, all of them, and
nothing else:

| field | what |
|---|---|
| `id` | yours: 1 to 64 lower case letters, digits and hyphens. It names the position in every other write |
| `name` | text of at most 128 bytes, as for the legal entity's name |
| `reports_to` | the `id` of the position above, or `null` for a top |
| `holder` | who fills it, or `null` while it is vacant: `{"ilk": …, "contact_channels": […]}` |
| `responsibilities` | a list, `[]` for none: what the position is responsible for |

- **The holder:** `ilk`, a registered person of your tenant: a person with an email
  (`register_human`), or one of your EDs (its `ilk_id`, `cd_tree`'s `grouping.id`). Never another
  tenant's, an agent, a node or a contact known only through a channel. One holder per position;
  a person may hold several. `contact_channels`, optional: which of the holder's emails and phones
  may be given to a contact, some of `email` and `phone`, each once.
- **A responsibility:** `{"id", "text", "limits", "approver"}`. `id` of the same form as a
  position's, and unique in the whole legal entity; `text`, required, and `limits`, optional, text
  of at most 2,048 bytes each (line breaks allowed), `limits` left out, `""` or `null` when none
  (read back as `""`); `approver`, optional, the position that approves beyond the limits, or `null` for the
  position above.

```json
{"status":"ok","op":"set_position","result":{"status":"ok","legal_entity":"ilk:…",
 "position":"sales-assistant","created":true,"document_hash":"<64 hex>"}}
```

**The whole is checked on every write.** The hive applies the position to the structure and checks
the whole; when a rule fails, nothing changes, `error_code` is the first rule that failed, and
`error_detail` names every one, `CODE: what`, separated by `; `. The rules:

- every `reports_to` and every `approver` names a position;
- no position answers to itself, through any chain;
- a responsibility's `id` is in one place only;
- the written position's holder is a member, as above;
- **an ED answers to someone:** a position an ED holds has, somewhere up its chain, a position held
  by a person or an ED. So the position above an ED is written, and filled, before the ED is
  placed;
- the whole stays within 1 MiB. One request is at most 64 KiB (§3), so one position is, too.

**A holder who is gone** (a person whose account is deleted, an ED removed, a person charged to
another tenant) reads as nobody: nothing refuses the deletion or the removal, the position reads as
vacant (`"holder": null, "holder_gone": "ilk:…"` in `get_legal_entity`), and the writes of other
positions do not count it. Write the position again with another holder or `null`; written again
with the gone holder, it is refused (`HOLDER_NOT_A_MEMBER`). An ED left without anyone above it by
a deletion does not stop the other writes.

#### `remove_position`

| field | | |
|---|---|---|
| `params.id` | required | the position's `id` |

```json
{"status":"ok","op":"remove_position","result":{"status":"ok","legal_entity":"ilk:…",
 "position":"sales-assistant","removed":true,"document_hash":"<64 hex>"}}
```

A position others report to, or whose `id` a responsibility names as its `approver`, is not removed
(`POSITION_HAS_REPORTS`, with each of them named): move them first, with `set_position`.

#### `get_legal_entity`

| field | | |
|---|---|---|
| `params.limit` | optional | at most this many positions in the page |
| `params.cursor` | optional | the `next_cursor` of the page before |

```json
{"status":"ok","op":"get_legal_entity","result":{"status":"ok","legal_entity":"ilk:…",
 "tenant_id":"tnt:…","name":"Papeles del Sur S.A.","document_hash":"<64 hex>","total":12,
 "next_cursor":"sales-assistant","positions":[
   {"id":"ceo","name":"CEO","reports_to":null,
    "holder":{"ilk":"ilk:…","contact_channels":["email","phone"]},"responsibilities":[]},
   {"id":"sales-assistant","name":"Sales assistant","reports_to":"sales-manager",
    "holder":null,"holder_gone":"ilk:…","responsibilities":[…]}]}}
```

- **Always in pages,** the positions sorted by `id`: at most 64 KiB of them, or `limit`. `total`
  counts every position; `next_cursor` is there while positions follow: send it as `params.cursor`.
- **`document_hash` names the version a page is of.** When it changes between two pages, the
  structure changed meanwhile: read it again from the first page.
- A read: safe to send again; never `BUSY`.

#### `update_person`

A person's informative data, after `register_human`: their name, their phones and their other
emails. **Never the account's email** (the one their registration vouched): it is the key of the
person's account.

| field | | |
|---|---|---|
| `params.ilk_id` | required | the person's `ilk_id` |
| `params.display_name` | optional | the person's name: text of at most 128 bytes, as for the legal entity's name |
| `params.phones` | optional | the person's phones, the whole list, at most 5, none twice; `[]` removes them all (from 0.1.212; `phone` before) |
| `params.emails` | optional | the person's other emails, the whole list, at most 5, none twice, never the account's email; `[]` removes them all (from 0.1.217) |

Each phone is 6 to 15 digits, with a `+` first if it has one, and only spaces, dots, hyphens or
brackets between; the hive keeps its digits (`"+54 11 5555-0100"` is `"+541155550100"`). It is an
identifier of the person in your tenant (`get_ilk_details` lists it in `identifiers`), which every
node of the hive reads: an ED gives it to a contact when the person's position allows `phone`. One
number is one person's in your tenant: one another person has answers `ADDRESS_TAKEN`.

Each other email is one address; the hive keeps it trimmed and in lower case. It is an identifier
of the person in your tenant too: **a mail from it reaches your tenant's EDs as the person**, and
an ED gives it to a contact after the account's email when the person's position allows `email`.
An ED still writes to the person at their account's email; it writes to another of their emails
only when it names that address. An email is one person's: `ADDRESS_TAKEN` for the email of
another person's account (a signup still pending included), another person's email of your
tenant, or an ED's email; `INVALID_REQUEST` for the email of the person's own account. A contact
who wrote to your tenant first from that address (known only because they wrote) **merges into
the person**, as a registration merges one: what that contact wrote is the person's from then on,
and the answer names the contact in `merged_from`.

At least one of `display_name`, `phones` and `emails`; the hive checks them all before it changes
anything. The person is one of your tenant's (charged to it),
registered (never a contact known only because they wrote), never an ED: an ED's name, surname and email are born once, and its settings change with
`set_ed_settings` (§5.9).

```json
{"status":"ok","op":"update_person","result":{"status":"ok","ilk_id":"ilk:…",
 "display_name":"Laura Gómez","phones":["+541155550100"],
 "emails":["laura.gomez@mail.example"],"merged_from":["ilk:…"]}}
```

The answer names the person's name, phones and other emails as they stand now (`phones: []`,
`emails: []` for none), and `merged_from` only when a contact merged. The same values again change
nothing, in any order.

#### Errors

| `error_code` | op | when | what to do |
|---|---|---|---|
| `INVALID_REQUEST` | any | a param missing, not of its type, or one the op does not take; a name, phone or email out of its form; the email of the person's own account among `emails` | fix the request; `error_detail` says what |
| `ADDRESS_TAKEN` | person | a phone or an email `update_person` gives and another person of your tenant has; the email of another person's account; an ED's email | |
| `ILK_DELETED` | person | a phone or an email a deleted identity keeps, until the operator purges it | another one |
| `TENANT_NOT_FOUND`, `TENANT_DELETED` | legal entity | a tenant the hive does not know, or one marked deleted | |
| `LEGAL_ENTITY_NOT_FOUND` | position, read | your tenant's legal entity has no name yet | `set_legal_entity` first |
| `INVALID_POSITION` | set | a key of the position missing, unknown, or out of its form; `error_detail` says which, never its value | fix the position |
| `REPORTS_TO_UNKNOWN` | set | a `reports_to` names no position | write the one above first |
| `REPORTS_IN_A_CYCLE` | set | the write would make a position answer to itself | |
| `HOLDER_NOT_A_MEMBER` | set | the holder is no registered person of your tenant: unknown, deleted, gone, another tenant's, an agent, or a person with no email | register the person, or another holder |
| `ED_WITHOUT_BOSS` | set | an ED holder with no filled position above it: the written position's, or one the write leaves without the one it had | fill the position above first |
| `RESPONSIBILITY_ID_TAKEN` | set | a responsibility's `id` is in another place of the legal entity, or twice in the position | another `id` |
| `APPROVER_UNKNOWN` | set | an `approver` names no position | |
| `LEGAL_ENTITY_TOO_LARGE` | set | the whole would pass 1 MiB | |
| `POSITION_NOT_FOUND` | remove | no position with that `id` | a removal sent again: it is done |
| `POSITION_HAS_REPORTS` | remove | positions report to it, or responsibilities name it as approver; `error_detail` names them | move them first |
| `INVALID_CURSOR` | read | a `cursor` that is no `next_cursor` | read from the first page |
| `ILK_NOT_FOUND` | person | no such person, or one whose account is deleted | |
| `INVALID_ILK_TYPE` | person | an agent's, a node's or a legal entity's ILK | |
| `ILK_TENANT_MISMATCH` | person | the person is charged to another tenant | name the tenant the person is charged to (`get_ilk`) |
| `PERSON_IS_AN_ED` | person | the ILK is one of your EDs: who it is never changes | |
| `DOCUMENT_WRITE_FAILED`, `DB_NOT_READY` | writes | the hive could not write it just then: nothing changed | send it again |

*legal entity* = every op but `update_person`, *set* = `set_position`, *position* = `set_position`
and `remove_position`, *remove* = `remove_position`, *read* = `get_legal_entity`, *person* =
`update_person`, *writes* = all but `get_legal_entity`.
`TENANT_ROOT_PROTECTED`, `UNAUTHORIZED` and `ADMIN_UNAVAILABLE` are SY.cloud's (§4.3).

---

## 6. Timeouts and retries

```text
you / the edge wait   30 s
SY.cloud waits        20 s for the hive (25 s for provision_node, stop_node, delete_node and get_usage)
register_human        10 s for the identity registry, then 20 s for the frontdesk (§5.2)
```

A request that takes between 20 (25) and 30 s answers `ADMIN_UNAVAILABLE` **while it may still be
completing inside**. Treat it as **unknown**, not failed:

- `create_tenant`, `update_tenant`, `put_token` (same value), `delete_*`, `restore_*`: safe to retry.
- `get_usage`: a read, safe to retry.
- `start_node`, `stop_node`: safe to retry: a start that did complete answers `already_running`, a
  stop `stopped` again.
- `delete_token`: a retry of a delete that did complete answers `KEY_NOT_FOUND`.
- `provision_node`: a retry answers `NODE_ALREADY_EXISTS`, which may mean the timed-out attempt
  worked. There is no idempotency key (`request_id` is for traces only); ask the operator.
- `delete_node`: a retry answers `NODE_NOT_FOUND` once the timed-out attempt finished, as it does
  while the node's hive cannot be reached (`unreachable_hives` then names it): in both cases, read
  `list_nodes` to know.
- `register_human`: safe to send again, a few times at most, on `FRONTDESK_UNAVAILABLE` or a 504
  (§5.2).
- the exposure ops: §5.8 says what each answers when sent again. All are safe but an
  `enable_exposure` whose first try was a renewal: the second ends the enablement the first one
  renewed, with its sessions.
- `cd_deploy`: safe to send again with the same `request_key`, which gives back the same deployment
  and resumes a failed one (from 0.1.189 every failed one: no connection fails for good, §5.9).
  The reads (`cd_get`, `cd_list`, `cd_catalog`, `cd_tree`) are safe. Before a `cd_remove` again,
  read `cd_get`: a removal that went through reads `removing` or `removed`.
- the legal entity's ops (§5.11): safe to send again. `set_legal_entity`, `set_position` and
  `update_person` with the same content change nothing; a `remove_position` that did complete
  answers `POSITION_NOT_FOUND`, which means it is done; `get_legal_entity` is a read.

**SY.cloud serves one request at a time.** Concurrent calls queue, and a queued one can spend the
edge's 30 s and get a 504. Serialize your calls.

**A `SERVICE_FAILED` from a node op is not unknown** (0.1.133): on `provision_node`, `start_node`,
`stop_node` or `delete_node` it says nothing was done (§5.4). Send it again.

**From the edge, a 502 `HANDLER_UNREACHABLE` is not unknown either:** the request never reached
SY.cloud (§7). Send it again after a pause, whatever the op. A 504 is unknown, as
`ADMIN_UNAVAILABLE` is.

---

## 7. Operator checklist

SY.cloud runs on the motherbee, a service of the hive that the package installs and keeps
running. Until its door is published it trusts no edge and drops every Cloud request (below).
Opening the door is one admin action, on the motherbee:

```bash
curl -s -X POST http://127.0.0.1:8080/hives/motherbee/cloud/endpoint \
     -H 'Content-Type: application/json' -d '{"edge_node":"SY.edge@ingress1"}'
```

It publishes SY.cloud's channel on that edge, mints the token, stores it in the vault, and answers
with `url` (`/e/<ich>`) and `token`. **The token is shown only here.** Give Cloud
`https://<public host><url>` and the token. A publish goes in this order:

1. **The checks,** before anything is read or recorded: `edge_node` must be `SY.edge@<hive>`,
   `cloud_origins` as "Inside Cloud's iframe" says (§5.8), and SY.cloud's channel must be there
   and enabled (SY.cloud registers it when it starts). Each answers `400 INVALID_REQUEST`.
2. **One publish at a time:** one asked while another runs is refused at once, `409 BUSY` with
   `payload.retryable: true`, nothing read, recorded or minted, so the token Cloud holds works as
   before. Ask again once the other has answered.
3. **The record, which is also the apply** (FINDINGS A-255, A-317): SY.admin reads SY.cloud's
   config (`CONFIG_GET`) and, unless it names that edge already, sets the edge in it: a
   `CONFIG_SET` of that config with `io.edge_node`, at its `config_version` + 1. SY.cloud keeps it
   in its own config file and trusts the edge at once, with no restart. A read or a write that is
   not answered or does not arrive, or a write refused as stale (another config reached SY.cloud
   between the read and the write), is tried once more, within 30 s in all.
4. **The door:** SY.admin publishes the channel on the edge, mints the token and stores it in the
   vault for that edge.
5. **Cloud's origins,** when the publish names them (§5.8): kept, then handed to the edge and
   SY.web, once the door is open.
6. **The old door,** when the door moved from another edge: closed (below).

The answer's `payload` holds `url`, `ich`, `owner_l2_name` (`SY.cloud@motherbee`), `edge_node` and
`token`; on a move, `previous_edge_node` and `previous_edge_closed`; `cloud_origins`, the origins
kept, and `cloud_origins_persisted` when the publish named them; and a `warning` when something is
left for the operator.

- **Rotate:** run it again on the same edge. A new token is minted; the previous one works 10 more
  minutes, or until the edge restarts or another rotation comes within them (§2). SY.cloud already
  trusts that edge: nothing in it changes.
- **Move** (FINDINGS A-317): run it with another edge. The record comes first, so from that moment
  SY.cloud drops what still comes through the old door, a few seconds before that door closes
  (Cloud gets a 504 for such a request). The door then opens on the new edge with a new token, and
  the door on the old edge is closed (`EDGE_CLOSE_URL`, asked once more at once if it does not
  close): the previous token stops at once, with no 10 minutes, and the old URL answers 404. Give
  Cloud the new URL, on the new edge's host, and the token at once. The answer names the old edge
  in `previous_edge_node`, and `previous_edge_closed: true` says its door closed. With
  `previous_edge_closed: false` (that edge refused or did not answer, twice) the `warning` says how
  to close it once that edge answers: `unexternalize`, that is `POST /channels/unexternalize` with
  `{"ich": "<ich>", "edge_node": "<old edge>"}`; a hive removed has no door left to close.
  Meanwhile the old door still takes the previous token and forwards to SY.cloud, which drops what
  comes from an edge it does not trust; once that edge restarts, it refuses every token.
- **A publish that answers `CONFIG_RECORD_FAILED`** (502) did nothing else (FINDINGS A-317): the
  record comes first, so no token was minted and no door opened or closed: the token Cloud holds
  works as before. Fix the cause the answer's detail names (SY.cloud not answering, say), then run
  the publish again, on the motherbee's HTTP API or through Archi, which shows the token once and
  keeps it masked (FINDINGS A-124). When a write got no answer, SY.cloud may have applied it all
  the same, and only then does the detail say so: `node_control_config_get` of
  `SY.cloud@motherbee` (`POST /hives/motherbee/nodes/SY.cloud@motherbee/control/config-get`) names
  the edge it trusts, `io.edge_node`. On a move, put it back to the old edge first
  (`node_control_config_set`, as the detail says): while SY.cloud trusts the new edge, where no
  door is open, it drops every Cloud request through the old door, and a publish again would take
  the new edge for the door's place and close no old door.
- **A publish whose door does not open** (the externalize's error: the vault or the edge refused,
  or the edge did not answer) puts the record back as it was before the publish: SY.cloud trusts
  the edge it trusted before, or none (on a rotation nothing changed). The error's detail says so.
  One it cannot put back is named there: SY.cloud may then still trust the edge whose door did not
  open, and drop every Cloud request through the door that is open; put `io.edge_node` back with
  `node_control_config_set`, or publish again on an edge that answers. When the edge refused the
  open or did not answer it, the vault had already taken the token the publish minted, for that
  edge, and nobody received it: the hive rolls the vault back to the token before it, the one Cloud
  holds, and the detail says so (the operator's call of 2026-11-12, FINDINGS A-317). On a rotation
  on the same edge, when the edge refused the open (or was not reached), Cloud's token goes on
  working, the edge reading it again when it restarts. An edge that did not answer the open may
  have taken it all the same: it answers an open and then reads its token from the vault, and the
  rollback does not reach its memory. It then serves the new token, which nobody received, until
  it restarts; on a rotation Cloud's goes on working beside it only for up to 10 minutes after the
  open (its grace), and again once the edge restarts and reads it from the vault. The detail says
  so: publish again, on an edge that answers, and give Cloud the new token at once. On a move the
  old edge, whose door Cloud uses, reads none once it restarts, as a deploy does, since the vault's
  key stays the new edge's: publish again, on an edge that answers, and give Cloud the new token at
  once. A rollback that fails is said in the detail too, and nothing asks again: the token Cloud
  holds then works at most until the edge the door was on restarts, so publish again the same way.
- **Check:** `curl 'http://127.0.0.1:8080/channels/externalized?edge_node=SY.edge@ingress1'` lists a
  row owned by `SY.cloud@motherbee`.
- **SY.cloud's own state** (FINDINGS A-91): while it trusts no edge, it drops every Cloud request,
  so `GET /hives/motherbee/nodes/SY.cloud@motherbee/status` says `health_state: DEGRADED` with
  `last_error.code: missing_edge_node`, and its `CONFIG_GET` (`node_control_config_get`) is not
  `ok`, with the same reason, `state: UNCONFIGURED`. Its config has one field, `io.edge_node`,
  kept in SY.cloud's own directory on the motherbee; any other field is dropped,
  `io.inbound_family` among them. A `CONFIG_SET` that names no edge is applied,
  and its answer gives the same reason (`node_error` in SY.admin's 200). A publish that answers ok
  changes that at once: trusting the edge, it is `HEALTHY` and `CONFIGURED`.
- **Smoke test** (no token needed for the first three):

```bash
URL="https://<host>/e/<ich>"
curl -s -o /dev/null -w 'no bearer -> %{http_code} (401)\n' -X POST "$URL" -d '{}'
curl -s -o /dev/null -w 'GET       -> %{http_code} (405)\n' "$URL"
curl -s -o /dev/null -w 'bad ich   -> %{http_code} (404)\n' -X POST "https://<host>/e/ich:00000000-0000-0000-0000-000000000000" -d '{}'
post '{"op":"list_cloud_actions"}'
```

| Cloud sees | likely cause on the hive |
|---|---|
| **404** | the endpoint was never published, or the hive was reinstalled: publish again. Or the request named a host other than the hive's (§2), or the door moved to another edge, which closed the old one: the operator gives you the new URL |
| **401** with the right token | the door was published again (new token), or the edge could not read the token from the vault (`could not fetch channel secret from vault` in its log), or a publish whose door did not open (§7): the edge did not answer it, and from 10 minutes after it may serve only the new token; or the hive could not roll the vault back, or it was a move, and the edge restarted since. The operator publishes again |
| **502** `HANDLER_UNREACHABLE` | SY.cloud is not running (restarting, for example), or the edge's hive cannot reach the motherbee: the request never reached SY.cloud |
| **502** `HANDLER_ERROR` | among other causes, since 0.1.143: SY.cloud had 1,024 requests (or 8 MiB of them) waiting already and took this one nowhere. Nothing of it ran (SY.cloud's journal warns `rpc command channel full`): send it again after a pause |
| **504** | SY.cloud is busy (§6) or does not answer, or it does not trust this edge: the door was never published on it, or it moved to another edge and the old door had not closed yet. SY.cloud's journal says `SY.cloud dropped a request for its channel` for a request from an edge it does not trust |

---

## 8. Limits and what is not there

1. **One platform token; the tenant is trusted as sent.** No per-tenant credentials and no
   end-user identity: whoever holds the token acts on any tenant. Guard it as a platform secret.
2. **`create_tenant` is not scoped:** it can set `status`, `settings` and a sponsor.
3. **The edge host is the trust anchor:** it checks the token and sees the traffic in clear. Moving
   Cloud's channel end to end is planned (host-posture spec, O5).
4. **No rate limit or quota.** The only protection is the edge's global concurrency cap (503).
5. **No compound transaction.** `create_tenant` → `put_token` → `provision_node` are independent
   calls; mind the `owner_node` order (§5.3).
6. **No idempotency key** (§6).
7. **The credential's value shape is not validated** (§5.3), and the vault has no "last error" or
   health per credential.
8. **Companies and members are Cloud's.** Fluxbee knows each person once and the tenant they are
   charged to now; which companies a person belongs to, and which one they act for, is Cloud's
   (`docs/ilk-tenant-model-v1.md`). Model spending is recorded per call and read with `get_usage`
   (§5.5); pricing it is Cloud's.
9. **Public pages** (§5.7). Cloud can neither list nor take down its tenant's pages. Each stays up
   until its fixed expiry (24 h by default, 30 days at most), also after its node is deleted or its
   tenant deleted or suspended; the node that published it, or the operator, can take it down
   sooner.
10. **Digital Executives** (§5.9): one email per ED, and a connection's address never changes
    (another address is another connection); `cd_list` pages (`limit`, `cursor`), from 0.1.179.
11. **The legal entity** (§5.11): one per tenant, its structure at most 1 MiB, written one
    position at a time; no op writes several positions in one step. A person's email never
    changes, nor an ED's name, surname and email.

---

## 9. What changed for Cloud

### 0.1.243

No order of yours changes, and a Slack connection needs nothing new: the app's definition already
asks for a group DM's permissions and events.

- **A Slack connection takes the group DMs its ED's account is in** ("A Slack connection"). Every
  message of one reaches the ED, and its answer goes in the group DM.
- **`extensions.channel.group_dms`**, new in a Slack IO's status: how many of its conversations
  are group DMs. `conversations` counts DMs and group DMs.
- **Each Slack IO starts as a new one at this update:** the file where it keeps how far it read
  each conversation changed its shape and is emptied. It reads each conversation from its start on
  0.1.243, less two minutes; nothing older is read again.

### 0.1.242

No order of yours changes. Two things you read of a Slack connection change ("A Slack
connection"), and an answer may be longer:

- **A revoked authorization shows at the IO's next call to Slack.** Until now it showed at the
  IO's check every 15 minutes alone. When Slack refuses the token in any call, the IO asks Slack
  who it is at once and reads `auth_failed`, with the same `detail` as before.
- **`extensions.channel.read_whole_ms_ago`**, new in a Slack IO's status: how long ago it last
  read all the account's DMs, which is how a message Slack did not bring to the door comes in.
  Null until the first reading after a start.
- **An answer's output limit is 8,192 tokens, where it was 4,096,** for every AI node on Anthropic
  whose package sets no `behavior.model_settings.max_output_tokens` (an ED's, the frontdesk's).
  An ED asked for a long text no longer fails at about 14,000 characters; a call's usage record
  (`get_usage`) may say up to 8,192 output tokens, and `truncated` is the outcome beyond that.

### 0.1.241

- **A connection whose channel is called in shows its door** (§5.9, "An ED's connections"): the
  node's status says `extensions.door`, and `cd_get` alone shows the address you give the
  channel's provider, in the node's `door`.
- **`chat-slack` 2 takes `chat-slack` 1's place:** the ED is a member of a Slack workspace, one
  Slack app serves the workspace, and the connection's credential is
  `{user_token, signing_secret}` ("A Slack connection"). Version `1` (an app of each ED's own,
  `{bot_token, app_token}`) is gone with its Socket Mode: remove a connection of it and order the
  new one. Making the app and the ED's authorization of it are yours; the hive gives the app's
  definition and the door's address.
- **Every connection says its own state:** an IO that is called in says `connected` once its login
  passed, the registry holds its channel and its door is open.

### 0.1.239

- `list_nodes` keeps the same request and response. Each hive now checks systemd and
  router visibility only for nodes whose configuration names the requested tenant.
  The unfiltered operator inventory still checks every node.

### 0.1.237

- `cd_list` and `cd_tree` take `params.node_status` (§5.9). Only `false` skips the live reads.
  Check that `list_cloud_actions` names the option before sending it to an older installation.
- `cd_tree` includes each ED's founding `email` when available, even with `node_status: false`.

### 0.1.232

No order of yours changes, and nothing you read changes shape. No ED needs an order: the change is
one text of the runtime every ED runs.

- **What an alarm is not for.** Where it sets an alarm, an ED now reads that an alarm waits for what
  can change by then: to ask again what was already refused it sets none, tells the person the case
  is for what came of it (a result, not a question to them) and closes the case. It completes
  0.1.231's "a case that cannot be done as it was asked". What was seen of it is in §10.

### 0.1.231

No order of yours changes, and nothing you read changes shape. No ED needs an order either: the
change is in the runtime every ED runs, and its package is the same.

- **What an ED decides alone.** An ED with a position reads, next to its boss's name, that what falls
  in its responsibilities and within their limits it decides alone, with what it has. What passes a
  limit still goes to whoever approves it (§5, `set_position`: `limits`, `approver`).
- **A case that cannot be done as it was asked.** An ED now reads that such a case ends too: it tells
  the person it is for what came of it and closes it, and the case's alarms end with it. If that
  person writes back, the ED goes on with it. Not yet what an ED does under a person's order not to
  be consulted (§10).
- **An ED with no position.** In a tenant whose legal entity has a structure, an ED that holds no
  position takes what passes its limits to whoever fills the top of that structure, by name. It is
  a last resort: the normal case is an ED with a position.
- **An ED in a tenant with no legal entity.** What passes its limits it decides alone: nobody is above
  it. Fluxbee does not refuse an ED in such a tenant. Decided 2026-12-27: Cloud validates on its
  side that a tenant with an ED has its legal entity.
- **No text of an ED ends in "I cannot decide it" any more.** In every state a decision has someone
  who takes it: the ED, its boss, the top of the structure.

### 0.1.230

No order of yours changes, and nothing you read changes shape. No ED needs an order either: the
change is in the runtime every ED runs, and its package is the same.

- **What an ED does differently with another ED.** Between the EDs of one legal entity, the messages
  on one matter were cut at 20. That cut is gone: every message goes and every message runs. Each ED's
  model reads how many messages went between EDs on the matter, and since when, and decides what to
  do. A matter an ED cannot move forward goes up to its boss, the nearest filled position above its
  own, who decides.
- **An ED with nobody above it.** `ED_WITHOUT_BOSS` (§5) refuses, as before, a write that leaves an ED
  with no filled position above. An ED that ends up there anyway, because the person above was
  removed later, now decides what reaches it; it no longer tells a person that it cannot decide.

### 0.1.229

No order of yours changes, and nothing you read changes shape.

- **What an ED does differently.** An ED's mail node no longer keeps, without running it, the sixth
  mail one address sends in one thread within ten minutes: every message runs. The ED's model reads
  the conversation's pace and decides; it may leave unanswered a message of an exchange that only
  repeats itself.

### 0.1.228

A person can now show `registering`: a capability's action may ask for a registered person. No order
of yours changes.

- **What starts it.** A capability's action can say it needs a registered person (in its door's
  definition, `requires_registration: true` on the action). When an ED asks that action for a person
  who is still `temporary`, the hive's frontdesk asks that person one question, by the ED's own
  channel (their name), and registers them with the name they confirm.
- **What you can read meanwhile** (`get_ilk`, `list_ilks`): `registration_status` is `registering`
  from the question until the person answers. It ends as `complete`, with the person's name, or goes
  back to `temporary` if they say no or write about something else. There is no time limit: a person
  who never answers stays `registering`. Treat it as `temporary`.
- **`register_human` is as it was.** It registers by command, with no question to the person, and takes
  over a `temporary` or a `registering` person of that email the same way.
- **Nothing changes for a capability that does not say it.** Its actions run for a temporary person as
  before.

### 0.1.227

One more value a person's `registration_status` can read, `registering`. No order of yours changes, and
nobody reads it yet.

- **`registration_status` can be `registering`** (`get_ilk`, `list_ilks`): a temporary person a
  capability's action asked to be registered, while the hive's frontdesk registers them. It ends as
  `complete`, or goes back to `temporary` if the person does not register. Treat it as `temporary`: the
  person is not registered yet, and a `register_human` of their email takes them over as it does a
  temporary one.
- **Nobody shows it yet.** The hive holds the status and its rule; what starts a registration (a
  capability's action that asks for a registered person) comes in a later release, and this section
  will say so.

### 0.1.226

Nothing: the release changed no operation and no answer of this contract.

### 0.1.225

An ED's removal frees its name, `connected` means the mailbox works, and "try again" is an order.
No package changes, and no order of yours changes its shape.

- **`cd_remove` of an ED frees its name.** Its mailbox name is free at once for a new ED, of any of
  your tenants, with a new and empty mailbox and no operator's purge. The hive holds no name for the
  tenant that had it, so **whom a freed name is given to is your rule**: mail still sent to that
  address reaches the ED that takes it. The removal frees every address the ED was born with: the
  email of an ED of `plain-ed` 6 (a customer's mailbox) too, which a connection of a new ED then
  takes. An ED removed on 0.1.224 or before keeps its email held until the operator purges it.
- **`cd_remove` of an ED deletes its mailbox's key** (`ed_mailbox:<short_id>`) with the mailbox;
  `list_tokens` lists it no more. Every key you stored stays yours to delete.
- **`connected` means it takes and sends.** A connection's IO says `connected` only once its server
  took its login and the identity registry holds its channel on the ED. A channel the registry
  refuses reads `address_refused` and never `connected` first, so a `connection_check` of
  `connected` no longer hides a mailbox that does nothing. In the run's steps `check_connection`
  now comes after `set_ilk_works_for`.
- **A wrong password takes no address.** The IO writes nothing in the identity registry before its
  login: an order with a wrong password reads `auth_failed`, and its address stays free.
- **New: the order to try again** (§5.9): `cd_upgrade` of a connection's deployment to the version
  it runs, with no blanks. The IO logs in once more and the run checks the connection again. Use it
  for `auth_failed` when the credential in the vault is already the right one, and for
  `address_refused` once its address is free: a "Retry" button on a connection in either state.
- **The same credential saved again starts nothing.** A `put_token` with the value the key already
  holds changes nothing and tells the IO nothing; before, the docs said it made the IO try again,
  and it did not. A new value still connects the IO by itself.

### 0.1.224

Every ED is born with a mailbox of its own on Fluxbee's mail server
([ed-system-mailbox-v1](ed-system-mailbox-v1.md)).

- **`plain-ed` 7 in place of 6.** Its blank `email` is gone, and with it the code Cloud sent to prove
  it; the blank `mailbox_name` comes in: the name before the `@`, made as Cloud chooses and taken as
  given (`pepita` makes `pepita@ed.fluxbee.ai`). The answer's `email` is that address.
- **The birth makes the mailbox first** (`ed_mailbox_make`), its password straight to your tenant's
  vault under `ed_mailbox:<short_id>`, then the ED and its conscious, then the mailbox's node, which
  logs in. A name the mail server holds fails the birth at that step with `MAILBOX_TAKEN`, nothing
  made; `cd_remove` ends it. An installation with no mail server for the EDs answers
  `MAILBOX_NOT_CONFIGURED` at the order.
- **A customer's mailbox** is the `email-imap` connection with its own address, added after the
  birth as before; with it, the ED writes first by it. `ADDRESS_NOT_THE_EDS` is gone: a connection
  that names the ED's system mailbox answers `ADDRESS_TAKEN`.
- **As many customer's mailboxes as the ED has.** `ONE_EMAIL_PER_ED` is gone: `email-imap` runs
  again in one ED with another address. Each mailbox's node, the system mailbox's included, is named
  by its address: `IO.imap.<short_id>.<local part>_<domain>@<hive>`, in lowercase, each character a
  node name does not take turned into `-` (`Ventas+ED@acme.com` is
  `IO.imap.ed4qm7k2xa.ventas-ed_acme.com@worker1`). The same address again, or one that gives the
  node name another of the ED's mailboxes holds, answers `ADDRESS_TAKEN`; an address whose node
  name passes 128 bytes, `BLANK_INVALID`. A removed mailbox added again takes back its own node.
  A Slack connection stays one per ED (`IO.slack.<short_id>@<hive>`), its order carrying no
  address.
- **`cd_remove` of an ED deletes its mailbox** with its mail; its key stays in your tenant's vault,
  which `put_token` and `delete_token` refuse (an `ed_mailbox:` key is the hive's).
- **The EDs born before have no mailbox:** the operator removes them and they are made again.

### 0.1.220

A channel is what a node connects, and nothing else. What a person is known by, their emails and
their phones, are their **identifiers** (§5.2, `get_ilk_details`).

- **The installation's identities are made again.** This release does not read the identity store
  of an earlier one: the operator recreates it with the upgrade. Every tenant, person, ED and node
  identity of before is gone, and what Cloud creates again gets new ids, a tenant's `tenant_id`
  included: an id Cloud kept from before names nothing.
- **The door's URL and token change.** The door's ICH is now made from its channel's type and
  name, `ich:ce77906d-1dab-5fdf-a00a-28f621ab4e3e` on every installation (§2), and the operator
  publishes the door again with a new token. Take the new URL and the new token together, as the
  operator hands them over: the old URL no longer leads to the hive's door.
- **`get_ilk_details`:** `ilk.identifiers` is new: what the identity is known by, each `{type,
  identifier, scope, source, written_by, written_at_ms}`, a person's emails and phones among
  them. `ilk.channels` lists only the channels a node connects for it, each `{ich_id,
  channel_type, node}`, with no `address` and no `enabled`: a person has none, and no channel has the
  type `cloud`. `identification` holds no `email` and no `phone`.
- **`provision_node` takes no `add_channels` and no `identity_change_reason`:** one sent is
  ignored, and `IDENTITY_UPDATE_FAILED` is gone. A node writes its own channel when it connects.
- **`register_human` answers fewer codes:** `ACCOUNT_AMBIGUOUS`, `CLOUD_CHANNEL_RESERVED`,
  `INVALID_SCOPE` and `ACCOUNT_IN_ROOT_TENANT` are gone. An email that is not one address answers
  `INVALID_REQUEST`, and nothing is created.
- **An ED's email another identity holds fails the birth, not the order.** `cd_deploy` answers
  `ADDRESS_TAKEN` only for an address another deployment holds. An email a Fluxbee Cloud account,
  a person or a contact of any tenant, or a removed identity holds no longer refuses the order:
  the deployment is accepted and fails at `create_virtual_person`, its `failure.error_code`
  `ADDRESS_TAKEN` or `ILK_DELETED` (§5.9). `get_ilk` by the email still finds an ED or an account
  before you order. A connection's address another identity holds is not refused at the order
  either: its IO's status says `address_refused` (§5.9).
- **An IO's status names its channel:** `extensions.ich`, the IO's `ich:<uuid>`.
  `extensions.person_ilk` is `{ilk, confirmed, reason?}` and holds no `ich`.
- **One person, one identity** (§5.2). `register_human` of an email someone already wrote from to
  an ED of your tenant completes that same identity: `ilk_id` is the one the ED already knew. Once
  an account is registered, the contacts who wrote from its email in other tenants are joined to
  it. A joined identity's id answers as the person it joined, with no end (`get_ilk`,
  `get_ilk_details`); it no longer reads `exists: false` after an hour.
- **`update_person` joins by phone too:** a contact of the tenant who wrote from one of the
  `phones` is joined to the person, as one who wrote from one of the `emails` is. A join the
  installation has no room for answers `ALIAS_TABLE_FULL` and changes nothing: the operator's to
  fix.
- **`register_human` no longer refuses a phone someone else has** (§5.2): `ADDRESS_TAKEN` naming a
  phone is gone. The person is registered, the phone stays with who had it, and
  `get_ilk_details` shows it on the person as `identification.claimed_phone`: what they typed,
  not a phone of theirs. `update_person` with it joins a contact who wrote from it; one another
  registered person has still answers `ADDRESS_TAKEN` there.

### 0.1.219

- **A version never changes an ED's personality** (FINDINGS A-431): `cd_upgrade` and `cd_rollback`
  answer `BLANK_INVALID` for a changed `personality.description`, `biographical` or `narrative`,
  as for the blanks that go into the ED's person, and `INVALID_REQUEST` for a version that would
  build the ED's personality otherwise. Before, an upgrade gave the ED's conscious a new narrative
  while its document kept naming the one it was born with. Its settings still change with
  `set_ed_settings`.

### 0.1.218

- **A contact merged into a person leaves `list_ilks` at once** (FINDINGS A-507). Before, after
  `update_person`'s `emails` or a registration merged it, it stayed listed for an hour as a
  temporary with no name. Nothing else changed in your calls.

### 0.1.217

- **`update_person` takes `emails`,** the person's other emails, the whole list (at most 5, `[]`
  removes them all), never the account's email (§5.11). A mail from one of them reaches your
  tenant's EDs as the person, and an ED gives them to a contact after the login when the person's
  position allows `email`. A contact who wrote to your tenant first from one of them merges into
  the person, and the answer names it in `merged_from`. `ADDRESS_TAKEN` for another person's email
  or login or an ED's address; `INVALID_REQUEST` for the person's own login.
- **A phone `update_person` removed stays removed.** Before, it came back to the person when the
  hive restarted. Nothing else changed in your calls.
- **An ED reads a mail's Word and Excel files** (FINDINGS A-504): a `.docx` as its paragraphs and
  tables, a `.xlsx` or `.xlsm` as its sheets in CSV, up to 100,000 characters. An old `.doc` or
  `.xls`, or a file with a password, it does not read, and it can ask for the file as `.docx`,
  `.xlsx` or a PDF.

### 0.1.216

- **A run that cannot make its state says so:** `failure.error_code` `DESIRED_STATE_INVALID` at
  the step `desired_state` (§5.9, `cd_deploy`'s table of failures), a value the package's own checks refuse;
  `SOURCE_NOT_FOUND` there is only a package the hive holds no copy of. Before, both were
  `SOURCE_NOT_FOUND`. Nothing else changed in your calls.

### 0.1.213

- **`register_human` names why a phone is refused,** before anything is created: one that is no
  phone, `INVALID_REQUEST` naming `params.subject.phone`; one another person of your tenant has,
  `ADDRESS_TAKEN` naming the phone (§5.2). In 0.1.212 they came back as the frontdesk's
  `invalid_request` and `register_failed`, with no reason, and left a temporary identity.
- **`plain-ed` 6** takes the place of 5: its conscious works with the other EDs of its legal
  entity (a handbook of its own). An order of 5 answers `SOURCE_NOT_FOUND`; the EDs born from 5
  keep running, and take 6's texts with a `cd_upgrade` to it.

### 0.1.212

- **`update_person` takes `phones`, a list,** the person's whole list (at most 5, `[]` removes them
  all), in place of `phone`, which it refuses now (§5.11). A person may have several phones.
- **A phone is a channel of the person:** `update_person`'s and `register_human`'s, kept as its
  digits. `update_person` refuses one that is no phone (`INVALID_REQUEST`) and one another person
  of your tenant has (`ADDRESS_TAKEN`). `register_human` refuses them too, but through the
  frontdesk, whose codes carry no reason: `invalid_request` and `register_failed` (§5.2); fixed in
  0.1.213 (below).
- **Each ED reads its place in your legal entity:** its positions, its boss, and who handles what,
  and gives a contact the channels a position allows (`contact_channels`). Nothing else changes in
  your calls.

### 0.1.211

- **Five new ops** (§5.11), each for the envelope's tenant:
  - `set_legal_entity`: your tenant's legal entity, named; the first call creates it.
  - `set_position` and `remove_position`: its positions, one at a time. The hive checks the whole
    structure on every write and refuses one that breaks a rule, naming each rule it breaks.
  - `get_legal_entity`: its name and its positions, in pages.
  - `update_person`: a person's name or phone, after `register_human`; never the email, never an
    ED.
- **The operator and Archi only read the legal entity.** No ED uses it yet: the coming releases
  give each ED its place in it.
- Nothing else changed.

### 0.1.204

- **New op `list_hives`** (§5.10): the installation's hives, each with its `hive_id`, its `role` and
  whether it is `alive`. No tenant, no params. A `worker` that is `alive` is where `cd_deploy`'s
  `params.hive` can send a new ED. Nothing else changed.

### 0.1.195

No operation changed, and Cloud has nothing to change.

- **An answer waits while the ED's mail server is down** (FINDINGS A-459): the ED sends it again for an hour.
  Until 0.1.194 it was lost after a minute.
- **An ED goes on answering while the installation's main machine is down** (FINDINGS A-466), with the AI key it
  last had, and its reminders come in time. Until 0.1.194, past a minute, it answered that its AI provider had a
  problem. Two things wait for that machine:
  - **Someone who writes to an ED of the installation for the first time:** their mail is answered once the
    machine is back.
  - **Cloud's door:** meanwhile it answers 502 `HANDLER_UNREACHABLE` (§7). Nothing of the request ran.
- **What an ED spends then is not all recorded:** a model call made more than 2 minutes before the machine is back
  is missing from `get_usage` (FINDINGS A-469).

### 0.1.194

No operation changed.

- **An installation's update leaves every mailbox connected** (FINDINGS A-465). Until 0.1.193 one could be
  cut for up to 15 minutes, with `waiting_credential` as its state though its key had a value. Its mails
  waited in the mailbox, and none was lost.
- **An ED that is written to during an update answers once it can** (FINDINGS A-466, A-467). Until 0.1.193 it
  could answer that its AI provider had a problem, or work for some seconds without its memory.

### 0.1.193

What the tests of 0.1.192 found, fixed. No operation changed.

- **A mail that comes while the ED takes another one** is taken at once (FINDINGS A-462). Until 0.1.192
  it waited for the next mail, or up to ten minutes: two people who wrote within the same second were
  enough.
- **An ED that is asked something answers it** (FINDINGS A-464). On 0.1.192, once in 283 turns, it sent
  nothing by mistake.
- **What an ED has done is closed in its notes** (FINDINGS A-458), so it does not say it still waits for
  something it already told.

### 0.1.192

- **An ED knows what it deals with** (docs/digital-executive-v1.md §64; §5.9): a fifth setting,
  `deals_with`, one paragraph in the personality of `cd_deploy`'s `blanks` or in `set_ed_settings`, at
  any time. The ED answers that and leaves the rest to others; with none, it answers as before.
- **`plain-ed` 5** takes the place of 4, with that optional field in its personality: an order of 4
  answers `SOURCE_NOT_FOUND`. The EDs born from 4 keep running. They take `deals_with` with
  `set_ed_settings`, and 5's new texts with a `cd_upgrade` to it.
- **An ED may leave a mail unanswered** (FINDINGS A-457): a thank-you that closes a matter, a mail that
  asks for no answer, or one that is for others to deal with. No answer does not mean it failed.
- **Two EDs in one mail** no longer answer each other (FINDINGS A-456): each answers the person, and
  reads the other's answer without sending anything.
- **A mail is not lost while the ED is being restarted or is stopped** (FINDINGS A-454): it waits in the
  mailbox, unmarked, and the ED takes it when it is back.
- **A person registered after they first wrote to an ED** is known by their name from then on (FINDINGS
  A-455).
- **A connection whose credential is already stored** is `active` up to 10 s sooner (FINDINGS A-453).

### 0.1.191

- **The email connection is ready to use** (§5.9). 0.1.189 shipped it without sending the ED's answers
  (FINDINGS A-447), which 0.1.190 does; this release closes what its tests found.
- **A mail's files never stop its answer** (FINDINGS A-451): an ED reads images, PDF, text files (a CSV,
  a calendar invitation) and an attached mail. Of any other (Word, Excel, a zip), a PDF with a
  password, one over 10 MB or one past the first 8, it knows the name and why it did not get it, and it
  answers the rest.
- **A writer is told when the ED fails on their mail** (FINDINGS A-452), with one fixed line: *"I
  couldn't take your message."*, or that they try again later.
- **`last_error` while the server is not reached or not trusted** is always the connection's state,
  `unreachable` or `untrusted_certificate` (§5.9): 0.1.189 and 0.1.190 said `listen_failed` between two
  tries (FINDINGS A-450).

### 0.1.189

- **The email connection ships again** (docs/io/io-email-imap-v1.md; §5.9): `email-imap` version 2,
  one `io.email.imap` per mailbox, IMAP in and SMTP out: a cPanel mailbox, or Gmail with an app
  password. Its blanks are version 1's; draw its form from `cd_catalog`, as before.
- **Its password may come after the order** (§5.3, §5.9): a key your tenant does not hold yet is
  reserved for the connection's IO with no value (`list_tokens`: `has_value: false`, `version: 0`),
  the IO waits (`waiting_credential`), and your `put_token` gives it its value. `has_value` is in
  every listing, read and assign. A `put_token` of another type on a reserved key, and an order
  whose credential key you hold with another type, answer `RESOURCE_TYPE_MISMATCH` (409).
- **No connection fails its deployment:** `check_connection` records the first state its IO says
  past `connecting` in `connection_check` (`cd_get`), and the deployment goes `active` whatever it
  says. Each state heals by itself or by an order: a `put_token`, or a `cd_upgrade` with the pin or
  the right host. **Gone: `CONNECTION_FAILED`**, with `failure.connection`, the failed connection
  that never resumed and the order sent again under a new key: drop their handling. A refusal
  SY.cloud relays carries `error_code` and `error_detail` alone (the `deployment_id`, `grouping`
  and `failure` it copied for that code, FINDINGS A-390, are gone).
- **A refused login waits** (FINDINGS A-441): `auth_failed` is not tried again until a new
  credential comes, so a wrong password feeds no server's lockout; a `put_token` on the same key,
  and the IO logs in by itself.
- **A connection's upgrade or going back checks it again,** and keeps its address: a version that
  changes it answers `BLANK_INVALID`.
- **The pin** (`tls_fingerprint`) takes that certificate as it is; a certificate a public
  authority signs for the host is taken too, pinned or not.
- **New in a connection's status:** `extensions.sends` and `extensions.arrivals`, and the marks
  `sends_failing` and `arrivals_refused` in `last_error` (§5.9).
- **A credential counts with a value:** `CREDENTIAL_MISSING` and `AI_KEY_MISSING` take no key that
  has none.

### 0.1.187

- **`rollback_to` leaves out the versions with the content a deployment runs** (§5.9): after a
  going back, the version it took; after the way out of a failed upgrade (`cd_upgrade` to the
  version it runs, no blank changed), the version it ran. A going back to one of them answered
  `INVALID_REQUEST` before, and still does; there is no need to filter `rollback_to` by hash.
- **`cd_rollback`'s refusal names the way out** when a failed deployment has no version to go back
  to.

### 0.1.186

- **A deployment's versions** (docs/deployment-versions-v1.md; §5.9): `cd_get` gives each
  deployment's `versions`, its `current` one, its run's `target` and `rollback_to`; `cd_list` each
  one's `current` and `versions` (number, hash, package, how and when). A failure's `operation` may
  be `upgrade` or `rollback` too.
- **New: `cd_upgrade` and `cd_rollback`** (§5.9), for one deployment of your tenant, in place:
  to another version of its package, or to its version with other blanks (a connection's server,
  for one), and back to one of its last three versions. Each answers at once, its deployment
  `upgrading` until `active` on a new version or `failed`.
- **A new state, `upgrading`,** while an upgrade or a going back runs; other orders into its ED
  answer `BUSY` meanwhile.
- **A `request_key` is one order's** across births, upgrades and goings back: a key a birth took
  is no upgrade's, nor the other way.
- **On 8.x the deployments were born again:** a record written before versions does not read, so
  every deployment of 0.1.185 was removed and forgotten before the update, and the standing ED
  born again: its old ids answer `NOT_FOUND`.

### 0.1.185

- **The catalog is read when you ask** (docs/package-catalog-one-store-v1.md; §5.9, `cd_catalog`).
  `cd_catalog` answers as before. A version Fluxbee stops shipping leaves it with the update that
  stops shipping it; a version the operator withdraws, or one of Archi's the operator deletes,
  leaves it at once, and its deployments keep running on their copies. An order of a version not
  in it answers `SOURCE_NOT_FOUND`, as before.
- **Gone: `CATALOG_NOT_READY`.** The catalog never waits for Archi: on a new installation the
  packages Fluxbee ships are offered from its install. Drop its handling.

### 0.1.184

- **An ED's settings change** (docs/digital-executive-v1-cloud-asks.md §1): `set_ed_settings`
  (§5.9) changes an ED's zone, country, region and default language, never who it is. Its conscious
  takes them within about 20 s, with no restart. After the birth the ED's document is the truth:
  `cd_tree` shows it, and the deployment's blanks stay what the birth was ordered with.
- **`plain-ed` 4** (docs/digital-executive-v1-cloud-asks.md §1.3), the birth's package (§5.9): its
  blanks are 3's but for the personality, which takes no `additional_languages` (an ED has its
  default language alone) and answers `BLANK_INVALID` for a `timezone` the IANA database does not
  name (before, a typo left the ED in UTC). Its settings live in its document alone. Versions 1 to
  3 are gone: an order of them answers `SOURCE_NOT_FOUND`.
- **Gone with the WhatsApp connection** (withdrawn in 0.1.179): the blank type `whatsapp_channel`
  and the code `NUMBER_TAKEN`.
- **A removed deployment can be forgotten** (§5.9, `cd_remove`): Archi and the operator, never
  Cloud, may forget one once its whole ED is removed. `cd_get` then answers `NOT_FOUND`, it leaves
  `cd_list` and `cd_tree`, and its `request_key` is free again: never send an old order again. A
  package version no deployment holds may be deleted, and leaves `cd_catalog`.
- **An exposure's unpublish deletes its keys** (FINDINGS A-426): its two session keys leave the
  hive's vault with it. Up to 0.1.183 they stayed. The answer is the same.
- **A person's purge removes their document** (the operator's; FINDINGS A-425): an ED purged, or
  its tenant, takes its document off every hive. Up to 0.1.183 it stayed.

### 0.1.183

- **A Digital Executive follows the hive's version** (FINDINGS A-417). Up to 0.1.182 SY.deploy
  pinned each node of a deployment to the runtime version current at its creation, and the next
  release removed that version: the ED stopped at its first restart after it. Its nodes now follow
  the hive's version, and a deployment's `nodes` no longer carry `runtime_version`: each node's
  `status.runtime_version` is the one it runs (§5.9). The three EDs it had stopped were brought
  back on 2026-12-03.

### 0.1.182

- **IO.cloud is SY.cloud** (docs/io-to-sy-v1.md): the door is a service of the hive itself, on its
  motherbee, which the package installs and keeps running. The ops, their params, their answers
  and the door's rules stay the same; `handled_by` names `SY.cloud@motherbee` (§4.2).
- **The door's URL and token change.** The door's channel is SY.cloud's own, so its ICH is now
  `ich:c0036cdf-e50d-5003-98e5-6f8058090a92` (§2), and the operator publishes it again with a new
  token. Take the new URL and the new token together, as the operator hands them over: the old URL
  no longer leads to the hive's door.
- **`get_ilk` by email answers one identity at most** (FINDINGS A-399): the ED, else the account,
  else nothing, as `{exists, ilk}`. `matches` is gone, with or without a tenant; an envelope
  `tenant_id` is checked and changes nothing (§5.2). An email held only inside one tenant, from
  before 0.1.65, is no longer found.
- **SY.cloud's config has `io.edge_node` alone:** `io.inbound_family` is gone.
- **The operator's brake on the exposures** (§5.8): the operator can close every enabled exposure
  at once; Cloud sees each one `closed` in `list_exposures`, still published, and opens it again
  with `enable_exposure`. It is not an op of the door.
- **The exposures' web node is SY.web,** a service of the hive that always runs: `IO_WEB_ABSENT`
  is gone, and `io_web.state` is `acknowledged` or `pending`, never `absent` (§5.8).
- **An exposure enabled before 0.1.182 needs a new enable.** Its key belongs to IO.web, and SY.web
  takes only keys of its own, so its links and sessions fail closed, while `list_exposures` still
  says `enabled`. An `enable_exposure` (a renewal) gives it a key SY.web takes. The exposures, their
  hosts and Cloud's origins stay as they were.
- **`publish_cloud_endpoint`** (the operator's, §7): `cloud_node` and `edge_applied` are gone. The
  record is SY.cloud's own config, set before the door, so an ok answer means SY.cloud trusts the
  edge. On a move SY.cloud drops what comes through the old door from the record on, a few seconds
  before that door closes, and the old door is always asked to close.
- **`provision_node`** no longer answers `CORE_IO_NAME_MISMATCH` or `TENANT_ROOT_REQUIRED`: no IO
  runtime belongs to the hive itself any more (§5.4).

### 0.1.181

- **`restore_ilk`** answers `ILK_KEY_CONFLICT` for a person whose email is a Digital Executive's
  (FINDINGS A-383; such a person can only come from data older than the checks).
- **`cd_deploy`** of a package whose runtime this installation has no current version of answers
  `RUNTIME_NOT_AVAILABLE`, not retryable (FINDINGS A-414); up to 0.1.180, `HIVE_UNAVAILABLE`.

### 0.1.180

- **An ED is born with its email and no connection** (§5.9, docs/digital-executive-v1.md §61):
  `cd_deploy` of `plain-ed` 3 with its email among its blanks makes the ED alone; prove the user
  holds the email (a code) before you order. Each connection is an order of its own into the ED,
  as one added later was. `params.connections` is refused (`INVALID_REQUEST`), and
  `EMAIL_CONNECTION_REQUIRED` is gone. Up to 0.1.179 a birth carried exactly one email connection
  whose IO proved the address first; a connection that does not connect now leaves the ED as it
  was.
- **The answers lose a birth's links:** the accepted answer has no `connections`, a record no
  `connections` or `birth`, a failure no `deployment_id`, and `progress` holds one deployment's
  steps. Old records read without them.
- **The catalog:** `plain-ed` 3 alone. `plain-ed` 1 and 2 are withdrawn (their EDs keep running;
  an order of them answers `INVALID_REQUEST`), and so are `email-imap` and `whatsapp`, with their
  IOs, until the new channel IOs ship.
- **`list_cloud_actions`' `cd_list` summary names its paging** (FINDINGS A-412).
- **`provision_node` with a channel runtime that left answers `RUNTIME_NOT_AVAILABLE`** (FINDINGS
  A-413): the hive no longer lists runtimes the package stopped bringing.

### 0.1.179

- **`cd_list` pages** (§5.9, FINDINGS A-391): `params.limit` (1 to 200, 100 without it) and
  `params.cursor`, the `next_cursor` of the page before. Up to 0.1.178 the door refused both and
  the answer gave the 100 newest.
- **An order that failed at its connection, sent again, answers with its `failure`** (§5.9,
  FINDINGS A-390): the IO's state, a certificate's fingerprint, with `deployment_id` and
  `grouping`, as `cd_get` shows it. Up to 0.1.178 it carried the failure as text only.
- **`list_cloud_actions`' summaries** of `cd_deploy`, `cd_catalog`, `cd_tree`, `get_ilk` and
  `list_ilks` say what the contract says since 0.1.172 (FINDINGS A-392). `cd_list`'s does not name
  `limit` and `cursor` yet (FINDINGS A-412): take them from §5.9.
- **No channel IO runs** (§5.9, "What is not there yet"): the package no longer brings io.imap, io.wapp, io.slack
  or io.api, so a Digital Executive's birth, and a connection added later, fail at
  `run_node:<role>` with `RUNTIME_NOT_PRESENT` until the new IOs ship. The EDs born before keep
  their conscious; their connections no longer run.

### 0.1.172

- **`get_ilk` by email finds a Digital Executive's email** (§5.2, FINDINGS A-394): its summary,
  whatever tenant the ED is charged to, before any account. Ask it before you send a signup's
  proof code, and send none to an ED. Up to 0.1.171 `get_ilk` found accounts only, and the code
  reached the ED's mailbox before `register_human` refused the email.
- **Every summary of `get_ilk` and `list_ilks` carries `virtual`** (FINDINGS A-396): `true` for an
  ED, `false` for anyone else, always present. An answer without it comes from an older hive.
- **A connection added later that did not connect is sent again** under a new `request_key`, with
  no `cd_remove` first (§5.9, FINDINGS A-393): its IO comes back on its identity, and the failed
  deployment stays `failed` beside the new one. Up to 0.1.171 the new order answered
  `INVALID_REQUEST`.
- **`CREDENTIAL_IN_USE`** (§5.9, FINDINGS A-395): an order naming a credential key another live
  deployment of your tenant holds, or one key twice, is refused before anything is done. Up to
  0.1.171 the new deployment took the key, and the first one's IO could no longer read it. Store
  each connection's credential under a key of its own.

### 0.1.171

- **Nothing changes in the ops.** SY.identity alone (FINDINGS A-385, A-386): a worker's copy of the
  identity registry no longer undoes the motherbee's writes, which in rare timing could remove a
  node's identity registered on that worker, or bring back a purged one.

### 0.1.170

- **A connection removed can be added again** (§5.9, FINDINGS A-373): the same package into the
  same ED, under a new `request_key`, takes back its removed IO's identity and runs its steps
  again, the email connection's check included. In 0.1.168 such an order answered
  `INVALID_REQUEST`; in 0.1.169 the email one failed at its check (`CONNECTION_FAILED`, the ED as
  it was) and the WhatsApp one answered `INVALID_REQUEST`.

### 0.1.169

- **`register_human` refuses a Digital Executive's email with `ADDRESS_TAKEN`** (§5.2, FINDINGS
  A-378): final, nothing made, nobody handed to the frontdesk. Up to 0.1.168 such a signup made a
  person of its own with the ED's email.
- **A connection goes `active` once its IO confirms its ED** (FINDINGS A-382), so its first
  messages already reach the ED as its own: a birth takes about 15 s (7 s before), WhatsApp added
  about 12 s (4 s). A deployment can fail with `PERSON_NOT_CONFIRMED`, which the same order
  resumes.

### 0.1.168: the Digital Executive's stage 4 (release 4D)

- **An ED is born with its email** (§5.9): `cd_deploy` of an executive carries `connections`, with
  exactly one email connection (`email-imap`), whose address becomes the ED's email, unique in the
  installation. An executive's order without one answers `EMAIL_CONNECTION_REQUIRED`, stage 2's
  order of `plain-ed` 1 included; `plain-ed` 2 is the newest.
- **The mailbox is checked before the ED exists:** a wrong password, an untrusted certificate or a
  server that does not answer fails the birth with `CONNECTION_FAILED` and what the mailbox said (a
  certificate's fingerprint, subject and issuer), and no ED is born. The order goes again under a
  new `request_key`, with `tls_fingerprint` once the user accepts the certificate.
- **The catalog lists connections** (kind `connection`) with their sheets (`family`, `address`,
  `credential`, `reports_connection`), and blanks of the new types `email`, `host`, `port`,
  `choice` and `fingerprint`, with `optional` and a choice's `options`.
- **Connections are added to an ED later** (`grouping {kind: "ed", id}`): WhatsApp is the
  `whatsapp` connection; one email connection per ED (`ONE_EMAIL_PER_ED`), with the ED's address
  (`ADDRESS_NOT_THE_EDS`); one removed with `cd_remove` leaves the ED and its email.
- **New codes:** `ADDRESS_TAKEN`, `EMAIL_CONNECTION_REQUIRED`, `ONE_EMAIL_PER_ED`,
  `ADDRESS_NOT_THE_EDS`, `CONNECTION_FAILED`. A birth's `cd_deploy` answer names its `email` and
  its `connections`.

### 0.1.164: the Digital Executive's stage 3 (release 3C)

- **`cd_catalog` lists packages and takes two filters** (§5.9): the packages your tenant is
  offered, each with its `kind` (`executive`, `capability`, `infrastructure`), `origin`, `title`
  and `description` besides its versions and blanks; `params.kind` and `params.grouping_id` narrow
  it. Before this release they were refused with `INVALID_REQUEST`.
- **A capability of the catalog deploys into an ED** (`grouping {kind: "ed", id}`), and `cd_tree`
  shows it among the ED's parts and deployments.
- **`cd_deploy` may answer `CATALOG_NOT_READY`** (retryable) on a new installation, until the hive
  holds its first package. No new op.

### 0.1.160: the Digital Executive's release (stage 2, 2D)

- **Six new ops, SY.deploy's orders** (§5.9): `cd_deploy`, `cd_get`, `cd_list`, `cd_remove`,
  `cd_catalog` and `cd_tree`, each for your tenant alone, each with only its own params.
  `list_cloud_actions` lists them. A new ED is a `put_token` of its WhatsApp credential and a
  `cd_deploy` of `plain-ed`, followed with `cd_get` (from 0.1.168 an ED is born with its email).
- **An ED's nodes are launched by SY.deploy, not by Cloud:** `start_node`, `stop_node` and
  `delete_node`, which act on the nodes Cloud launched, answer `NODE_NOT_FOUND` for them, and
  `cd_remove` retires them. Nothing else changes for Cloud.

### 0.1.153

- **`delete_ilk`, `restore_ilk` and `set_ilk_tenant` answer `ILK_VIRTUAL` for a Digital
  Executive** (§5.2), a virtual person whose life the operator kept in this release, and
  `IDENTITY_UNAVAILABLE` (retryable) while the hive cannot tell whether an identity is one. From
  0.1.160 an ED ends with `cd_remove`.

### 0.1.152

- **A worker the hive records at an address no exposure is led to is refused at publish**
  (§5.8, the `hive` upstream and `HIVE_ADDRESS_REFUSED`): before, such an exposure was published and
  answered 502 at every request. The same label and upstream published again still answers
  `created: false`, without this check. Where the worker is recorded by a name that did not resolve,
  `error_detail` says so, and sending it again later may pass.
- Nothing else changes for Cloud. A tenant's or a person's purge stays the operator's (from 0.1.152
  also through Archi); Cloud marks and restores, as before.

### 0.1.151

- **An exposure leads to its upstream** (§5.8): with a session, the person uses Archi, or the
  exposure's system, as on its own port, through a transparent proxy, where 0.1.150 showed a
  placeholder page.
- **Inside Cloud's iframe** (§5.8, "Inside Cloud's iframe"): the iframe's `src` is the link's `url`.
  The hive frames only the origins its operator named with `publish_cloud_endpoint`'s new
  `cloud_origins`, which rotates Cloud's token once when the operator names them. Cloud's page must
  share the hive's domain, and Cloud's own credentials must be host-only `__Host-` cookies.
- **A renewal moves the sessions** and interrupts nobody; **a disable cuts what is open** at once.
- **Writes come from the exposure's own page:** a write or a WebSocket from another origin, Cloud's
  page included, answers 403.

### 0.1.150

- **Nothing changes for Cloud.** The set SY.admin sends io.web can carry the origins of
  Cloud's page (io.web stage 2.2's first release, the Rust SDK alone); nothing sends them yet. Stage
  2.2 brings Archi inside Cloud's iframe (docs/io-web-v2.md §13).

### 0.1.149

- **The door comes back by itself after a restart of the hive's edge** (FINDINGS A-353): when the
  edge restarted before the hive's vault answered it, the door answered 401 to every request until
  the edge was restarted by hand (on PROD, for 2 minutes after 0.1.148's installation, on
  2026-11-19 from 02:34 to 02:36 UTC). Now the edge asks the vault again every 30 s, and the door
  answers again within about 30 s of the vault. A 401 with the right token is then transient:
  send it again after 30 s; if it stays, tell the operator.
- **A new exposure's `certificate.state` reads `pending` while its certificate is ordered**, never
  `held` for those seconds (A-354); `held` means only that it waits for the hive's own limits.

### 0.1.148

- **New: exposures** (§5.8), listed by `list_cloud_actions`. Six ops publish a web host of the hive, `<label>.<hive public host>`,
  that leads to one upstream, open it for a while, let a person in with a one-time link, close it,
  remove it and list them: `publish_exposure`, `enable_exposure`, `disable_exposure`,
  `unpublish_exposure`, `issue_exposure_link` and `list_exposures`. They take no tenant and refuse
  any envelope `tenant_id` but `null`. Up to 0.1.146 they answer `INVALID_REQUEST` (an unknown op),
  and in 0.1.147 `UNAUTHORIZED`.

### 0.1.147

- **`get_ilk_details` by email refuses an envelope `tenant_id` that is not a string**
  (`INVALID_REQUEST`), where it searched the whole installation, as with no tenant. The ops that
  take no tenant still ignore one (§3). Send a tenant as `tnt:<uuid>`, or leave it out.

### 0.1.146

- **The hive no longer stores your requests or its answers in its message store** (FINDINGS
  A-349): until 0.1.145 each request through the door, and io.cloud's answer, was kept whole in
  SY.storage's `turns`, a `put_token`'s credential values among them. Nothing changes in what you
  send or get back. On PROD, what was stored before was deleted on 2026-11-13.

### 0.1.145

- **`web_exposure_key:*` joined the reserved keys** (`put_token`, `assign_token` and `delete_token`
  answer `INVALID_REQUEST`): the hive keeps its exposures' session keys there, and only the hive
  writes them.

### 0.1.144

- **`provision_node` refuses a `params.config` whose top holds a `config` or a `_system` key**,
  `INVALID_REQUEST`, before anything is created (§5.4, FINDINGS A-346): the config is the node's own
  keys at its top. Up to 0.1.143 a `config` key there was stored as it came, and the node took it as
  its whole config at its next start; a `_system` key answered `CONFIG_WRITE_FAILED` once the node's
  identity had been registered. Send the node's keys at the top of `params.config`.

### 0.1.143

- **`list_cloud_actions` describes the answers §5.4 lists since 0.1.133** (FINDINGS A-285). The
  ops themselves did not change:
  - `list_nodes` and `get_node_status` name the state `UNKNOWN`, which the hive gives while its
    systemd does not answer for the node: read it again.
  - `provision_node`, `start_node`, `stop_node` and `delete_node` name `SERVICE_FAILED`: nothing
    was done, so send the op again.
- **IO.cloud takes at most 1,024 waiting requests, or 8 MiB of them** (FINDINGS A-295). Past that, the next is taken
  nowhere at once, and the edge answers 502 `HANDLER_ERROR` (§7): nothing of it ran. It is far past
  the serialized calls this contract asks for (§6), which wait their turn as before.

### 0.1.142

- **Nothing to change on your side.** §5.4 now says what `list_nodes`' `health_state` is: the hive's
  own reading of the node (`HEALTHY` while it runs with its config, `ERROR` when that config is
  missing or invalid, `UNKNOWN` when it does not run), not the node's answer, which
  `get_node_status` reads. An AI node of your tenant reports its load since 0.1.142 (`DEGRADED`
  while it turns messages away); that reaches only the operator's status read, never this API.
  0.1.140 (the router) and 0.1.141 (the Go SDK) changed nothing for you.

### 0.1.139

- **`register_human` answers `identity_unavailable` where it answered `tenant_unresolved`** when
  the hive's frontdesk could not read its identity registry for the moment (FINDINGS A-303): send
  the request again, as on any `identity_unavailable` (§5.2). The frontdesk reads the registry
  again for up to about 0.75 s before it answers so. `tenant_unresolved` stays final, for an
  identity the frontdesk's copy of the registry (the hive's shared memory) does not hold; the
  identity may still exist, so give the operator the `request_id`.
- **A publish of the door that fails at its record changes nothing for you** (§7, FINDINGS A-317):
  the hive records the edge in IO.cloud's config before it mints the token, so a
  `CONFIG_RECORD_FAILED` leaves the token you hold working. Up to 0.1.138 that answer left a new
  token nobody received on the edge, and yours stopped within 10 minutes.
- **A door moved to another edge closes the old one at once** (§7), once IO.cloud trusts the new
  edge: your previous token stops then, with no 10 minutes, and the old URL answers 404; the
  operator gives you the new URL and token at once. Up to 0.1.138 the old door stayed open with
  the old token until its edge restarted, and IO.cloud dropped what came through it (a 504 for
  you). While IO.cloud has not taken the new edge, the old door stays open, since it may still be
  your only way in.
- **A rotation on the same edge is as before** (§2): the previous token works up to 10 minutes, and
  an edge restart or another rotation within them ends it. Nothing extends it.
- **A publish whose door does not open rolls the vault back to your token** (§7, FINDINGS A-317):
  the hive rolls the vault back to the token you hold, so the edge reads it again when it restarts,
  and an edge that refused the open goes on serving it. An edge that did not answer the open may
  have taken it all the same: your token then works for up to 10 minutes after it, then not until
  the edge restarts, and the operator publishes again and gives you the new token at once. On a
  move the old edge reads none once it restarts, and the operator publishes again. Up to 0.1.138
  such a publish left a new token nobody received in the vault, and yours stopped once the edge
  restarted.
- **`list_nodes` answers within about 12 s**, naming a hive whose orchestrator does not answer in
  `unreachable_hives` (`NODE_LIST_FAILED`), even while the operator's version reads wait on that
  hive (§5.4, FINDINGS A-308). Up to 0.1.138 it waited behind them and could answer `TIMEOUT` past
  your 20 s: 30.0 s seen on 0.1.138.

### 0.1.137

- **`register_human`: a frontdesk error that says sending the request again may pass** answers
  `FRONTDESK_UNAVAILABLE`, as a frontdesk that does not answer in time does: send the request
  again, a few times at most. It answered `FRONTDESK_REJECTED`, which stays for an error that does
  not say so. Today's frontdesk sends no such error for a registration (a busy one drops it, which
  is the 20 s wait); this is ready for one that does. Both, `INVALID_FRONTDESK_RESPONSE` and the
  frontdesk's own codes are listed with what to do (§5.2), and `error_detail` starts with the
  frontdesk's own code when it gave one.
- **`register_human` refuses a `subject` without a `display_name`, or with a field of another
  type**, with `INVALID_REQUEST` naming the field, before anything is created: `display_name` is a
  string with the person's name, `phone` and `company_name` are strings, `attributes` an object
  (§5.2). A request without a name was answered `missing_required_fields` by the frontdesk and
  left a pending signup; one with a field of another type went on to the frontdesk, which took it
  for a conversation, not a registration.
- **IO.cloud logs the `request_id` of each request**, next to its trace, so the operator finds the
  trace from the `request_id` you report (§4.2).
- **A publish of the door tries its record once more** before it answers `CONFIG_RECORD_FAILED`,
  so a passing failure no longer costs the operator a run (§7). A publish that answers it still
  hands over no token, and the token you hold stops within 10 minutes: the operator fixes the
  cause, publishes again and gives you the new token.
- **A publish through Archi that makes a runtime's version current no longer deletes and relaunches
  your nodes** (§5.4, FINDINGS A-298): the hive moves a running node on `current` to the new
  version in place, with its identity, credentials, config and `launched_by`, and leaves a pinned
  or stopped node as it is. Up to 0.1.136 such a publish deleted every node of that runtime on the
  motherbee and launched it again with a new identity and `launched_by: "archi"`, so `start_node`,
  `stop_node` and `delete_node` answered `NODE_NOT_FOUND` for it.
- **An `IO.*` or `WF.*` node can take down a page it published** (§5.7, FINDINGS A-243), and only
  its own, as an agent can. Cloud still has no op to list or take down pages.

### 0.1.136

- **`register_human` no longer waits behind the frontdesk's conversations** (FINDINGS A-257). The
  hive's frontdesk takes the handoff at once, however many conversations it is answering, where it
  waited its turn behind them: past IO.cloud's 20 s that answered `FRONTDESK_UNAVAILABLE`, and the
  person could still be registered afterwards. Up to 8 handoffs run at once; one that finds no
  place is dropped unanswered, and IO.cloud answers `FRONTDESK_UNAVAILABLE` at its 20 s. A handoff
  whose `subject` has a field of another type (a number for `phone`, say) is still a conversation
  to the frontdesk, and waits its turn.

### 0.1.134

- **While 0.1.133 ran, the node ops failed for a node with no unit** (2026-11-11, from 22:35Z, when
  0.1.133's deploy began, to 23:32Z, when 0.1.134's ended; FINDINGS A-314). The hive took a unit
  its systemd does not have, a new node's before its first launch or a stopped node's once it is
  gone, for a systemd that did not answer: `provision_node` of a new node, and `start_node`,
  `stop_node` and `delete_node` of a stopped one, answered `SERVICE_FAILED` with nothing done, and
  sending them again answered the same;
  `list_nodes` and `get_node_status` read such a stopped node `UNKNOWN`. 0.1.134 reads that unit as
  a node that does not run: those ops go on as before 0.1.133, and a stopped node reads `STOPPED`
  again. An op that got this `SERVICE_FAILED` in that window did nothing: send it again.

### 0.1.133

- **The door works as soon as the operator publishes it or moves it to another edge** (§7). Before,
  a first publish or a move left Cloud with 504s until IO.cloud restarted; a rotation on the same
  edge never did.
- **`lifecycle_state` can be `UNKNOWN`** in `list_nodes` and `get_node_status`: the hive's systemd
  did not answer for the node. The hive no longer reports a `STOPPED` it did not see. Read it again.
- **`SERVICE_FAILED` on `provision_node`, `start_node`, `stop_node` and `delete_node`** means the
  hive's systemd did not answer whether the node runs, asked again for a second: nothing was done.
  Send it again. New: `start_node` answers it (in 0.1.132 it went on as if the node did not run),
  and a provision leaves nothing of the node behind (in 0.1.132 its config and identity stayed,
  and a retry answered `NODE_ALREADY_EXISTS`); `stop_node` and `delete_node` answered it already,
  after one check. The answer has no retry flag: match on the code.
- **`get_node_status` no longer waits behind a change on any hive**, the node's own included
  (0.1.127 freed a node of another hive only from the motherbee's changes).

### 0.1.131

- **`delete_node` is never refused for public pages** (§5.7). A page the node published stays up
  until its fixed expiry, and the answer does not name it. From 0.1.127 to 0.1.130 such a delete
  answered `NODE_HAS_PAGES`, and one whose page list could not be read `PAGES_CHECK_FAILED`.

### 0.1.127

- **`list_nodes`, and `get_node_status` of a node on another hive, no longer wait behind a change**
  the motherbee runs (a provision, a delete, the operator's work), where they could reach
  IO.cloud's 20 s and answer `ADMIN_UNAVAILABLE`.
- **A request that fails inside the hive's node launcher answers `INTERNAL_ERROR`** at once, where
  it went unanswered until IO.cloud's wait ran out. Do not retry it in a loop: give the operator the
  `request_id`.
- **`delete_node` of a node with a public page up, or a publish in flight, answers
  `NODE_HAS_PAGES`** (until 0.1.131).

### 0.1.125

- **`register_human`'s `human_message` is in English** (it was Spanish). It is the frontdesk's text
  for the person: never match on it.
- **The frontdesk tries a passing failure of the identity registry again**, for up to 8 s, before it
  answers: `register_human` can take that much longer.

### 0.1.124

- **While the edge cannot reach IO.cloud's hive, the door answers 502 `HANDLER_UNREACHABLE`** within
  seconds, where it could wait 30 s for a 504 for as long as the outage lasted. A link that falls
  silent is cut after 40 s, and since 0.1.129 a link too busy to take the request answers the same
  way. Such a request never reached IO.cloud: send it again (§6).

### 0.1.123

- **New error code `REPLY_TOO_LARGE`** (§4.4): an answer too large for one mesh frame comes back
  as this error at once, with how to page it, instead of a timeout (`ADMIN_UNAVAILABLE`).
- **Pages** for `list_tenants` (`params.limit`, `params.cursor`, §5.1), `list_tokens`
  (`params.cursor`, §5.3) and `list_nodes` (`params.limit`, `params.cursor`, §5.4): `next_cursor`
  while more follow, and `total`. Without them every answer is what it was. A cursor the op did
  not give is refused with the new code `INVALID_CURSOR`.

### 0.1.106

- **`restore_ilk`:** a vouched email (`identification.email`) blocks a restore only when another
  person charged to the same tenant holds it; before 0.1.106, one in any tenant did. The account's
  email still blocks it in the whole hive (§5.2).

### 0.1.104

- **`get_usage`: new `tenant_source` `writer`** (§5.5): the hive's memory of a conversation with no
  agent (people talking through a workflow), charged to the tenant of the person who wrote each
  turn; `counterpart_ilk` is that person.

### 0.1.88

- **A launch checks the whole runtime first:** `provision_node` and `start_node` answer
  `RUNTIME_NOT_PRESENT`, before anything starts, while any part of that version has not reached the
  node's hive (retry later).
- **A failed start stays wanted:** after `START_FAILED` the hive tries the node again every minute
  until `stop_node`.
- **A node on `current` follows it:** when the operator makes another version current, the hive
  restarts the node on it within a minute; a version named in `runtime_version` pins it. A publish
  through Archi does more up to 0.1.136 (§5.4).

### 0.1.85

- **`provision_node` refuses the hive's core IO runtimes** (`io.cloud`, `io.blob`, `io.web`) and
  their node names: `CORE_IO_NAME_MISMATCH`, or `TENANT_ROOT_REQUIRED` for the exact core node.

### 0.1.84

- **The door answers the hive's own name only:** another `Host` answers 404, two `Host` headers 400
  (`BAD_HOST`). A body not whole within 30 s answers 408 (`BODY_TIMEOUT`). The edge's `message` is
  a fixed text per code: match on `error_code`.

### 0.1.83

- **`register_human`'s email is vouched** (§5.2): it is the person's `identification.email`. An
  email someone only typed in a conversation is kept as `claimed_email`, which never identifies or
  joins anyone.

### 0.1.82

- **`acme_account*` joined the reserved keys** (`put_token`, `assign_token` and `delete_token`
  answer `INVALID_REQUEST`).
- **PROD's certificate comes from Let's Encrypt, and the hive renews it:** validate it against the
  system's CAs; never pin it.

### 0.1.79

- **New op `get_usage`** (§5.5): your tenant's model calls, one record each, with their tokens.
  A period grouped by day, model or node, or record by record; or the records stored since a
  cursor, to sync as they arrive. Pricing is yours, per record.

### 0.1.68

- **"Tenant", never "company", in this contract.** Fluxbee sees tenants; which company a tenant
  stands for is yours.
- **`update_tenant` edits the whole tenant:** also `status` (`active` or `suspended`), `settings`
  and `sponsor_tenant_id`. Suspending a tenant cuts its credentials and stops it starting nodes;
  reactivating it brings everything back.
- **`get_tenant` answers the whole record** through the hive's admin (it was a fast local read of
  `exists` and `ilk_count`): name, domain, status, settings, sponsor, `deleted_at_ms`,
  `people_count` and `node_count`.
- **New `list_tenants`:** every tenant but the genesis one, deleted ones included.
- **Your nodes:** new `list_nodes` and `get_node_status` (state, not process), and `start_node`,
  `stop_node` (it stays stopped) and `delete_node` for the IO nodes you launched.
- **`set_ilk_tenant`'s refusal of a contact** of a tenant that is not deleted answers
  `INVALID_TENANT_TRANSITION` alone (in 0.1.67 the detail came after a `|`).

### 0.1.67

- **`delete_tenant` disables the tenant and marks no person.** `TENANT_HAS_ACCOUNTS` is gone, and
  so are `cascaded_ilks` and `pending_signups` in its answer; it answers `people_charged`.
  `restore_tenant` answers `people_charged` instead of `restored_ilks`.
- **`set_ilk_tenant` moves contacts too, out of a deleted tenant,** to empty it before the
  operator purges it. `INVALID_TENANT_TRANSITION` now means a contact of a tenant that is not
  deleted.
- **`restore_ilk` brings a person back while their tenant is deleted** (it answered
  `TENANT_DELETED`).
- **A tenant that is not active starts no node:** `provision_node` answers `TENANT_NOT_ACTIVE`
  while it is pending or suspended (a deleted one already failed to register the node). Its running
  nodes keep running without credentials.

### 0.1.66

- **`pending_signup`** in every summary `get_ilk` and `list_ilks` answer: `true` for a signup nobody
  finished.
- **Who uses a credential** (§5.3): `put_token` takes `params.nodes`, and the new `assign_token`
  changes them without touching the value; `list_tokens` shows `metadata.assigned_ilks`. A
  credential with no owner and no node is general, as the pool was.
- **A suspended or deleted tenant's credentials are not handed out** to its nodes.

### 0.1.65

- **One email is one account, in the whole hive.** `register_human` for an email that already has
  one answers `existing: true` with that account and its tenant, and creates nothing.
  `ACCOUNT_AMBIGUOUS` and `ACCOUNT_IN_ROOT_TENANT` mark data from before.
- **New op `set_ilk_tenant`:** charge a person to your tenant.
- **People are not tenant-scoped:**
  - `get_ilk`, `get_ilk_details`, `delete_ilk` and `restore_ilk` take no tenant;
  - `get_ilk` by email answers the account;
  - `delete_ilk` and `restore_ilk` act on people only (`ILK_TYPE_MISMATCH` for anything else).
- **`delete_tenant` is refused while accounts are charged to it** (`TENANT_HAS_ACCOUNTS`). A signup
  never completed does not block it and is not marked (`pending_signups` counts them).
- The existing data moves when the hive upgrades: an email held by one person becomes their
  account; one held twice waits for the operator.

### 0.1.64

- **New ops:** `list_tokens`, `delete_token`, `update_tenant`.
- **`tenant_id` moved to the envelope root for the reads:** `get_ilk`, `get_tenant`, `list_ilks` and
  `get_ilk_details` by email used `params.tenant_id`. Now a `tenant_id` inside `params` is refused on
  every op.
- **`get_ilk` and `get_ilk_details` by `ilk_id` need the tenant** and answer only within it.
- **`get_ilk_details` by email answers `NOT_FOUND`** (was `ILK_NOT_FOUND`), like by id.
- **No op acts on the root tenant** (`TENANT_ROOT_PROTECTED`; `provision_node` used to answer
  `TENANT_ROOT_NOT_ALLOWED` from the hive).
- **`put_token` can no longer overwrite another tenant's key** (`KEY_TAKEN`), and
  `edge_fanout_verify:*` joined the reserved keys.
- **Every error carries `error_code`** and every reply carries `op`. IO.cloud's own validation
  errors are `INVALID_REQUEST`; a hive that does not answer in time is `ADMIN_UNAVAILABLE`.
- Fixed earlier, in 0.1.50: the admin's HTTP API decodes `%3A` in query strings (it affected tools
  that called the admin directly, not IO.cloud).

---

## 10. Checked live

**0.1.242** (2027-01-02, 00:17Z to 00:22Z). In the same test tenant. A Slack connection whose
account revoked its authorization read `auth_failed` 23 s after the revocation, at the IO's
first call to Slack after it, with the same `detail` as before; a valid token put on the key
(`put_token` 1.1 s) healed it in 1.9 s. Both Slack connections' status showed
`extensions.channel.read_whole_ms_ago`: null right after a start, a number once the reading at
the start ended (29 s to 47 s after the login). An ED asked by mail for a text of 15,670
characters back whole answered 36 s later with all of it: `get_usage` shows that call with 6,964
output tokens and `outcome` `ok` (up to 0.1.241 it was cut at 4,096 and the turn failed).

**0.1.241** (2026-12-31 22:02Z to 2027-01-01 00:45Z). In a test tenant, two EDs as members of a
test Slack workspace, behind one door and one Slack app. Each connection opened the channel's door
by itself (2.4 s after its IO registered) and `cd_get` showed its address (0.8 s), the same for
both. An order with its credential already there read `connected` 10.9 s after `cd_deploy`
answered (1.0 s); a credential put later was taken in one to two seconds (`put_token` 0.7 s to
1.2 s). A DM to each ED: Slack's call reached the installation about 1 s after the message, both
connections counted it as reached and passed, one took it, and the ED's answer was in Slack 12 s
to 14 s after the message. A call with a false signature and one ten minutes old reached both
connections and passed in neither. A token short of six permissions read `auth_failed` naming
the six. A revoked authorization read `auth_failed` 899 s after the revocation, and a valid token
put on the key healed it by itself. Messages written while Slack was not calling the door, and
one written while the IO was stopped, were answered from the IO's reading of the DMs at its
start.

**0.1.239** (2026-12-30, 21:47Z). In the same test tenant the median of three
`list_nodes` requests over public HTTPS went from 3,045.2 ms on 0.1.238 to 1,461.1 ms
on 0.1.239. A second series gave 1,462.2 ms. All hives answered, with the same 19 nodes,
order and field names as 0.1.236. This compares one tenant, including connection setup.
The saving depends on how many nodes the hives run for other tenants.

On 0.1.239 the same `cd_list` page (one ED, three deployments) took 813.4 ms by default
and 660.5 ms with `params.node_status` set to `false`. The tree (seven EDs, 18 live
parts) took 1,625.7 and 829.4 ms respectively. Only the live status fields differed.
The standing ED's email agreed with the founding `cd_get`.

**0.1.237** (2026-12-30, 20:21Z). On the public door, three reads per mode, in one test
tenant. Without live status the three deployments of one ED took 770.9 ms at the median
(930.9 ms with it). The tree of seven EDs with 18 live parts took 865.5 ms (1,815.7 ms
with it). The responses matched apart from live status. The standing ED's email agreed
with its founding `cd_get`. Each timing includes a new HTTPS connection. The worker was
still running the previous release's runtimes during this check (FINDINGS A-568).

**0.1.232:** on PROD, 2026-12-28 from 00:22Z (`lab/DEPLOYMENTS.md`, 0.1.232). In a test tenant, two
EDs by mail, each told by its person to accept one day alone and not to be consulted, two runs: the
ED that holds no position told its person where it stood and set no alarm to insist, both times. The
ED that holds a position under a boss told its person nothing: once it kept an alarm to ask again,
once it took the matter up to its boss. Open: whether an order of a contact that an ED in the
structure cannot meet goes back to that contact or up to the ED's boss.

**0.1.231:** on PROD, 2026-12-27 from 19:47Z (`lab/DEPLOYMENTS.md`, 0.1.231). In a test tenant: a
purchase within a position's limit was ordered with nothing going up, and one past it went to whoever
approves and waited for the word, four times of four. An ED that holds no position took a request past
its capability's limits to the person at the top of the structure within 40 s, and closed its case on
her decision. A mail that asks an ED for no answer got no acknowledgement in 13 of 14. Two things an
ED reads and did not do: with a clash inside its own responsibility it still went up to its boss (four
of four), and
two EDs by mail, each told by its person not to be consulted, stopped writing but kept the matter on
an alarm and told nobody (two of two).

**0.1.230:** on PROD, 2026-12-24 from 18:46Z (`lab/DEPLOYMENTS.md`, 0.1.230). In a test tenant: two EDs
of one legal entity exchanged 24 messages on one matter, and the 21st and the 23rd went. A matter neither
could move went up to their boss 75 to 124 s after it started, in four runs, in one of them over a vacant
position (`set_position` of a vacant position accepted in 1.4 s); on the boss's answer each ED told the
other and its contact within a minute.

**0.1.229:** on PROD, 2026-12-24 from 01:10Z (`lab/DEPLOYMENTS.md`, 0.1.229). An ED's birth by your
door (`cd_deploy`) accepted in 0.97 s, the ED active 7.4 s after the order with its system mailbox. In a
test tenant, by mail: a person who writes eight requests a minute apart is answered eight times.

**0.1.228:** on PROD, 2026-12-23 from 05:06Z (`lab/DEPLOYMENTS.md`, 0.1.228). In a test tenant, by mail: a
person nobody knew asks a price and is answered while `temporary`; asks for an order whose action needs
a registered person, gets one question, and reads `registering`; answers their name and reads `complete`
with that name; a second person says no and reads `temporary` again; a third writes to another ED
meanwhile and reads `temporary` again. `register_human` by your door registers a person in 1.0 s
(`complete`). The statuses were read by the hive's own admin interface, not by `get_ilk`.

**0.1.227:** on PROD, 2026-12-22 from 18:25Z (`lab/DEPLOYMENTS.md`, 0.1.227). The door's answers as before
in the smoke and the standing EDs' runs (their nodes' statuses, their records). `registering` was shown by
nobody: nothing starts a registration yet, so it is not checked live.

**0.1.225:** on PROD, 2026-12-22 from 07:03Z (`lab/DEPLOYMENTS.md`, 0.1.225). An ED removed and ordered again
with its name, with no purge: its `cd_remove` accepted in 0.76 s and removed 2.6 s after, its person holding no
address and its `ed_mailbox:` key gone from `list_tokens`; the same `mailbox_name` ordered again accepted in
0.88 s and active 7.8 s after under a new short id, a mail to the address answered from it in 19.1 s. A
connection whose mail server refused the login: active 6.9 s after its order with `connection_check.state`
`auth_failed`, its address written on nobody; the same value put again (`changed: false`) began nothing in
30 s. The order to try again (§5.9): accepted in 1.28 s, active 7.6 s after with `connected`, its run's three
steps `done` and `current` one more; the same `request_key` again answered `accepted: false`; a mail to that
mailbox was answered from it in 8.9 s. A connection whose address a registered person held: active 6.8 s after
its order with `address_refused`, its IO never `connected` in 180 readings over 50 s; with that person purged,
the same order to try again connected it in 7.4 s. An ED with two connections removed in 9.9 s, each of its
three addresses free after it. `list_cloud_actions` answered its 46 ops in 0.81 s; `cd_catalog` offered
`chat-slack` 1, `email-imap` 2, `oeeasy-support` 1, 2 and 3 and `plain-ed` 7 in 0.70 s; an order of `plain-ed`
6 answered `SOURCE_NOT_FOUND` in 0.69 s, nothing recorded. Not checked live: a freed name ordered by another
tenant, and the removal of an ED born of `plain-ed` 6.

**0.1.224:** on PROD, 2026-12-22 from 01:12Z (`lab/DEPLOYMENTS.md`, 0.1.224). An ED born of `plain-ed` 7 with
its system mailbox: its order accepted in 0.77 s, active 7.0 s after, its mailbox's IO connected 2.2 s later; a
mail to its address was answered from it in under 10 s. A name another deployment holds answered
`ADDRESS_TAKEN` in 0.80 s; one the mail server held failed the birth at its first step in 2.5 s
(`MAILBOX_TAKEN`); with the mail service stopped the birth failed after 46.9 s
(`MAILBOX_SERVICE_UNAVAILABLE`) and the same order resumed it. Two mailboxes at work in one ED, each mail
answered from the mailbox it reached (6.7 s and 14.3 s). An ED with two connections removed in 10.0 s, its
mailbox deleted. A removed ED's name ordered again failed at `create_virtual_person` in 1.9 s (`ILK_DELETED`);
the mailbox a removed ED of `plain-ed` 7 had connected was written on another ED by its new connection, and
that ED's marked person kept its system address alone. `list_cloud_actions` answered its 46 ops in 1.02 s;
`cd_catalog` offered `chat-slack` 1, `email-imap` 2, `oeeasy-support` 1, 2 and 3 and `plain-ed` 7 in 0.80 s;
an order of `plain-ed` 6 answered `SOURCE_NOT_FOUND` in 1.02 s, nothing recorded.

**0.1.216:** on PROD, 2026-12-13 from 23:25Z (`lab/DEPLOYMENTS.md`, 0.1.216). `list_cloud_actions` answered its
46 ops in 0.72 s; `cd_catalog` offered `plain-ed` 6, `email-imap` 2 and `oeeasy-support` 1, 2 and 3 (3 with its
blank `support_promises`); an order of `plain-ed` 5 answered `SOURCE_NOT_FOUND` in 0.60 s, nothing recorded.
`DESIRED_STATE_INVALID` was not triggered: an order's own checks refuse a bad value first (`BLANK_INVALID`), and
SY.deploy's test covers both codes.

**0.1.204:** on PROD, 2026-12-11 from 21:11Z (`lab/DEPLOYMENTS.md`, 0.1.204). `list_cloud_actions` answered its
41 ops in 0.71 s, `list_hives` among them. `list_hives` answered in 0.54 s: the four hives (egress1, ingress1,
motherbee, worker1), each `alive: true`, with no address. With an envelope `tenant_id` it answered
`INVALID_REQUEST`.

**0.1.195:** on PROD, 2026-12-08 from 06:58Z (`lab/DEPLOYMENTS.md`, 0.1.195). `list_cloud_actions` answered its
40 ops in 0.72 s; an order of `plain-ed` 4 answered `SOURCE_NOT_FOUND`, nothing recorded. With an ED's mail server
closed for 3 minutes, the answers to three people arrived once, 11 and 12 s after it opened; on 0.1.194 the three
were lost. With the main machine shut down, two mails were answered in 1 and 3 s, and the door answered 502
`HANDLER_UNREACHABLE` in 0.5 s; it answered as usual again 212 s after the machine was started.

**0.1.193 and 0.1.194:** on PROD, 2026-12-08 from 00:46Z and from 02:40Z (`lab/DEPLOYMENTS.md`, both
versions). `list_cloud_actions` answered its 40 ops in 0.72 s; an order of `plain-ed` 4 answered
`SOURCE_NOT_FOUND`, nothing recorded; `set_ed_settings` with `deals_with` answered in 0.80 s, and the ED had
it 11.4 s after the order. Two mails at once, eight times, were answered in 1 to 3 s each, and eight at once
within 3 s. On 0.1.194, with the two services an update restarts first restarted in its order under eight
mails, three times, no mailbox was cut and the 24 were answered right in 1 to 7 s; on 0.1.193 the
mailboxes were cut each time, and one of the 24 was answered in time. With the service that keeps the keys
stopped for 25 s, a mail sent meanwhile was answered right, 24 s after it was sent.

**0.1.192:** on PROD, 2026-12-07 from 23:03Z, through Cloud's door (`lab/DEPLOYMENTS.md`, 0.1.192): two
EDs born from `plain-ed` 5, one with `deals_with` in its personality, `active` in 2.4 and 5.3 s; their
mailboxes, with the password stored first, `active` in 14.1 and 7.9 s. `set_ed_settings` with
`deals_with` answered in 0.83 s, and the ED had it 20.4 s after the order; a text of 1,025 characters, one
of two lines and an empty one answered `INVALID_REQUEST`. With it, the ED answered its own matters, in
mails to several too, sent nothing about another's, and, asked alone for one, said it was not its own. An
ED of `plain-ed` 4 taken up to 5 was `active` in 8.1 s, not restarted, its notes kept. A mail that came
with the ED stopped waited in the mailbox and was answered when it was back. Three mails that closed a
matter got no answer, and two EDs in one mail answered once each.

**0.1.190 and 0.1.191:** on PROD, 2026-12-07 from 02:29Z and from 15:54Z, through Cloud's door
(`lab/DEPLOYMENTS.md`, both versions), an ED's mailbox on a lab server and on Gmail. `cd_catalog`
lists `email-imap` 2 with its ten blanks. An order that named a key of another type answered
`RESOURCE_TYPE_MISMATCH` in 0.70 s, naming the blank, nothing done. With no password, the connection
was accepted in 0.77 s and `active` in 5.8 s, `waiting_credential`, its key reserved (`has_value:
false`, `version: 0`); the `put_token` on that key, and the IO logged in by itself in 2.1 s and read
`untrusted_certificate` with the fingerprint; `cd_upgrade` with it was `active` in 7.0 s,
`connected`, the IO not restarted. With its password stored first and the pin in the order, the
connection was `active` in 15.5 s, `connected`. A wrong password read `auth_failed` in 5.1 s and was
tried once in a minute; the right one, `connected` 1.7 s after its `put_token`. `cd_upgrade` with
another address answered `BLANK_INVALID` in 0.66 s. Gmail took an app password with no pin,
connected 13.4 s after the order. With the server stopped for 90 s, `last_error` said `unreachable`
in every read, and the IO connected again by itself. The ED's answers came 10 to 30 s after each
mail, the longest with 19 MB of files.

**0.1.187:** on PROD, 2026-12-05 from 00:47Z, through Cloud's door (`lab/DEPLOYMENTS.md`,
0.1.187): a capability's upgrade failed at an agent's config, and `cd_rollback` answered
`INVALID_REQUEST` in 0.53 s naming the way out; `cd_upgrade` to the version it runs made version 2
with version 1's content, and `rollback_to` was empty after it (0.1.186 listed version 1); a blank
alone made version 3, and a going back without `to` made version 4 with version 2's content, after
which `rollback_to` was [3]. A going back to a version with the content it runs answered
`INVALID_REQUEST` in 0.55 s, nothing moved. `list_cloud_actions` answered its 40 ops in 0.77 s.

**0.1.186:** on PROD, 2026-12-04 from 23:22Z, through Cloud's door (`lab/DEPLOYMENTS.md`,
0.1.186): an ED born from `plain-ed` 4 was `active` in 2.9 s, its `cd_get` and `cd_list` giving
version 1 (`deploy`) and an empty `rollback_to`. A capability with versions, into an ED:
`cd_upgrade` to its version 2 was accepted in 0.71 s and `active` 9.1 s later on version 2 (an
agent's config changed live, an agent launched and one retired); a blank alone made version 3;
`cd_rollback` to 1 made version 4, `back_to` 1, with version 1's hash. An upgrade to a withdrawn
version answered `SOURCE_NOT_FOUND` in 0.55 s, nothing moved; a going back to its content was taken
with a `warning`, and so was one to a version deleted from the catalog. An upgrade that failed at
an agent's config left the deployment `failed` (operation `upgrade`) on its current version; the
same order again failed at the same step; `cd_upgrade` to the version it runs ended well in 2.9 s.
Both orders with another tenant answered `NOT_FOUND`.

**0.1.185:** on PROD, 2026-12-04 from 16:13Z, through Cloud's door (`lab/DEPLOYMENTS.md`,
0.1.185): `cd_catalog` offered `plain-ed` 4 in 0.63 s, its version's hash the one a running ED's
deployment names. Once the operator withdrew it, `cd_catalog` left it out and a `cd_deploy` of it
answered `SOURCE_NOT_FOUND` in 0.83 s, nothing recorded; it stayed out through the restarts of the
hive's Archi and SY.deploy, and came back when offered again. The running ED stayed `active`
throughout. An ED born from it was `active` in 5.8 s and removed in 3.2 s.

**0.1.181:** on PROD, 2026-12-02 from 05:38Z, through Cloud's door (`lab/DEPLOYMENTS.md`,
0.1.181): a Cloud signup with an ED's email in upper case answered `ADDRESS_TAKEN` in 0.60 s; a
person whose email is their own was deleted and restored; a capability whose IO runs a runtime the
package no longer brings answered `RUNTIME_NOT_AVAILABLE` in 0.55 s, nothing made.

**0.1.180:** on PROD, 2026-12-02 from 03:49Z, through Cloud's door (`lab/DEPLOYMENTS.md`,
0.1.180): an ED born with its email and no connection, accepted in 0.78 s and `active` in 4.5 s
(seven steps, no IO); `get_ilk` by its email answered the ED, `virtual: true`; a second birth with
the same email answered `ADDRESS_TAKEN` in 0.98 s; a birth with `connections` and one of `plain-ed`
2 answered `INVALID_REQUEST`; once the old packages were unpublished, `cd_catalog` offered
`plain-ed` 3 alone of the system packages; the ED was removed in 3.4 s. `list_cloud_actions`'
`cd_list` summary names its paging.

**0.1.179:** on PROD, 2026-12-02 from 01:07Z (22:07 ART on 2026-12-01), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.179): `list_cloud_actions` answered 37 ops in 0.71 s, `cd_deploy`'s
summary naming `connections`, `CREDENTIAL_IN_USE` and a connection's failure for good, `get_ilk`'s
naming `virtual`; `cd_list` with `limit: 1` gave one deployment and a `next_cursor`, and the next
page another. An ED's birth with its email connection was accepted in 0.98 s and failed after
45.8 s at `run_node:mailbox` with `RUNTIME_NOT_PRESENT`, no ED made; `cd_remove` by its
`grouping_id` removed it.

**0.1.172:** on PROD, 2026-11-30 from 00:28Z (21:28 ART on 2026-11-29), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.172): an ED born with the lab's mailbox, active in 14.9 s; `get_ilk` by
its email, with a tenant and email-only, answered the ED with `virtual: true`, by its id too, and
`list_ilks` marked it alone among the tenant's 22 identities; a Cloud login's email answered the
person with `virtual: false`, and an unknown email `exists: false`. A second ED's birth naming the
first's mailbox key answered `CREDENTIAL_IN_USE` in 0.59 s with nothing done, its text naming the
blank and the holding deployment, and the first ED's mailbox stayed connected past a vault refresh.
The email connection removed and added again with a wrong password failed `auth_failed`; the
password set right with `put_token` on the same key, the order again under a new `request_key`
went active in 7.2 s on the same identity, the failed deployment still `failed`, and a client's
mail was answered.

**0.1.171:** on PROD, 2026-11-29 from 21:58Z (18:58 ART), the Digital Executive's steps again
through Cloud's door, the lab's mail server behind the mailbox (`lab/DEPLOYMENTS.md`, 0.1.171): an
ED born with its email, active in 15.6 s; WhatsApp added in 15.3 s and answered; the email
connection removed and added again at once on the same identity, in 4.3 s, and a client's mail
answered; the WhatsApp connection removed and added again on the same identity, in 8.6 s, and
answered; a signup with the ED's email refused; the ED removed.

**0.1.170:** on PROD, 2026-11-29 from 02:22Z (23:22 ART on 2026-11-28), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.170): an ED born with the lab's certificate pinned, active in 13.6 s;
WhatsApp added, a message at once to the ED; the email connection removed and added again at once,
on the same identity, active in 6.9 s, connected, and a client's mail answered; the WhatsApp
connection removed and added again on the same identity in 9.8 s, and answered; a signup with the
ED's email refused, no person made; the ED removed.

**0.1.169:** on PROD, 2026-11-29 from 01:03Z (22:03 ART on 2026-11-28) (`lab/DEPLOYMENTS.md`,
0.1.169): WhatsApp added as a connection went `active` once its IO confirmed its ED, in 12.3 s
(4.2 s before), and a message sent at once reached the ED; a birth took 16 s (7 s before); a signup
with the ED's email answered `ADDRESS_TAKEN` in 0.56 s, no person made. A connection removed and
added again failed (the email one timed out at its check, `CONNECTION_FAILED`, the ED as it was;
the WhatsApp one `INVALID_REQUEST`): fixed in 0.1.170.

**0.1.168:** on PROD, 2026-11-28 from 23:33Z (20:33 ART), through Cloud's door, the lab's mail
server behind the mailbox (`lab/DEPLOYMENTS.md`, 0.1.168):

- `cd_catalog` lists `email-imap` (family `email`, credential `password`, its ten blanks) and
  `whatsapp`, and `plain-ed`'s newest is 2;
- a wrong password failed the birth 12.4 s after the order (`CONNECTION_FAILED`, `auth_failed`),
  and the lab's certificate failed it with its fingerprint, subject and issuer
  (`untrusted_certificate`); no ED was born either time;
- the order again with that fingerprint pinned, under a new key: active 7.2 s after it, the IO
  first, the ED holding its email, `cd_tree` showing its two deployments;
- `ADDRESS_TAKEN` at once (0.7 s) for that email and for a Cloud login's;
- a client's mail answered by the ED, in its thread;
- WhatsApp added as a connection, active in 4.2 s, and a message answered;
- a second email connection `ONE_EMAIL_PER_ED`; the email connection removed in 3.4 s, the ED
  keeping its email; another address `ADDRESS_NOT_THE_EDS`;
- the ED removed with its connections in 3.2 s.

**0.1.164:** on PROD, 2026-11-28 from 05:36Z (02:36 ART), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.164): `cd_catalog` shows `plain-ed` as an executive, and a capability
Archi released for the test tenant; an ED born from the published package, active 5.6 s after the
order; the capability added to it, active in 6.1 s, `cd_tree` showing it; the capability removed
in 4.1 s, the ED in 3.3 s.

**0.1.160:** on PROD, 2026-11-28 from 00:00Z (21:00 ART on 2026-11-27), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.160): a WhatsApp credential put; `cd_catalog` lists `plain-ed`;
`cd_deploy` accepted in 1.18 s, the ED active 4.7 s after the order; `cd_tree` with the ED, its
parts and its deployment, no secret; the same key gave the same deployment, another key with the
same number `NUMBER_TAKEN`, another tenant `NOT_FOUND`, and `delete_ilk` on the ED `ILK_VIRTUAL`;
each ED removed in 3 to 4 s.

**0.1.153:** on PROD, 2026-11-26 from 02:34Z (23:34 ART on 2026-11-25), through Cloud's door
(`lab/DEPLOYMENTS.md`, 0.1.153): `delete_ilk`, `restore_ilk` and `set_ilk_tenant` on an ED
answered `ILK_VIRTUAL` in 0.5 s each, the ED untouched; a person registered, deleted and restored
as before.

**0.1.152:** on PROD, 2026-11-20 at 22:18Z (19:18 ART), through the public door with Cloud's token
(`lab/DEPLOYMENTS.md`, 0.1.152): a person registered with `register_human` in a test tenant; a `hive`
upstream on a worker at a private address published and unpublished; the motherbee and an unknown
hive as a `hive` upstream refused `INVALID_REQUEST`, as before. A worker at a public address could not
be tried on PROD (none is); its refusal is checked by SY.admin's tests.

**0.1.151:** on PROD, 2026-11-19 from 20:12Z (17:12 ART), through the public door with
Cloud's token (`lab/DEPLOYMENTS.md`, 0.1.151): Cloud's origin `https://cloud.fluxbee.ai` named by the
operator (Cloud's token rotated then); an exposure to a test system on a worker answered as the system
itself: a 90 s answer, a stream every second with no burst, 100 MB uploaded whole, a WebSocket, the
system's cookies (never Fluxbee's), the public host; the headers of §5.8; a write or a WebSocket
from a sibling origin refused 403; a disable cut a stream, a waiting request and a WebSocket before
its answer came; a renewal cut nothing; an enablement's end cut a stream at once; Archi's page,
status, sessions, messages stream and one chat turn through the proxy. The iframe in a real
browser inside Cloud's page: the operator saw Archi working there on 2026-11-20.

**0.1.149:** on PROD, 2026-11-19 at 03:11Z (00:11 ART), through the public door with Cloud's token
(`lab/DEPLOYMENTS.md`, 0.1.149): with the hive's vault frozen and its edge restarted, the door
answered 401, then 200 3.6 s after the vault answered again, with no restart; a new exposure's
certificate read `pending`, then `covered` at 9.1 s, never `held`.

**0.1.148:** on PROD, 2026-11-19 from 02:35Z (23:35 ART on 2026-11-18), through the public door with
Cloud's token (`lab/DEPLOYMENTS.md`, 0.1.148): every op of §5.8. `list_cloud_actions` names the six;
`archi` published (`covered` at once: the certificate already named it) and a new host certified
in 8 s; the refusals of §5.8; an exposure enabled, a link opened once into a session cookie, the
same link again, on another host and after 125 s refused; a session cut at its enablement's end and
at once by `disable_exposure`; a renewal kept the earlier session; io.web, SY.admin and the edge
restarted with the session and the hosts back within 3 s; an exposure unpublished answered 404.
For two minutes after the deploy the door answered 401 (FINDINGS A-353, fixed in 0.1.149), and a
new host read `held` for its order's 8 s (A-354, 0.1.149).

**0.1.147:** on PROD, 2026-11-19 at 00:42Z (21:42 ART on 2026-11-18), through the public door with
Cloud's token (`lab/DEPLOYMENTS.md`, 0.1.147): `list_exposures` and `publish_exposure` answered
`UNAUTHORIZED` (open from 0.1.148); `get_ilk_details` by email with a numeric `tenant_id` answered
`INVALID_REQUEST`.

**0.1.146:** on PROD, 2026-11-14 at 02:00Z (23:00 ART on 2026-11-13), through the public door with
Cloud's token (`lab/DEPLOYMENTS.md`, 0.1.146; FINDINGS A-349): a `put_token` and its
`delete_token` left no row in the hive's message store, where 0.1.145 kept 4 (each request and
its answer).

**0.1.145:** on PROD, 2026-11-14 at 01:26Z (22:26 ART on 2026-11-13), through the public door
with Cloud's token (`lab/DEPLOYMENTS.md`, 0.1.145): `put_token`, `assign_token` and `delete_token` of a
`web_exposure_key:` key answered `INVALID_REQUEST` (HTTP 200); a control `put_token` of another key
was taken and deleted.

**0.1.143:** on PROD, 2026-11-13 from 18:48Z, through the public door with Cloud's token
(`lab/DEPLOYMENTS.md`, 0.1.143; FINDINGS A-285): `list_cloud_actions` every 10 s across the deploy
answered its 25 ops with the old summaries 19 times, then the new ones 19 times, never back; one
answer, while IO.cloud restarted on the new release, was the edge's 502 (§4, the request did not
reach IO.cloud). After it exactly six summaries had changed: `list_nodes` and `get_node_status`
name `UNKNOWN`, the four node ops `SERVICE_FAILED`. IO.cloud's bound of 1,024 waiting requests was
not reached live (a test node of the gate showed the Rust SDK's bound: §9).

**0.1.139:** on PROD, 2026-11-12/13, from inside the hive (`lab/DEPLOYMENTS.md`, 0.1.139; FINDINGS
A-317, A-308, A-303):

- the vault's rollback: with the edge frozen, a publish's door did not open (`INVALID_REQUEST`
  after 17.7 s, no token); the hive rolled the vault back to the token you held, and that token
  still opened the door, HTTP 200 (through the public door);
- the record before the token: the edge was recorded in IO.cloud's config 16 ms before the vault
  took the new token;
- a refused `edge_node` and a publish whose record failed changed nothing: no token minted, nothing
  rotated, IO.cloud not restarted;
- your token rotated on 2026-11-13 at 03:42Z, on the same edge: the previous one worked its 10
  minutes;
- `list_nodes` for a test tenant, with a worker's orchestrator frozen: 200 in 12.5 s, that worker
  in `unreachable_hives` (`NODE_LIST_FAILED`), where 0.1.138 answered `TIMEOUT` at 30.0 s;
- the frontdesk, with its identity registry unreadable, answered `identity_unavailable` in about
  0.77 s, asked from inside the hive, not through the door.

A door moved to another edge, and the old door's close, were not run live: their tests cover them.

**0.1.137:** on PROD, 2026-11-12 from 10:07Z, through the public door with Cloud's token, in a test
tenant (`lab/DEPLOYMENTS.md`, 0.1.137; FINDINGS A-293):

- `register_human` with `subject.phone` a number answered `INVALID_REQUEST`, its `error_detail`
  *"params.subject.phone must be a string"*, and one without `display_name` answered
  `INVALID_REQUEST` naming the field; for neither did the email then have an account
  (`exists: false`);
- a well-formed registration answered ok, `complete`, in 1.42 s, and the same again
  `existing: true` in 0.50 s;
- with the hive's frontdesk stopped, `FRONTDESK_UNAVAILABLE` in 0.79 s, its `error_detail` the
  hive's *"frontdesk handoff failed: transport unreachable"* (`NODE_NOT_FOUND`), with no `ilk_id`;
  sent again once the frontdesk was back, ok, 5.7 s after its start. The hive starts a stopped
  frontdesk again within seconds: a try right after the stop already found it back and answered
  ok;
- IO.cloud's journal names the `request_id` of each of the 9 requests (§4.2).

Before the deploy, IO.cloud's journal of the last 30 days held 24 `register_human`: none answered
`FRONTDESK_REJECTED`, and the 2 refused `missing_required_fields` for a missing `display_name` were
the hive's own live checks of 2026-10-15, none of Cloud's. A frontdesk error marked retryable was
not seen: today's frontdesk sends none for a registration (§5.2).

**0.1.134:** on PROD, 2026-11-11 at 23:33Z, from inside the hive (`lab/DEPLOYMENTS.md`, 0.1.134;
FINDINGS A-314): a new node was launched and stopped, and the stopped nodes with no unit read
`STOPPED`.

**0.1.133:** on PROD, 2026-11-11 at 23:20Z, from inside the hive (`lab/DEPLOYMENTS.md`, 0.1.133;
FINDINGS A-255): the operator rotated Cloud's token on `SY.edge@ingress1`, the edge IO.cloud
already trusted (§7). The publish answered ok with `edge_applied: true`; IO.cloud kept running and
was not restarted; the previous token worked 10 more minutes. A rotation on the same edge never
needed a restart; what 0.1.133 fixed, a first publish or a move to another edge (§9), was not run
live: its tests cover it.

**0.1.82 to 0.1.90:** on PROD, through the public door (`lab/DEPLOYMENTS.md`; 0.1.90 in
`lab/logbook/2026-10-29.md`):

- 0.1.90, 2026-10-29, right after the token was rotated: `list_cloud_actions` with the new token
  answered its 25 ops; without a token, 401;
- 0.1.85: a relay with Cloud's token;
- 0.1.84: `list_tenants` with Cloud's token; another host answered 404, and two `Host` headers 400;
- 0.1.83: `list_tenants`, `create_tenant`, and `register_human`, which completed with the email in
  `identification.email`;
- 0.1.82: the Let's Encrypt certificate, verified from outside against the system's CAs.

**0.1.79:** on PROD, 2026-10-17, through the public door with Cloud's token, with a test tenant
whose agent, memory and frontdesk made model calls (`lab/DEPLOYMENTS.md`, 0.1.79):

- `list_cloud_actions` lists `get_usage`;
- `get_usage` by day and by node answers the tenant's groups; since a cursor, its records only,
  charged as `node`, `agent` and `case`;
- the root tenant answers `TENANT_ROOT_PROTECTED`; no tenant, `all_tenants` or another tenant in
  `params`, or a period over 92 days, `INVALID_REQUEST`.

**0.1.68 and 0.1.69:** on PROD, 2026-10-15, through the public door with Cloud's token, with the
operator launching a node of its own in the same tenant (`lab/DEPLOYMENTS.md`):

- `list_cloud_actions` lists 24 ops;
- `update_tenant` with settings and a sponsor, read back with `get_tenant`; `pending` and the
  genesis tenant refused; `list_tenants` without the genesis tenant;
- a node launched by Cloud shows in `list_nodes` with `launched_by: cloud` and its state only; a
  node of another tenant answers `NODE_NOT_FOUND`, and so does the operator's node, for start, stop
  and delete;
- `stop_node`: the node stays down past the hive's relaunch pass; `start_node` brings it back;
- a tenant Cloud suspended starts no node and its node is refused its credential; reactivated, the
  node reads it again;
- `delete_node` (0.1.69): its own credential goes, the assigned one stays, and the name is free
  again;
- a refused `set_ilk_tenant` of a contact answers `INVALID_TENANT_TRANSITION` alone.

**0.1.67:** on PROD, 2026-10-15, through the public door with Cloud's token, with the operator
suspending, reactivating and purging (`lab/DEPLOYMENTS.md`, 0.1.67):

- a suspended tenant's node is refused a restart (`TENANT_NOT_ACTIVE`) and keeps running without its
  credential; a new node is refused; stopped, it is not relaunched; reactivated, it comes back
  within a minute;
- `delete_tenant` with people charged marks nobody: `people_charged` counts them, they still answer
  (by id and by email), a deleted person comes back with `restore_ilk`, and `restore_tenant`
  brings the tenant back as it was;
- `delete_tenant` with a node answers `TENANT_HAS_NODES`;
- `set_ilk_tenant` moves an account and a contact out of the deleted tenant; a contact of a tenant
  that is not deleted is refused. **In 0.1.67 that refusal arrives with its detail after a `|` in
  `error_code` (`INVALID_TENANT_TRANSITION|…`); fixed for the next release.**

**0.1.66:** on PROD, 2026-10-14, through the public door with Cloud's token: 22 checks, all passing
(`lab/DEPLOYMENTS.md`, 0.1.66). What each node read was taken from the hive's vault audit, with four
IO.slack nodes of two tenants:

- a credential assigned to two nodes reaches those two only; taken from one, that one stops at once;
- general, it reaches every node of its tenant and none of another;
- assigning a node of another tenant, or a person, answers `INVALID_REQUEST`; another tenant
  assigning your key answers `KEY_NOT_FOUND`;
- a suspended tenant's nodes are refused it, and get it back when the tenant is reactivated;
- `get_ilk` and `list_ilks` summaries carry `pending_signup`.

**0.1.65:** on PROD, 2026-10-14, through the public door from outside, with Cloud's token: 30 checks,
all passing (`lab/DEPLOYMENTS.md`, 0.1.65). The data was made with 0.1.64 first: the same email from
two tenants, a unique email, a deleted person.

- the email held twice answers `ACCOUNT_AMBIGUOUS`;
- the unique email, asked from another tenant, answers its account (`existing: true`, still
  charged where it was);
- a new account asked from two tenants is one identity;
- `set_ilk_tenant` moves it (`changed: false` the second time), never to the root tenant;
- a person deleted before 0.1.65, once restored, is where `register_human` finds her;
- reads by id across tenants work;
- `delete_ilk` of a node answers `ILK_TYPE_MISMATCH`;
- `delete_tenant` with an account charged answers `TENANT_HAS_ACCOUNTS` (no longer since 0.1.67:
  deleting a tenant marks no one);
- once the operator purged the extra identity and the hive restarted, the email that had been held
  twice answered its one account.

**0.1.64:** on PROD, 2026-10-13, same door and token: 53 checks of §3–§5, all passing.

- the catalog lists 16 ops;
- rule 3: the envelope tenant only, never the root, the canonical spelling only;
- credentials:
  - `KEY_TAKEN` across tenants, even with the same value;
  - the listing shows metadata and never the value;
  - another tenant's key reads exactly like a missing one;
  - reserved keys are refused;
- `update_tenant` with its `*_TAKEN` codes;
- a node in the tenant with its own credential, which the node's teardown deleted.

Two of its checks no longer hold since 0.1.65: a person read by id from another tenant (now
visible, since a tenant is a cost center), and `delete_ilk` from another tenant
(`ILK_TENANT_MISMATCH`; now `delete_ilk` takes no tenant and acts on people only).

The status and error codes, and the fields those checks read, matched §5. The rest of each example
body comes from the code.
