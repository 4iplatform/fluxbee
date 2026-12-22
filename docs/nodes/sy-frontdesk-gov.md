# SY.frontdesk.gov

SY.frontdesk.gov is the identity frontdesk: the node that turns a temporary sender into a
registered person. It is one node, on the motherbee. It registers a person in one of two ways: when
a capability's door asks for it (`registration_request`), by one question in the person's
conversation whose one answer its LLM reads; or by a structured `frontdesk_handoff`, which it runs
without an LLM. Either way the registration is an `ILK_REGISTER` to SY.identity, in the tenant of
the case. It talks to nobody it was not asked to register
([registration-by-capability-v1](../registration-by-capability-v1.md)).

Source: `nodes/gov/ai-frontdesk-gov/src/bin/ai_node_runner.rs` (the whole node), with
`nodes/gov/common/src/lib.rs` (case tenant, identity target),
`nodes/gov/common/src/frontdesk_contract.rs` (the handoff contract) and
`crates/fluxbee_ai_sdk/src/registration.rs` (a registration's request and result).

| | |
| --- | --- |
| Binary | `/usr/bin/sy-frontdesk-gov` (crate `sy-frontdesk-gov`; `stage_bin` in `packaging/build-deb.sh`) |
| Node name | `SY.frontdesk.gov@<hive>` |
| Role | motherbee |
| systemd unit | `sy-frontdesk-gov.service`: `After=network.target rt-gateway.service sy-identity.service`, `Wants=rt-gateway.service sy-identity.service`, `Restart=always`, `RestartSec=5`, `TimeoutStopSec=15` |
| Listens on | nothing: it connects to the local router socket |
| State | `/var/lib/fluxbee/state/ai-nodes/SY.frontdesk.gov_<hive>/lancedb/threads/` |

## Where it runs

- It is listed only in the release's list for the motherbee (`src/release_settings.rs`), before
  `SY.vault` as `check_system_nodes` requires of a vault consumer. The orchestrator starts it
  and its watchdog restarts it like any system node.
- The unit has no role gate (`unit_role_gate` in `packaging/build-deb.sh` covers only sy-admin,
  sy-storage and sy-identity).
- Other code assumes the motherbee: the router takes its usage records only on a motherbee hive
  (`usage_producer_allowed` in `src/router/stream.rs`), and `add_hive` writes into a worker's
  hive.yaml `government.identity_frontdesk: "SY.frontdesk.gov@<motherbee>"`, so a worker's router
  sends its unknown senders to the motherbee's frontdesk (`add_hive_flow` in
  `src/bin/sy_orchestrator.rs`).

## How it starts

`main` and `run_unconfigured_bootstrap`:

1. Computes its own ILK, `deterministic_system_ilk_id("SY.frontdesk.gov@<hive>")`, from
   `/etc/fluxbee/hive.yaml`.
2. Resolves its name: `--node-name`, else `FLUXBEE_NODE_NAME`, `AI_NODE_NAME` or `NODE_NAME`,
   else `SY.frontdesk.gov@<hive_id>` from hive.yaml (`bootstrap_node_from_args`,
   `infer_frontdesk_node_name_from_hive`). The unit passes no arguments.
3. Builds its behavior from a baked document: an `ai_chat` behavior with the embedded prompt
   `FRONTDESK_DEFAULT_SYSTEM_PROMPT`, and the provider and model from the hive's `ai` settings
   (`load_hive_ai_engine`, `frontdesk_ai_settings`): the installation file once its hive holds one,
   the hive.yaml `ai` section while it holds none ([hive-config-update-v1](../hive-config-update-v1.md)
   §4). It logs which, with the file's version and hash. hive.yaml's `ai` is read untyped, and
   typed only while the hive holds no file, so an old `ai` never stops the name or the start. If
   that fails (hive.yaml unreadable, an installation file no reader can use, which is never a
   fallback to hive.yaml, or an invalid hive.yaml `ai` while the hive holds no file) it boots
   `FAILED_CONFIG` with the reason; otherwise `UNCONFIGURED`. A new version of the installation
   file restarts it through the motherbee's orchestrator (the update with category `config`) only
   when its engine, the default provider with that provider's model, changed, or at the
   motherbee's first config update, when no record says what it runs
   ([hive-config-update-v1](../hive-config-update-v1.md) §4, "As built (stage 3c)").
4. Connects to the router (`RouterDispatcher::connect_with_retry`, every 1 s); every message goes
   to the AI runtime channel (`build_frontdesk_gov_rpc_profile`).
5. Asks SY.vault for the AI key (`boot_self_configure`). On an upgrade the whole hive restarts at
   once, so this read waits for a vault that does not answer yet, up to 60 s (`VAULT_BOOT_WAIT`;
   FINDINGS A-141), as SY.architect's does. Found: `CONFIGURED`. Not found: stays `UNCONFIGURED`,
   and the log says the deterministic handoff still works. A later read goes on with the last key
   the vault gave while the vault gives no verdict (`resolve_resource_or_last`, since 0.1.195,
   FINDINGS A-466); with none yet, a registration's model call waits the same 60 s, and any other
   asks once.
