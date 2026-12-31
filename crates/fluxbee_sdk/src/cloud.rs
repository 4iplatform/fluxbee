//! Canonical Fluxbee Cloud relay vocabulary — the SINGLE source shared by SY.admin (the
//! `SY.cloud@motherbee` row of its mesh allowlist, `authorize_mesh_caller`) and SY.cloud (the `op → admin action` translation),
//! so the two can never drift. SY.cloud lives in its own crate (nodes/sy/cloud), so this crate
//! (`fluxbee_sdk`, a dependency of both) is the only place both can import. See EDGE-06:
//! advertised == enforced.
//!
//! **Two categories of Cloud op** (docs/io-cloud-api.md §5): RELAY ops (`CLOUD_OP_ACTIONS`, relayed to
//! `SY.admin`) and SY.cloud-local ops (`CLOUD_LOCAL_OPS`, handled by SY.cloud itself — they NEVER
//! touch `SY.admin`, e.g. `register_human` provisions the ilk + hands off to the frontdesk).
//! `cloud_action_catalog()` is the discoverable surface (relay + local, with help) that SY.cloud's
//! `list_cloud_actions` op returns to Cloud.

use serde_json::{json, Value};

/// Fluxbee Cloud's door on an installation: the SY service SY.cloud on the motherbee
/// (docs/io-to-sy-v1.md). The services that admit it by name (SY.identity, the frontdesk, the AI
/// runtime's handoff lane) compare a router-stamped sender with this one name.
pub const CLOUD_DOOR_NODE: &str = "SY.cloud@motherbee";

/// Whether the router-stamped `sender` is Fluxbee Cloud's door, [`CLOUD_DOOR_NODE`].
pub fn is_cloud_door_node(sender: &str) -> bool {
    sender.trim() == CLOUD_DOOR_NODE
}

/// The type of the door's channel, the ICH `publish_cloud_endpoint` opens on an edge, which
/// [`CLOUD_DOOR_NODE`] registers on its own system ILK. No person's identifier has this type: a
/// Fluxbee Cloud account's email is an `email` identifier in the installation's scope
/// (docs/ich-and-identifiers-v1.md §3, §5).
pub const CLOUD_DOOR_CHANNEL_TYPE: &str = "cloud";

/// What names the door's channel outside. With its type it is the seed of the door's ICH id
/// (`crate::identity::stable_ich_id`), the same for SY.cloud, which registers the channel, and for
/// SY.admin, which finds it. The channel itself holds no address.
pub const CLOUD_DOOR_NAME: &str = "door";

/// Cloud op → admin action mapping. SY.cloud accepts these ops and relays each as the mapped admin
/// action; SY.admin authorizes ONLY the mapped actions over the SY.cloud relay. Adding a Cloud
/// capability = add one row here (plus the op's param-translation in SY.cloud and, if the action is
/// new, the admin handler) — nowhere else.
pub const CLOUD_OP_ACTIONS: &[(&str, &str)] = &[
    ("create_tenant", "create_tenant"),
    ("put_token", "vault_put"),
    ("provision_node", "run_node"),
    // Full identity read (all `identification` PII, its channels, its identifiers and its tenant) —
    // relayed to SY.admin's
    // `get_ilk`. The FAST existence/subset reads live in CLOUD_LOCAL_OPS (SY.cloud reads the identity
    // SHM directly, no round-trip); this is the "give me everything" path that pays for the DB read.
    ("get_ilk_details", "get_ilk"),
    // Lifecycle (operator decision 2026-09-28): Cloud may MARK deleted and RESTORE -- reversible --
    // but never purge (purge_ilk / purge_tenant stay operator-only, outside this allowlist).
    // SY.cloud always scopes them to the tenant Cloud claims.
    ("delete_ilk", "delete_ilk"),
    ("restore_ilk", "restore_ilk"),
    ("delete_tenant", "delete_tenant"),
    ("restore_tenant", "restore_tenant"),
    // The tenant's credentials (2026-10-13): list them (metadata only, never the value), delete
    // one, and edit the tenant's own name and domain. Always the tenant Cloud claims.
    ("list_tokens", "vault_list"),
    ("delete_token", "vault_delete"),
    ("update_tenant", "update_tenant"),
    // A tenant is a cost center (docs/ilk-tenant-model-v1.md): Cloud charges a person to another
    // one (an account from anywhere, a temporary only out of a deleted tenant).
    ("set_ilk_tenant", "set_ilk_tenant"),
    // Which of the tenant's nodes use a credential (stage 2, §2.2), without rewriting its value.
    ("assign_token", "vault_assign"),
    // Stage 4 (§2.4): the whole tenant record and every tenant but the genesis one, through the
    // admin (identity's store holds what the SHM does not: settings, sponsor, the deleted mark).
    ("get_tenant", "get_tenant"),
    ("list_tenants", "list_tenants"),
    // The tenant's nodes on every hive, and one node's status.
    ("list_nodes", "list_tenant_nodes"),
    ("get_node_status", "get_node_status"),
    // The lifecycle of the IO nodes Cloud launched, and only those (SY.admin stamps the
    // requirement; the hive that holds the node checks it): a stop lasts, a delete is the teardown.
    ("start_node", "start_node"),
    ("stop_node", "kill_node"),
    ("delete_node", "kill_node"),
    // The tenant's LLM usage, one record per model call (docs/router-stream-v1.md §7.6): a read,
    // always of the tenant Cloud claims, never every tenant's nor the root tenant's.
    ("get_usage", "get_llm_usage"),
    ("get_usage_limit", "get_usage_limit"),
    ("set_usage_limit", "set_usage_limit"),
    ("reset_usage", "reset_usage"),
    ("remove_usage_limit", "remove_usage_limit"),
    // SY.web's exposures (docs/io-web-v2-stage-2-1.md §5.3): web hosts of the installation, never
    // a tenant's, so SY.cloud refuses an envelope tenant_id; SY.admin's handlers take them from
    // SY.cloud@motherbee alone (`MeshAccess::Cloud`).
    ("publish_exposure", "publish_exposure"),
    ("enable_exposure", "enable_exposure"),
    ("disable_exposure", "disable_exposure"),
    ("unpublish_exposure", "unpublish_exposure"),
    ("issue_exposure_link", "issue_exposure_link"),
    ("list_exposures", "list_exposures"),
    // SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2): a Digital Executive's birth and
    // end, and their reads. Each relays to the SY.admin action of its own name, always for the
    // tenant Cloud claims, which SY.admin carries to SY.deploy as the caller's (`_caller.tenant_id`):
    // SY.deploy answers NOT_FOUND for another tenant's and lists only that one. Each takes the
    // params `CLOUD_DEPLOY_OP_PARAMS` names. An upgrade and a going back move one deployment of the
    // tenant in place (docs/deployment-versions-v1.md §3.8).
    ("cd_deploy", "cd_deploy"),
    ("cd_upgrade", "cd_upgrade"),
    ("cd_rollback", "cd_rollback"),
    ("cd_get", "cd_get"),
    ("cd_list", "cd_list"),
    ("cd_remove", "cd_remove"),
    ("cd_catalog", "cd_catalog"),
    ("cd_tree", "cd_tree"),
    // An ED's settings (docs/digital-executive-v1-cloud-asks.md §1.4): its zone, country, region
    // and default language, never who it is. It relays to the settings mode of
    // `set_person_document`, which SY.admin takes from SY.cloud for a virtual person of the tenant
    // Cloud claims alone, never the whole document (`enforce_cloud_relay_content`).
    ("set_ed_settings", "set_person_document"),
    // The installation's hives (docs/io-cloud-api.md §5.10): which there are, what each is and
    // whether it runs now, never how to reach one. Like an exposure, the installation's: SY.cloud
    // refuses an envelope tenant_id.
    ("list_hives", "list_hives"),
    // The tenant's legal entity, and a person's own data (docs/digital-executive-v1-layer-3.md §9,
    // §14 "Step 1's contract"): Cloud is the only writer of the legal entity, which the operator
    // and Archi only read. Each relays to the SY.admin action of its own name, always for the
    // tenant Cloud claims, which SY.admin passes on to SY.identity; the writes SY.admin takes from
    // SY.cloud@motherbee alone (`MeshAccess::Cloud`).
    ("set_legal_entity", "set_legal_entity"),
    ("set_position", "set_position"),
    ("remove_position", "remove_position"),
    ("get_legal_entity", "get_legal_entity"),
    ("update_person", "update_person"),
];