6. Runs the AI node runtime (`NodeRuntime::run_with_config`) with its own ILK on its replies.

## Who reaches it

**The router.** For a message addressed by resolution (`Destination::Resolve`), the router asks
the baked system policy whether to force it to the frontdesk (`policy/system.rego`, entrypoint
`fluxbee/system/frontdesk_route`):

- the message carries no ILK at all (`not input.src_ilk_present`);
- the sender's ILK is `temporary` (provisioned, not yet registered) or `registering` (this node
  took them to register, and has not ended).

For a message that names its node the policy says yes in one case: an IO node sends it, it is no
notice, and its writer is `registering`
([routing-and-policy](../reference/routing-and-policy.md) §5). The router notes it in the message's
trace (`registering`), which is how the frontdesk tells a message the router brought from one a
node addressed to it. The frontdesk writes `registering` itself, for a person a door asks it to
register (below).

`resolve_target_with_identity` and `apply_identity_pre_resolve` in `src/router/mod.rs` apply it.
The target is `government.identity_frontdesk` from hive.yaml (with `@<hive>` added if it has
none), else `SY.frontdesk.gov@<hive>` (`src/config/mod.rs`).

**Direct senders.**

- `SY.cloud@motherbee`, Fluxbee Cloud's door, for Cloud's `register_human` (below).
- A capability's door (a `WF.*` node), with a `registration_request`. It names no destination and
  its writer is the person, so the router's rule for a `temporary` or `registering` writer brings
  it. No door sends it yet: the door's check is the second part of
  [registration-by-capability-v1](../registration-by-capability-v1.md)'s stage 2.
- `IO.api` sent a handoff when its target was the frontdesk or its subject was not complete
  (target `IO_API_FRONTDESK_TARGET`, default `SY.frontdesk.gov@motherbee`), until 0.1.179 set the
  channel IOs aside, to be written again on the IO skeleton. An `IO.*` sender is still admitted.

A handoff is a `user` message its producer marks as one, `meta.msg` = `frontdesk_handoff`, whose
payload parses as one (`parse_frontdesk_handoff` in `nodes/gov/common/src/frontdesk_contract.rs`).
The payload's shape alone is not enough, since an IO node may relay a payload someone else wrote:
an unmarked one is no handoff, the log says `frontdesk: not a handoff`, and it is taken as any other
message (refused, unless it is a registration's).

A handoff is taken only from an IO node or Fluxbee Cloud's door: the router-stamped
`routing.src_l2_name` must start with `IO.` or be exactly `SY.cloud@motherbee` (`CLOUD_DOOR_NODE`,
`frontdesk_handoff_sender_allowed`). Any other sender (an AI or WF node, another SY node, a message
without a stamped name) gets `INVALID_REQUEST`, nothing is registered or stored, and the log says
`frontdesk handoff refused: the sender is not an IO node`. The sender answers for the subject it
sends, its email included ([control-path hardening](../control-path-hardening-v1.md) §7).

## Handling a message

`on_message`, in order:

1. `VAULT_SECRET_CHANGED`: re-resolve the AI key (a delete sets `UNCONFIGURED`).
2. Control plane (`msg_type` `system` or `admin`): `handle_control_plane` (see Config).
3. Anything else that is no `user` message: refused, `NOT_TAKEN` `no_registration`, not retryable.
4. A `user` message marked and shaped as a `frontdesk_handoff` (above): the deterministic path,
   refused unless the sender is an IO node or Fluxbee Cloud's door.
5. A `registration_request` (`meta.msg`): a registration starts, or gains one more ED that asked
   (next section). Its sender gets no answer.
6. Everything else is a person's message, and belongs to a registration or is refused (next
   section).

## A registration a capability asks for

The design, with the operator's decisions, is
[registration-by-capability-v1](../registration-by-capability-v1.md) §5.6 and §6. As built:

**The request** (`take_registration_request`, `registration_request_of`):

- Shape: a `user` message with `meta.msg` = `registration_request`, the person as `meta.src_ilk`,
  and a payload `{request_id, ed_ilk, ed_node, action, conversation}`. The capability is the sender
  the router stamps, never a field. The conversation is the one the door's request carried
  (`CapabilityConversation`): its thread, its person, its IO node, whether it takes an answer and,
  when the request adds it, the name the medium shows (`sender_name`).
- It is refused, with a WARN and no answer, when a field is missing, when its person is not its
  writer, when its conversation is not an IO node's or takes no answer, or when identity does not
  name its sender a capability of the ED it names (`capabilities_of`: an ILK with `work_role`
  `capability` whose `handler_node` is the sender, working for that ED or for every ED of its
  tenant). When the identity SHM cannot be read, after reading it again, the request is dropped
  with a WARN.
- A person identity already holds past `registering`: the ED is told `registered` at once.
- A person the frontdesk is already registering: the request is added to the registration's
  askers and the person is asked nothing more; the same ED in the same conversation changes nothing.
- Otherwise, in this order:
  1. the model writes the question (`write_question`: one call, no tool), given the channel, the
     name the medium shows, and the language, which is the asking ED's default language
     (`ed_language_in`: `personality.primary_language` of its person's document in the motherbee's
     `people` folder, named by the hash identity gives) or English when that is not known;
  2. `ILK_BEGIN_REGISTRATION` to SY.identity: the person is `registering`;
  3. the registration is kept (below);
  4. the question goes to the IO node of the conversation, as a message that IO sends
     (`Outbox::send_into`).
  A step that fails ends it as `never_asked`: the ED is told, and after step 2 the person goes
  back to `temporary`.

**A person's message** (`take_person_message`), under one lock per person:

| The message | What the frontdesk does |
| --- | --- |
| In the conversation of the person's registration | One model call with the one tool `ilk_register` (`read_answer`). A name, or a yes to the name offered: `ILK_REGISTER`, and the registration ends `registered`. No tool call: it ends `not_registered` / `not_given`. The model or the registration fails: `not_registered` / `failed`. The message gets no answer |
| In another conversation, with a registration open | No model call: the registration ends `not_registered` / `wrote_elsewhere`, and the message is given back |
| No registration, and the router brought it (its trace says `registering`) | `ILK_CANCEL_REGISTRATION` (identity refuses it when the person is no longer `registering`, which is only logged), and the message is given back |
| No registration, and a node addressed it to the frontdesk | Refused: `NOT_TAKEN` `no_registration`, not retryable |
| The registrations cannot be read | Given back |

"Given back" is `NOT_TAKEN` `no_registration`, retryable: the IO that sent it sends it again
([io-skeleton-v1](../io/io-skeleton-v1.md), row 9), the router no longer takes it to the frontdesk,
and it reaches the node it named.

**The endings** (`end_registered`, `end_not_registered`, `tell_asker`):

- Registered: the registration is deleted, and every ED that asked is told.
- Not registered, in this order, a failed step never stopping the next:
  `ILK_CANCEL_REGISTRATION` (the person is `temporary` again), the registration is deleted, every
  ED that asked is told.
- The word to an ED is a `user` message to its node with `meta.msg` = `registration_result`, the
  ED's ILK as `meta.dst_ilk`, the asker's own thread, and in `meta.context.registration_result`:
  `{request_id, ed_ilk, capability, action, status, reason, asked_here, carries_message, conversation}`.
  `status` is `registered` or `not_registered`; `reason` is `not_given`, `wrote_elsewhere`,
  `never_asked` or `failed`. With `carries_message` (the ED of the registration's conversation, on
  `not_given` and `failed`) the payload is the person's last message as it came; otherwise it is a
  fixed line in English.
- The frontdesk says no last word to the person: after its write in identity, the next message to
  them is the ED's.

**A lost question** (`on_lost`): the AI runtime sends the question again while its IO does not take
it, for an hour, and tells the node when it is refused for good or the hour is over. The
registration then ends `not_registered` / `never_asked`. A lost `registration_result` is only
logged.

**A handoff** that registers a person with a registration open ends it as `registered`
(`registered_by_a_handoff`).

- Tool: `ilk_register`, given to the model only on the call that reads an answer. Its only required
  datum is the name; an email, a phone or a company the person adds go with it, the email as
  `identification.claimed_email`. No tool takes an ILK from the model.
- The prompt (`FRONTDESK_DEFAULT_SYSTEM_PROMPT`) names the two calls, and forbids asking for
  anything but the name.
- Memory: the node keeps the registration, not the conversation. The immediate memory is off
  (`ImmediateMemorySection::default`, `enabled: false`) and CONFIG_SET changes nothing: it is code
  no path runs (FINDINGS A-548).
- When the provider gives no answer, or the node has no key: the question's call ends the
  registration as `never_asked`, the answer's as `failed`. The journal has the provider's status.

## Deterministic handoff

The contract (`frontdesk_contract.rs`):
`{type: "frontdesk_handoff", schema_version, operation, subject {display_name, email, phone, company_name, attributes}, tenant_id?, context?}`.

`handle_frontdesk_handoff` runs it with no LLM, no `CONFIGURED` state and no `thread_id`:

- The sender must be an IO node or Fluxbee Cloud's door (above), else `INVALID_REQUEST`.
- `operation` must be `complete_registration`, else `INVALID_REQUEST`.
- The case tenant is checked first, the identity SHM read again while it cannot be read (Case
  tenant rules).
- A field the handoff lacks is taken from the case's state, what an earlier handoff of the case
  left, but an email taken that way stays a claim. The handoff's own `subject.email` is vouched,
  and the case keeps it apart until it registers, under `vouched_email:<src_ilk>` in the same
  store, which only the frontdesk's code writes. So a later registration of the case (a handoff
  without an email, or the person's answer to a registration's question) still registers it as
  vouched.