/// The params each of SY.deploy's orders takes from Fluxbee Cloud (docs/digital-executive-v1-stage-2.md
/// §2), besides the tenant, which travels at the envelope root (docs/io-cloud-api.md §3, rule 3).
/// One list for both sides: SY.cloud refuses any other param, and SY.admin admits from SY.cloud's
/// relay these and `tenant_id`, nothing else (`enforce_cloud_relay_content`).
pub const CLOUD_DEPLOY_OP_PARAMS: &[(&str, &[&str])] = &[
    // An ED is born with its email and no connection; each connection is an order of its own
    // into the ED's grouping (docs/digital-executive-v1.md §61).
    (
        "cd_deploy",
        &["request_key", "source", "grouping", "blanks", "hive"],
    ),
    // One deployment moved to a version in place, or back to one of its last three
    // (docs/deployment-versions-v1.md D4, D5).
    (
        "cd_upgrade",
        &["deployment_id", "version", "blanks", "request_key"],
    ),
    ("cd_rollback", &["deployment_id", "to", "request_key"]),
    ("cd_get", &["deployment_id"]),
    // `limit` and `cursor` page the list, as SY.deploy's `REPLY_TOO_LARGE` asks (FINDINGS A-391).
    (
        "cd_list",
        &[
            "grouping_kind",
            "grouping_id",
            "limit",
            "cursor",
            "node_status",
        ],
    ),
    ("cd_remove", &["deployment_id", "grouping_id"]),
    // Two optional filters (docs/digital-executive-v1-stage-3.md §4, §7): a package's kind, and
    // one ED, for the capabilities offered to it.
    ("cd_catalog", &["kind", "grouping_id"]),
    ("cd_tree", &["node_status"]),
];

/// The params a deploy order (`cd_*`) takes from Fluxbee Cloud, or `None` for any other op.
pub fn cloud_deploy_op_params(op: &str) -> Option<&'static [&'static str]> {
    CLOUD_DEPLOY_OP_PARAMS
        .iter()
        .find(|(deploy_op, _)| *deploy_op == op)
        .map(|(_, params)| *params)
}

/// The admin actions SY.cloud may relay over the mesh — the security allowlist SY.admin enforces for
/// `SY.cloud@motherbee` (`authorize_mesh_caller`). Kept as a `&[&str]` const for ergonomic `.contains()` at the gate; a
/// unit test pins it to be exactly the dedup range of [`CLOUD_OP_ACTIONS`], so the two SDK constants
/// (and therefore SY.admin's enforcement and SY.cloud's translation) can never diverge.
pub const CLOUD_EXPOSED_ACTIONS: &[&str] = &[
    "create_tenant",
    "vault_put",
    "run_node",
    "get_ilk",
    "delete_ilk",
    "restore_ilk",
    "delete_tenant",
    "restore_tenant",
    "vault_list",
    "vault_delete",
    "update_tenant",
    "set_ilk_tenant",
    "vault_assign",
    "get_tenant",
    "list_tenants",
    "list_tenant_nodes",
    "get_node_status",
    "start_node",
    "kill_node",
    "get_llm_usage",
    "get_usage_limit",
    "set_usage_limit",
    "reset_usage",
    "remove_usage_limit",
    "publish_exposure",
    "enable_exposure",
    "disable_exposure",
    "unpublish_exposure",
    "issue_exposure_link",
    "list_exposures",
    "cd_deploy",
    "cd_upgrade",
    "cd_rollback",
    "cd_get",
    "cd_list",
    "cd_remove",
    "cd_catalog",
    "cd_tree",
    "set_person_document",
    "list_hives",
    "set_legal_entity",
    "set_position",
    "remove_position",
    "get_legal_entity",
    "update_person",
];

/// The [`CLOUD_EXPOSED_ACTIONS`] set computed from [`CLOUD_OP_ACTIONS`] (deduped, first-seen order).
pub fn cloud_exposed_actions() -> Vec<&'static str> {
    let mut actions: Vec<&'static str> = Vec::new();
    for (_, action) in CLOUD_OP_ACTIONS {
        if !actions.contains(action) {
            actions.push(action);
        }
    }
    actions
}

/// The admin action a Cloud `op` maps to, or `None` if the op is not exposed.
pub fn admin_action_for_cloud_op(op: &str) -> Option<&'static str> {
    CLOUD_OP_ACTIONS
        .iter()
        .find(|(cloud_op, _)| *cloud_op == op)
        .map(|(_, action)| *action)
}

/// Cloud ops SY.cloud handles LOCALLY — it does the work itself instead of relaying to `SY.admin`.
/// Kept SEPARATE from `CLOUD_OP_ACTIONS` (the admin-relay allowlist SY.admin
/// enforces) so a local op can NEVER leak into the relay gate: local ops never send an ADMIN_COMMAND.
/// - `register_human`: provisions a temporary human ilk (`ILK_PROVISION`, which SY.identity takes
///   from IO.* nodes and SY.cloud alone) and hands the frontdesk_handoff to `SY.frontdesk.gov` —
///   admin can do neither the provision nor the register.
/// - `list_cloud_actions`: SY.cloud answers Cloud's discovery query from `cloud_action_catalog()`.
pub const CLOUD_LOCAL_OPS: &[&str] = &[
    "register_human",
    "list_cloud_actions",
    // FAST identity reads served straight from the local identity SHM (SY.cloud co-resides with
    // SY.identity on motherbee) — NO mesh round-trip, the io.api read pattern. They return the SHM
    // subset (identity + tenant + status + name); the full `identification` PII lives behind the
    // `get_ilk_details` relay. (`get_tenant` moved to the admin in stage 4: the whole record.)
    "get_ilk",
    "list_ilks",
];

/// Whether `op` is a SY.cloud-local op (dispatched by SY.cloud itself, not relayed to admin).
pub fn is_cloud_local_op(op: &str) -> bool {
    CLOUD_LOCAL_OPS.contains(&op)
}