- Missing name or email: `needs_input` / `MISSING_REQUIRED_FIELDS`, and the partial data is kept.
- Otherwise it calls `ilk_register`. Success: `REGISTERED` (or `MERGED`, which only a vouched
  email can give), the case's state is deleted, and a registration open for the person ends as
  `registered`. Failure: the state is kept, as
  `awaiting_confirmation` after a failure that may pass (`IDENTITY_UNAVAILABLE`), else as
  `completed_error`; the journal line says which (`case_status`). Sending the handoff again
  retries either way.
- Its `human_message`s are fixed texts in English (FINDINGS A-214), for example "I need your email
  to continue with the registration.", "Registration completed successfully." or "I could not
  complete the registration right now. Please try again in a moment."
  (`frontdesk_missing_fields_message`, `build_frontdesk_result_from_register_response`).

**`register_human` from Fluxbee Cloud.** Cloud → SY.edge → `SY.cloud` (`handle_register_human`
in `nodes/sy/cloud/src/main.rs`). It is a local SY.cloud operation that never goes through
SY.admin (`CLOUD_LOCAL_OPS` in `crates/fluxbee_sdk/src/cloud.rs`). SY.cloud:

1. validates the request; the root tenant is refused (`TENANT_ROOT_NOT_REGISTRABLE`);
2. provisions the person's account (`provision_ilk` in `nodes/sy/common/src/provision.rs`): the
   email is named as an `email` identifier in the installation's scope, and SY.identity answers
   the ILK that holds it there, or a new temporary person born with it, charged to the tenant
   Cloud named. An account that is already complete is answered at once
   (`existing_account_reply`), and a Digital Executive's email is refused there by SY.identity
   (`ADDRESS_TAKEN`, passed to Cloud by `provision_error_reply`), so the frontdesk never sees it;
3. sends the handoff as a `user` message to `SY.frontdesk.gov@motherbee`
   (`DEFAULT_FRONTDESK_TARGET`) with the temporary ILK as `src_ilk`, asks for a structured reply,
   and waits 20 s (`FRONTDESK_UNAVAILABLE`, `FRONTDESK_REJECTED`, `INVALID_FRONTDESK_RESPONSE` on
   failure);
4. answers Cloud with the frontdesk's verdict.

## Case tenant rules

The tenant of a case is the tenant SY.identity holds for the sender's ILK, read from the identity
SHM of the frontdesk's hive (`identity_shm_ilk_tenant`, a read of the region's ILKs). A read
gives one of three answers (`IlkTenantRead`, `ilk_tenant_in_region`):

- **the ILK's tenant**: the region holds the ILK;
- **not held**: the region holds SY.identity's own system ILK
  (`deterministic_system_ilk_id("SY.identity@<hive>")`, seeded before its first write, so every
  region SY.identity wrote holds it) but not the case's. Mostly SY.identity has no such ILK, or
  holds it marked deleted; two other paths read the same and are not told apart (below);
- **unreadable**: the read failed (SY.identity was writing the region for longer than a reader's 5 ms
  seqlock wait, as every whole rewrite did up to 0.1.193, FINDINGS A-467, or creating it again, or it
  is gone), or the region does not hold
  SY.identity's own ILK: created again empty, when SY.identity starts with other limits, and not
  written yet ([shared memory](../reference/shared-memory.md) §7). It says nothing of the case.

`case_tenant_from_read` passes the tenant to `resolve_case_tenant`; an unreadable read is
`CASE_TENANT_UNREADABLE` (`"identity_shm_unreadable"`) before it, never the final
`CASE_TENANT_MISSING` (FINDINGS A-303):

```rust
let Some(ilk_tenant) = ilk_tenant.map(str::trim).filter(|tenant| looks_like_tenant_id(tenant))
else { return Err(CASE_TENANT_MISSING); };          // "missing_tenant_id"
if informed.is_some_and(|informed| informed != ilk_tenant) {
    return Err(CASE_TENANT_MISMATCH);                // "tenant_mismatch"
}
if ilk_tenant == fluxbee_sdk::DEFAULT_ROOT_TENANT_ID {
    return Err(TENANT_ROOT_NOT_REGISTRABLE);
}
```

- **A registration reads it again** (`case_tenant_to_register`, `read_ilk_tenant`; the handoff
  and `ilk_register` alike): while a read is unreadable, after 50 ms, 200 ms and 500 ms
  (`SHM_READ_RETRY`), and takes the first answer the region gives. A region that stays unreadable
  costs about 0.75 s, before the registration's 8 s. Then nothing is sent and the answer is one
  that may pass: `retryable: true`, `IDENTITY_UNAVAILABLE` / `identity_unavailable` with
  `error_code` `identity_shm_unreadable` (`identity_error_is_transient` counts it). A handoff sent
  again retries it; in a registration a capability asked for it is the answer's attempt (see
  ILK_REGISTER), and the registration ends `failed`. A handoff reads the region once:
  its registration takes the tenant the handoff read (`IlkRegisterTool::case_tenant`), so it
  spends those 0.75 s once before the 8 s, under io.api's 10 s.