/// The discoverable Cloud action catalog — both categories (relay + local) with a one-line `summary`
/// so Fluxbee Cloud can DISCOVER what SY.cloud offers and how to use it (returned by the
/// `list_cloud_actions` op). Single source; the detailed contract lives in `docs/io-cloud-api.md`.
pub fn cloud_action_catalog() -> Value {
    json!([
        { "op": "create_tenant", "category": "relay",
          "summary": "Create (or find: idempotent by domain, then by name) a tenant. No envelope tenant_id: the tenant does not exist yet. params.name required, params.domain recommended (the dedup key)." },
        { "op": "update_tenant", "category": "relay",
          "summary": "Edit YOUR tenant (the envelope tenant_id), any of: params.name, params.domain (\"\" or null clears it), params.status (active or suspended: a suspended tenant gets no credentials and starts no node; active again, everything resumes), params.settings (an object), params.sponsor_tenant_id (another tenant, or null). A name or domain another tenant holds answers TENANT_NAME_TAKEN / TENANT_DOMAIN_TAKEN. Never the genesis tenant. Returns {status, tenant_id, sponsor_tenant_id}; get_tenant reads it again." },
        { "op": "get_tenant", "category": "relay",
          "summary": "The whole record of YOUR tenant (the envelope tenant_id): tenant {name, domain, status, settings, sponsor_tenant_id, deleted_at_ms}, its sponsor, children, ilk_count, people_count (people charged to it) and node_count (node identities charged to it)." },
        { "op": "list_tenants", "category": "relay",
          "summary": "Every tenant but the genesis one, deleted ones included (deleted_at_ms set, so you can restore them): tenant_id, name, domain, status, settings, sponsor_tenant_id, ilk_count, people_count, node_count. No envelope tenant_id." },
        { "op": "list_nodes", "category": "relay",
          "summary": "The nodes charged to YOUR tenant (the envelope tenant_id) on every hive: node_name, hive, runtime {name, version}, lifecycle_state (RUNNING, STARTING, STOPPED, FAILED, or UNKNOWN while the hive cannot tell: its systemd did not answer for the node, so read it again; never a STOPPED the hive did not see), health_state, identity {ilk_id, tenant_id} (the ilk_id is what list_tokens shows in assigned_ilks), launched_by (cloud for yours) and relaunch_on_boot (false once stopped). A hive that does not answer is listed in unreachable_hives. Health is what each node reports: an older IO node may answer UNKNOWN." },
        { "op": "get_node_status", "category": "relay",
          "summary": "The status of one node of YOUR tenant: the envelope tenant_id + params.node_name (IO.*@hive). The same view as list_nodes, its lifecycle_state included (UNKNOWN while the hive cannot tell: read it again). A node of another tenant answers NODE_NOT_FOUND." },
        { "op": "start_node", "category": "relay",
          "summary": "Start one IO node YOU launched (provision_node) in YOUR tenant: the envelope tenant_id + params.node_name. Any other node answers NODE_NOT_FOUND. Refused with TENANT_NOT_ACTIVE while the tenant is pending or suspended. Already running answers state already_running. SERVICE_FAILED: the hive's systemd did not answer and nothing was started; send it again." },
        { "op": "stop_node", "category": "relay",
          "summary": "Stop one IO node YOU launched in YOUR tenant: the envelope tenant_id + params.node_name. It stays stopped, kept with its config and identity, until start_node. Any other node answers NODE_NOT_FOUND. SERVICE_FAILED: the hive's systemd did not answer and nothing was stopped; send it again." },
        { "op": "delete_node", "category": "relay",
          "summary": "Delete one IO node YOU launched in YOUR tenant: the envelope tenant_id + params.node_name. It stops, and its timers, the credentials it owns and its identity go; credentials only assigned to it stay (they are the tenant's), and the name is free again. Final. Any other node answers NODE_NOT_FOUND. SERVICE_FAILED: the hive's systemd did not answer and nothing was removed; send it again." },
        { "op": "put_token", "category": "relay",
          "summary": "Store a credential for YOUR tenant (the envelope tenant_id, who pays for its use) + params.key ([a-z0-9:_-], one namespace for the whole hive: a key another tenant holds answers KEY_TAKEN) + params.value + params.resource_type. Who uses it: one IO.* node that owns it (params.owner_node), the nodes it is assigned to (params.nodes: node names or ILK ids, each charged to your tenant), or, with neither, every node of your tenant (a general credential). Storing the same value again changes nothing: change the nodes with assign_token. A key reserved for a connection's IO (has_value false) takes its first value from a put_token of its resource_type, its node kept; another type answers RESOURCE_TYPE_MISMATCH. Infrastructure keys are refused." },
        { "op": "assign_token", "category": "relay",
          "summary": "Replace the nodes one credential of YOUR tenant is assigned to, without touching its value: the envelope tenant_id + params.key + params.nodes (node names or ILK ids, each charged to your tenant; [] leaves it unassigned, so with no owner it is general again). Every node that had it or has it now reloads it. A key that does not exist or belongs to another tenant answers KEY_NOT_FOUND." },
        { "op": "list_tokens", "category": "relay",
          "summary": "List YOUR tenant's credentials: key, metadata (with its owner ilk and assigned_ilks, the nodes that use it; neither = general), version, has_value (false for a key reserved for a connection's IO, until a put_token gives it its value), access_count and last_accessed_at, never the value. Needs the envelope tenant_id; optional params.resource_type, params.prefix, params.limit (default 200, max 1000)." },
        { "op": "delete_token", "category": "relay",
          "summary": "Delete one credential of YOUR tenant. Needs the envelope tenant_id + params.key. A key that does not exist or belongs to another tenant answers KEY_NOT_FOUND; infrastructure keys are refused." },
        { "op": "provision_node", "category": "relay",
          "summary": "Spawn an IO.* node in YOUR tenant. Needs the envelope tenant_id + params.node_name (IO.*) + params.runtime. A tenant that is not active (pending, suspended) starts no node: TENANT_NOT_ACTIVE. SERVICE_FAILED: the hive's systemd did not answer and nothing was launched, nothing of the node stays; send it again. NOT idempotent." },
        { "op": "register_human", "category": "local",
          "summary": "Register a person's Fluxbee Cloud account, charged to YOUR tenant (the envelope tenant_id). params = a frontdesk_handoff {type:'frontdesk_handoff', schema_version:1, operation:'complete_registration', subject:{display_name,email,phone?,company_name?,attributes?}}. One email is one account: an email that already has one answers existing:true with its ilk_id and tenant, and nothing is created (charging it elsewhere is set_ilk_tenant). Otherwise SY.cloud provisions the person and hands it to SY.frontdesk.gov; returns the frontdesk verdict + ilk_id." },
        { "op": "set_ilk_tenant", "category": "relay",
          "summary": "Charge a person (params.ilk_id) to YOUR tenant (the envelope tenant_id): a tenant is a cost center, so this grants and revokes nothing, and the person's identifiers (their emails, their phones) keep their scope. An account moves from anywhere; a contact that never registered only out of a deleted tenant (INVALID_TENANT_TRANSITION otherwise). The target must be active, never the root tenant. DUPLICATE_EMAIL when another person there holds the same email. Each change is recorded." },
        { "op": "list_cloud_actions", "category": "local",
          "summary": "Return this catalog (the actions SY.cloud offers: relay + local) so Cloud can discover its surface." },
        { "op": "get_ilk", "category": "local",
          "summary": "FAST existence+subset read from the identity SHM (no round-trip). Selector: params.ilk_id (ilk:<uuid>) OR params.email (the account's email, ASCII case-insensitive). By id: any ilk, whatever tenant it is charged to. By email: the one ILK that holds it for the whole installation, whatever tenant it is charged to, a Digital Executive (ask before you send a signup's proof code, and send none to an ED) or the Fluxbee Cloud account, else nothing; an email only a tenant knows someone by (a contact who wrote in, a person's other email) names no account -> {exists, ilk?}, one identity at most (a tenant_id at the envelope is checked and changes nothing). Subset = {ilk_id, ilk_type, registration_status, tenant_id (the tenant it is charged to), display_name, pending_signup (true for a signup nobody finished; the next register_human of that email takes it over), virtual (true for an ED, false for anyone else)}. For the full identification, its channels and its identifiers use get_ilk_details." },
        { "op": "list_ilks", "category": "local",
          "summary": "List the ilks charged to YOUR tenant (the envelope tenant_id) from the identity SHM (subset each). Returns {tenant_id, count, ilks:[{ilk_id, ilk_type, registration_status, tenant_id, display_name, pending_signup, virtual}]} (virtual: true for an ED)." },
        { "op": "get_ilk_details", "category": "relay",
          "summary": "FULL identity read of one ilk — relayed to SY.admin: all identification PII, the tenant it is charged to, and two lists that never mix: channels, the physical channels a node connects for it, each {ich_id, channel_type, node, enabled} and never an address; and identifiers, what it is known by outside (a person's emails and phones among them), each {type, identifier, scope (installation, or a tenant's id), source (registration, io or edit), written_by, written_at_ms}. params.ilk_id (ilk:<uuid>) OR params.email (the account). Not tenant-filtered. One that does not exist answers NOT_FOUND. Slower than get_ilk (a DB read); use it when you need everything." },
        { "op": "delete_ilk", "category": "relay",
          "summary": "Mark one person's account deleted (reversible: hidden, its identifiers, its email among them, stay reserved until the operator purges it). params.ilk_id. People only: another type answers ILK_TYPE_MISMATCH (node identities are the orchestrator's). Not tenant-scoped. Idempotent." },
        { "op": "restore_ilk", "category": "relay",
          "summary": "Undo delete_ilk for one person. params.ilk_id. People only. Also while the tenant they are charged to is deleted: they come back charged to it, and set_ilk_tenant moves them." },
        { "op": "delete_tenant", "category": "relay",
          "summary": "Disable YOUR tenant (the envelope tenant_id): it is marked deleted, reversibly, and its name/domain stay reserved. No person is marked: the people charged to it stay usable and set_ilk_tenant charges them elsewhere. Answers people_charged. Refused while node identities live in it (kill them first) or while it sponsors tenants." },
        { "op": "restore_tenant", "category": "relay",
          "summary": "Undo delete_tenant for YOUR tenant: it comes back as it was." },
        { "op": "get_usage", "category": "relay",
          "summary": "Read YOUR tenant's LLM usage (the envelope tenant_id), one record per model call: a period (params.from + params.to, RFC 3339, at most 92 days) grouped by params.group_by (day, model or node) or record by record, or params.since for the records stored after a cursor, to sync as they arrive (they arrive late: a period is final only later). The answer's next is params.after for the next page or params.since for the next sync; params.limit 1 to 1000. Never another tenant's records, nor the root tenant's." },
        { "op": "get_usage_limit", "category": "relay",
          "summary": "Read the token limit, accumulated usage, available tokens and blocked state of YOUR tenant (the envelope tenant_id). Takes no params. A null limit means unlimited." },
        { "op": "set_usage_limit", "category": "relay",
          "summary": "Set the token limit of YOUR tenant (the envelope tenant_id) to params.limit_tokens, a nonnegative integer. Keeps accumulated usage. Supply a unique params.operation_id and reuse it for retries of this change." },
        { "op": "reset_usage", "category": "relay",
          "summary": "Top up YOUR tenant (the envelope tenant_id) by params.tokens, a positive integer. Accumulated usage and history stay intact. Use one unique params.operation_id per top-up and reuse it on retries so the credit is added only once." },
        { "op": "remove_usage_limit", "category": "relay",
          "summary": "Remove the token limit of YOUR tenant (the envelope tenant_id). Keeps accumulated usage. Supply a unique params.operation_id and reuse it for retries of this change." },
        { "op": "publish_exposure", "category": "relay",
          "summary": "Publish a web host of the hive, <label>.<hive public host>, that leads to one fixed upstream. No envelope tenant_id: an exposure is the installation's (one is refused). params.label (lowercase ASCII letters, digits and hyphens, 1 to 63, starting and ending with a letter or a digit, never '--' as its 3rd and 4th characters; taken as given, never lowered) + params.upstream: {kind: archi}, {kind: hive, hive, port} (a worker, by its hive id) or {kind: address, address, port} (a private IP literal); Fluxbee's own ports are refused. Returns {exposure: the view, created}: the same label and upstream again answers created false; another upstream EXPOSURE_EXISTS; EXPOSURE_LIMIT at 16; NO_MAIN_HOST is the operator's; BUSY and RECORD_FAILED: send it again. A new exposure is closed: read list_exposures until its certificate.state is covered before you let anyone in." },
        { "op": "enable_exposure", "category": "relay",
          "summary": "Open an exposure until enabled_until. No envelope tenant_id. params.exposure_id (exp:<uuid>) + params.duration_s (60 to 28800). Each enable is a new enablement with a new secret that never leaves the hive; one before enabled_until renews it (renewed true), with no gap. At most two stay live: renew once, well before the end, and send it again only after ADMIN_UNAVAILABLE. Returns {exposure: the view (state enabled, enabled_until, io_web.state acknowledged or pending), renewed}. VAULT_UNAVAILABLE, RECORD_FAILED and BUSY: nothing changed, send it again; EXPOSURE_NOT_FOUND." },
        { "op": "issue_exposure_link", "category": "relay",
          "summary": "A one-time link into an enabled exposure, from its newest enablement. No envelope tenant_id. params.exposure_id. Returns {exposure_id, url, expires_at (RFC 3339), link_id}: open url once, top-level, in Cloud's own tab, within about 120 s; never fetch, log or store it (log link_id). EXPOSURE_CLOSED: enable it first; IO_WEB_UNAVAILABLE: send it again shortly; EXPOSURE_NOT_FOUND. Never BUSY." },
        { "op": "disable_exposure", "category": "relay",
          "summary": "Close an exposure: every link and session of it stops working, and it stays published (enable it again at will). No envelope tenant_id. params.exposure_id. Returns {exposure, was_enabled, persisted}: a closed one answers was_enabled false; persisted false means it took effect and the hive records it again every minute. BUSY and RECORD_FAILED: send it again; EXPOSURE_NOT_FOUND." },
        { "op": "unpublish_exposure", "category": "relay",
          "summary": "Remove an exposure: it closes and its host answers 404; its label can be published again, as a new exposure. No envelope tenant_id. params.exposure_id. Returns {exposure_id, host, removed, route, io_web, persisted}. EXPOSURE_NOT_FOUND: no such exposure (after an unpublish sent again, done). BUSY and RECORD_FAILED: send it again." },
        { "op": "list_exposures", "category": "relay",
          "summary": "Every published exposure, the closed ones included: {exposures: [view], count, max: 16}. Each view: exposure_id, label, host, url, upstream, state (closed, or enabled with enabled_until), published_at, certificate.state (covered, pending, waiting_dns, failed, held, off), route.state (acknowledged, pending, no_edge) and io_web.state (acknowledged, pending: SY.web's). No envelope tenant_id, no params. Never BUSY." },
        { "op": "cd_deploy", "category": "relay",
          "summary": "Deploy a source into a grouping of YOUR tenant (the envelope tenant_id): a new Digital Executive is an executive package (plain-ed) into params.grouping {kind: ed}, always born with its system mailbox on Fluxbee's mail server: its blank mailbox_name is the name YOU choose (pepita gives pepita@<the installation's mail domain>, taken as given: 1 to 64 of a-z, 0-9, '.', '_' and '-'), and the answer's email names the address. The address is the ED's alone: another deployment's answers ADDRESS_TAKEN at once; one the mail server holds fails the accepted deployment at its first step with nothing made (cd_get's failure MAILBOX_TAKEN: order again with another name and request_key); one another identity holds fails it at the step that makes its person (ADDRESS_TAKEN, or ILK_DELETED while a deleted identity keeps it). An installation with no mail server answers MAILBOX_NOT_CONFIGURED. The ED reads and sends that mailbox through an IO of its own, born with it. Each connection (an email connection is a customer's own mailbox, with its own address, never the ED's system mailbox, ADDRESS_TAKEN otherwise; an ED holds as many as it has, each its own IO), and each capability, is an order of its own into the ED's grouping {kind: ed, id}. cd_remove deletes the ED's system mailbox with its mail. params.request_key (your id for this deployment, at most 64 characters of [A-Za-z0-9._:-]: the same key gives back the same deployment, other content answers REQUEST_KEY_REUSED), params.source {id, version} (without a version, the newest), params.grouping {kind, id} (no id: a new one), params.blanks (exactly the source's, as cd_catalog lists them), params.hive (optional). No secret travels: a credential is the key of one you stored with put_token. Answers at once {accepted: true, deployment_id, grouping, state: deploying}: read cd_get until active or failed. A failed one stays failed with its step and code: cd_deploy again with the same request_key resumes it, cd_remove ends it. A connection's own credential may come after its order: its key is reserved for its IO (list_tokens' has_value false), which waits for it (waiting_credential) and connects once your put_token gives it its value. A connection's run records the first state its IO says (cd_get's connection_check) and goes active whatever it says: connected, waiting_credential, auth_failed (put_token the right one), untrusted_certificate (cd_upgrade with its fingerprint in tls_fingerprint) or unreachable (it keeps trying). SOURCE_NOT_FOUND, BLANK_INVALID, AI_KEY_MISSING, CREDENTIAL_MISSING (a key the blanks name not in your vault with a value, but a connection's own credential), CREDENTIAL_IN_USE (a credential key another deployment of your tenant holds, or one key twice), RESOURCE_TYPE_MISMATCH (a connection's credential key you hold of another resource_type), ADDRESS_TAKEN (also an address another of the ED's mailboxes gives the same node name: its characters a node name does not take turn into '-'), REQUEST_KEY_REUSED: change the request. MAILBOX_NOT_CONFIGURED: this installation names no mail server, not retryable. RUNTIME_NOT_AVAILABLE (a package's runtime this installation does not hold): not retryable. HIVE_UNAVAILABLE, BUSY and DEPLOY_UNAVAILABLE (retryable): send it again with the same request_key." },
        { "op": "cd_upgrade", "category": "relay",
          "summary": "Upgrade one deployment of YOUR tenant (the envelope tenant_id) in place: params.deployment_id, params.version (one cd_catalog offers it, or the one it runs, to change its blanks alone), params.blanks (optional: only the ones that change; a blank not sent keeps its value, a blank the version adds must be sent; none that goes into an ED's person, its names, email and settings, which set_ed_settings and identity hold, and never a connection's address: a new address is a new connection), params.request_key (your id for this order, unique in your tenant across your orders: the same key and content again is the same order). The same deployment, its nodes and their identities: each node takes its new config, a node the version adds is launched, one it drops retired; a connection is checked again (cd_get's connection_check). Answers at once {accepted: true, deployment_id, state: upgrading, current, target}: read cd_get until active on a new version (its versions, current), or failed with the version it ran still current: the same order again resumes it, and an upgrade to the version it runs, no blank changed, leaves it on that content (a new version). SOURCE_NOT_FOUND (a version not offered), BLANK_INVALID, CREDENTIAL_MISSING, CREDENTIAL_IN_USE, RESOURCE_TYPE_MISMATCH, AI_KEY_MISSING, REQUEST_KEY_REUSED, INVALID_REQUEST (it changes nothing, it would change a node's name or runtime, or the deployment is not active nor failed by an upgrade or a going back): change the request. RUNTIME_NOT_AVAILABLE: not retryable. HIVE_UNAVAILABLE, BUSY (another run of its ED under way) and DEPLOY_UNAVAILABLE (retryable): send it again with the same request_key." },
        { "op": "cd_rollback", "category": "relay",
          "summary": "Take one deployment of YOUR tenant (the envelope tenant_id) back, in place, to one of its last three versions: params.deployment_id, params.to (optional: a version's number, one of cd_get's rollback_to, none with the content it runs; the previous one without it), params.request_key (your id for this order, unique in your tenant across your orders). A new version with that one's package and blanks, whatever the catalog says of it: when it is withdrawn or no longer offered, the answer's warning says so. Answers at once {accepted: true, deployment_id, state: upgrading, current, target}: read cd_get until active, or failed with the version it ran still current. CREDENTIAL_MISSING (a key that version names is no longer in your vault with a value, but a connection's own credential: nothing moved), INVALID_REQUEST (no such version among the last three, the one it runs, or one with the content it runs), REQUEST_KEY_REUSED: change the request. HIVE_UNAVAILABLE, BUSY and DEPLOY_UNAVAILABLE (retryable): send it again with the same request_key." },
        { "op": "cd_get", "category": "relay",
          "summary": "One deployment of YOUR tenant (the envelope tenant_id): params.deployment_id. Its state (deploying, active, upgrading, failed, removing, removed), grouping, source and version, and its nodes with their status; its versions (each with its number, hash, package, blanks and how it came: deploy, upgrade or rollback), current (the version it runs), target (the version a run under way, or one that failed, goes to) and rollback_to (the versions cd_rollback takes); a failed one names its operation, step, code and detail; a connection's names connection {family, address} and connection_check {state, detail?, fingerprint?, subject?, issuer?, at_ms}, what its last run's check read (its IO's status says the state now). One of another tenant answers NOT_FOUND. DEPLOY_UNAVAILABLE (retryable): read it again." },
        { "op": "cd_list", "category": "relay",
          "summary": "YOUR tenant's deployments (the envelope tenant_id), the newest first, optionally of one grouping kind (params.grouping_kind, ed) or one grouping (params.grouping_id). Never another tenant's. Set params.node_status to false to skip reading and returning each node's live status (default true). Each deployment keeps its state. Paged: params.limit (1 to 200; 100 without it) and params.cursor (the next_cursor of the page before, with the same filters); while more follow, the answer names next_cursor. A cursor that is no deployment of that list answers INVALID_REQUEST; a page too large for one frame, REPLY_TOO_LARGE: a smaller limit. DEPLOY_UNAVAILABLE (retryable): read it again." },
        { "op": "cd_remove", "category": "relay",
          "summary": "Remove one deployment of YOUR tenant (the envelope tenant_id), params.deployment_id, or a whole grouping, an ED, params.grouping_id: exactly one of the two. Answers at once {accepted: true, ...}: read cd_get until removed. An ED's nodes are retired, their identities kept and marked, and the ED is marked; its credentials stay, for you to delete (delete_token). The founding deployment alone, while its grouping has others, answers DEPLOYMENT_NOT_REMOVABLE. One of another tenant answers NOT_FOUND. BUSY and DEPLOY_UNAVAILABLE (retryable): send it again." },
        { "op": "cd_catalog", "category": "relay",
          "summary": "The packages ready to deploy that YOUR tenant (the envelope tenant_id) is offered: the system and catalog ones, offered to every tenant, and the custom ones made for yours. Each with its kind (executive: a new ED; connection: one IO, a channel of one ED, with its sheet; capability: an extension of one ED, deployed into it; infrastructure: for all your EDs), origin (system, catalog, custom), title, description, versions and blanks, the fields cd_deploy's params.blanks takes. params.kind (optional): one kind. params.grouping_id (optional): one ED, its grouping.id: a capability offered to named EDs only is listed only for one of them. DEPLOY_UNAVAILABLE (retryable): read it again." },
        { "op": "set_ed_settings", "category": "relay",
          "summary": "Change the settings of an ED of YOUR tenant (the envelope tenant_id), never who it is: params.ilk_id (the ED's, as cd_tree lists it) + params.settings, at least one of timezone (a zone as the IANA database spells it, such as Europe/Madrid), country_code (where the ED works), region_code, primary_language (the language it speaks by default), each text of at most 64 bytes, and deals_with (what the ED deals with, one paragraph of at most 1024 bytes: it answers that and leaves the rest to others); null removes region_code or deals_with. Identity writes a new version of the ED's document, which cd_tree shows; its conscious takes the settings within about 10 s, with no restart, and its pending tasks keep their instants, shown in the new zone. Returns {status, ilk_id, document_hash, file}; the same settings again change nothing. An ILK that is no ED of your tenant answers ILK_NOT_FOUND. INVALID_REQUEST: a zone the IANA database does not name so, a field it does not take, or an ED whose birth has not written its document yet. DOCUMENT_WRITE_FAILED, DB_NOT_READY and IDENTITY_UNAVAILABLE (retryable): send it again." },
        { "op": "cd_tree", "category": "relay",
          "summary": "YOUR tenant's tree (the envelope tenant_id), read when asked: its general infra, its EDs (its virtual persons, each with its document and the email its founding deployment records), each ED's parts (the identities that work for it, with their role, node and status), its connections and its deployments (source, version, state, each agent's assets, each IO's credential key names). Set params.node_status to false to skip reading and returning each part's live status (default true). Never a secret." },
        { "op": "list_hives", "category": "relay",
          "summary": "The installation's hives: {hives: [{hive_id, role, alive}], count}. role: motherbee, worker, ingress or egress (null while a hive's join is being accepted); alive: true while it runs and the main machine reaches it, false otherwise, null when the main machine cannot tell now. cd_deploy's params.hive takes a worker that is alive. Never an address or how a hive is reached. No envelope tenant_id, no params." },
        { "op": "set_legal_entity", "category": "relay",
          "summary": "Name YOUR tenant's legal entity (the envelope tenant_id): params.name, text of at most 128 bytes. The first call creates it, its ILK fixed by the tenant; a later one renames it and never makes a second. Returns {status, legal_entity (its ilk_id), tenant_id, name, created, document_hash}. Only Cloud writes the legal entity; the operator and Archi read it. The set-up's order: register the people (register_human), name the legal entity, write its positions from the top down, deploy an ED (cd_deploy), then write its position again with the ED as holder. TENANT_NOT_FOUND, TENANT_DELETED, INVALID_REQUEST: change the request. DOCUMENT_WRITE_FAILED and DB_NOT_READY (retryable): send it again." },
        { "op": "set_position", "category": "relay",
          "summary": "Write one position of YOUR tenant's legal entity (the envelope tenant_id), whole, created or replaced: params.position {id (yours: 1 to 64 lower case letters, digits and hyphens; it names the position in every other write), name (at most 128 bytes), reports_to (a position's id, or null for a top), holder (null, or {ilk, contact_channels}: a registered person of your tenant with an email, or an ED of it, and which of its channels, of email and phone, may be given to a contact), responsibilities ([{id, text, limits, approver}]: each id unique in the legal entity, text and limits at most 2048 bytes, approver a position's id or null for the position above)}. A person may hold several positions; a position has one holder at most. Identity checks the whole structure and refuses a change that breaks a rule, naming each in the detail; nothing changes. Returns {status, legal_entity, position (its id), created, document_hash}. LEGAL_ENTITY_NOT_FOUND (name it first), INVALID_POSITION, REPORTS_TO_UNKNOWN, REPORTS_IN_A_CYCLE, HOLDER_NOT_A_MEMBER, ED_WITHOUT_BOSS (an ED holder needs a filled position above it), RESPONSIBILITY_ID_TAKEN, APPROVER_UNKNOWN, LEGAL_ENTITY_TOO_LARGE (the whole past 1 MiB): change the request. DOCUMENT_WRITE_FAILED and DB_NOT_READY (retryable): send it again." },
        { "op": "remove_position", "category": "relay",
          "summary": "Remove one position of YOUR tenant's legal entity (the envelope tenant_id): params.id. Returns {status, legal_entity, position (its id), removed: true, document_hash}. POSITION_HAS_REPORTS while another position reports to it or a responsibility names it as approver: move them first (the detail names them). POSITION_NOT_FOUND (after a removal sent again, done), LEGAL_ENTITY_NOT_FOUND. DOCUMENT_WRITE_FAILED and DB_NOT_READY (retryable): send it again." },
        { "op": "get_legal_entity", "category": "relay",
          "summary": "YOUR tenant's legal entity (the envelope tenant_id), the one in force: {status, legal_entity, tenant_id, name, document_hash, positions, total, next_cursor while more follow}, its positions sorted by id, each as set_position wrote it, a page at a time (at most 64 KiB of them, or params.limit). Pass next_cursor as params.cursor until the answer has none; when document_hash changes between pages, read again from the first. A holder who is no longer a member of your tenant reads holder null and holder_gone (the ilk it was): the position is vacant. LEGAL_ENTITY_NOT_FOUND until it is named; INVALID_CURSOR: a cursor no page gave." },
        { "op": "update_person", "category": "relay",
          "summary": "Change a registered person's data in YOUR tenant (the envelope tenant_id): params.ilk_id + any of params.display_name (at most 128 bytes), params.phones (the whole list, at most 5: each 6 to 15 digits, a + first if it has one; [] removes them all) and params.emails (the person's other emails, the whole list, at most 5, never the account's email; [] removes them all). A mail from one of the other emails reaches your tenant's EDs as the person. A contact who wrote to your tenant first from one of them merges into the person, as a registration merges one. Never the account's email (the one their registration vouched, the key of the person's account), and never an ED's data, whose name, surname and email are born once (PERSON_IS_AN_ED). Returns {status, ilk_id, display_name, phones, emails}, as they stand, and merged_from (the contacts merged) when there were any. ADDRESS_TAKEN: a phone or an email another person holds, an ED's email or another person's Fluxbee Cloud account's. ILK_DELETED: a marked ILK keeps it. ILK_NOT_FOUND, INVALID_ILK_TYPE (not a person), ILK_TENANT_MISMATCH (a person of another tenant), INVALID_REQUEST (no field, or one out of its form): change the request. DB_NOT_READY (retryable): send it again." }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_door_is_sy_cloud_on_the_primary_hive() {
        assert_eq!(
            CLOUD_DOOR_NODE,
            format!("SY.cloud@{}", crate::protocol::PRIMARY_HIVE_ID)
        );
        assert!(is_cloud_door_node(" SY.cloud@motherbee "));
        for other in [
            "SY.cloud@worker1",
            "IO.cloud@motherbee",
            "SY.web@motherbee",
            "",
        ] {
            assert!(!is_cloud_door_node(other), "{other}");
        }
    }

    #[test]
    fn every_deploy_order_summary_names_its_params() {
        // Cloud reads list_cloud_actions to learn the orders: a param the door takes and the
        // summary does not name is one Cloud never learns of (FINDINGS A-412).
        let catalog = cloud_action_catalog();
        let actions = catalog.as_array().expect("the catalog is a list");
        for (op, params) in CLOUD_DEPLOY_OP_PARAMS {
            let summary = actions
                .iter()
                .find(|action| action["op"] == *op)
                .and_then(|action| action["summary"].as_str())
                .unwrap_or_else(|| panic!("{op} has no summary in the catalog"));
            for param in *params {
                assert!(
                    summary.contains(&format!("params.{param}")),
                    "{op}'s summary does not name params.{param}"
                );
            }
        }
    }

    #[test]
    fn exposed_actions_are_the_dedup_range_of_the_map() {
        // The allowlist SY.admin enforces is exactly the set of actions SY.cloud can produce.
        assert_eq!(
            cloud_exposed_actions(),
            vec![
                "create_tenant",
                "vault_put",
                "run_node",
                "get_ilk",
                "delete_ilk",
                "restore_ilk",
                "delete_tenant",
                "restore_tenant",
                "vault_list",
                "vault_delete",
                "update_tenant",
                "set_ilk_tenant",
                "vault_assign",
                "get_tenant",
                "list_tenants",
                "list_tenant_nodes",
                "get_node_status",
                "start_node",
                "kill_node",
                "get_llm_usage",
                "get_usage_limit",
                "set_usage_limit",
                "reset_usage",
                "remove_usage_limit",
                "publish_exposure",
                "enable_exposure",
                "disable_exposure",
                "unpublish_exposure",
                "issue_exposure_link",
                "list_exposures",
                "cd_deploy",
                "cd_upgrade",
                "cd_rollback",
                "cd_get",
                "cd_list",
                "cd_remove",
                "cd_catalog",
                "cd_tree",
                "set_person_document",
                "list_hives",
                "set_legal_entity",
                "set_position",
                "remove_position",
                "get_legal_entity",
                "update_person"
            ]
        );
    }

    #[test]
    fn const_allowlist_matches_the_derived_range() {
        // CLOUD_EXPOSED_ACTIONS (the const used at the gate) must equal the range of CLOUD_OP_ACTIONS,
        // so a new op row can never silently leave the security allowlist stale.
        assert_eq!(CLOUD_EXPOSED_ACTIONS.to_vec(), cloud_exposed_actions());
    }

    #[test]
    fn op_lookup_matches_the_table() {
        assert_eq!(
            admin_action_for_cloud_op("create_tenant"),
            Some("create_tenant")
        );
        assert_eq!(admin_action_for_cloud_op("put_token"), Some("vault_put"));
        assert_eq!(
            admin_action_for_cloud_op("provision_node"),
            Some("run_node")
        );
        assert_eq!(admin_action_for_cloud_op("list_tokens"), Some("vault_list"));
        assert_eq!(
            admin_action_for_cloud_op("delete_token"),
            Some("vault_delete")
        );
        assert_eq!(
            admin_action_for_cloud_op("update_tenant"),
            Some("update_tenant")
        );
        assert_eq!(
            admin_action_for_cloud_op("set_ilk_tenant"),
            Some("set_ilk_tenant")
        );
        assert_eq!(
            admin_action_for_cloud_op("assign_token"),
            Some("vault_assign")
        );
        assert_eq!(
            admin_action_for_cloud_op("list_nodes"),
            Some("list_tenant_nodes")
        );
        assert_eq!(admin_action_for_cloud_op("stop_node"), Some("kill_node"));
        assert_eq!(
            admin_action_for_cloud_op("set_ed_settings"),
            Some("set_person_document")
        );
        assert_eq!(admin_action_for_cloud_op("delete_node"), Some("kill_node"));
        assert_eq!(
            admin_action_for_cloud_op("get_usage"),
            Some("get_llm_usage")
        );
        // Cloud names its node ops; the admin action names are not Cloud ops.
        assert_eq!(admin_action_for_cloud_op("kill_node"), None);
        assert_eq!(admin_action_for_cloud_op("list_tenant_nodes"), None);
        assert_eq!(admin_action_for_cloud_op("get_llm_usage"), None);
    }

    #[test]
    fn local_ops_are_disjoint_from_relay_ops() {
        // A local op must NEVER be a relay op — else it would leak into SY.admin's relay
        // allowlist. is_cloud_local_op and admin_action_for_cloud_op must never both hit.
        for op in CLOUD_LOCAL_OPS {
            assert!(is_cloud_local_op(op));
            assert_eq!(
                admin_action_for_cloud_op(op),
                None,
                "local op {op} must not map to an admin relay action"
            );
        }
        for (relay_op, _) in CLOUD_OP_ACTIONS {
            assert!(
                !is_cloud_local_op(relay_op),
                "relay op {relay_op} must not be local"
            );
        }
    }

    /// The node ops' summaries name what their answers can say since 0.1.133 (FINDINGS A-285;
    /// docs/io-cloud-api.md §5.4): a lifecycle_state UNKNOWN while the hive cannot tell, and
    /// SERVICE_FAILED, nothing done, for the ops that start, stop or remove a node.
    #[test]
    fn the_node_ops_name_unknown_and_service_failed() {
        let catalog = cloud_action_catalog();
        let summary = |op: &str| -> String {
            catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["op"] == op)
                .and_then(|entry| entry["summary"].as_str())
                .unwrap_or_else(|| panic!("catalog has no {op}"))
                .to_string()
        };
        for op in ["list_nodes", "get_node_status"] {
            assert!(
                summary(op).contains("UNKNOWN while the hive cannot tell"),
                "{op} names the lifecycle_state UNKNOWN"
            );
        }
        for op in ["provision_node", "start_node", "stop_node", "delete_node"] {
            let summary = summary(op);
            assert!(
                summary.contains("SERVICE_FAILED") && summary.contains("send it again"),
                "{op} names SERVICE_FAILED and what to do"
            );
        }
    }

    /// io.web's exposures (docs/io-web-v2-stage-2-1.md §5.3): each op relays to SY.admin's action
    /// of its own name, and its summary says it takes no tenant and names its own codes.
    #[test]
    fn the_exposure_ops_take_no_tenant_and_name_their_codes() {
        let catalog = cloud_action_catalog();
        let summary = |op: &str| -> String {
            catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["op"] == op)
                .and_then(|entry| entry["summary"].as_str())
                .unwrap_or_else(|| panic!("catalog has no {op}"))
                .to_string()
        };
        let codes: &[(&str, &[&str])] = &[
            (
                "publish_exposure",
                &["EXPOSURE_EXISTS", "EXPOSURE_LIMIT", "NO_MAIN_HOST", "BUSY"],
            ),
            ("enable_exposure", &["VAULT_UNAVAILABLE", "RECORD_FAILED"]),
            (
                "issue_exposure_link",
                &["EXPOSURE_CLOSED", "IO_WEB_UNAVAILABLE", "Never BUSY"],
            ),
            ("disable_exposure", &["was_enabled", "EXPOSURE_NOT_FOUND"]),
            (
                "unpublish_exposure",
                &["EXPOSURE_NOT_FOUND", "RECORD_FAILED"],
            ),
            (
                "list_exposures",
                &["waiting_dns", "pending: SY.web's", "Never BUSY"],
            ),
        ];
        for (op, names) in codes {
            assert_eq!(
                admin_action_for_cloud_op(op),
                Some(*op),
                "{op} relays to its own name"
            );
            let summary = summary(op);
            assert!(
                summary.contains("No envelope tenant_id"),
                "{op} takes no tenant"
            );
            for name in *names {
                assert!(summary.contains(name), "{op}'s summary names {name}");
            }
        }
    }

    /// SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2): each op relays to SY.admin's
    /// action of its own name, names the tenant it acts for, and has its params listed, the one
    /// list SY.cloud's translation and SY.admin's relay check read. The writes answer accepted and
    /// say what to read next; each names DEPLOY_UNAVAILABLE.
    #[test]
    fn the_deploy_ops_act_for_the_claimed_tenant_and_list_their_params() {
        let catalog = cloud_action_catalog();
        let summary = |op: &str| -> String {
            catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["op"] == op)
                .and_then(|entry| entry["summary"].as_str())
                .unwrap_or_else(|| panic!("catalog has no {op}"))
                .to_string()
        };
        let ops: Vec<&str> = CLOUD_DEPLOY_OP_PARAMS.iter().map(|(op, _)| *op).collect();
        assert_eq!(
            ops,
            vec![
                "cd_deploy",
                "cd_upgrade",
                "cd_rollback",
                "cd_get",
                "cd_list",
                "cd_remove",
                "cd_catalog",
                "cd_tree"
            ]
        );
        for op in ops {
            assert_eq!(
                admin_action_for_cloud_op(op),
                Some(op),
                "{op} relays to its own name"
            );
            assert!(CLOUD_EXPOSED_ACTIONS.contains(&op), "{op}");
            let summary = summary(op);
            assert!(
                summary.contains("YOUR tenant") && summary.contains("(the envelope tenant_id)"),
                "{op} acts for the claimed tenant"
            );
            let params = cloud_deploy_op_params(op).expect("listed");
            assert!(
                !params.contains(&"tenant_id"),
                "{op}: the tenant is the envelope's"
            );
            assert!(
                !params.contains(&"_caller"),
                "{op}: SY.admin stamps the caller"
            );
        }
        for op in ["cd_deploy", "cd_upgrade", "cd_rollback", "cd_remove"] {
            let summary = summary(op);
            assert!(summary.contains("accepted: true") && summary.contains("cd_get"));
            assert!(summary.contains("DEPLOY_UNAVAILABLE"), "{op}");
        }
        // An upgrade and a going back (docs/deployment-versions-v1.md D4, D5).
        assert_eq!(
            cloud_deploy_op_params("cd_upgrade"),
            Some(&["deployment_id", "version", "blanks", "request_key"][..])
        );
        assert_eq!(
            cloud_deploy_op_params("cd_rollback"),
            Some(&["deployment_id", "to", "request_key"][..])
        );
        assert!(summary("cd_rollback").contains("warning"));
        assert!(summary("cd_get").contains("rollback_to"));
        assert!(summary("cd_deploy").contains("REQUEST_KEY_REUSED"));
        assert!(summary("cd_remove").contains("DEPLOYMENT_NOT_REMOVABLE"));
        assert_eq!(
            cloud_deploy_op_params("cd_remove"),
            Some(&["deployment_id", "grouping_id"][..])
        );
        // The catalog's two filters (docs/digital-executive-v1-stage-3.md §7), each its summary
        // names.
        assert_eq!(
            cloud_deploy_op_params("cd_catalog"),
            Some(&["kind", "grouping_id"][..])
        );
        let catalog = summary("cd_catalog");
        for words in [
            "params.kind",
            "params.grouping_id",
            "executive",
            "capability",
            "infrastructure",
            "origin",
        ] {
            assert!(catalog.contains(words), "{words}");
        }
        assert_eq!(cloud_deploy_op_params("list_tokens"), None);
    }

    /// The tenant's legal entity and a person's data (docs/digital-executive-v1-layer-3.md §9, §14
    /// "Step 1's contract"): each op relays to SY.admin's action of its own name, is exposed, acts
    /// for the claimed tenant, and its summary names its params and its codes.
    #[test]
    fn the_legal_entity_ops_act_for_the_claimed_tenant_and_name_their_codes() {
        let catalog = cloud_action_catalog();
        let summary = |op: &str| -> String {
            catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["op"] == op)
                .and_then(|entry| entry["summary"].as_str())
                .unwrap_or_else(|| panic!("catalog has no {op}"))
                .to_string()
        };
        let ops: &[(&str, &[&str])] = &[
            (
                "set_legal_entity",
                &[
                    "params.name",
                    "created",
                    "TENANT_NOT_FOUND",
                    "DOCUMENT_WRITE_FAILED",
                ],
            ),
            (
                "set_position",
                &[
                    "params.position",
                    "LEGAL_ENTITY_NOT_FOUND",
                    "INVALID_POSITION",
                    "REPORTS_TO_UNKNOWN",
                    "REPORTS_IN_A_CYCLE",
                    "HOLDER_NOT_A_MEMBER",
                    "ED_WITHOUT_BOSS",
                    "RESPONSIBILITY_ID_TAKEN",
                    "APPROVER_UNKNOWN",
                    "LEGAL_ENTITY_TOO_LARGE",
                ],
            ),
            (
                "remove_position",
                &["params.id", "POSITION_HAS_REPORTS", "POSITION_NOT_FOUND"],
            ),
            (
                "get_legal_entity",
                &[
                    "params.cursor",
                    "params.limit",
                    "holder_gone",
                    "INVALID_CURSOR",
                ],
            ),
            (
                "update_person",
                &[
                    "params.ilk_id",
                    "params.display_name",
                    "params.phones",
                    "params.emails",
                    "Never the account's email",
                    "merged_from",
                    "ADDRESS_TAKEN",
                    "PERSON_IS_AN_ED",
                    "ILK_TENANT_MISMATCH",
                ],
            ),
        ];
        for (op, names) in ops {
            assert_eq!(
                admin_action_for_cloud_op(op),
                Some(*op),
                "{op} relays to its own name"
            );
            assert!(CLOUD_EXPOSED_ACTIONS.contains(op), "{op}");
            let summary = summary(op);
            assert!(
                summary.contains("YOUR tenant") && summary.contains("(the envelope tenant_id)"),
                "{op} acts for the claimed tenant"
            );
            for name in *names {
                assert!(summary.contains(name), "{op}'s summary names {name}");
            }
        }
    }

    #[test]
    fn catalog_covers_every_relay_and_local_op() {
        let catalog = cloud_action_catalog();
        let ops: std::collections::HashSet<&str> = catalog
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.get("op").and_then(|v| v.as_str()).unwrap())
            .collect();
        for (relay_op, _) in CLOUD_OP_ACTIONS {
            assert!(
                ops.contains(relay_op),
                "catalog missing relay op {relay_op}"
            );
        }
        for local_op in CLOUD_LOCAL_OPS {
            assert!(
                ops.contains(local_op),
                "catalog missing local op {local_op}"
            );
        }
        // Reverse (no drift / mis-category): every catalog row is a KNOWN op in exactly one set, and
        // its "category" matches that set. Catches a hand-edited catalog with a bogus/mis-tagged op.
        for entry in catalog.as_array().unwrap() {
            let op = entry.get("op").and_then(|v| v.as_str()).unwrap();
            let category = entry.get("category").and_then(|v| v.as_str()).unwrap();
            let is_relay = admin_action_for_cloud_op(op).is_some();
            let is_local = is_cloud_local_op(op);
            assert!(
                is_relay ^ is_local,
                "catalog op {op} must be exactly one of relay|local"
            );
            assert_eq!(
                category,
                if is_local { "local" } else { "relay" },
                "catalog op {op} has the wrong category"
            );
        }
    }
}