- **Root-tenant case: stop.** A handoff is answered before any identity call or state write:
  `TENANT_NOT_REGISTRABLE` / `TENANT_ROOT_NOT_REGISTRABLE`, "I cannot complete the registration
  through this channel: it does not belong to any organization." The ILK stays temporary.
  `ilk_register` refuses the same, so a registration a capability asked for in the root tenant
  ends `failed` once the person answers (no ED runs there).
- **No tenant, or a mismatched one.** `ilk_register` refuses without sending anything
  (`case_tenant_error_payload`). In a handoff the answer is immediate (`TENANT_UNRESOLVED` or
  `INVALID_REQUEST`); a registration a capability asked for ends `failed`. Both are final.
- **Usage.** `usage_account` charges the case tenant with source `case`, from one read; when
  `case_tenant_of` fails (an unreadable read included), `AiAccount::charge` charges the root tenant
  as `fallback_root` (`crates/fluxbee_ai_sdk/src/usage.rs`).
- **Not told apart** (FINDINGS A-303; left as they are and recorded, the operator's call of
  2026-11-12): two paths read as not held, a final `TENANT_UNRESOLVED`, although SY.identity holds
  the ILK. The region looks the same as for an ILK SY.identity does not hold, and the frontdesk
  asks SY.identity nothing in its place:
  - an ILK whose provision SY.identity answered although its write to the region failed
    (`identity shm delta apply FAILED` in SY.identity's journal; a full region does it), until
    SY.identity writes the whole region again with it (a full region needs higher limits first);
  - every person, while the primary SY.identity runs without its database (`sy.identity started
    without active DB backend` or `continuing with in-memory bootstrap` in its journal; SY.vault not
    answering within the 60 s SY.identity waits for it at its start does it, until SY.vault's
    secret broadcast restarts SY.identity): it writes the region from its bootstrap store, the root
    tenant and the system ILKs (its own, and those its replicas publish), with no person in it.
    With no database at all it answers a provision and a registration `DB_NOT_READY`, so what
    meets this is a case provisioned before that start: an io.api handoff for a subject io.api
    keeps in its cache, or a person's answer to a registration's question, which ends it `failed`.
- The frontdesk never creates a tenant and takes none from the person, the LLM or its config
  (doc comment of `resolve_case_tenant`).

## ILK_REGISTER

`IlkRegisterTool::call` acts only on the case's own ILK, the message's `src_ilk`
(`scoped_src_ilk`), never on one the model names: a message without one registers nobody
(`missing_src_ilk`). It checks a name (the only datum it requires: a handoff asks for the email
before it calls the tool) and the case tenant, then sends:

```json
{ "ilk_id": "<src_ilk>", "ilk_type": "human", "tenant_id": "<case tenant>",
  "identification": { "display_name": "...", "email": "<vouched or null>", "claimed_email": "<claimed or null>",
                      "phone": "...", "company_name": "...", "attributes": {} } }
```

as `msg_type: system`, `msg: ILK_REGISTER` to `SY.identity@motherbee` (`GovIdentityConfig`:
`GOV_IDENTITY_TARGET` / `IDENTITY_TARGET`, timeout 10 s, `GOV_IDENTITY_TIMEOUT_MS`). The answer
is `ILK_REGISTER_RESPONSE`.

A failure that may pass (`identity_error_is_transient`: `UNREACHABLE`, `TTL_EXCEEDED`, `TIMEOUT`,
`IDENTITY_ERROR`, `NOT_PRIMARY`, `DB_NOT_READY`, `DB_WRITE_FAILED`) is sent again
(`send_register`, `REGISTER_RETRY`; FINDINGS A-216): after 0.5 s, 1 s and 2 s, all the attempts
within one 8 s deadline (`REGISTER_DEADLINE`), under the 10 s io.api waits for a handoff's answer,
on both paths. Each attempt's timeout is the identity's or the time left, whichever is less
(`RegisterRetry::attempt_timeout`; a fallback target gets what the first send left of it), and no
retry starts with less than 1 s left. So SY.identity that does not answer costs 8 s, never more.
Each retry logs `ILK_REGISTER failed for a reason that may pass; sending it again`, and the last
failure `ILK_REGISTER failed` with its `attempts`. The tool's error answer says `retryable`.
Registering again is safe: SY.identity replaces the identification of an ILK registered twice.

The model call that reads a person's answer sends at most one `ILK_REGISTER`, whatever the model
does (`IlkRegisterTool::call`): a later `ilk_register` in the same call gets the answer of its
registration, kept in `BehaviorContext::register_answer`, and sends nothing, with a WARN
`ilk_register called again in the same turn`. A call that sent nothing for what the model gave (no
name, no ILK) does not count. One whose case has no tenant to register into, or whose tenant could
not be read after reading the identity SHM again (see Case tenant rules), is kept as the attempt,
as an `ILK_REGISTER` that failed is. What the registration ends as is read from that kept answer,
never from the model's text: ok is `registered`, an error is `failed`, none is `not_given`.

The email goes in exactly one of the two keys (`person_identification`, with the tool's
`email_vouched`):

| Path | Key |
| --- | --- |
| A handoff's own `subject.email` (io.api, SY.cloud's `register_human`), or the one an earlier handoff of the case left (`read_vouched_email`) | `email`: vouched. SY.identity keeps it as the person's `email` identifier, in the tenant's scope unless the ILK holds it in the installation's already, as a Cloud signup does. When a registered person of the tenant already has it, the case's ILK merges into them (`MERGED`); a contact of the tenant who wrote from it, a temporary person, merges into the case's ILK. A Digital Executive's is refused, in any tenant (`ADDRESS_TAKEN`: `register_failed` in the verdict). |
| An email the person adds to their answer, or one a handoff takes from the case's state, when it is not the vouched one | `claimed_email`: stored and shown, never indexed, looked up or merged. |

On the identity side `ILK_REGISTER` is accepted only from names starting with
`SY.frontdesk.gov@` or `SY.orchestrator@` (an orchestrator only for its own hive's nodes), plus
the configured frontdesk name and SY.identity's own (`src/bin/sy_identity.rs`; otherwise
`UNAUTHORIZED_REGISTRAR`). `ILK_BEGIN_REGISTRATION` and `ILK_CANCEL_REGISTRATION` are the
frontdesk's alone. The frontdesk registers people and writes no channel: SY.identity refuses its
`ILK_ADD_CHANNEL` the same way.
SY.identity's own error code is kept. The frontdesk maps outcomes to `REGISTERED`, `MERGED`,
`IDENTITY_UNAVAILABLE` (the failures that may pass), `TENANT_UNRESOLVED`,
`TENANT_NOT_REGISTRABLE`, `INVALID_REQUEST` or `REGISTER_FAILED`. Logs show which fields were
present, never their values.

## LLM, key and usage records

- **Provider and model**: the default provider and its model of the hive's `ai` settings
  (`HiveAiConfig::effective`): the installation file, or the hive.yaml `ai` section while the hive
  holds none. Read at the start: a file that arrives later is read at the next start.
- **Key**: from SY.vault, `resolve_resource(<provider resource type>, <root tenant>)` as itself:
  first a secret it owns, then one assigned to it, then the root tenant's general key. The value
  is a string or `{api_key}`.
- **Usage**: `UsageRecorder` appends one record per model call to the router stream subject
  `storage.usage`, with tenant source `case` (or `fallback_root`), the node's ILK, the sender as
  counterpart, the trace and the thread. SY.storage accepts `case` only from the frontdesk
  (`check_usage_record` in `src/bin/sy_storage.rs`). A registration a capability asked for makes
  two model calls, the question and the reading of the answer. Handoffs use no LLM and leave no
  record.

## Config

There is nothing to configure. `handle_control_plane` answers:

| Request | Reply |
| --- | --- |
| `NODE_STATUS_GET` | the SDK's managed answer (`build_node_status_response_payload`): `health_state` `HEALTHY` when `CONFIGURED`, `DEGRADED` (never `ERROR`) when `UNCONFIGURED` or `FAILED_CONFIG`, with `lifecycle_state` and the reason in `last_error`: `missing_secret` (no key) or `invalid_ai_config` (`ai` settings it cannot use: the installation file, or the hive.yaml `ai` section while the hive holds none). Then its AI runtime's load (since 0.1.142, FINDINGS A-290): `extensions.ai_runtime`, and `DEGRADED` with `last_error` `ai_runtime_saturated` while the runtime turned work away in the last 30 s (see Health) |
| `CONFIG_GET` | `state`, `config_source: "baked"`, `api_key_source`, the provider and model; `error` is the same reason as `last_error` |
| `CONFIG_SET` | refuses every field under `config` (`config_not_accepted`), the prompt (`behavior`) and `runtime` included; an empty `config` re-reads the key from the vault. Nothing is persisted |
| `PING`, `STATUS` | `PONG`, `STATUS_RESPONSE` |
| a notice or a reply: no `src_l2_name` (the router's `UNREACHABLE`, `TTL_EXCEEDED`), `HELLO`, `ANNOUNCE`, `WITHDRAW`, any `*_RESPONSE`, `NOT_TAKEN`, an error answer `<msg>.error` | nothing; it is logged, a router notice as a WARN with its reason (`is_infrastructure_message`, FINDINGS A-112: an answer to the router's notice bounced between the two forever). A `NOT_TAKEN`, a node's word that it took nowhere a message the frontdesk sent (nothing of it ran there), is a WARN that names that node (`refused_by`), its `reason` and `retryable`; the frontdesk does not send the message again (since 0.1.142, FINDINGS A-339; before, it answered a `NOT_TAKEN` or a `<msg>.error` with `unknown_system_msg`) |
| a tap copy (`meta.via_tap`), of any kind, a person's message included | nothing: the AI SDK's runtime takes it to no handler (FINDINGS A-248); it counts in `tap_copies_ignored`, in the `ai runtime metrics` line, and its own line is at debug |

The router delivers `CONFIG_GET` and `CONFIG_SET` only from `SY.admin@motherbee`
(`policy/system.rego` rule (2)); SY.admin sends them for
`POST /hives/{hive}/nodes/SY.frontdesk.gov@motherbee/control/config-get` and `config-set`.

Environment: `RUST_LOG`; `GOV_IDENTITY_TARGET`, `GOV_IDENTITY_FALLBACK_TARGET`,
`GOV_IDENTITY_TIMEOUT_MS` (or the `IDENTITY_*` names); `AI_CONFIG_DIR`,
`AI_DYNAMIC_CONFIG_DIR`, `AI_ROUTER_SOCKET`, `AI_UUID_PERSISTENCE_DIR`, `AI_NODE_VERSION`.

## State on disk

- `/var/lib/fluxbee/state/ai-nodes/SY.frontdesk.gov_<hive>/lancedb/threads/`
  (`LanceDbThreadStateStore::path_for_node`), JSON files only the frontdesk's code writes:
  - `<src_ilk>`: a handoff's case, the name, email, phone and company it gave, until a handoff
    succeeds. An email kept there is only ever registered as a claim;
  - `vouched_email:<src_ilk>`: the email a handoff vouched for, until the case registers;
  - `registration:<person ilk>`: a registration a capability asked for, from its request to its
    ending: the conversation, the question asked and who asked. One that does not read as a
    registration is deleted and taken as none.
- `/var/lib/fluxbee/state/nodes/`: the node UUID.
- Reads `/etc/fluxbee/hive.yaml` and the identity SHM.

## Failure behavior

- **No AI key**: `UNCONFIGURED`. Handoffs still work. A registration a capability asks for cannot
  write its question and ends `never_asked`, so its ED answers the person; an answer to a question
  already asked ends its registration `failed`. A later `VAULT_SECRET_CHANGED` for the key turns
  the model on.
- **Invalid hive.yaml, installation file or `ai` section**: `FAILED_CONFIG` with the reason;
  handoffs still work. An installation file no reader can use is never a fallback to hive.yaml.
- **SY.identity down, restarting or slow**: `ilk_register` retries for a few seconds, never past
  its 8 s deadline (see ILK_REGISTER); if it still fails, a handoff answers `IDENTITY_UNAVAILABLE`
  and its case stays `awaiting_confirmation`: the handoff sent again retries it. In a registration
  a capability asked for: an `ILK_BEGIN_REGISTRATION` that fails ends it `never_asked`; an
  `ilk_register` that still fails ends it `failed`; an `ILK_CANCEL_REGISTRATION` that fails
  leaves the person `registering` with no registration here, and their next message, which the
  router brings, cancels it and is given back. Begin and cancel are sent once.
- **Identity SHM unreadable** (since 0.1.139, FINDINGS A-303): a registration reads it again after
  50 ms, 200 ms and 500 ms. Still unreadable, it sends nothing and answers `IDENTITY_UNAVAILABLE`
  (`identity_shm_unreadable`, `retryable: true`), and a handoff's case stays open: the handoff
  sent again retries it. Up to 0.1.138 it answered the final `TENANT_UNRESOLVED`. A region created
  again empty, before SY.identity writes it, reads the same. A `registration_request` that finds
  it unreadable on every read is dropped with a WARN: whether its sender is a capability of its ED
  is unknown. The usage account reads it once: usage goes to `fallback_root`. A region SY.identity wrote without the case's ILK (its write of it
  failed, or a primary without its database) still answers the final `TENANT_UNRESOLVED` (Case
  tenant rules, not told apart).
- **Handler errors**: each message runs once under the AI runtime
  (`crates/fluxbee_ai_sdk/src/runtime.rs`): up to 47 min per registration's message (a door's
  request or a person's), each model call bounded at 5 min, and 30 s per handoff or `system`
  request. When the handler fails or runs out of time, the sender gets an `ai_runtime_error` or
  `ai_runtime_timeout` error and the message is not run again (it may already have called the
  model or `ILK_REGISTER`); a `system` request gets no answer. The node keeps running.
- **Registrations that keep every worker busy**: the AI runtime runs 4 of a registration's
  messages at once and lets up to 128 more wait, in the order they came; the next is refused
  without running and answered `ai_runtime_busy` (`retryable: true`), on which an IO sends a
  person's message again. A handoff runs as it comes beside them, never behind one, and so does
  every `system` or `admin` request (`NODE_STATUS_GET`, `CONFIG_GET`,
  `CONFIG_SET`, `VAULT_SECRET_CHANGED`): io.api has its answer within the registration's 8 s
  (since 0.1.136, FINDINGS A-257; `runs_without_model`,
  [the AI SDK](../../crates/fluxbee_ai_sdk/README.md#writing-an-ai-node)).
  - Only a handoff the node parses runs that way: a message marked `frontdesk_handoff` whose
    payload does not parse (a field of the wrong type) waits for a worker as a registration's
    message does, and is refused there.
  - Up to 64 run at once, each within 30 s; handoffs (and the `ai_runtime_busy` answers) take at
    most 8 of those places, so SY.identity gets the registrations of at most 8 handoffs at once
    and a burst of them never stops a status or config request. Past its places a message is
    dropped unanswered, and its sender's own timeout reports it: io.api's
    `frontdesk_unavailable` after 10 s, SY.cloud's `FRONTDESK_UNAVAILABLE` after 20 s.
- **An answer over the frame limit** (128 KiB) fails its message alone (since 0.1.142, FINDINGS
  A-294): it is not sent, and the node goes on. A handoff's sender gets the
  error `ai_runtime_reply_too_large` (`retryable: false`) in its place, unless that does not fit
  either (the request's context, which a reply carries, is what is too large); a `system` request
  gets nothing. Before, it stopped the node's process.

## Health

- `systemctl status sy-frontdesk-gov`; `journalctl -u sy-frontdesk-gov`. Lines to look for:
  `frontdesk-gov connected to router`, `AI token resolved from vault → Configured`,
  `frontdesk handoff REGISTERED (ILK_REGISTER complete)`.
- A registration a capability asked for, each line with the person's ILK and never a name or a
  text: INFO `frontdesk: a registration started: the person is asked their name`, `frontdesk: one
  more ED waits for the registration's end`, `frontdesk: a registration ended: registered`,
  `frontdesk: a registration ended: not registered` (with its `reason`), `frontdesk: an ED was
  told its registration's result`; WARN `frontdesk: a registration_request refused: ...` (with
  why), `frontdesk: its question never reached the person: the registration ends as never asked`,
  `frontdesk: an ED could not be told its registration's result`, `frontdesk: a person was
  registering with no registration here: cancelled, and the message given back`.
- The identity SHM (FINDINGS A-303), each with the `ilk_id`: WARN `identity SHM unreadable:
  reading it again` (with `read`, `retry_in_ms` and the `reason`), INFO `identity SHM readable
  again: its answer for the case is taken` (with `reads`), WARN `identity SHM unreadable on every
  read: ...` (with the last `reason`; the answer that may pass follows: `frontdesk handoff: the
  tenant of the case could not be read for now` or, from `ilk_register`, `the tenant of the case
  could not be read for now: ILK_REGISTER not sent`), and WARN `identity SHM unreadable on one
  read: the turn goes on ...` (the usage account).
- Under load (since 0.1.136, FINDINGS A-257), WARN lines, each at once and then at most one every
  10 s with how many since: `ai runtime refused an LLM turn without running it` (every worker busy
  and the queue full, a registration's message; its sender gets `ai_runtime_busy`), `ai runtime dropped a message, neither
  run nor answered` (a handoff or a request past its places), and `ai runtime sent no
  ai_runtime_busy answer to a refused LLM turn`. The `ai runtime metrics` line, every 30 s, counts
  them (`turns_refused`, `direct_dropped`, `busy_answers_dropped`) beside `turns_waiting`,
  `turns_running` and `direct_running`, and `replies_too_large`.
- `NODE_STATUS_GET` says whether the model runs: `HEALTHY`, or `DEGRADED` with
  `missing_secret` or `invalid_ai_config` in `last_error`. Handoffs work in every state. `CONFIG_GET`
  (through SY.admin's `node_control_config_get`) shows the same state and reason.
- Since 0.1.142 (FINDINGS A-290) it also says whether the AI runtime keeps up:
  `extensions.ai_runtime` has its `state` (`serving`, or `saturated` while it turned work away in
  the last 30 s: a turn refused `ai_runtime_busy`, a handoff or a request dropped past its places,
  a busy answer not sent), `last_turned_away_ms_ago`, the workers busy of 4, the turns waiting of
  128, the direct lane's tasks of 64, and the counts since it started. While `saturated`, a
  `CONFIGURED` frontdesk reports `DEGRADED` with `last_error` `ai_runtime_saturated`, and `HEALTHY`
  again 30 s after the last one; one without its key keeps `missing_secret`. Before 0.1.142 a
  saturated frontdesk read `HEALTHY`.

## Links

- [SY.admin](sy-admin.md): the control-plane routes that reach it.
- [SY.orchestrator](sy-orchestrator.md): starts it; writes `government.identity_frontdesk` on workers.
- [SY.vault](sy-vault.md): where its AI key lives.
- [SY.identity](sy-identity.md): `ILK_REGISTER`, `ILK_BEGIN_REGISTRATION`, `ILK_CANCEL_REGISTRATION`,
  temporary ILKs, merges.
- [Registration asked by a capability](../registration-by-capability-v1.md): the circuit a
  `registration_request` is part of, and the decisions behind it.
- [Control-path hardening](../control-path-hardening-v1.md) §7: vouched and claimed emails (A-42).
- [The router](rt-gateway.md): the forced route to the frontdesk.
- [ILK and tenant model](../ilk-tenant-model-v1.md): temporary ILKs, tenants as cost centers.
- [Frontdesk spec](../ai-frontdesk-gov-spec.md): the design.
- [SY.cloud API](../io-cloud-api.md): `register_human`.
- [Router stream](../router-stream-v1.md): usage records (§7).
- `nodes/gov/ai-frontdesk-gov/README.md`: the node's README.
