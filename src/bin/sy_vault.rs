use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use chrono::Utc;
use fluxbee_sdk::identity::list_ilks_from_hive_config;
use fluxbee_sdk::mesh::{is_valid_hive_id, HiveRegistry};
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, VaultSecretChangedPayload, VaultSecretOp,
    MSG_VAULT_SECRET_CHANGED, SCOPE_GLOBAL, SYSTEM_KIND, VAULT_BOOTSTRAP_ACTION,
};
use fluxbee_sdk::{
    try_handle_default_node_status, NodeConfig, NodeSender, NodeUuidMode, OperationalRouteProfile,
    RouteMatch, RouteTarget, RouterDispatcher, VaultFilter, VaultListRequest, VaultMetadata,
    VaultRotateRequest, VaultScopedKeyRequest, VaultSecretSummary, MSG_VAULT_ASSIGN,
    MSG_VAULT_ASSIGN_RESPONSE, MSG_VAULT_DELETE, MSG_VAULT_DELETE_RESPONSE, MSG_VAULT_GET,
    MSG_VAULT_GET_METADATA, MSG_VAULT_GET_METADATA_RESPONSE, MSG_VAULT_GET_RESPONSE,
    MSG_VAULT_LIST, MSG_VAULT_LIST_RESPONSE, MSG_VAULT_PUT, MSG_VAULT_PUT_RESPONSE,
    MSG_VAULT_ROLLBACK, MSG_VAULT_ROLLBACK_RESPONSE, MSG_VAULT_ROTATE, MSG_VAULT_ROTATE_RESPONSE,
};
use json_router::mesh_reply::{self, PageAsk};
use json_router::release_settings::HiveRole;
use nix::libc::{flock, LOCK_EX, LOCK_NB};
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

type VaultResult<T> = Result<T, VaultError>;

const VAULT_NODE_BASE_NAME: &str = "SY.vault";
const VAULT_NODE_VERSION: &str = "0.1";
const RPC_CH_SYSTEM: &str = "system";

fn build_vault_rpc_profile() -> Result<OperationalRouteProfile, fluxbee_sdk::RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(RPC_CH_SYSTEM)
        .post_pending_rule(
            RouteMatch::any_msg_type(SYSTEM_KIND),
            RouteTarget::Command(RPC_CH_SYSTEM),
        )
        .build()
}
const DEFAULT_DB_PATH: &str = "/var/lib/fluxbee/vault.db";
const DEFAULT_MASTER_KEY_PATH: &str = "/etc/fluxbee/vault.master.key";
const DEFAULT_LOCK_PATH: &str = "/var/run/fluxbee/sy-vault.lock";
const MAX_SECRET_VALUE_BYTES: usize = 1024 * 1024;
/// The version of a key reserved for its node, with no value yet (`handle_assign` with a resource
/// type): a put gives it its first value, version 1.
const RESERVED_VERSION: i64 = 0;

#[derive(Debug, thiserror::Error)]
enum VaultError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("node error: {0}")]
    Node(#[from] fluxbee_sdk::NodeError),
    #[error("identity SHM error: {0}")]
    Identity(#[from] fluxbee_sdk::IdentityShmError),
    #[error("invalid master key: {0}")]
    InvalidMasterKey(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// A cursor VAULT_LIST did not give (FINDINGS A-198): another listing's, or not one at all.
    #[error("invalid cursor: {0}")]
    InvalidCursor(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("key not found")]
    KeyNotFound,
    /// The key exists, but in another tenant than the request names: answered exactly like a key
    /// that does not exist (same code, same text), so naming another tenant's key reveals nothing.
    /// Only the audit row tells them apart ("denied").
    #[error("key not found")]
    KeyNotFoundInTenant,
    /// A put names a key that already belongs to another tenant. The namespace is global, so the
    /// name is taken; the put never takes it over.
    #[error("key is taken by another tenant")]
    KeyTaken,
    /// The key is of another resource type than the request names: a put on a key reserved for
    /// its node, or an assignment that reserves (FINDINGS A-424). The node reads its key by its
    /// type, so a value of another would never reach it.
    #[error("{0}")]
    ResourceTypeMismatch(String),
    /// The secret's tenant is not active (docs/ilk-tenant-model-v1.md §2.2): the one thing the vault
    /// checks about a tenant. Answered as UNAUTHORIZED, with the reason, so every consumer stops
    /// using the secret as it does for a refusal.
    #[error("the secret's tenant {0}")]
    TenantNotActive(String),
    /// The secret's tenant is not in the identity SHM: deleted, or identity has not loaded its data
    /// yet (a degraded start writes only the root tenant). The value is not handed out, but the
    /// answer is retryable (IDENTITY_UNAVAILABLE), so a consumer keeps what it holds instead of
    /// dropping it during an identity outage. A deleted tenant has no node left to ask.
    #[error("the secret's tenant {0}")]
    TenantUnknown(String),
    /// The caller's `meta.src_ilk` is not the ILK registered for the node the router says sent the
    /// request (`routing.src_l2_name`, which the node cannot choose). Without this check any node
    /// could claim another's ILK and read its secrets, or claim SY.admin's and write any.
    #[error("caller {0}")]
    CallerMismatch(String),
    /// The caller's ILK is not in the identity SHM, or the SHM cannot be read: retryable, since a
    /// degraded identity start writes only the system's ILKs.
    #[error("caller {0}")]
    CallerUnknown(String),
    #[error("no previous version available")]
    NoPreviousVersion,
    #[error("storage error: {0}")]
    Storage(String),
    #[error("encryption error")]
    Encryption,
}

impl VaultError {
    fn code(&self) -> &'static str {
        match self {
            VaultError::InvalidMasterKey(_) => "MASTER_KEY_NOT_AVAILABLE",
            VaultError::InvalidRequest(_) => "INVALID_REQUEST",
            VaultError::InvalidCursor(_) => mesh_reply::INVALID_CURSOR,
            VaultError::Unauthorized
            | VaultError::TenantNotActive(_)
            | VaultError::CallerMismatch(_) => "UNAUTHORIZED",
            VaultError::KeyNotFound | VaultError::KeyNotFoundInTenant => "KEY_NOT_FOUND",
            VaultError::KeyTaken => "KEY_TAKEN",
            VaultError::ResourceTypeMismatch(_) => "RESOURCE_TYPE_MISMATCH",
            VaultError::NoPreviousVersion => "NO_PREVIOUS_VERSION",
            VaultError::Sqlite(_) | VaultError::Storage(_) => "STORAGE_ERROR",
            VaultError::Encryption => "ENCRYPTION_ERROR",
            VaultError::Identity(_)
            | VaultError::TenantUnknown(_)
            | VaultError::CallerUnknown(_) => "IDENTITY_UNAVAILABLE",
            VaultError::Io(_) => "IO_ERROR",
            VaultError::Json(_) => "INVALID_VALUE",
            VaultError::Node(_) => "NODE_ERROR",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Caller {
    l2_name: Option<String>,
    ilk_id: Option<String>,
    tenant_id: Option<String>,
    ilk_type: Option<String>,
}

impl Caller {
    /// True when the caller's ILK matches one of the well-known administrative
    /// ILKs computed deterministically at boot (admin + architect).
    ///
    /// In Model D' this is the only fast-path: there's no string-based
    /// "trust whoever claims SY.admin in their L2 name" — we compare the
    /// deterministic ILK exactly. Identity is NOT in this set anymore; its
    /// boot-time chicken/egg is resolved by direct ILK-equality match
    /// (`caller.ilk == secret.ilk`) which doesn't need SHM resolution.
    fn is_well_known_admin(&self, well_known: &HashSet<String>) -> bool {
        self.ilk_id
            .as_deref()
            .map(|ilk| well_known.contains(ilk))
            .unwrap_or(false)
    }
}

#[derive(Debug)]
struct LockGuard {
    path: PathBuf,
    _file: File,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug)]
struct SecretRecord {
    key: String,
    metadata: VaultMetadata,
    version: i64,
    current_nonce: Vec<u8>,
    current_ciphertext: Vec<u8>,
    previous_nonce: Option<Vec<u8>>,
    previous_ciphertext: Option<Vec<u8>>,
    previous_version: Option<i64>,
    access_count: i64,
    last_accessed_at: Option<String>,
}

impl SecretRecord {
    /// A key reserved for its node: no value until a put gives it one.
    fn reserved(&self) -> bool {
        self.version == RESERVED_VERSION
    }
}

struct VaultRotateResult {
    rotated_at: String,
    current_version: i64,
    previous_version: i64,
}

struct VaultRollbackResult {
    current_version: i64,
    previous_version: i64,
}

struct VaultStore {
    conn: Connection,
    cipher: Aes256Gcm,
}

#[cfg(test)]
thread_local! {
    /// How many times this thread read the secrets table (`VaultStore::matching`): what the tests
    /// count a listing's cost by.
    static SECRETS_TABLE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[tokio::main]
async fn main() -> Result<(), VaultError> {
    if cfg!(not(target_os = "linux")) {
        eprintln!("sy_vault supports only Linux targets.");
        std::process::exit(1);
    }

    let log_level = std::env::var("JSR_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_level))
        .init();

    let config_dir = json_router::paths::config_dir();
    let state_dir = json_router::paths::state_dir();
    let hive_id = fluxbee_sdk::load_hive_id(&config_dir)?;
    let node_base_name = VAULT_NODE_BASE_NAME.to_string();
    let node_name = ensure_l2_name(&node_base_name, &hive_id);
    // Model D' / Phase J'-13: vault is self-contained and does NOT wait
    // for identity SHM. It computes every system ILK it needs locally with
    // the same deterministic formula identity uses to seed SHM. This
    // eliminates the legacy chicken-and-egg even though identity needs vault
    // to resolve its postgres secret. The lifecycle still starts vault last so
    // its bootstrap broadcasts reach consumers already registered in router.
    let self_ilk_id = fluxbee_sdk::deterministic_system_ilk_id(&node_name);
    tracing::info!(self_ilk_id = %self_ilk_id, "self system ILK computed deterministically (no SHM wait)");

    // Phase J' / Model D' — well-known administrative ILKs (admin /
    // architect): only these can write to vault.
    let well_known_admin_ilks: HashSet<String> = {
        let admin_ilk = fluxbee_sdk::deterministic_system_ilk_id(&format!("SY.admin@{}", hive_id));
        let architect_ilk =
            fluxbee_sdk::deterministic_system_ilk_id(&format!("SY.architect@{}", hive_id));
        tracing::info!(
            admin_ilk = %admin_ilk,
            architect_ilk = %architect_ilk,
            "well-known administrative ILKs computed"
        );
        let mut set = HashSet::with_capacity(2);
        set.insert(admin_ilk);
        set.insert(architect_ilk);
        set
    };

    // Well-known SY system ILKs — the SY nodes of this hive's role (the
    // release's list, `release_settings`) plus the admin/architect override set. Used by
    // `authorize_read` to grant root-tenant pool reads to any SY system
    // caller WITHOUT requiring identity SHM to be populated. This is the
    // piece that closes the boot chicken/egg: vault can authorize reads
    // for identity (and any other SY) at boot even if identity hasn't
    // written its SHM yet.
    let well_known_system_ilks: HashSet<String> =
        compute_well_known_system_ilks(&config_dir, &hive_id, &self_ilk_id, &well_known_admin_ilks);
    tracing::info!(
        count = well_known_system_ilks.len(),
        "well-known SY system ILKs computed from the role's system nodes (no SHM dependency)"
    );

    let _lock = acquire_lock(Path::new(DEFAULT_LOCK_PATH))?;
    let key = load_or_create_master_key(Path::new(DEFAULT_MASTER_KEY_PATH))?;
    let mut store = VaultStore::open(Path::new(DEFAULT_DB_PATH), &key)?;

    let node_config = NodeConfig {
        name: node_base_name,
        router_socket: json_router::paths::router_socket_dir(),
        uuid_persistence_dir: state_dir.join("nodes"),
        uuid_mode: NodeUuidMode::Persistent,
        config_dir: config_dir.clone(),
        version: VAULT_NODE_VERSION.to_string(),
    };
    let profile = build_vault_rpc_profile()
        .map_err(|err| VaultError::Storage(format!("sy.vault rpc profile invalid: {err}")))?;
    let dispatcher =
        RouterDispatcher::connect_with_retry(node_config, Duration::from_secs(1), profile).await?;
    tracing::info!(node_name = %node_name, "sy.vault started");

    let mut system_rx = dispatcher
        .take_command_receiver(RPC_CH_SYSTEM)
        .await
        .map_err(|err| VaultError::Storage(format!("sy.vault system receiver: {err}")))?;

    // Model D' / Phase J'-13c — bootstrap broadcast. Emit one
    // VAULT_SECRET_CHANGED with `op=put` for each secret already in
    // vault.db so consumers that arrived before us and got
    // VAULT_UNAVAILABLE can react now. Without this, vault.db with
    // pre-existing secrets + a boot race leaves consumers stuck in
    // `secret_source = Missing` because no future mutation will fire to
    // wake them up.
    //
    // The OUTCOME is idempotent for consumers already configured — they end up on the same
    // value — but the mechanism is not free. SY.identity and SY.storage take a new postgres secret
    // only by restarting; until FINDINGS A-420 they restarted on this broadcast whether it changed
    // anything or not, about 5 s after their own start in every release. Now, while their pool
    // runs with a secret, they ask the vault once and restart only when it answers another; without
    // one they restart, the rescue this broadcast exists for. A patch, not the fix: the mechanism
    // (a one-shot broadcast to everyone, restarts to take a secret, versions a rollback re-mints)
    // is to be reviewed (FINDINGS A-437). Do not read this comment as "nothing happens".
    {
        let sender = dispatcher.sender_snapshot();
        if let Err(err) = emit_bootstrap_secret_broadcasts(&sender, &store, &hive_id).await {
            tracing::warn!(
                error = %err,
                "failed to emit bootstrap secret broadcasts; consumers may stay degraded until next mutation"
            );
        }
    }

    loop {
        let Some(msg) = system_rx.recv().await else {
            tracing::warn!("sy.vault system channel closed; exiting main loop");
            return Ok(());
        };
        let sender = dispatcher.sender_snapshot();
        if try_handle_default_node_status(&sender, &msg).await? {
            continue;
        }
        if !is_system_kind(&msg.meta.msg_type) {
            continue;
        }
        let action = msg.meta.msg.as_deref().unwrap_or_default();
        if !matches!(
            action,
            MSG_VAULT_PUT
                | MSG_VAULT_GET
                | MSG_VAULT_GET_METADATA
                | MSG_VAULT_LIST
                | MSG_VAULT_DELETE
                | MSG_VAULT_ROTATE
                | MSG_VAULT_ROLLBACK
                | MSG_VAULT_ASSIGN
        ) {
            continue;
        }
        if let Err(err) = handle_vault_message(
            &sender,
            &mut store,
            &config_dir,
            &hive_id,
            &well_known_admin_ilks,
            &well_known_system_ilks,
            &msg,
        )
        .await
        {
            tracing::warn!(
                error = %err,
                action,
                trace_id = %msg.routing.trace_id,
                "vault message failed before response"
            );
            let _ = send_error_response(&sender, &msg, response_action_for(action), &err).await;
        }
    }
}

/// Output of a vault handler. Carries the response payload sent back to
/// the caller, plus (for mutating actions) an optional payload for the
/// `VAULT_SECRET_CHANGED` notices: the broadcast to all hive nodes, and the
/// copy addressed to an edge that owns the secret (`secret_changed_notices`).
struct HandlerOutcome {
    response: Value,
    broadcast: Option<VaultSecretChangedPayload>,
    /// The changed secret's owner as the read rules see it (`secret_owner_ilk`: the `ilk` field,
    /// else the legacy `owner_ilk`, which the payload's `ilk` leaves out), so an edge that reads
    /// the secret as its owner is also the one told about it.
    owner: Option<String>,
}

impl HandlerOutcome {
    fn response_only(response: Value) -> Self {
        Self {
            response,
            broadcast: None,
            owner: None,
        }
    }
}

/// Compute the set of well-known SY system ILKs. Includes `self_ilk` (vault),
/// `well_known_admin_ilks` (admin + architect), and every SY node the release runs on this hive's
/// role (`release_settings`; the role from `hive.yaml`, the motherbee when it names none) mapped
/// via `deterministic_system_ilk_id`. Does NOT depend on identity SHM being populated. This is what
/// closes the boot chicken-and-egg in Model D'.
fn compute_well_known_system_ilks(
    config_dir: &Path,
    hive_id: &str,
    self_ilk_id: &str,
    admin_set: &HashSet<String>,
) -> HashSet<String> {
    let mut set: HashSet<String> = HashSet::new();
    set.insert(self_ilk_id.to_string());
    set.extend(admin_set.iter().cloned());
    let hive_yaml_path = config_dir.join("hive.yaml");
    let Ok(yaml_str) = std::fs::read_to_string(&hive_yaml_path) else {
        tracing::warn!(
            path = %hive_yaml_path.display(),
            "could not read hive.yaml; SY system ILK set will be admin+architect+self only"
        );
        return set;
    };
    let Ok(value) = serde_yaml::from_str::<serde_yaml::Value>(&yaml_str) else {
        tracing::warn!(
            path = %hive_yaml_path.display(),
            "could not parse hive.yaml; SY system ILK set will be admin+architect+self only"
        );
        return set;
    };
    let role = value
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or("motherbee");
    let Some(role) = HiveRole::from_role(Some(role)) else {
        tracing::warn!(
            role,
            "hive.yaml names no known role; SY system ILK set will be admin+architect+self only"
        );
        return set;
    };
    for name in role.settings().system_nodes.nodes {
        set.insert(fluxbee_sdk::deterministic_system_ilk_id(&format!(
            "{name}@{hive_id}"
        )));
    }
    set
}

async fn handle_vault_message(
    sender: &NodeSender,
    store: &mut VaultStore,
    config_dir: &Path,
    hive_id: &str,
    well_known_admin_ilks: &HashSet<String>,
    well_known_system_ilks: &HashSet<String>,
    msg: &Message,
) -> VaultResult<()> {
    let action = msg.meta.msg.as_deref().unwrap_or_default();
    let response_action = response_action_for(action);
    let caller = match resolve_caller(config_dir, msg) {
        Ok(caller) => caller,
        Err(err) => {
            // Answered and audited like any refusal, never dropped: the caller must not wait.
            let claimed = Caller {
                l2_name: msg.source_l2_name().map(ToString::to_string),
                ilk_id: msg.meta.src_ilk.clone(),
                ..Caller::default()
            };
            tracing::warn!(
                action,
                caller_l2_name = ?claimed.l2_name,
                caller_ilk = ?claimed.ilk_id,
                error = %err,
                "vault request refused: the caller's ILK is not bound to the sending node"
            );
            let key = request_key(&msg.payload);
            let _ = store.audit(
                action,
                key.as_deref(),
                &claimed,
                audit_result_for_error(&err),
                Some(err.code()),
            );
            send_system_response(sender, msg, response_action, error_payload(&err)).await?;
            return Ok(());
        }
    };
    let result = match action {
        MSG_VAULT_PUT => handle_put(store, msg, &caller, well_known_admin_ilks, hive_id),
        MSG_VAULT_GET => handle_get(
            store,
            msg,
            &caller,
            well_known_system_ilks,
            true,
            &|tenant: &str| ensure_tenant_active(config_dir, tenant),
        )
        .map(HandlerOutcome::response_only),
        MSG_VAULT_GET_METADATA => handle_get(
            store,
            msg,
            &caller,
            well_known_system_ilks,
            false,
            &|tenant: &str| ensure_tenant_active(config_dir, tenant),
        )
        .map(HandlerOutcome::response_only),
        MSG_VAULT_LIST => handle_list(store, msg, &caller).map(HandlerOutcome::response_only),
        MSG_VAULT_DELETE => handle_delete(store, msg, &caller, well_known_admin_ilks, hive_id),
        MSG_VAULT_ROTATE => handle_rotate(store, msg, &caller, well_known_admin_ilks, hive_id),
        MSG_VAULT_ROLLBACK => handle_rollback(store, msg, &caller, well_known_admin_ilks, hive_id),
        MSG_VAULT_ASSIGN => handle_assign(store, msg, &caller, well_known_admin_ilks, hive_id),
        _ => Err(VaultError::InvalidRequest(
            "unsupported vault action".to_string(),
        )),
    };

    let outcome = match result {
        Ok(outcome) => outcome,
        Err(err) => {
            let key = request_key(&msg.payload);
            let _ = store.audit(
                action,
                key.as_deref(),
                &caller,
                audit_result_for_error(&err),
                Some(err.code()),
            );
            HandlerOutcome::response_only(error_payload(&err))
        }
    };
    send_system_response(sender, msg, response_action, outcome.response).await?;

    // Event-driven notification of the change: a broadcast to every hive node, mirroring the
    // CONFIG_CHANGED pattern (scope=global, no auth required: metadata only, the plaintext stays
    // in vault and requires an authorized vault_get), and the same notice to the edge that owns
    // the secret, if one does (A-78).
    if let Some(payload) = outcome.broadcast {
        let edges = edge_nodes(hive_id, &HiveRegistry::motherbee());
        match secret_changed_notices(
            sender.uuid(),
            msg.meta.dst_ilk.as_deref(),
            false,
            &payload,
            outcome.owner.as_deref(),
            &edges,
        ) {
            Ok(notices) => {
                for notice in notices {
                    if let Err(err) = send_secret_changed_notice(sender, notice, &payload).await {
                        tracing::warn!(
                            error = %err,
                            action,
                            trace_id = %msg.routing.trace_id,
                            "failed to emit VAULT_SECRET_CHANGED (consumers will retry on next poll/refresh)"
                        );
                    }
                }
            }
            Err(err) => tracing::warn!(
                error = %err,
                action,
                trace_id = %msg.routing.trace_id,
                "failed to build VAULT_SECRET_CHANGED (consumers will retry on next poll/refresh)"
            ),
        }
    }
    Ok(())
}

/// The public edge's role. It runs in the DMZ, so the vault keeps two rules for it
/// (docs/acme-edge-certificates-v1.md §5): it reads no general secret (`authorize_read`), and it
/// hears about its own secrets in a notice addressed to it, never through the broadcast (A-78).
const EDGE_NODE_BASE_NAME: &str = "SY.edge";

/// Whether a node name is an edge's, `SY.edge@<hive>`.
fn is_edge_node_name(name: &str) -> bool {
    name.split_once('@').map_or(name, |(role, _)| role) == EDGE_NODE_BASE_NAME
}

/// An edge the vault can address: its node name and the ILK derived from it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EdgeNode {
    name: String,
    ilk: String,
}

/// The edges a secret may belong to: `SY.edge@<hive>` on this hive and on every hive the hive
/// registry lists (A-48, the loose reading: a directory with a valid hive id). The vault keeps a
/// secret's owner as an ILK, and a system node's ILK is derived from its name
/// (`deterministic_system_ilk_id`), so an owner is an edge when it is one of these ILKs. Read for
/// each change, so a hive joined after the vault started counts.
fn edge_nodes(own_hive: &str, registry: &HiveRegistry) -> Vec<EdgeNode> {
    let mut hives = vec![own_hive.to_string()];
    for entry in registry.entries().unwrap_or_default() {
        if is_valid_hive_id(entry.name()) {
            hives.push(entry.name().to_string());
        }
    }
    hives.sort();
    hives.dedup();
    hives
        .into_iter()
        .map(|hive| {
            let name = format!("{EDGE_NODE_BASE_NAME}@{hive}");
            let ilk = fluxbee_sdk::deterministic_system_ilk_id(&name);
            EdgeNode { name, ilk }
        })
        .collect()
}

/// The edge among `edges` whose ILK is `owner`, if any.
fn edge_owner<'a>(owner: Option<&str>, edges: &'a [EdgeNode]) -> Option<&'a str> {
    let owner = owner.map(str::trim).filter(|ilk| !ilk.is_empty())?;
    edges
        .iter()
        .find(|edge| edge.ilk == owner)
        .map(|edge| edge.name.as_str())
}

/// The `VAULT_SECRET_CHANGED` notices for one change: the broadcast every interested node filters
/// (scope `global`), and, when the secret's owner is an edge, the same notice addressed to that
/// edge. The router keeps the broadcast out of the DMZ, since it names every stored key, its tenant
/// and its owners (A-78, `vpn_allows_broadcast_between` in src/router/mod.rs).
///
/// `owner` is the secret's owner as the read rules see it (`secret_owner_ilk`, the legacy
/// `owner_ilk` included), not the payload's `ilk`: the edge told is the edge that reads it.
/// `src_ilk` is the ILK the mutation request was addressed to (none at boot). `bootstrap` marks the
/// boot re-announcement (`VAULT_BOOTSTRAP_ACTION`), so destructive consumers can tell it apart
/// from a real change (SY.edge, PB-9; SY.identity and SY.storage, FINDINGS A-420). Each notice gets a new
/// trace_id: it is an event, not a reply. The payload carries no back-pointer to the mutation's
/// trace_id because consumers react to the resource change, not to the RPC that caused it; the
/// originating trace_id is in vault's audit log under the same `at_ms`.
fn secret_changed_notices(
    src_uuid: &str,
    src_ilk: Option<&str>,
    bootstrap: bool,
    payload: &VaultSecretChangedPayload,
    owner: Option<&str>,
    edges: &[EdgeNode],
) -> VaultResult<Vec<Message>> {
    let payload_value = serde_json::to_value(payload)?;
    let notice = |dst: Destination| {
        let scope = matches!(dst, Destination::Broadcast).then(|| SCOPE_GLOBAL.to_string());
        Message {
            routing: Routing {
                src: src_uuid.to_string(),
                src_l2_name: None,
                dst,
                ttl: 16,
                trace_id: Uuid::new_v4().to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_VAULT_SECRET_CHANGED.to_string()),
                src_ilk: src_ilk.map(str::to_string),
                scope,
                action: bootstrap.then(|| VAULT_BOOTSTRAP_ACTION.to_string()),
                ..Meta::default()
            },
            payload: payload_value.clone(),
        }
    };
    let mut notices = vec![notice(Destination::Broadcast)];
    if let Some(edge) = edge_owner(owner, edges) {
        notices.push(notice(Destination::Unicast(edge.to_string())));
    }
    Ok(notices)
}

/// Send one notice from `secret_changed_notices` over the router socket.
async fn send_secret_changed_notice(
    sender: &NodeSender,
    notice: Message,
    payload: &VaultSecretChangedPayload,
) -> VaultResult<()> {
    let edge = match &notice.routing.dst {
        Destination::Unicast(edge) => Some(edge.clone()),
        _ => None,
    };
    sender.send(notice).await?;
    match edge {
        None => tracing::info!(
            op = %payload.op.as_str(),
            resource_type = %payload.resource_type,
            tenant_id = %payload.tenant_id,
            ilk = %payload.ilk.as_deref().unwrap_or(""),
            version = payload.version,
            key = %payload.key,
            "vault secret changed broadcast sent"
        ),
        Some(edge) => tracing::info!(
            op = %payload.op.as_str(),
            version = payload.version,
            key = %payload.key,
            edge = %edge,
            "vault secret changed notice sent to the edge that owns the secret"
        ),
    }
    Ok(())
}

/// Emit one `VAULT_SECRET_CHANGED` (op=put) for each secret currently
/// stored in vault.db. Called once at boot, after the router connection
/// is established and right before entering the receive loop.
///
/// Why: the `VAULT_SECRET_CHANGED` broadcast is the consumers' wake-up
/// signal. It normally fires on put/rotate/delete/rollback. If vault.db
/// already has secrets at boot (reinstall without cleanall, or simple
/// restart), no mutation will fire — and any consumer that arrived
/// before vault was routable saw `VAULT_UNAVAILABLE` and stayed
/// degraded. The bootstrap broadcast rescues them: each receives the
/// event, filters by interest, and reacts (exit/refresh).
///
/// Idempotent for consumers already configured: they re-resolve the
/// same value and continue. The cost is N small messages at boot, where
/// N = number of secrets in vault.db — bounded by operator intent — plus
/// one addressed to its edge for each secret an edge owns (A-78).
///
/// Every secret, in one read of the table (FINDINGS A-200), the newest
/// write first as VAULT_LIST orders them (`VaultStore::matching`). A
/// listing pages because its answer must fit a frame, and each page reads
/// the whole table again; the boot sends notices, not an answer, so it
/// needs no page, and N secrets cost one read, not about N²/200 rows,
/// before the receive loop.
async fn emit_bootstrap_secret_broadcasts(
    sender: &NodeSender,
    store: &VaultStore,
    hive_id: &str,
) -> VaultResult<()> {
    let summaries = store.matching(&VaultFilter::default(), &Caller::default())?;
    if summaries.is_empty() {
        tracing::info!("sy.vault bootstrap broadcast: vault.db is empty, nothing to announce");
        return Ok(());
    }
    let edges = edge_nodes(hive_id, &HiveRegistry::motherbee());
    let src_uuid = sender.uuid().to_string();
    let secrets = summaries.len();
    let mut emitted = 0usize;
    let mut skipped = 0usize;
    let mut edge_notices = 0usize;
    for (_, summary) in summaries {
        let Some(payload) = build_secret_changed_payload(
            VaultSecretOp::Put,
            &summary.key,
            &summary.metadata,
            None,
            summary.version,
            hive_id,
        ) else {
            // Secret has no resource_type — Model D' rejects this on put,
            // but legacy records could still exist. Skip and log.
            skipped += 1;
            tracing::warn!(
                key = %summary.key,
                "bootstrap broadcast skipped: secret has no resource_type (legacy record?)"
            );
            continue;
        };
        // No originating msg here (this is boot, not a mutation): no src_ilk, and the notices
        // are marked as the boot re-announcement.
        let owner = secret_owner_ilk(&summary.metadata);
        for notice in secret_changed_notices(&src_uuid, None, true, &payload, owner, &edges)? {
            let to_edge = matches!(notice.routing.dst, Destination::Unicast(_));
            if let Err(err) = sender.send(notice).await {
                tracing::warn!(
                    error = %err,
                    key = %summary.key,
                    to_edge,
                    "bootstrap broadcast failed for one secret; continuing with the rest"
                );
                continue;
            }
            if to_edge {
                edge_notices += 1;
            } else {
                emitted += 1;
            }
        }
    }
    tracing::info!(
        secrets = secrets,
        emitted = emitted,
        skipped = skipped,
        edge_notices = edge_notices,
        "sy.vault bootstrap broadcast complete (rescues consumers that raced ahead at boot)"
    );
    Ok(())
}

fn now_epoch_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// VAULT_LIST: one page of the secrets the filter matches (`VaultStore::list_page`), the page after
/// the request's `cursor`, with `next_cursor` while secrets follow (FINDINGS A-198).
fn handle_list(store: &mut VaultStore, msg: &Message, caller: &Caller) -> VaultResult<Value> {
    let request: VaultListRequest = serde_json::from_value(msg.payload.clone())?;
    // The cursor beside the SDK's filter, which has no field for one.
    let cursor = match msg.payload.get("cursor") {
        None | Some(Value::Null) => None,
        Some(Value::String(cursor)) => {
            Some(cursor.trim().to_string()).filter(|cursor| !cursor.is_empty())
        }
        Some(_) => {
            return Err(VaultError::InvalidCursor(
                "cursor must be the next_cursor of the page before, a string".to_string(),
            ))
        }
    };
    if cursor
        .as_deref()
        .is_some_and(|cursor| VaultListPlace::parse(cursor).is_none())
    {
        return Err(VaultError::InvalidCursor(
            "cursor is not a next_cursor of VAULT_LIST".to_string(),
        ));
    }
    let page = store.list_page(request.filter.unwrap_or_default(), caller, cursor)?;
    store.audit(MSG_VAULT_LIST, None, caller, "success", None)?;
    let count = page.rows.len();
    Ok(page.into_answer("secrets", json!({ "status": "ok", "count": count })))
}

/// The most secrets one VAULT_LIST page may hold, whatever its filter names.
const VAULT_LIST_MAX_LIMIT: u32 = 1000;

/// VAULT_LIST's page when its filter names no limit, and the most it may name.
fn vault_list_limit(filter: &VaultFilter) -> usize {
    filter.limit.unwrap_or(200).clamp(1, VAULT_LIST_MAX_LIMIT) as usize
}

/// The most bytes of secrets one VAULT_LIST answer carries (FINDINGS A-198): what would not fit the
/// mesh's frame goes in the next page, after `next_cursor`. A caller that asks no more than fits
/// gets its whole limit, as before the pages.
const VAULT_LIST_PAGE_MAX_BYTES: usize = 96 * 1024;

/// A secret's place in VAULT_LIST's order: the newest write first (`updated_at` descending), then
/// `created_at` descending and `key` ascending. Its `cursor` is the hex of the three, so a caller
/// passes it back as it is, in a query string too.
#[derive(Debug, Clone, PartialEq, Eq)]
struct VaultListPlace {
    updated_at: String,
    created_at: String,
    key: String,
}

impl VaultListPlace {
    fn cursor(&self) -> String {
        hex::encode(format!(
            "{}\u{1f}{}\u{1f}{}",
            self.updated_at, self.created_at, self.key
        ))
    }

    fn parse(cursor: &str) -> Option<Self> {
        let text = String::from_utf8(hex::decode(cursor.trim()).ok()?).ok()?;
        let mut parts = text.splitn(3, '\u{1f}');
        Some(Self {
            updated_at: parts.next()?.to_string(),
            created_at: parts.next()?.to_string(),
            key: parts.next()?.to_string(),
        })
    }

    /// Whether this place comes after `other` in the listing's order.
    fn after(&self, other: &Self) -> bool {
        other
            .updated_at
            .cmp(&self.updated_at)
            .then_with(|| other.created_at.cmp(&self.created_at))
            .then_with(|| self.key.cmp(&other.key))
            .is_gt()
    }
}

fn handle_delete(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known: &HashSet<String>,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    let request: VaultScopedKeyRequest = serde_json::from_value(msg.payload.clone())?;
    validate_key(&request.key)?;
    let tenant = validate_request_tenant(&request.tenant_id)?;
    let pre_metadata = store.get_record(&request.key)?.map(|r| r.metadata);
    ensure_in_tenant(pre_metadata.as_ref(), tenant)?;
    // Auth: admin/architect can delete anything; non-admin can only delete
    // secrets dedicated to their own ILK.
    if !caller.is_well_known_admin(well_known) {
        let Some(existing_metadata) = pre_metadata.as_ref() else {
            return Err(VaultError::Unauthorized);
        };
        let owner_ilk = secret_owner_ilk(existing_metadata);
        match (owner_ilk, caller.ilk_id.as_deref()) {
            (Some(owner), Some(self_ilk)) if owner == self_ilk => {}
            _ => return Err(VaultError::Unauthorized),
        }
    }
    store.delete(&request.key, caller)?;
    let broadcast = pre_metadata.as_ref().and_then(|metadata| {
        build_secret_changed_payload(
            VaultSecretOp::Delete,
            &request.key,
            metadata,
            None,
            // After delete the version is gone; report 0 to signal absence.
            0,
            hive_id,
        )
    });
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": request.key,
            "deleted": true,
        }),
        broadcast,
        owner: pre_metadata
            .as_ref()
            .and_then(secret_owner_ilk)
            .map(str::to_string),
    })
}

fn handle_rotate(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known: &HashSet<String>,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    let request: VaultRotateRequest = serde_json::from_value(msg.payload.clone())?;
    validate_key(&request.key)?;
    let tenant = validate_request_tenant(&request.tenant_id)?;
    let record = store.get_record(&request.key)?;
    let reserved = record.as_ref().is_some_and(SecretRecord::reserved);
    let pre_metadata = record.map(|r| r.metadata);
    ensure_in_tenant(pre_metadata.as_ref(), tenant)?;
    if !caller.is_well_known_admin(well_known) {
        let Some(existing_metadata) = pre_metadata.as_ref() else {
            return Err(VaultError::Unauthorized);
        };
        let owner_ilk = secret_owner_ilk(existing_metadata);
        match (owner_ilk, caller.ilk_id.as_deref()) {
            (Some(owner), Some(self_ilk)) if owner == self_ilk => {}
            _ => return Err(VaultError::Unauthorized),
        }
    }
    // A rotation keeps the value before for a rollback; a reserved key has none.
    if reserved {
        return Err(VaultError::InvalidRequest(format!(
            "the key '{}' is reserved and holds no value yet: a put gives it its first",
            request.key
        )));
    }
    let value_bytes = serde_json::to_vec(&request.value)?;
    if value_bytes.len() > MAX_SECRET_VALUE_BYTES {
        return Err(VaultError::InvalidRequest(
            "secret value exceeds 1 MiB".to_string(),
        ));
    }
    let result = store.rotate(&request.key, request.value, caller)?;
    let broadcast = pre_metadata.as_ref().and_then(|metadata| {
        build_secret_changed_payload(
            VaultSecretOp::Rotate,
            &request.key,
            metadata,
            None,
            result.current_version,
            hive_id,
        )
    });
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": request.key,
            "rotated_at": result.rotated_at,
            "current_version": result.current_version,
            "previous_version": result.previous_version,
        }),
        broadcast,
        owner: pre_metadata
            .as_ref()
            .and_then(secret_owner_ilk)
            .map(str::to_string),
    })
}

fn handle_rollback(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known: &HashSet<String>,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    let request: VaultScopedKeyRequest = serde_json::from_value(msg.payload.clone())?;
    validate_key(&request.key)?;
    let tenant = validate_request_tenant(&request.tenant_id)?;
    let pre_metadata = store.get_record(&request.key)?.map(|r| r.metadata);
    ensure_in_tenant(pre_metadata.as_ref(), tenant)?;
    if !caller.is_well_known_admin(well_known) {
        let Some(existing_metadata) = pre_metadata.as_ref() else {
            return Err(VaultError::Unauthorized);
        };
        let owner_ilk = secret_owner_ilk(existing_metadata);
        match (owner_ilk, caller.ilk_id.as_deref()) {
            (Some(owner), Some(self_ilk)) if owner == self_ilk => {}
            _ => return Err(VaultError::Unauthorized),
        }
    }
    let result = store.rollback(&request.key, caller)?;
    let broadcast = pre_metadata.as_ref().and_then(|metadata| {
        build_secret_changed_payload(
            VaultSecretOp::Rollback,
            &request.key,
            metadata,
            None,
            result.current_version,
            hive_id,
        )
    });
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": request.key,
            "current_version": result.current_version,
            "previous_version": result.previous_version,
        }),
        broadcast,
        owner: pre_metadata
            .as_ref()
            .and_then(secret_owner_ilk)
            .map(str::to_string),
    })
}

fn handle_put(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known: &HashSet<String>,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    // Model D': only well-known admin ILKs (SY.admin, SY.architect) can
    // write to vault. Other nodes consume secrets via resolve_resource.
    if !caller.is_well_known_admin(well_known) {
        return Err(VaultError::Unauthorized);
    }
    let request: fluxbee_sdk::VaultPutRequest = serde_json::from_value(msg.payload.clone())?;
    validate_key(&request.key)?;
    validate_metadata(&request.metadata)?;
    let value_bytes = serde_json::to_vec(&request.value)?;
    if value_bytes.len() > MAX_SECRET_VALUE_BYTES {
        return Err(VaultError::InvalidRequest(
            "secret value exceeds 1 MiB".to_string(),
        ));
    }
    let previous = store
        .get_record(&request.key)?
        .map(|record| record.metadata);
    let mut metadata = request.metadata;
    // An update keeps who uses the secret unless the put names it (docs/ilk-tenant-model-v1.md
    // §2.2): a new value never turns a restricted secret into a general one. Otherwise only
    // VAULT_ASSIGN changes the nodes.
    if let Some(previous) = previous.as_ref() {
        let names_users =
            secret_owner_ilk(&metadata).is_some() || !metadata.assigned_ilks.is_empty();
        if !names_users && previous.tenant_id.trim() == metadata.tenant_id.trim() {
            metadata.ilk = previous.ilk.clone();
            metadata.owner_ilk = previous.owner_ilk.clone();
            metadata.assigned_ilks = previous.assigned_ilks.clone();
        }
    }
    let metadata_for_broadcast = metadata.clone();
    let owner = secret_owner_ilk(&metadata).map(str::to_string);
    let (version, changed) = store.put(&request.key, request.value, metadata, caller)?;
    // Only emit a broadcast when something actually changed. Idempotent
    // re-puts (same value) return changed=false and version unchanged —
    // emitting an event for those would spam consumers with no-ops.
    let broadcast = if changed {
        build_secret_changed_payload(
            VaultSecretOp::Put,
            &request.key,
            &metadata_for_broadcast,
            previous.as_ref(),
            version,
            hive_id,
        )
    } else {
        None
    };
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": request.key,
            "version": version,
            "changed": changed,
        }),
        broadcast,
        owner,
    })
}

/// VAULT_ASSIGN: replace the nodes a secret is assigned to, in the tenant the request names; the
/// value, its version and the owner stay. Administrative, like a put. Everyone who had it or has
/// it now is told (docs/ilk-tenant-model-v1.md §2.2).
fn handle_assign(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known: &HashSet<String>,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    if !caller.is_well_known_admin(well_known) {
        return Err(VaultError::Unauthorized);
    }
    let request: fluxbee_sdk::VaultAssignRequest = serde_json::from_value(msg.payload.clone())?;
    validate_key(&request.key)?;
    let tenant = validate_request_tenant(&request.tenant_id)?;
    let resource_type = match request.resource_type.as_deref().map(str::trim) {
        None => None,
        Some("") => {
            return Err(VaultError::InvalidRequest(
                "resource_type must not be empty".to_string(),
            ))
        }
        Some(resource_type) => Some(resource_type),
    };
    let record = store.get_record(&request.key)?;
    ensure_in_tenant(record.as_ref().map(|record| &record.metadata), tenant)?;
    let mut assigned: Vec<String> = request
        .assigned_ilks
        .iter()
        .map(|ilk| ilk.trim().to_string())
        .filter(|ilk| !ilk.is_empty())
        .collect();
    assigned.sort_unstable();
    assigned.dedup();
    let Some(record) = record else {
        // Not there yet: reserved for its nodes when the request names its type.
        let Some(resource_type) = resource_type else {
            return Err(VaultError::KeyNotFound);
        };
        return reserve_key(
            store,
            &request.key,
            tenant,
            resource_type,
            assigned,
            caller,
            hive_id,
        );
    };
    if let Some(resource_type) = resource_type {
        let found = record
            .metadata
            .resource_type
            .as_deref()
            .map(str::trim)
            .unwrap_or_default();
        if found != resource_type {
            return Err(VaultError::ResourceTypeMismatch(format!(
                "the key '{}' is of resource_type {found}, not {resource_type}",
                request.key
            )));
        }
    }
    let has_value = !record.reserved();
    let previous = record.metadata;
    let mut metadata = previous.clone();
    metadata.assigned_ilks = assigned;
    validate_metadata(&metadata)?;
    let (version, changed) = store.set_assigned(&request.key, metadata.clone(), caller)?;
    let broadcast = if changed {
        build_secret_changed_payload(
            VaultSecretOp::Assign,
            &request.key,
            &metadata,
            Some(&previous),
            version,
            hive_id,
        )
    } else {
        None
    };
    let owner = secret_owner_ilk(&metadata).map(str::to_string);
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": request.key,
            "assigned_ilks": metadata.assigned_ilks,
            "general": is_general_secret(&metadata),
            "changed": changed,
            "has_value": has_value,
        }),
        broadcast,
        owner,
    })
}

/// A key reserved for the nodes a VAULT_ASSIGN names (FINDINGS A-424): in the request's tenant, of
/// the type it names, with no value until a put gives it one. Never general: it needs a node, and
/// each node it names is told, as by any assignment.
fn reserve_key(
    store: &mut VaultStore,
    key: &str,
    tenant: &str,
    resource_type: &str,
    assigned: Vec<String>,
    caller: &Caller,
    hive_id: &str,
) -> VaultResult<HandlerOutcome> {
    if assigned.is_empty() {
        return Err(VaultError::InvalidRequest(
            "a key is reserved for the nodes it is assigned to: name one in assigned_ilks"
                .to_string(),
        ));
    }
    let metadata = VaultMetadata {
        tenant_id: tenant.to_string(),
        owner_ilk: String::new(),
        resource_type: Some(resource_type.to_string()),
        ilk: None,
        assigned_ilks: assigned,
        description: None,
        created_by: None,
        created_at: None,
        updated_at: None,
        tags: Vec::new(),
    };
    validate_metadata(&metadata)?;
    store.reserve(key, metadata.clone(), caller)?;
    let broadcast = build_secret_changed_payload(
        VaultSecretOp::Assign,
        key,
        &metadata,
        None,
        RESERVED_VERSION,
        hive_id,
    );
    Ok(HandlerOutcome {
        response: json!({
            "status": "ok",
            "key": key,
            "assigned_ilks": metadata.assigned_ilks,
            "general": false,
            "changed": true,
            "has_value": false,
        }),
        broadcast,
        owner: None,
    })
}

/// A reserved key's first value is of the type it was reserved for (FINDINGS A-424): its node reads
/// it by that type.
fn ensure_reserved_type(
    key: &str,
    reserved: &VaultMetadata,
    given: &VaultMetadata,
) -> VaultResult<()> {
    let reserved = reserved
        .resource_type
        .as_deref()
        .map(str::trim)
        .unwrap_or_default();
    let given = given
        .resource_type
        .as_deref()
        .map(str::trim)
        .unwrap_or_default();
    if reserved == given {
        return Ok(());
    }
    Err(VaultError::ResourceTypeMismatch(format!(
        "the key '{key}' is reserved for resource_type {reserved}: a put of {given} is refused"
    )))
}

/// Build the broadcast payload from the secret's metadata. Returns `None`
/// when metadata is missing `resource_type` (legacy/incomplete records),
/// since downstream consumers filter by `resource_type`. `previous` is the metadata before this
/// change, when it changed who reads the secret: the nodes it had and the ones it has now are all
/// told, and so is every node of the tenant when it was or is general.
fn build_secret_changed_payload(
    op: VaultSecretOp,
    key: &str,
    metadata: &VaultMetadata,
    previous: Option<&VaultMetadata>,
    version: i64,
    hive_id: &str,
) -> Option<VaultSecretChangedPayload> {
    let resource_type = metadata.resource_type.clone()?;
    // The previous owner, when the change took it away, is told like a node that lost it.
    let previous_owner = previous
        .and_then(secret_owner_ilk)
        .filter(|owner| Some(*owner) != secret_owner_ilk(metadata));
    let mut assigned_ilks: Vec<String> = metadata
        .assigned_ilks
        .iter()
        .chain(
            previous
                .into_iter()
                .flat_map(|previous| previous.assigned_ilks.iter()),
        )
        .map(String::as_str)
        .chain(previous_owner)
        .map(|ilk| ilk.trim().to_string())
        .filter(|ilk| !ilk.is_empty())
        .collect();
    assigned_ilks.sort_unstable();
    assigned_ilks.dedup();
    Some(VaultSecretChangedPayload {
        op,
        resource_type,
        tenant_id: metadata.tenant_id.clone(),
        ilk: metadata.ilk.clone().filter(|v| !v.is_empty()),
        assigned_ilks,
        general: is_general_secret(metadata) || previous.is_some_and(is_general_secret),
        version,
        key: key.to_string(),
        hive_id: hive_id.to_string(),
        at_ms: now_epoch_ms(),
    })
}

/// Extract the canonical owner ILK from a metadata record, preferring the
/// new `ilk` field (Model D') and falling back to the legacy `owner_ilk`
/// string for transitional reads of secrets written by the old schema.
fn secret_owner_ilk(metadata: &VaultMetadata) -> Option<&str> {
    if let Some(ilk) = metadata
        .ilk
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return Some(ilk);
    }
    let legacy = metadata.owner_ilk.trim();
    if legacy.is_empty() {
        None
    } else {
        Some(legacy)
    }
}

/// `tenant_active` is the tenant check (`ensure_tenant_active`), passed in so the handler stays
/// testable without an identity SHM.
fn handle_get(
    store: &mut VaultStore,
    msg: &Message,
    caller: &Caller,
    well_known_system: &HashSet<String>,
    include_value: bool,
    tenant_active: &dyn Fn(&str) -> VaultResult<()>,
) -> VaultResult<Value> {
    let key = request_key_required(&msg.payload)?;
    validate_key(&key)?;
    let record = store.get_record(&key)?.ok_or(VaultError::KeyNotFound)?;
    // The value goes out under the read rules, and only while its tenant is active. The metadata
    // follows the list rule: whoever may list sees it (`VaultStore::list`), and it carries no value.
    if include_value {
        authorize_read(caller, &record.metadata, well_known_system)?;
        tenant_active(&record.metadata.tenant_id)?;
    }
    // A key reserved for its node reads as no value: the node waits for the put that gives it one.
    let has_value = !record.reserved();
    let mut payload = json!({
        "status": "ok",
        "key": record.key,
        "metadata": record.metadata,
        "version": record.version,
        "has_value": has_value,
        "last_accessed_at": record.last_accessed_at,
        "access_count": record.access_count,
    });
    if include_value && has_value {
        let value = store.decrypt_value(&record.current_nonce, &record.current_ciphertext)?;
        payload["value"] = value;
        store.mark_accessed(&key)?;
    }
    store.audit(
        if include_value {
            MSG_VAULT_GET
        } else {
            MSG_VAULT_GET_METADATA
        },
        Some(&key),
        caller,
        if include_value && !has_value {
            "no_value"
        } else {
            "success"
        },
        None,
    )?;
    Ok(payload)
}

impl VaultStore {
    fn open(db_path: &Path, key: &[u8; 32]) -> VaultResult<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // VA-F9b: lock the at-rest DB to 0600 (SQLite creates it 0644 by default). The rows
        // are AES-256-GCM ciphertext so 0644 leaks no plaintext without the (already-0600)
        // master key, but defense-in-depth keeps the encrypted blobs owner-only too. The WAL
        // journal_mode above has already materialized the -wal/-shm sidecars (which carry the
        // same ciphertext), so tighten all three; best-effort — a chmod failure must not stop
        // the vault from serving.
        for suffix in ["", "-wal", "-shm"] {
            let path = if suffix.is_empty() {
                db_path.to_path_buf()
            } else {
                let mut name = db_path.as_os_str().to_os_string();
                name.push(suffix);
                std::path::PathBuf::from(name)
            };
            if path.exists() {
                if let Err(err) = fs::set_permissions(&path, fs::Permissions::from_mode(0o600)) {
                    tracing::warn!(path = %path.display(), error = %err, "sy-vault could not tighten DB file permissions to 0600");
                }
            }
        }
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER NOT NULL
            );
            INSERT INTO schema_version (version)
                SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM schema_version);

            CREATE TABLE IF NOT EXISTS secrets (
                key TEXT PRIMARY KEY,
                metadata_json TEXT NOT NULL,
                version INTEGER NOT NULL,
                current_nonce BLOB NOT NULL,
                current_ciphertext BLOB NOT NULL,
                previous_nonce BLOB,
                previous_ciphertext BLOB,
                previous_version INTEGER,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                last_accessed_at TEXT,
                access_count INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS audit_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                operation TEXT NOT NULL,
                key TEXT,
                caller_l2_name TEXT,
                caller_ilk TEXT,
                caller_tenant_id TEXT,
                result TEXT NOT NULL,
                error_code TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_audit_key ON audit_log(key);
            CREATE INDEX IF NOT EXISTS idx_audit_caller ON audit_log(caller_ilk);
            CREATE INDEX IF NOT EXISTS idx_audit_operation ON audit_log(operation);
            "#,
        )?;
        Ok(Self {
            conn,
            cipher: Aes256Gcm::new_from_slice(key)
                .map_err(|_| VaultError::InvalidMasterKey("invalid AES key".to_string()))?,
        })
    }

    fn put(
        &mut self,
        key: &str,
        value: Value,
        mut metadata: VaultMetadata,
        caller: &Caller,
    ) -> VaultResult<(i64, bool)> {
        let now = Utc::now().to_rfc3339();
        metadata.created_by = caller.ilk_id.clone();
        metadata.updated_at = Some(now.clone());

        let existing = self.get_record(key)?;
        if let Some(existing) = existing {
            // Checked before the no-op shortcut: a put of the same value under another tenant
            // must not answer ok as if the caller held the key.
            if existing.metadata.tenant_id.trim() != metadata.tenant_id.trim() {
                return Err(VaultError::KeyTaken);
            }
            if existing.reserved() {
                // Its first value: of the type it was reserved for.
                ensure_reserved_type(key, &existing.metadata, &metadata)?;
            } else {
                let current_value =
                    self.decrypt_value(&existing.current_nonce, &existing.current_ciphertext)?;
                if current_value == value {
                    self.audit(MSG_VAULT_PUT, Some(key), caller, "noop", None)?;
                    return Ok((existing.version, false));
                }
            }
            metadata.created_at = existing.metadata.created_at.clone().or(Some(now.clone()));
            let (nonce, ciphertext) = self.encrypt_value(&value)?;
            let metadata_json = serde_json::to_string(&metadata)?;
            let version = existing.version.saturating_add(1);
            // The value before becomes the one a rollback goes back to; a reserved key had none.
            let previous = (!existing.reserved()).then_some((
                existing.current_nonce,
                existing.current_ciphertext,
                existing.version,
            ));
            let (previous_nonce, previous_ciphertext, previous_version) = match previous {
                Some((nonce, ciphertext, version)) => {
                    (Some(nonce), Some(ciphertext), Some(version))
                }
                None => (None, None, None),
            };
            let tx = self.conn.transaction()?;
            tx.execute(
                r#"
                UPDATE secrets
                   SET metadata_json = ?2,
                       version = ?3,
                       current_nonce = ?4,
                       current_ciphertext = ?5,
                       previous_nonce = ?6,
                       previous_ciphertext = ?7,
                       previous_version = ?8,
                       updated_at = ?9
                 WHERE key = ?1
                "#,
                params![
                    key,
                    metadata_json,
                    version,
                    nonce,
                    ciphertext,
                    previous_nonce,
                    previous_ciphertext,
                    previous_version,
                    now
                ],
            )?;
            audit_with_tx(&tx, MSG_VAULT_PUT, Some(key), caller, "success", None)?;
            tx.commit()?;
            return Ok((version, true));
        }

        metadata.created_at = Some(now.clone());
        let (nonce, ciphertext) = self.encrypt_value(&value)?;
        let metadata_json = serde_json::to_string(&metadata)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            r#"
            INSERT INTO secrets (
                key, metadata_json, version, current_nonce, current_ciphertext,
                created_at, updated_at, access_count
            ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?5, 0)
            "#,
            params![key, metadata_json, nonce, ciphertext, now],
        )?;
        audit_with_tx(&tx, MSG_VAULT_PUT, Some(key), caller, "success", None)?;
        tx.commit()?;
        Ok((1, true))
    }

    fn get_record(&self, key: &str) -> VaultResult<Option<SecretRecord>> {
        self.conn
            .query_row(
                r#"
                SELECT key, metadata_json, version, current_nonce, current_ciphertext,
                       previous_nonce, previous_ciphertext, previous_version,
                       access_count, last_accessed_at
                  FROM secrets
                 WHERE key = ?1
                "#,
                params![key],
                |row| {
                    let metadata_json: String = row.get(1)?;
                    let metadata =
                        serde_json::from_str::<VaultMetadata>(&metadata_json).map_err(|err| {
                            rusqlite::Error::FromSqlConversionFailure(
                                1,
                                rusqlite::types::Type::Text,
                                Box::new(err),
                            )
                        })?;
                    Ok(SecretRecord {
                        key: row.get(0)?,
                        metadata,
                        version: row.get(2)?,
                        current_nonce: row.get(3)?,
                        current_ciphertext: row.get(4)?,
                        previous_nonce: row.get(5)?,
                        previous_ciphertext: row.get(6)?,
                        previous_version: row.get(7)?,
                        access_count: row.get(8)?,
                        last_accessed_at: row.get(9)?,
                    })
                },
            )
            .optional()
            .map_err(VaultError::from)
    }

    /// Reserve `key` for the nodes its metadata names (`handle_assign` with a resource type): of
    /// its resource type, with no value (version 0 and no ciphertext) until a put gives it its
    /// first.
    fn reserve(
        &mut self,
        key: &str,
        mut metadata: VaultMetadata,
        caller: &Caller,
    ) -> VaultResult<()> {
        let now = Utc::now().to_rfc3339();
        metadata.created_by = caller.ilk_id.clone();
        metadata.created_at = Some(now.clone());
        metadata.updated_at = Some(now.clone());
        let metadata_json = serde_json::to_string(&metadata)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            r#"
            INSERT INTO secrets (
                key, metadata_json, version, current_nonce, current_ciphertext,
                created_at, updated_at, access_count
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 0)
            "#,
            params![
                key,
                metadata_json,
                RESERVED_VERSION,
                Vec::<u8>::new(),
                Vec::<u8>::new(),
                now
            ],
        )?;
        audit_with_tx(&tx, MSG_VAULT_ASSIGN, Some(key), caller, "reserved", None)?;
        tx.commit()?;
        Ok(())
    }

    /// The first secrets `filter` matches, up to its limit (200 without one): the tests' listing.
    /// Every listing the vault answers or makes pages (`list_page`), the boot's included (A-200).
    #[cfg(test)]
    fn list(&self, filter: VaultFilter, caller: &Caller) -> VaultResult<Vec<VaultSecretSummary>> {
        let limit = vault_list_limit(&filter);
        Ok(self
            .matching(&filter, caller)?
            .into_iter()
            .take(limit)
            .map(|(_, summary)| summary)
            .collect())
    }

    /// One page of the secrets `filter` matches (FINDINGS A-198): after `cursor` (a `next_cursor`
    /// of the page before), at most the filter's limit, and at most `VAULT_LIST_PAGE_MAX_BYTES`,
    /// so the answer always fits the mesh's frame; `next_cursor` while secrets follow and `total`,
    /// how many it matches in all. A secret written while its caller pages moves to the front, so
    /// a later page does not list it again.
    fn list_page(
        &self,
        filter: VaultFilter,
        caller: &Caller,
        cursor: Option<String>,
    ) -> VaultResult<mesh_reply::ListPage> {
        let ask = PageAsk {
            limit: Some(vault_list_limit(&filter)),
            cursor,
        };
        let rows = self
            .matching(&filter, caller)?
            .into_iter()
            .map(|(place, summary)| {
                serde_json::to_value(summary).map(|summary| (place.cursor(), summary))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(mesh_reply::list_page(
            rows,
            &ask,
            VAULT_LIST_PAGE_MAX_BYTES,
            |row, cursor| match (VaultListPlace::parse(row), VaultListPlace::parse(cursor)) {
                (Some(row), Some(cursor)) => row.after(&cursor),
                // A cursor this vault did not write starts nothing: every row follows it.
                _ => true,
            },
        ))
    }

    /// Every secret `filter` matches, each with its place in the listing's order: one read of the
    /// whole table.
    fn matching(
        &self,
        filter: &VaultFilter,
        caller: &Caller,
    ) -> VaultResult<Vec<(VaultListPlace, VaultSecretSummary)>> {
        #[cfg(test)]
        SECRETS_TABLE_READS.with(|reads| reads.set(reads.get() + 1));
        // Order most-recently-WRITTEN first so the consumer-resolution path (VaultClient
        // ::resolve_resource -> list_then_get_first, which takes the FIRST match holding a value)
        // selects the freshest secret when several share the same (resource_type, tenant, ilk) — the
        // VA-J'-2e "most-recent-pool-wins" contract (resolve_resource's doc-comment promises
        // "most recent"). The prior `ORDER BY key` returned the alphabetically-first key.
        // We sort by `updated_at` (not `created_at`): `created_at` is frozen at INSERT and is
        // NOT bumped by a same-key re-put/rotate, so ordering by it would let a just-rewritten
        // key lose to an older-created sibling; `updated_at` is set on every write, giving true
        // last-write-wins. `created_at` then `key` are deterministic tiebreaks. Both columns are
        // NOT NULL and RFC3339, so lexical DESC == chronological DESC.
        let mut stmt = self.conn.prepare(
            r#"
            SELECT key, metadata_json, version, access_count, last_accessed_at,
                   updated_at, created_at
              FROM secrets
             ORDER BY updated_at DESC, created_at DESC, key ASC
            "#,
        )?;
        let mut rows = stmt.query([])?;
        let mut summaries = Vec::new();
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            if let Some(prefix) = filter.prefix.as_deref() {
                if !key.starts_with(prefix) {
                    continue;
                }
            }
            let metadata_json: String = row.get(1)?;
            let metadata: VaultMetadata = serde_json::from_str(&metadata_json)?;
            if let Some(tenant_id) = filter.tenant_id.as_deref() {
                if metadata.tenant_id != tenant_id {
                    continue;
                }
            }
            // Model D' filter: resource_type
            if let Some(resource_type) = filter.resource_type.as_deref() {
                let resource_matches = metadata
                    .resource_type
                    .as_deref()
                    .map(|v| v == resource_type)
                    .unwrap_or(false);
                if !resource_matches {
                    continue;
                }
            }
            // Model D' filter: ilk — `Some("")` means "general only" (no owner and no assigned
            // node), `Some("ilk:...")` means "dedicated to that ILK", `None` means "don't filter".
            if let Some(ilk_filter) = filter.ilk.as_deref() {
                if ilk_filter.is_empty() {
                    if !is_general_secret(&metadata) {
                        continue;
                    }
                } else if secret_owner_ilk(&metadata) != Some(ilk_filter) {
                    continue;
                }
            }
            if let Some(assigned) = filter.assigned_ilk.as_deref() {
                if !metadata
                    .assigned_ilks
                    .iter()
                    .any(|ilk| ilk.trim() == assigned.trim())
                {
                    continue;
                }
            }
            if !filter
                .tags
                .iter()
                .all(|tag| metadata.tags.iter().any(|candidate| candidate == tag))
            {
                continue;
            }
            // Model D': list is open. Anyone in the hive can see metadata of
            // any secret. The protection is on `vault_get` plaintext, not on
            // the list of keys.
            let _ = caller; // silence unused warning in this loop scope
            let place = VaultListPlace {
                updated_at: row.get(5)?,
                created_at: row.get(6)?,
                key: key.clone(),
            };
            let version: i64 = row.get(2)?;
            summaries.push((
                place,
                VaultSecretSummary {
                    key,
                    metadata,
                    version,
                    has_value: version != RESERVED_VERSION,
                    access_count: row.get(3)?,
                    last_accessed_at: row.get(4)?,
                },
            ));
        }
        Ok(summaries)
    }

    /// Rewrite a secret's metadata for VAULT_ASSIGN: the value and its version stay. Answers the
    /// version and whether the assignment changed.
    fn set_assigned(
        &mut self,
        key: &str,
        mut metadata: VaultMetadata,
        caller: &Caller,
    ) -> VaultResult<(i64, bool)> {
        let existing = self.get_record(key)?.ok_or(VaultError::KeyNotFound)?;
        if existing.metadata.assigned_ilks == metadata.assigned_ilks {
            self.audit(MSG_VAULT_ASSIGN, Some(key), caller, "noop", None)?;
            return Ok((existing.version, false));
        }
        let now = Utc::now().to_rfc3339();
        metadata.updated_at = Some(now.clone());
        let metadata_json = serde_json::to_string(&metadata)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE secrets SET metadata_json = ?2, updated_at = ?3 WHERE key = ?1",
            params![key, metadata_json, now],
        )?;
        audit_with_tx(&tx, MSG_VAULT_ASSIGN, Some(key), caller, "success", None)?;
        tx.commit()?;
        Ok((existing.version, true))
    }

    fn delete(&mut self, key: &str, caller: &Caller) -> VaultResult<()> {
        let tx = self.conn.transaction()?;
        let deleted = tx.execute("DELETE FROM secrets WHERE key = ?1", params![key])?;
        if deleted == 0 {
            return Err(VaultError::KeyNotFound);
        }
        audit_with_tx(&tx, MSG_VAULT_DELETE, Some(key), caller, "success", None)?;
        tx.commit()?;
        Ok(())
    }

    fn rotate(
        &mut self,
        key: &str,
        value: Value,
        caller: &Caller,
    ) -> VaultResult<VaultRotateResult> {
        let existing = self.get_record(key)?.ok_or(VaultError::KeyNotFound)?;
        let mut metadata = existing.metadata;
        let now = Utc::now().to_rfc3339();
        metadata.updated_at = Some(now.clone());
        let metadata_json = serde_json::to_string(&metadata)?;
        let (nonce, ciphertext) = self.encrypt_value(&value)?;
        let previous_version = existing.version;
        let current_version = existing.version.saturating_add(1);
        let tx = self.conn.transaction()?;
        tx.execute(
            r#"
            UPDATE secrets
               SET metadata_json = ?2,
                   version = ?3,
                   current_nonce = ?4,
                   current_ciphertext = ?5,
                   previous_nonce = ?6,
                   previous_ciphertext = ?7,
                   previous_version = ?8,
                   updated_at = ?9
             WHERE key = ?1
            "#,
            params![
                key,
                metadata_json,
                current_version,
                nonce,
                ciphertext,
                existing.current_nonce,
                existing.current_ciphertext,
                previous_version,
                now
            ],
        )?;
        audit_with_tx(&tx, MSG_VAULT_ROTATE, Some(key), caller, "success", None)?;
        tx.commit()?;
        Ok(VaultRotateResult {
            rotated_at: Utc::now().to_rfc3339(),
            current_version,
            previous_version,
        })
    }

    fn rollback(&mut self, key: &str, caller: &Caller) -> VaultResult<VaultRollbackResult> {
        let existing = self.get_record(key)?.ok_or(VaultError::KeyNotFound)?;
        let previous_nonce = existing
            .previous_nonce
            .ok_or(VaultError::NoPreviousVersion)?;
        let previous_ciphertext = existing
            .previous_ciphertext
            .ok_or(VaultError::NoPreviousVersion)?;
        let previous_version = existing
            .previous_version
            .ok_or(VaultError::NoPreviousVersion)?;
        let mut metadata = existing.metadata;
        metadata.updated_at = Some(Utc::now().to_rfc3339());
        let metadata_json = serde_json::to_string(&metadata)?;
        let old_current_version = existing.version;
        let tx = self.conn.transaction()?;
        tx.execute(
            r#"
            UPDATE secrets
               SET metadata_json = ?2,
                   version = ?3,
                   current_nonce = ?4,
                   current_ciphertext = ?5,
                   previous_nonce = ?6,
                   previous_ciphertext = ?7,
                   previous_version = ?8,
                   updated_at = ?9
             WHERE key = ?1
            "#,
            params![
                key,
                metadata_json,
                previous_version,
                previous_nonce,
                previous_ciphertext,
                existing.current_nonce,
                existing.current_ciphertext,
                old_current_version,
                Utc::now().to_rfc3339()
            ],
        )?;
        audit_with_tx(&tx, MSG_VAULT_ROLLBACK, Some(key), caller, "success", None)?;
        tx.commit()?;
        Ok(VaultRollbackResult {
            current_version: previous_version,
            previous_version: old_current_version,
        })
    }

    fn mark_accessed(&self, key: &str) -> VaultResult<()> {
        self.conn.execute(
            "UPDATE secrets SET last_accessed_at = ?2, access_count = access_count + 1 WHERE key = ?1",
            params![key, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    fn audit(
        &self,
        operation: &str,
        key: Option<&str>,
        caller: &Caller,
        result: &str,
        error_code: Option<&str>,
    ) -> VaultResult<()> {
        audit_with_conn(&self.conn, operation, key, caller, result, error_code)
    }

    fn encrypt_value(&self, value: &Value) -> VaultResult<(Vec<u8>, Vec<u8>)> {
        let plaintext = serde_json::to_vec(value)?;
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ciphertext = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce), plaintext.as_slice())
            .map_err(|_| VaultError::Encryption)?;
        Ok((nonce.to_vec(), ciphertext))
    }

    fn decrypt_value(&self, nonce: &[u8], ciphertext: &[u8]) -> VaultResult<Value> {
        if nonce.len() != 12 {
            return Err(VaultError::Encryption);
        }
        let plaintext = self
            .cipher
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .map_err(|_| VaultError::Encryption)?;
        Ok(serde_json::from_slice(&plaintext)?)
    }
}

fn audit_with_conn(
    conn: &Connection,
    operation: &str,
    key: Option<&str>,
    caller: &Caller,
    result: &str,
    error_code: Option<&str>,
) -> VaultResult<()> {
    conn.execute(
        r#"
        INSERT INTO audit_log (
            timestamp, operation, key, caller_l2_name, caller_ilk,
            caller_tenant_id, result, error_code
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        "#,
        params![
            Utc::now().to_rfc3339(),
            operation,
            key,
            caller.l2_name.as_deref(),
            caller.ilk_id.as_deref(),
            caller.tenant_id.as_deref(),
            result,
            error_code,
        ],
    )?;
    Ok(())
}

fn audit_with_tx(
    tx: &rusqlite::Transaction<'_>,
    operation: &str,
    key: Option<&str>,
    caller: &Caller,
    result: &str,
    error_code: Option<&str>,
) -> VaultResult<()> {
    tx.execute(
        r#"
        INSERT INTO audit_log (
            timestamp, operation, key, caller_l2_name, caller_ilk,
            caller_tenant_id, result, error_code
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        "#,
        params![
            Utc::now().to_rfc3339(),
            operation,
            key,
            caller.l2_name.as_deref(),
            caller.ilk_id.as_deref(),
            caller.tenant_id.as_deref(),
            result,
            error_code,
        ],
    )?;
    Ok(())
}

/// Who is asking: the router-stamped node name and the ILK the request claims (`meta.src_ilk`,
/// which the caller computes: deterministic for SY, from its env for AI/IO/WF), which must be the
/// one registered for that node (`check_caller_binding`), enriched with its tenant and type from
/// the identity SHM. A request with no ILK goes on unresolved: it reads nothing but what is open.
fn resolve_caller(config_dir: &Path, msg: &Message) -> VaultResult<Caller> {
    // Exactly as stamped: node names are exact strings everywhere (router, identity, orchestrator).
    let l2_name = msg
        .source_l2_name()
        .filter(|v| !v.is_empty())
        .map(ToString::to_string);
    let ilk_id = msg
        .meta
        .src_ilk
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string);
    let mut caller = Caller {
        l2_name: l2_name.clone(),
        ilk_id: ilk_id.clone(),
        tenant_id: None,
        ilk_type: None,
    };
    let Some(ilk_id) = ilk_id else {
        return Ok(caller);
    };
    let snapshot = list_ilks_from_hive_config(config_dir).ok();
    let registered = snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.ilks.iter().find(|ilk| ilk.ilk_id == ilk_id));
    check_caller_binding(l2_name.as_deref(), &ilk_id, registered)?;
    if let Some(ilk) = registered {
        caller.tenant_id = Some(ilk.tenant_id.clone());
        caller.ilk_type = Some(ilk.ilk_type.clone());
    }
    Ok(caller)
}

/// The claimed ILK must be the sending node's (io.web spec §21, phase 0): a system node's is derived
/// from its name, so it proves itself without the SHM (the core reads its keys at boot); any other
/// node's is the one identity registered for its name. `registered` is the SHM's entry for the
/// claimed ILK, if any. Names compare exactly: two names that differ only in case are two nodes.
///
/// How far this reaches (FINDINGS A-65): across hives the stamped name is authenticated (the WAN
/// router canonicalizes it to `role@<cert-bound hive>`, EDGE-01), so a compromised spoke can no longer
/// act as SY.admin or as another hive's node. On one host the name is still the one the process
/// declared in its HELLO (binding it to the process is P-1), and managed nodes run as root (A-60).
fn check_caller_binding(
    l2_name: Option<&str>,
    ilk_id: &str,
    registered: Option<&fluxbee_sdk::identity::IdentityIlkOption>,
) -> VaultResult<()> {
    let Some(l2_name) = l2_name else {
        return Err(VaultError::CallerMismatch(format!(
            "claims {ilk_id} without a router-stamped node name"
        )));
    };
    if l2_name.starts_with("SY.") && fluxbee_sdk::deterministic_system_ilk_id(l2_name) == ilk_id {
        return Ok(());
    }
    match registered {
        Some(ilk) if ilk.handler_node.as_deref() == Some(l2_name) => Ok(()),
        Some(_) => Err(VaultError::CallerMismatch(format!(
            "{l2_name} claims {ilk_id}, which identity registered for another node"
        ))),
        None => Err(VaultError::CallerUnknown(format!(
            "{l2_name} claims {ilk_id}, which the identity SHM does not hold (yet)"
        ))),
    }
}

/// Model D' read authorization of a secret's value (`VAULT_GET`). The metadata is not gated here:
/// `VAULT_GET_METADATA` follows the list rule (`handle_get`).
///
/// Rules:
/// - Dedicated secret (`secret.ilk` set): only that ILK reads. **No admin
///   bypass** — the operator's "read my own secret" path is `vault_get`
///   from a node that owns it, not admin reading on the operator's behalf.
/// - Pool secret (`secret.ilk` empty/null) in the hive's fixed root tenant:
///   readable by any caller whose ILK is in `well_known_system_ilks`. This
///   set is computed locally from `hive.yaml` at boot and does NOT depend
///   on identity SHM, so consumers can resolve their boot secrets even
///   when identity hasn't written SHM yet.
/// - Pool secret with `tenant_id == "tnt:<uuid>"`: readable by any caller
///   in the same tenant (resolved from SHM). If SHM isn't populated yet,
///   only the dedicated path applies.
/// - An edge (`SY.edge@<hive>`, `caller_is_an_edge`) reads no pool secret,
///   whatever the two rules above would say.
fn authorize_read(
    caller: &Caller,
    metadata: &VaultMetadata,
    well_known_system_ilks: &HashSet<String>,
) -> VaultResult<()> {
    let secret_owner = secret_owner_ilk(metadata);
    let caller_ilk = caller.ilk_id.as_deref().filter(|v| !v.is_empty());

    // (1) Dedicated match (works without SHM resolution).
    if let (Some(owner), Some(self_ilk)) = (secret_owner, caller_ilk) {
        if owner == self_ilk {
            return Ok(());
        }
    }
    // (1b) Assigned to the caller (works without SHM resolution).
    if let Some(self_ilk) = caller_ilk {
        if metadata
            .assigned_ilks
            .iter()
            .any(|ilk| ilk.trim() == self_ilk)
        {
            return Ok(());
        }
    }
    // (2) General: no owner and no assigned node.
    if is_general_secret(metadata) {
        // Never to an edge: it runs in the DMZ and reads only the secrets it owns or is assigned
        // (docs/acme-edge-certificates-v1.md §5). Its ILK does not resolve on the motherbee, so it
        // used to be told to retry; this refuses it for good, and keeps it refused if its ILK
        // ever resolves.
        if caller_is_an_edge(caller) {
            return Err(VaultError::Unauthorized);
        }
        // (2a) Root-tenant pool universal for SY system callers (no SHM
        // needed). This is the path that closes the boot chicken/egg:
        // any node whose ILK matches a deterministic SY system ILK from
        // hive.yaml can read root-tenant pool secrets, even before identity has
        // written SHM.
        if metadata.tenant_id == fluxbee_sdk::DEFAULT_ROOT_TENANT_ID {
            if let Some(self_ilk) = caller_ilk {
                if well_known_system_ilks.contains(self_ilk) {
                    return Ok(());
                }
            }
            // Fallback: if SHM is populated, accept callers tagged as
            // system there (covers non-SY system callers we haven't
            // anticipated).
            if caller.ilk_type.as_deref() == Some("system") {
                return Ok(());
            }
            // A system node of another hive the identity SHM does not hold yet (identity is
            // restarting, as in a deploy): retry, not refused. Nothing is handed out without the
            // SHM; only the answer says to come back (0.1.68 gate on 8.x: SY.cognition@worker1
            // was refused once while the motherbee's identity restarted).
            if caller.ilk_type.is_none() && caller_is_a_system_node_by_name(caller) {
                return Err(VaultError::CallerUnknown(format!(
                    "{} is a system node the identity SHM does not hold yet; retry",
                    caller.l2_name.as_deref().unwrap_or_default()
                )));
            }
        }
        // (2b) The caller's tenant's general secret: every node charged to the tenant reads it
        // (requires the caller's tenant from the SHM). Cloud makes a secret general by saving it
        // with no owner and no node.
        if let Some(tenant) = caller.tenant_id.as_deref() {
            if tenant == metadata.tenant_id {
                return Ok(());
            }
        }
    }
    Err(VaultError::Unauthorized)
}

/// The caller is an edge, `SY.edge@<any hive>`, by the router-stamped name: a node cannot choose
/// it, and across hives the router binds it to the authenticated hive (EDGE-01).
fn caller_is_an_edge(caller: &Caller) -> bool {
    caller.l2_name.as_deref().is_some_and(is_edge_node_name)
}

/// The caller proved, by the router-stamped name, that it is a system node: a `SY.*` name and the
/// ILK derived from it (what `check_caller_binding` accepts without the SHM).
fn caller_is_a_system_node_by_name(caller: &Caller) -> bool {
    match (caller.l2_name.as_deref(), caller.ilk_id.as_deref()) {
        (Some(name), Some(ilk)) => {
            name.starts_with("SY.") && fluxbee_sdk::deterministic_system_ilk_id(name) == ilk
        }
        _ => false,
    }
}

/// A general secret: no owner and no assigned node. Every node of its tenant reads it
/// (docs/ilk-tenant-model-v1.md §2.2).
fn is_general_secret(metadata: &VaultMetadata) -> bool {
    secret_owner_ilk(metadata).is_none()
        && metadata
            .assigned_ilks
            .iter()
            .all(|ilk| ilk.trim().is_empty())
}

/// The one thing the vault checks about a tenant (docs/ilk-tenant-model-v1.md §2.2): a secret is
/// handed out only while its tenant exists and is active, read from the identity SHM (which leaves
/// deleted tenants out). The genesis tenant always counts as active: the core reads its keys at
/// boot, before identity has written the SHM.
fn ensure_tenant_active(config_dir: &Path, tenant_id: &str) -> VaultResult<()> {
    if fluxbee_sdk::is_root_tenant(tenant_id) {
        return Ok(());
    }
    tenant_check(tenant_id, || {
        fluxbee_sdk::identity::tenant_status_in_hive_config(config_dir, tenant_id)
    })
}

/// The tenant decision, apart from the SHM read: a malformed tenant id and a tenant that is not
/// active are refused (UNAUTHORIZED); one the SHM does not hold, or an unreadable SHM, is
/// retryable (IDENTITY_UNAVAILABLE).
fn tenant_check(
    tenant_id: &str,
    status: impl FnOnce() -> Result<Option<String>, fluxbee_sdk::IdentityShmError>,
) -> VaultResult<()> {
    let valid = tenant_id
        .trim()
        .strip_prefix("tnt:")
        .is_some_and(|raw| Uuid::parse_str(raw).is_ok());
    if !valid {
        return Err(VaultError::TenantNotActive(format!(
            "{tenant_id} is not a valid tenant id"
        )));
    }
    match status()? {
        Some(status) if status == "active" => Ok(()),
        Some(status) => Err(VaultError::TenantNotActive(format!(
            "{tenant_id} is not active ({status})"
        ))),
        None => Err(VaultError::TenantUnknown(format!(
            "{tenant_id} is not in the identity SHM (deleted, or identity has not loaded yet)"
        ))),
    }
}

fn audit_result_for_error(err: &VaultError) -> &'static str {
    match err {
        // Reaching for another tenant's key is a refusal, even when the caller is told "not found".
        VaultError::Unauthorized
        | VaultError::TenantNotActive(_)
        | VaultError::TenantUnknown(_)
        | VaultError::CallerMismatch(_)
        | VaultError::CallerUnknown(_)
        | VaultError::KeyNotFoundInTenant
        | VaultError::KeyTaken => "denied",
        _ => "error",
    }
}

fn validate_key(key: &str) -> VaultResult<()> {
    // The charset itself lives in the SDK (`vault_key_is_valid`) so the consumers that have to
    // NAME a key in their config can check it too — they ship in a different cargo workspace and
    // used to carry example keys this function rejects. The specific messages stay here: they are
    // what an operator sees, and "prefix" vs "format" tells them which rule they broke.
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 256 {
        return Err(VaultError::InvalidRequest("invalid key length".to_string()));
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(VaultError::InvalidRequest("invalid key prefix".to_string()));
    }
    if !fluxbee_sdk::vault_key_is_valid(key) {
        return Err(VaultError::InvalidRequest("invalid key format".to_string()));
    }
    Ok(())
}

fn validate_metadata(metadata: &VaultMetadata) -> VaultResult<()> {
    let tenant = metadata.tenant_id.trim();
    if !tenant.starts_with("tnt:") {
        return Err(VaultError::InvalidRequest(
            "metadata.tenant_id must be tnt:<uuid> (use the hive's root tenant for infrastructure secrets — admin defaults to it when tenant_id is omitted)".to_string(),
        ));
    }
    // Model D': resource_type is mandatory on every PUT. We accept either
    // a known canonical string (e.g. "openai") or a custom one — but it
    // must be already normalized by the caller (admin's HTTP path does it
    // before forwarding). Reject empty.
    let Some(resource_type) = metadata.resource_type.as_deref().map(str::trim) else {
        return Err(VaultError::InvalidRequest(
            "metadata.resource_type is required (e.g. 'openai', 'postgres')".to_string(),
        ));
    };
    if resource_type.is_empty() {
        return Err(VaultError::InvalidRequest(
            "metadata.resource_type must not be empty".to_string(),
        ));
    }
    // Optional: if ilk is set, it must be a well-formed ilk: id.
    if let Some(ilk) = metadata
        .ilk
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        if !ilk.starts_with("ilk:") {
            return Err(VaultError::InvalidRequest(
                "metadata.ilk must be ilk:<uuid> (or omit for pool)".to_string(),
            ));
        }
    }
    // The assigned nodes are ILKs.
    if metadata
        .assigned_ilks
        .iter()
        .map(|ilk| ilk.trim())
        .any(|ilk| !ilk.starts_with("ilk:"))
    {
        return Err(VaultError::InvalidRequest(
            "metadata.assigned_ilks must hold ilk:<uuid> values".to_string(),
        ));
    }
    // owner_ilk (legacy field) is no longer required. If present, validate;
    // if empty, fine — Model D' uses metadata.ilk instead.
    if !metadata.owner_ilk.is_empty() && !metadata.owner_ilk.starts_with("ilk:") {
        return Err(VaultError::InvalidRequest(
            "metadata.owner_ilk if provided must be ilk:<uuid>; prefer metadata.ilk in Model D'"
                .to_string(),
        ));
    }
    Ok(())
}

/// The tenant a delete, rotate or rollback acts for. Every write names one (a put through
/// `metadata.tenant_id`); infrastructure keys live in the root tenant.
fn validate_request_tenant(tenant_id: &str) -> VaultResult<&str> {
    let tenant = tenant_id.trim();
    if !tenant.starts_with("tnt:") {
        return Err(VaultError::InvalidRequest(
            "tenant_id must be tnt:<uuid> (the tenant the key belongs to; the hive's root tenant for infrastructure keys)".to_string(),
        ));
    }
    Ok(tenant)
}

/// A key of another tenant is answered like a missing one. A missing key passes: each operation
/// reports it as before.
fn ensure_in_tenant(metadata: Option<&VaultMetadata>, tenant: &str) -> VaultResult<()> {
    match metadata {
        Some(metadata) if metadata.tenant_id.trim() != tenant => {
            Err(VaultError::KeyNotFoundInTenant)
        }
        _ => Ok(()),
    }
}

fn request_key(payload: &Value) -> Option<String> {
    payload
        .get("key")
        .and_then(Value::as_str)
        .map(|value| value.trim().to_string())
}

fn request_key_required(payload: &Value) -> VaultResult<String> {
    request_key(payload)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| VaultError::InvalidRequest("missing key".to_string()))
}

fn error_payload(err: &VaultError) -> Value {
    json!({
        "status": "error",
        "error_code": err.code(),
        "message": err.to_string(),
    })
}

async fn send_error_response(
    sender: &NodeSender,
    request: &Message,
    msg_name: &str,
    err: &VaultError,
) -> VaultResult<()> {
    send_system_response(sender, request, msg_name, error_payload(err)).await
}

/// Every SY.vault answer goes out here. One the frame refuses (FINDINGS A-198), a value too large
/// for one frame, is answered all the same: `REPLY_TOO_LARGE` goes in its place with the answer's
/// outcome (`mesh_reply::reply_too_large_payload`), so the caller learns why at once and a write's
/// notices still go out.
async fn send_system_response(
    sender: &NodeSender,
    request: &Message,
    msg_name: &str,
    payload: Value,
) -> VaultResult<()> {
    let reply = |payload: Value| Message {
        routing: Routing {
            src: sender.uuid().to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(request.routing.src.clone()),
            ttl: 16,
            trace_id: request.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(msg_name.to_string()),
            ..Meta::default()
        },
        payload,
    };
    let outcome = mesh_reply::reply_outcome(&payload);
    let rows = mesh_reply::listing_rows(&payload);
    let message = reply(payload);
    // Measured against the frame less the router's reserve (FINDINGS A-202), and the SDK's own
    // refusal taken the same way.
    let size = match mesh_reply::oversized(&message) {
        Some(size) => size,
        None => match sender.send(message).await {
            Ok(()) => return Ok(()),
            Err(fluxbee_sdk::NodeError::MessageTooLarge { size, .. }) => size,
            Err(err) => return Err(err.into()),
        },
    };
    let max = mesh_reply::REPLY_MAX_BYTES;
    let request_msg = request.meta.msg.as_deref().unwrap_or(msg_name);
    tracing::warn!(
        request = request_msg,
        caller = request.routing.src_l2_name.as_deref().unwrap_or(""),
        size,
        max,
        "a vault answer does not fit one frame: REPLY_TOO_LARGE sent in its place"
    );
    let how = if request_msg == MSG_VAULT_LIST {
        "ask it in pages with filter.limit and cursor, following next_cursor"
    } else {
        "the secret's value is too large for one frame; read its metadata with VAULT_GET_METADATA"
    };
    let small = mesh_reply::reply_too_large_payload(request_msg, size, max, outcome, rows, how);
    sender.send(reply(small)).await?;
    Ok(())
}

fn response_action_for(action: &str) -> &'static str {
    match action {
        MSG_VAULT_PUT => MSG_VAULT_PUT_RESPONSE,
        MSG_VAULT_GET_METADATA => MSG_VAULT_GET_METADATA_RESPONSE,
        MSG_VAULT_GET => MSG_VAULT_GET_RESPONSE,
        MSG_VAULT_LIST => MSG_VAULT_LIST_RESPONSE,
        MSG_VAULT_DELETE => MSG_VAULT_DELETE_RESPONSE,
        MSG_VAULT_ROTATE => MSG_VAULT_ROTATE_RESPONSE,
        MSG_VAULT_ROLLBACK => MSG_VAULT_ROLLBACK_RESPONSE,
        MSG_VAULT_ASSIGN => MSG_VAULT_ASSIGN_RESPONSE,
        _ => MSG_VAULT_GET_RESPONSE,
    }
}

fn load_or_create_master_key(path: &Path) -> VaultResult<[u8; 32]> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if !path.exists() {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(&key)?;
        return Ok(key);
    }
    let metadata = fs::metadata(path)?;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(VaultError::InvalidMasterKey(
            "master key permissions must be 0600 or stricter".to_string(),
        ));
    }
    let data = fs::read(path)?;
    if data.len() != 32 {
        return Err(VaultError::InvalidMasterKey(
            "master key must be exactly 32 bytes".to_string(),
        ));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&data);
    Ok(key)
}

fn acquire_lock(path: &Path) -> VaultResult<LockGuard> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(VaultError::from)?;
    // libc flock is process-scoped and released when the file descriptor closes.
    let lock_result = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if lock_result != 0 {
        return Err(VaultError::Storage(format!(
            "lock unavailable: {}",
            std::io::Error::last_os_error()
        )));
    }
    writeln!(file, "{}", std::process::id())?;
    Ok(LockGuard {
        path: path.to_path_buf(),
        _file: file,
    })
}

fn ensure_l2_name(name: &str, hive_id: &str) -> String {
    if name.contains('@') {
        name.to_string()
    } else {
        format!("{name}@{hive_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(tenant_id: &str, ilk: Option<&str>) -> VaultMetadata {
        VaultMetadata {
            tenant_id: tenant_id.to_string(),
            owner_ilk: String::new(),
            resource_type: Some("postgres".to_string()),
            ilk: ilk.map(str::to_string),
            assigned_ilks: Vec::new(),
            description: None,
            created_by: None,
            created_at: None,
            updated_at: None,
            tags: Vec::new(),
        }
    }

    fn vault_request(action: &str, payload: Value) -> Message {
        Message {
            routing: Routing {
                src: String::new(),
                src_l2_name: None,
                dst: Destination::Unicast("SY.vault@motherbee".to_string()),
                ttl: 16,
                trace_id: String::new(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(action.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    fn caller(ilk_id: Option<&str>, tenant_id: Option<&str>, ilk_type: Option<&str>) -> Caller {
        Caller {
            l2_name: Some("SY.test@motherbee".to_string()),
            ilk_id: ilk_id.map(str::to_string),
            tenant_id: tenant_id.map(str::to_string),
            ilk_type: ilk_type.map(str::to_string),
        }
    }

    fn assert_unauthorized(result: VaultResult<()>) {
        assert!(matches!(result, Err(VaultError::Unauthorized)));
    }

    #[test]
    fn authorize_read_allows_dedicated_owner_without_shm() {
        let caller = caller(Some("ilk:owner"), None, None);
        let metadata = metadata("tnt:client", Some("ilk:owner"));

        authorize_read(&caller, &metadata, &HashSet::new()).expect("owner reads own secret");
    }

    #[test]
    fn authorize_read_denies_dedicated_secret_to_different_ilk() {
        let caller = caller(Some("ilk:other"), Some("tnt:client"), Some("system"));
        let metadata = metadata("tnt:client", Some("ilk:owner"));

        assert_unauthorized(authorize_read(&caller, &metadata, &HashSet::new()));
    }

    #[test]
    fn authorize_read_allows_root_pool_for_well_known_system_ilk_without_shm() {
        let caller = caller(Some("ilk:sy-storage"), None, None);
        let metadata = metadata(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID, None);
        let well_known_system_ilks = HashSet::from(["ilk:sy-storage".to_string()]);

        authorize_read(&caller, &metadata, &well_known_system_ilks)
            .expect("well-known system caller reads root pool");
    }

    /// The well-known SY ILKs are the release's SY nodes for the hive's role, the motherbee's list
    /// hive.yaml's `system_nodes` gave and SY.deploy, added since; a `system_nodes` still in the
    /// file is ignored.
    #[test]
    fn well_known_system_ilks_come_from_the_release_s_list() {
        let config_dir = std::env::temp_dir().join(format!(
            "fluxbee-vault-system-ilks-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&config_dir).expect("create config dir");
        fs::write(
            config_dir.join("hive.yaml"),
            "hive_id: motherbee\nrole: motherbee\nsystem_nodes:\n  motherbee:\n    nodes:\n      - SY.identity\n      - IO.blob\n",
        )
        .expect("write hive config");

        let self_ilk = fluxbee_sdk::deterministic_system_ilk_id("SY.vault@motherbee");
        let admin_ilk = fluxbee_sdk::deterministic_system_ilk_id("SY.admin@motherbee");
        let admin_set = HashSet::from([admin_ilk.clone()]);
        let system_ilks =
            compute_well_known_system_ilks(&config_dir, "motherbee", &self_ilk, &admin_set);

        let expected: HashSet<String> = [
            "SY.config.routes",
            "SY.identity",
            "SY.opa.rules",
            "SY.admin",
            "SY.architect",
            "SY.storage",
            "SY.cognition",
            "SY.timer",
            "SY.wf-rules",
            "SY.deploy",
            "SY.frontdesk.gov",
            "SY.cloud",
            "SY.web",
            "SY.blob",
            "SY.vault",
        ]
        .iter()
        .map(|node| fluxbee_sdk::deterministic_system_ilk_id(&format!("{node}@motherbee")))
        .collect();
        assert_eq!(system_ilks, expected);
        assert!(system_ilks.contains(&self_ilk) && system_ilks.contains(&admin_ilk));
        assert!(
            !system_ilks.contains(&fluxbee_sdk::deterministic_system_ilk_id(
                "IO.blob@motherbee"
            ))
        );

        fs::remove_dir_all(config_dir).expect("remove config dir");
    }

    #[test]
    fn authorize_read_denies_root_pool_to_unknown_unresolved_caller() {
        let caller = caller(Some("ilk:unknown"), None, None);
        let metadata = metadata(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID, None);

        assert_unauthorized(authorize_read(&caller, &metadata, &HashSet::new()));
    }

    #[test]
    fn authorize_read_allows_same_tenant_pool_from_shm() {
        let caller = caller(Some("ilk:client-node"), Some("tnt:client"), Some("ai"));
        let metadata = metadata("tnt:client", None);

        authorize_read(&caller, &metadata, &HashSet::new()).expect("same tenant reads tenant pool");
    }

    #[test]
    fn authorize_read_denies_cross_tenant_pool() {
        let caller = caller(Some("ilk:client-node"), Some("tnt:client-a"), Some("ai"));
        let metadata = metadata("tnt:client-b", None);

        assert_unauthorized(authorize_read(&caller, &metadata, &HashSet::new()));
    }

    #[test]
    fn well_known_admin_authorization_uses_ilk_not_l2_name() {
        let admin_ilks = HashSet::from(["ilk:admin".to_string()]);

        assert!(caller(Some("ilk:admin"), None, None).is_well_known_admin(&admin_ilks));
        assert!(!caller(Some("ilk:other"), None, None).is_well_known_admin(&admin_ilks));
        assert!(!caller(None, None, Some("system")).is_well_known_admin(&admin_ilks));
    }

    #[test]
    fn validate_metadata_rejects_sys_tenant_alias() {
        let metadata = metadata("sys", None);

        let err = validate_metadata(&metadata).expect_err("sys is not a tenant id");
        assert!(matches!(err, VaultError::InvalidRequest(_)));
    }

    // ---- VA-H storage/crypto suite (VA-H1..H7 + VA-J'-10c) ------------------
    // Deterministic unit coverage for the on-disk VaultStore: key validation,
    // encrypt/decrypt, wrong-key isolation, put/get, rotation, rollback, audit
    // rows, and the most-recent-pool-wins ordering. (VA-H8 is a diag binary/script,
    // not a unit test.) Each test uses a fresh temp SQLite DB and a fixed 32-byte
    // master key so results never depend on the machine key or wall clock.

    fn open_test_store(master: [u8; 32]) -> (VaultStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("fluxbee-vault-h-{}", Uuid::new_v4().simple()));
        let db = dir.join("vault.db");
        let store = VaultStore::open(&db, &master).expect("open vault store");
        (store, dir)
    }

    fn cleanup(dir: PathBuf) {
        let _ = fs::remove_dir_all(dir);
    }

    /// FINDINGS A-198: VAULT_LIST answers its filter's limit within the frame; past it, the page
    /// ends with next_cursor, and the pages that follow it list every secret once, newest write
    /// first, as one answer would.
    #[test]
    fn the_vault_listing_pages_within_the_frame() {
        let (mut store, dir) = open_test_store([7u8; 32]);
        let admin = admin_caller();
        for n in 0..120 {
            let mut meta = metadata(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID, None);
            meta.description = Some("d".repeat(1_000));
            store
                .put(&format!("infra:k{n:03}"), json!("v"), meta, &admin)
                .expect("put");
        }
        let list = |store: &mut VaultStore, payload: Value| {
            handle_list(store, &vault_request(MSG_VAULT_LIST, payload), &admin).expect("list")
        };
        // A limit within the frame comes whole, with how many there are.
        let first = list(&mut store, json!({ "filter": { "limit": 10 } }));
        assert_eq!(first["count"], json!(10));
        assert_eq!(first["total"], json!(120));
        let cursor = first["next_cursor"]
            .as_str()
            .expect("next page")
            .to_string();
        assert!(VaultListPlace::parse(&cursor).is_some());
        // Its whole limit would pass the frame: the page stops within it.
        let whole = list(&mut store, json!({ "filter": { "limit": 1000 } }));
        let rows = whole["secrets"].as_array().expect("secrets").len();
        assert!(rows < 120, "{rows} secrets in one page");
        assert!(mesh_reply::serialized_len(&whole) <= VAULT_LIST_PAGE_MAX_BYTES + 1_024);
        // Following the cursor lists every secret once, in the same order.
        let mut keys = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut payload = json!({ "filter": { "limit": 1000 } });
            if let Some(cursor) = &cursor {
                payload["cursor"] = json!(cursor);
            }
            let page = list(&mut store, payload);
            keys.extend(
                page["secrets"]
                    .as_array()
                    .expect("secrets")
                    .iter()
                    .filter_map(|secret| secret["key"].as_str().map(str::to_string)),
            );
            match page["next_cursor"].as_str() {
                Some(next) => cursor = Some(next.to_string()),
                None => break,
            }
        }
        let every: Vec<String> = store
            .list(
                VaultFilter {
                    limit: Some(1000),
                    ..VaultFilter::default()
                },
                &admin,
            )
            .expect("list")
            .into_iter()
            .map(|summary| summary.key)
            .collect();
        assert_eq!(keys.len(), 120);
        assert_eq!(keys, every);
        // A cursor this vault did not write is refused.
        let err = handle_list(
            &mut store,
            &vault_request(MSG_VAULT_LIST, json!({ "cursor": "not-hex" })),
            &admin,
        )
        .expect_err("refused");
        assert_eq!(err.code(), "INVALID_CURSOR");
        cleanup(dir);
    }

    /// FINDINGS A-198: an answer the frame refuses goes as REPLY_TOO_LARGE in its place, with its
    /// outcome (the key and its version, never the value), never left for the caller to wait out.
    #[tokio::test]
    async fn a_vault_answer_past_the_frame_goes_as_reply_too_large() {
        let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
            "SY.vault@motherbee",
            build_vault_rpc_profile().expect("profile"),
        );
        let sender = client.sender_snapshot();
        let request = vault_request(MSG_VAULT_GET, json!({ "key": "infra:big" }));
        let huge = json!({
            "status": "ok",
            "key": "infra:big",
            "version": 3,
            "value": "v".repeat(200_000),
        });
        send_system_response(&sender, &request, MSG_VAULT_GET_RESPONSE, huge)
            .await
            .expect("answered");
        let reply = harness
            .next_outgoing_within(Duration::from_secs(1))
            .await
            .expect("a reply");
        assert_eq!(reply.meta.msg.as_deref(), Some(MSG_VAULT_GET_RESPONSE));
        assert_eq!(
            reply.payload["error_code"],
            json!(mesh_reply::REPLY_TOO_LARGE)
        );
        assert_eq!(
            reply.payload["outcome"],
            json!({ "status": "ok", "key": "infra:big", "version": 3 })
        );
        assert!(!reply.payload.to_string().contains("vvvv"));
    }

    /// FINDINGS A-198: a secret's place in the listing's order, newest write first.
    #[test]
    fn a_vault_place_comes_after_the_newer_ones() {
        let place = |updated: &str, created: &str, key: &str| VaultListPlace {
            updated_at: updated.to_string(),
            created_at: created.to_string(),
            key: key.to_string(),
        };
        let newest = place("2026-11-09T10:00:00Z", "2026-01-01T00:00:00Z", "b");
        let older = place("2026-11-08T10:00:00Z", "2026-01-01T00:00:00Z", "a");
        assert!(older.after(&newest));
        assert!(!newest.after(&older));
        let same_time_next_key = place("2026-11-09T10:00:00Z", "2026-01-01T00:00:00Z", "c");
        assert!(same_time_next_key.after(&newest));
        assert_eq!(VaultListPlace::parse(&newest.cursor()), Some(newest));
    }

    /// A vault holding 250 secrets of about 1 KiB each, more than one VAULT_LIST page holds (200
    /// without a limit, 1000 at most, and 96 KiB), with their keys in the listing's order, the
    /// newest write first.
    fn vault_past_one_page() -> (VaultStore, PathBuf, Vec<String>) {
        let (mut store, dir) = open_test_store([9u8; 32]);
        let admin = admin_caller();
        for n in 0..250 {
            let mut meta = metadata(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID, None);
            meta.description = Some("d".repeat(1_000));
            store
                .put(&format!("infra:k{n:03}"), json!("v"), meta, &admin)
                .expect("put");
        }
        let first = store
            .list_page(
                VaultFilter {
                    limit: Some(VAULT_LIST_MAX_LIMIT),
                    ..VaultFilter::default()
                },
                &Caller::default(),
                None,
            )
            .expect("a page");
        assert!(first.rows.len() < 250, "{} rows", first.rows.len());
        let keys = store
            .matching(&VaultFilter::default(), &Caller::default())
            .expect("every secret")
            .into_iter()
            .map(|(_, summary)| summary.key)
            .collect();
        (store, dir, keys)
    }

    /// The boot's announcement of `store`, as the router gets it: each notice's key, in order.
    async fn boot_announcements(store: &VaultStore) -> Vec<String> {
        let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
            "SY.vault@motherbee",
            build_vault_rpc_profile().expect("profile"),
        );
        let sender = client.sender_snapshot();
        let drain = async {
            let mut announced = Vec::new();
            while let Some(notice) = harness.next_outgoing_within(Duration::from_secs(2)).await {
                assert_eq!(notice.meta.msg.as_deref(), Some(MSG_VAULT_SECRET_CHANGED));
                assert_eq!(notice.meta.action.as_deref(), Some(VAULT_BOOTSTRAP_ACTION));
                announced.push(notice.payload["key"].as_str().expect("its key").to_string());
            }
            announced
        };
        let (result, announced) = tokio::join!(
            emit_bootstrap_secret_broadcasts(&sender, store, "motherbee"),
            drain
        );
        result.expect("announced");
        announced
    }

    /// FINDINGS A-200: the boot re-announces every secret once, past one listing's page, the
    /// newest write first, each as a VAULT_SECRET_CHANGED broadcast marked as the boot's.
    #[tokio::test]
    async fn the_boot_announces_every_secret_once() {
        let (store, dir, keys) = vault_past_one_page();
        assert_eq!(boot_announcements(&store).await, keys);
        cleanup(dir);
    }

    /// FINDINGS A-200: the boot reads the secrets table once, however many pages a listing of it
    /// would take: it sends notices, not an answer, so it needs no page, and a page reads the whole
    /// table each time.
    #[tokio::test]
    async fn the_boot_reads_the_secrets_table_once() {
        let (store, dir, keys) = vault_past_one_page();
        SECRETS_TABLE_READS.with(|reads| reads.set(0));
        let announced = boot_announcements(&store).await;
        assert_eq!(announced.len(), keys.len());
        assert_eq!(SECRETS_TABLE_READS.with(|reads| reads.get()), 1);
        cleanup(dir);
    }

    // ---- Secrets, stage 2 (docs/ilk-tenant-model-v1.md §2.2) ----

    #[test]
    fn assigned_nodes_read_a_secret_and_other_nodes_of_its_tenant_do_not() {
        let none = HashSet::new();
        let node = |ilk: &str| caller(Some(ilk), Some("tnt:client-a"), Some("agent"));
        let mut slack = metadata("tnt:client-a", None);
        slack.assigned_ilks = vec!["ilk:sales".to_string(), "ilk:support".to_string()];
        authorize_read(&node("ilk:sales"), &slack, &none).expect("assigned");
        assert_unauthorized(authorize_read(&node("ilk:billing"), &slack, &none));
        // General (no owner, no assigned node): every node of its tenant, nobody else.
        slack.assigned_ilks.clear();
        authorize_read(&node("ilk:billing"), &slack, &none).expect("general");
        assert_unauthorized(authorize_read(
            &caller(Some("ilk:x"), Some("tnt:client-b"), Some("agent")),
            &slack,
            &none,
        ));
        // A person's secret: its assigned node reads it, the rest of the tenant does not.
        let mut erp = metadata("tnt:client-a", Some("ilk:person"));
        erp.assigned_ilks = vec!["ilk:agent".to_string()];
        authorize_read(&node("ilk:agent"), &erp, &none).expect("assigned to a person's secret");
        assert_unauthorized(authorize_read(&node("ilk:billing"), &erp, &none));
    }

    #[test]
    fn the_value_goes_out_only_while_its_tenant_is_active() {
        let (mut store, dir) = open_test_store([3u8; 32]);
        store
            .put(
                "pg:client-a:pool",
                json!({"url": "x"}),
                metadata("tnt:client-a", None),
                &admin_caller(),
            )
            .expect("put");
        let reader = caller(Some("ilk:node"), Some("tnt:client-a"), Some("agent"));
        let request = vault_request(MSG_VAULT_GET, json!({"key": "pg:client-a:pool"}));
        let suspended = |tenant: &str| -> VaultResult<()> {
            Err(VaultError::TenantNotActive(format!(
                "{tenant} is not active (suspended)"
            )))
        };
        let err = handle_get(
            &mut store,
            &request,
            &reader,
            &HashSet::new(),
            true,
            &suspended,
        )
        .expect_err("suspended");
        assert_eq!(err.code(), "UNAUTHORIZED");
        assert_eq!(audit_result_for_error(&err), "denied");
        // Its metadata still reads; the value goes out once the tenant is active.
        handle_get(
            &mut store,
            &request,
            &reader,
            &HashSet::new(),
            false,
            &suspended,
        )
        .expect("metadata");
        let active = |_: &str| -> VaultResult<()> { Ok(()) };
        let got = handle_get(
            &mut store,
            &request,
            &reader,
            &HashSet::new(),
            true,
            &active,
        )
        .expect("value");
        assert_eq!(got["value"]["url"], "x");
        // The genesis tenant needs no SHM; another one does, and an unreadable one is retried.
        let nowhere = Path::new("/nonexistent/fluxbee");
        ensure_tenant_active(nowhere, fluxbee_sdk::DEFAULT_ROOT_TENANT_ID).expect("genesis");
        let err = ensure_tenant_active(nowhere, "tnt:11111111-1111-4111-8111-111111111111")
            .expect_err("no SHM");
        assert_eq!(err.code(), "IDENTITY_UNAVAILABLE");
        cleanup(dir);
    }

    /// The metadata follows the list rule: SY.admin (root tenant, neither owner nor assigned)
    /// reads the metadata of an owned, an assigned and another tenant's general secret, as
    /// VAULT_LIST already shows it. The value still follows the read rules (FINDINGS A-76).
    #[test]
    fn metadata_follows_the_list_rule_and_the_value_the_read_rules() {
        let (mut store, dir) = open_test_store([5u8; 32]);
        let admin = admin_caller();
        let owned = metadata("tnt:client-a", Some("ilk:owner"));
        let mut assigned = metadata("tnt:client-a", None);
        assigned.assigned_ilks = vec!["ilk:sales".to_string()];
        let general = metadata("tnt:client-a", None);
        for (key, meta) in [
            ("edge-secret", owned),
            ("slack:client-a:bot", assigned),
            ("pg:client-a:pool", general),
        ] {
            store
                .put(key, json!({"v": key}), meta, &admin)
                .expect("put");
        }
        let active = |_: &str| -> VaultResult<()> { Ok(()) };
        let wk = HashSet::from(["ilk:admin".to_string()]);
        for key in ["edge-secret", "slack:client-a:bot", "pg:client-a:pool"] {
            let request = vault_request(MSG_VAULT_GET_METADATA, json!({ "key": key }));
            let got =
                handle_get(&mut store, &request, &admin, &wk, false, &active).expect("metadata");
            assert_eq!(got["key"], json!(key));
            assert_eq!(got["metadata"]["tenant_id"], json!("tnt:client-a"));
            assert!(
                got.get("value").is_none(),
                "metadata never carries the value"
            );
            let request = vault_request(MSG_VAULT_GET, json!({ "key": key }));
            let err = handle_get(&mut store, &request, &admin, &wk, true, &active)
                .expect_err("not its value");
            assert_eq!(err.code(), "UNAUTHORIZED", "{key}");
        }
        // Who may read the value still reads it.
        let owner = caller(Some("ilk:owner"), Some("tnt:client-a"), Some("agent"));
        let request = vault_request(MSG_VAULT_GET, json!({"key": "edge-secret"}));
        let got = handle_get(&mut store, &request, &owner, &wk, true, &active).expect("value");
        assert_eq!(got["value"]["v"], json!("edge-secret"));
        // A key that does not exist is still not found.
        let request = vault_request(MSG_VAULT_GET_METADATA, json!({"key": "nothing-here"}));
        let err =
            handle_get(&mut store, &request, &admin, &wk, false, &active).expect_err("missing");
        assert_eq!(err.code(), "KEY_NOT_FOUND");
        cleanup(dir);
    }

    #[test]
    fn assign_replaces_the_nodes_and_tells_who_had_it() {
        let (mut store, dir) = open_test_store([4u8; 32]);
        let admin = admin_caller();
        let admins: HashSet<String> = HashSet::from(["ilk:admin".to_string()]);
        store
            .put(
                "slack:client-a:bot",
                json!({"t": 1}),
                metadata("tnt:client-a", None),
                &admin,
            )
            .expect("put a general secret");
        let assign = |tenant: &str, nodes: &[&str]| {
            vault_request(
                MSG_VAULT_ASSIGN,
                json!({"key": "slack:client-a:bot", "tenant_id": tenant, "assigned_ilks": nodes}),
            )
        };
        let a = "tnt:client-a";
        // Administrative, like a put.
        let node = caller(Some("ilk:sales"), Some(a), Some("agent"));
        let refused = handle_assign(
            &mut store,
            &assign(a, &["ilk:sales"]),
            &node,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("not an admin");
        assert_eq!(refused.code(), "UNAUTHORIZED");
        // General -> two nodes: every node of the tenant is told, since it was general.
        let out = handle_assign(
            &mut store,
            &assign(a, &["ilk:support", "ilk:sales", "ilk:sales"]),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("assign");
        assert_eq!(
            out.response["assigned_ilks"],
            json!(["ilk:sales", "ilk:support"])
        );
        assert_eq!(out.response["general"], false);
        let event = out.broadcast.expect("an event");
        assert_eq!(event.op, VaultSecretOp::Assign);
        assert!(event.general);
        assert_eq!(event.assigned_ilks, vec!["ilk:sales", "ilk:support"]);
        // The same list again changes nothing and tells nobody.
        let again = handle_assign(
            &mut store,
            &assign(a, &["ilk:sales", "ilk:support"]),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("again");
        assert_eq!(again.response["changed"], false);
        assert!(again.broadcast.is_none());
        // Down to one: the node removed is told too; the value and its version stay.
        let out = handle_assign(
            &mut store,
            &assign(a, &["ilk:sales"]),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("unassign one");
        let event = out.broadcast.expect("an event");
        assert!(!event.general);
        assert_eq!(event.assigned_ilks, vec!["ilk:sales", "ilk:support"]);
        let record = store.get_record("slack:client-a:bot").unwrap().unwrap();
        assert_eq!(record.version, 1);
        assert_eq!(record.metadata.assigned_ilks, vec!["ilk:sales"]);
        // Another tenant's key reads like a missing one; a node id must be an ILK.
        let err = handle_assign(
            &mut store,
            &assign("tnt:client-b", &[]),
            &admin,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("another tenant");
        assert_eq!(err.code(), "KEY_NOT_FOUND");
        let err = handle_assign(
            &mut store,
            &assign(a, &["IO.slack@motherbee"]),
            &admin,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("not an ILK");
        assert_eq!(err.code(), "INVALID_REQUEST");
        cleanup(dir);
    }

    /// A key reserved for its node before its value (FINDINGS A-424): a VAULT_ASSIGN that names a
    /// resource type makes it, never general; its node reads it as no value; a put of another type
    /// is refused, and one of its type gives it its first value and keeps its node.
    #[test]
    fn a_key_reserved_for_its_node_waits_for_its_value() {
        let (mut store, dir) = open_test_store([8u8; 32]);
        let admin = admin_caller();
        let admins: HashSet<String> = HashSet::from(["ilk:admin".to_string()]);
        let a = "tnt:client-a";
        let key = "imap:client-a:laura";
        let assign = |nodes: &[&str], resource_type: Option<&str>| {
            let mut payload = json!({"key": key, "tenant_id": a, "assigned_ilks": nodes});
            if let Some(resource_type) = resource_type {
                payload["resource_type"] = json!(resource_type);
            }
            vault_request(MSG_VAULT_ASSIGN, payload)
        };
        let active = |_: &str| -> VaultResult<()> { Ok(()) };
        // Without a type, a key that is not there is still not found; with one, it needs a node.
        let err = handle_assign(
            &mut store,
            &assign(&["ilk:io"], None),
            &admin,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("no type");
        assert_eq!(err.code(), "KEY_NOT_FOUND");
        let err = handle_assign(
            &mut store,
            &assign(&[], Some("imap")),
            &admin,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("no node");
        assert_eq!(err.code(), "INVALID_REQUEST");
        // Reserved: its node is told, it reads as no value, and the listing says so.
        let out = handle_assign(
            &mut store,
            &assign(&["ilk:io"], Some("imap")),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("reserve");
        assert_eq!(out.response["has_value"], false);
        assert_eq!(out.response["general"], false);
        let event = out.broadcast.expect("an event");
        assert_eq!(event.op, VaultSecretOp::Assign);
        assert_eq!(event.assigned_ilks, vec!["ilk:io"]);
        assert!(!event.general);
        let io = caller(Some("ilk:io"), Some(a), None);
        let get = vault_request(MSG_VAULT_GET, json!({ "key": key }));
        let got = handle_get(&mut store, &get, &io, &HashSet::new(), true, &active).expect("read");
        assert_eq!(got["has_value"], false);
        assert!(got.get("value").is_none());
        // Never general: another node of its tenant reads nothing.
        let other = caller(Some("ilk:other"), Some(a), Some("agent"));
        let err = handle_get(&mut store, &get, &other, &HashSet::new(), true, &active)
            .expect_err("not its key");
        assert_eq!(err.code(), "UNAUTHORIZED");
        let listed = store.list(VaultFilter::default(), &admin).expect("list");
        assert_eq!((listed[0].version, listed[0].has_value), (0, false));
        // No value to rotate.
        let rotate = vault_request(
            MSG_VAULT_ROTATE,
            json!({"key": key, "tenant_id": a, "value": {"password": "x"}}),
        );
        let err = handle_rotate(&mut store, &rotate, &admin, &admins, "motherbee")
            .map(|_| ())
            .expect_err("nothing to rotate");
        assert_eq!(err.code(), "INVALID_REQUEST");
        // An assignment that names another type, and a put of another type, are refused.
        let err = handle_assign(
            &mut store,
            &assign(&["ilk:io"], Some("smtp")),
            &admin,
            &admins,
            "motherbee",
        )
        .map(|_| ())
        .expect_err("another type");
        assert_eq!(err.code(), "RESOURCE_TYPE_MISMATCH");
        let put = |resource_type: &str| {
            vault_request(
                MSG_VAULT_PUT,
                json!({"key": key, "value": {"password": "s3cret"},
                       "metadata": {"tenant_id": a, "resource_type": resource_type}}),
            )
        };
        let err = handle_put(&mut store, &put("smtp"), &admin, &admins, "motherbee")
            .map(|_| ())
            .expect_err("another type");
        assert_eq!(err.code(), "RESOURCE_TYPE_MISMATCH");
        // Of its type: its first value, with nothing to roll back to; its node kept, and told.
        let out = handle_put(&mut store, &put("imap"), &admin, &admins, "motherbee").expect("put");
        assert_eq!(out.response["version"], 1);
        assert_eq!(
            out.broadcast.expect("an event").assigned_ilks,
            vec!["ilk:io"]
        );
        let got = handle_get(&mut store, &get, &io, &HashSet::new(), true, &active).expect("read");
        assert_eq!(got["has_value"], true);
        assert_eq!(got["value"]["password"], "s3cret");
        let record = store.get_record(key).unwrap().unwrap();
        assert_eq!(record.metadata.assigned_ilks, vec!["ilk:io"]);
        assert!(record.previous_version.is_none());
        cleanup(dir);
    }

    #[test]
    fn a_new_value_keeps_who_uses_the_secret() {
        let (mut store, dir) = open_test_store([6u8; 32]);
        let admin = admin_caller();
        let admins: HashSet<String> = HashSet::from(["ilk:admin".to_string()]);
        let put = |value: Value, metadata: Value| {
            vault_request(
                MSG_VAULT_PUT,
                json!({"key": "openai:a:vip", "value": value, "metadata": metadata}),
            )
        };
        let base = json!({"tenant_id": "tnt:client-a", "resource_type": "openai"});
        let mut assigned = base.clone();
        assigned["assigned_ilks"] = json!(["ilk:vip"]);
        handle_put(
            &mut store,
            &put(json!({"k": 1}), assigned),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("put assigned");
        // Refreshing the value without naming who uses it keeps the assignment: it does not
        // become the tenant's general secret, and the event says so.
        let out = handle_put(
            &mut store,
            &put(json!({"k": 2}), base.clone()),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("refresh the value");
        let event = out.broadcast.expect("an event");
        assert!(!event.general);
        assert_eq!(event.assigned_ilks, vec!["ilk:vip"]);
        let record = store.get_record("openai:a:vip").unwrap().unwrap();
        assert_eq!(record.metadata.assigned_ilks, vec!["ilk:vip"]);
        assert_eq!(record.version, 2);
        // A put that names an owner replaces who uses it; the nodes that lost it are told.
        let mut owned = base.clone();
        owned["ilk"] = json!("ilk:owner");
        let out = handle_put(
            &mut store,
            &put(json!({"k": 3}), owned),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("put owned");
        let event = out.broadcast.expect("an event");
        assert_eq!(event.ilk.as_deref(), Some("ilk:owner"));
        assert_eq!(event.assigned_ilks, vec!["ilk:vip"]);
        // A new owner: the previous one is told too.
        let mut other = base;
        other["ilk"] = json!("ilk:other");
        let out = handle_put(
            &mut store,
            &put(json!({"k": 4}), other),
            &admin,
            &admins,
            "motherbee",
        )
        .expect("another owner");
        assert_eq!(
            out.broadcast.expect("an event").assigned_ilks,
            vec!["ilk:owner"]
        );
        cleanup(dir);
    }

    #[test]
    fn the_tenant_decision_refuses_inactive_and_retries_unknown() {
        let tenant = "tnt:11111111-1111-4111-8111-111111111111";
        let with = |status: Option<&str>| {
            let status = status.map(str::to_string);
            tenant_check(tenant, move || Ok(status))
        };
        with(Some("active")).expect("active");
        for status in ["suspended", "pending"] {
            let err = with(Some(status)).expect_err(status);
            assert_eq!(err.code(), "UNAUTHORIZED", "{status}");
            assert!(err.to_string().contains(status));
        }
        // Not in the SHM: deleted, or identity not loaded yet; retryable, still not handed out.
        let err = with(None).expect_err("unknown");
        assert_eq!(err.code(), "IDENTITY_UNAVAILABLE");
        assert_eq!(audit_result_for_error(&err), "denied");
        // A malformed tenant id is refused, never retried forever.
        let err = tenant_check("tnt:client-a", || Ok(Some("active".to_string())))
            .expect_err("not a uuid");
        assert_eq!(err.code(), "UNAUTHORIZED");
    }

    /// A system node of another hive the SHM does not hold yet is told to retry, never handed a
    /// genesis secret and never refused for good.
    #[test]
    fn a_remote_system_node_the_shm_does_not_hold_yet_retries() {
        let name = "SY.cognition@worker1";
        let remote = Caller {
            l2_name: Some(name.to_string()),
            ilk_id: Some(fluxbee_sdk::deterministic_system_ilk_id(name)),
            tenant_id: None,
            ilk_type: None,
        };
        let genesis_pool = metadata(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID, None);
        let local_system = HashSet::new();
        let err = authorize_read(&remote, &genesis_pool, &local_system).unwrap_err();
        assert_eq!(err.code(), "IDENTITY_UNAVAILABLE");
        // Once the SHM holds it, it reads.
        let known = Caller {
            ilk_type: Some("system".to_string()),
            ..remote.clone()
        };
        assert!(authorize_read(&known, &genesis_pool, &local_system).is_ok());
        // A name that is not a system node's, or an ILK that is not the one derived from it: refused.
        let impostor = Caller {
            l2_name: Some("IO.x@worker1".to_string()),
            ..remote.clone()
        };
        assert_eq!(
            authorize_read(&impostor, &genesis_pool, &local_system)
                .unwrap_err()
                .code(),
            "UNAUTHORIZED"
        );
        let wrong_ilk = Caller {
            ilk_id: Some("ilk:11111111-1111-4111-8111-111111111111".to_string()),
            ..remote
        };
        assert_eq!(
            authorize_read(&wrong_ilk, &genesis_pool, &local_system)
                .unwrap_err()
                .code(),
            "UNAUTHORIZED"
        );
    }

    /// The edge runs in the DMZ: it reads the secrets it owns or is assigned, and no general one,
    /// even if its ILK ever resolved on the motherbee (docs/acme-edge-certificates-v1.md §5).
    #[test]
    fn an_edge_reads_no_general_secret() {
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let name = "SY.edge@ingress1";
        let edge_ilk = fluxbee_sdk::deterministic_system_ilk_id(name);
        let edge = Caller {
            l2_name: Some(name.to_string()),
            ilk_id: Some(edge_ilk.clone()),
            tenant_id: None,
            ilk_type: None,
        };
        let none = HashSet::new();
        let genesis_pool = metadata(root, None);
        // Refused for good, where it used to be told to retry (its ILK does not resolve here).
        let err = authorize_read(&edge, &genesis_pool, &none).unwrap_err();
        assert_eq!(err.code(), "UNAUTHORIZED");
        // Refused if it did resolve: in the system set, typed `system`, charged to the tenant.
        let system_set = HashSet::from([edge_ilk.clone()]);
        assert_unauthorized(authorize_read(&edge, &genesis_pool, &system_set));
        let resolved = Caller {
            tenant_id: Some(root.to_string()),
            ilk_type: Some("system".to_string()),
            ..edge.clone()
        };
        assert_unauthorized(authorize_read(&resolved, &genesis_pool, &system_set));
        let charged = Caller {
            tenant_id: Some("tnt:client-a".to_string()),
            ..resolved.clone()
        };
        assert_unauthorized(authorize_read(
            &charged,
            &metadata("tnt:client-a", None),
            &system_set,
        ));
        // Without an ILK the edge's name reads nothing general either.
        let no_ilk = Caller {
            ilk_id: None,
            ..resolved.clone()
        };
        assert_unauthorized(authorize_read(&no_ilk, &genesis_pool, &system_set));
        // Its own certificate and a secret assigned to it, it reads; another edge's, it does not.
        authorize_read(&edge, &metadata(root, Some(&edge_ilk)), &none).expect("its own");
        let mut assigned = metadata(root, Some("ilk:someone"));
        assigned.assigned_ilks = vec![edge_ilk.clone()];
        authorize_read(&edge, &assigned, &none).expect("assigned to it");
        let another_edge = fluxbee_sdk::deterministic_system_ilk_id("SY.edge@ingress2");
        assert_unauthorized(authorize_read(
            &edge,
            &metadata(root, Some(&another_edge)),
            &none,
        ));
        // The rule is the edge's alone: any other system node still reads the genesis pool.
        for other in ["SY.storage@motherbee", "SY.edge.relay@ingress1"] {
            let ilk = fluxbee_sdk::deterministic_system_ilk_id(other);
            let caller = Caller {
                l2_name: Some(other.to_string()),
                ilk_id: Some(ilk.clone()),
                tenant_id: None,
                ilk_type: None,
            };
            authorize_read(&caller, &genesis_pool, &HashSet::from([ilk])).expect(other);
        }
        for (name, is_edge) in [
            ("SY.edge@ingress1", true),
            ("SY.edge@motherbee", true),
            ("SY.edge", true),
            ("SY.edge.relay@ingress1", false),
            ("SY.edgex@ingress1", false),
            ("sy.edge@ingress1", false),
            ("IO.edge@ingress1", false),
        ] {
            assert_eq!(is_edge_node_name(name), is_edge, "{name}");
        }
    }

    fn temp_hive_registry(hives: &[&str]) -> HiveRegistry {
        let root =
            std::env::temp_dir().join(format!("fluxbee-vault-hives-{}", Uuid::new_v4().simple()));
        for hive in hives {
            fs::create_dir_all(root.join(hive)).expect("create hive dir");
        }
        HiveRegistry::new(root)
    }

    #[test]
    fn the_edges_are_this_hives_and_the_joined_hives() {
        // A file and a name that is not a hive id are not hives; this hive counts once.
        let registry = temp_hive_registry(&["ingress1", "worker-2", "motherbee", "bad.name"]);
        fs::write(registry.root().join("notes.txt"), "not a hive").expect("write file");
        let edges = edge_nodes("motherbee", &registry);
        let names: Vec<&str> = edges.iter().map(|edge| edge.name.as_str()).collect();
        assert_eq!(
            names,
            ["SY.edge@ingress1", "SY.edge@motherbee", "SY.edge@worker-2"]
        );
        for edge in &edges {
            assert_eq!(
                edge.ilk,
                fluxbee_sdk::deterministic_system_ilk_id(&edge.name)
            );
        }
        // No registry (a fresh motherbee): this hive's edge only.
        let only_this_hive = edge_nodes(
            "motherbee",
            &HiveRegistry::new(registry.root().join("missing")),
        );
        assert_eq!(
            only_this_hive,
            vec![EdgeNode {
                name: "SY.edge@motherbee".to_string(),
                ilk: fluxbee_sdk::deterministic_system_ilk_id("SY.edge@motherbee"),
            }]
        );
        cleanup(registry.root().to_path_buf());
    }

    /// A-78: the notice about a secret an edge owns also goes to that edge, addressed to it, with
    /// the payload the edge parses; a secret of any other owner, or of none, gets the broadcast only.
    /// The owner is the one the read rules see (`secret_owner_ilk`), the legacy field included.
    #[test]
    fn a_notice_about_an_edges_secret_is_also_addressed_to_that_edge() {
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let registry = temp_hive_registry(&["ingress1", "worker1"]);
        let edges = edge_nodes("motherbee", &registry);
        let edge_ilk = fluxbee_sdk::deterministic_system_ilk_id("SY.edge@ingress1");
        // As the vault builds them: the payload, and the owner as the read rules see it.
        let notices_for =
            |op: VaultSecretOp, secret: &VaultMetadata, src_ilk: Option<&str>, bootstrap: bool| {
                let event =
                    build_secret_changed_payload(op, "edge_tls", secret, None, 3, "motherbee")
                        .expect("a payload");
                secret_changed_notices(
                    "vault-uuid",
                    src_ilk,
                    bootstrap,
                    &event,
                    secret_owner_ilk(secret),
                    &edges,
                )
                .expect("notices")
            };
        let owned = metadata(root, Some(&edge_ilk));
        // Owned through the legacy field: the payload's `ilk` leaves it out, the edge still reads
        // it (`authorize_read`), so it is told too.
        let legacy = VaultMetadata {
            owner_ilk: edge_ilk.clone(),
            ..metadata(root, None)
        };
        for (field, secret) in [("ilk", &owned), ("owner_ilk", &legacy)] {
            for op in [
                VaultSecretOp::Put,
                VaultSecretOp::Rotate,
                VaultSecretOp::Rollback,
                VaultSecretOp::Delete,
            ] {
                let notices = notices_for(op, secret, Some("ilk:vault"), false);
                assert_eq!(notices.len(), 2, "{field} {op:?}");
                let (broadcast, unicast) = (&notices[0], &notices[1]);
                assert!(matches!(broadcast.routing.dst, Destination::Broadcast));
                assert_eq!(broadcast.meta.scope.as_deref(), Some(SCOPE_GLOBAL));
                assert!(
                    matches!(&unicast.routing.dst, Destination::Unicast(dst) if dst == "SY.edge@ingress1"),
                    "{field} {op:?}"
                );
                assert_eq!(unicast.meta.scope, None);
                assert_ne!(broadcast.routing.trace_id, unicast.routing.trace_id);
                for notice in &notices {
                    assert_eq!(notice.routing.src, "vault-uuid");
                    assert_eq!(notice.routing.src_l2_name, None);
                    assert_eq!(notice.meta.msg_type, SYSTEM_KIND);
                    assert_eq!(notice.meta.msg.as_deref(), Some(MSG_VAULT_SECRET_CHANGED));
                    assert_eq!(notice.meta.src_ilk.as_deref(), Some("ilk:vault"));
                    assert_eq!(notice.meta.action, None);
                    let parsed: VaultSecretChangedPayload =
                        serde_json::from_value(notice.payload.clone()).expect("the edge parses it");
                    assert_eq!(parsed.op, op);
                    assert_eq!(parsed.key, "edge_tls");
                    assert_eq!(parsed.ilk.as_deref(), secret.ilk.as_deref(), "{field}");
                }
            }
            // The boot re-announcement: both notices marked, with no src_ilk.
            let boot = notices_for(VaultSecretOp::Put, secret, None, true);
            assert_eq!(boot.len(), 2, "{field}");
            for notice in &boot {
                assert_eq!(notice.meta.action.as_deref(), Some(VAULT_BOOTSTRAP_ACTION));
                assert_eq!(notice.meta.src_ilk, None);
            }
        }
        // An edge on the vault's own hive is matched too.
        let local_edge = fluxbee_sdk::deterministic_system_ilk_id("SY.edge@motherbee");
        let notices = notices_for(
            VaultSecretOp::Put,
            &metadata(root, Some(&local_edge)),
            None,
            false,
        );
        assert!(
            matches!(&notices[1].routing.dst, Destination::Unicast(dst) if dst == "SY.edge@motherbee")
        );
        // Any other owner gets the broadcast alone: another system node (by either field), an
        // application node, the edge of a hive the registry does not list, no owner, an edge the
        // secret is only assigned to, and an edge in the legacy field under another node's `ilk`
        // (the `ilk` wins, as in the read rules).
        let admin_ilk = fluxbee_sdk::deterministic_system_ilk_id("SY.admin@motherbee");
        let mut assigned_to_the_edge = metadata(root, Some("ilk:someone"));
        assigned_to_the_edge.assigned_ilks = vec![edge_ilk.clone()];
        for other in [
            metadata(root, Some(&admin_ilk)),
            VaultMetadata {
                owner_ilk: admin_ilk.clone(),
                ..metadata(root, None)
            },
            metadata(root, Some("ilk:11111111-1111-4111-8111-111111111111")),
            metadata(
                root,
                Some(&fluxbee_sdk::deterministic_system_ilk_id(
                    "SY.edge@ingress9",
                )),
            ),
            metadata(root, None),
            assigned_to_the_edge,
            VaultMetadata {
                owner_ilk: edge_ilk.clone(),
                ..metadata(root, Some("ilk:someone"))
            },
        ] {
            let notices = notices_for(VaultSecretOp::Put, &other, None, false);
            assert_eq!(notices.len(), 1, "{:?} {:?}", other.ilk, other.owner_ilk);
            assert!(matches!(notices[0].routing.dst, Destination::Broadcast));
        }
        cleanup(registry.root().to_path_buf());
    }

    /// The handlers name the owner of every change as the read rules see it, so a put, rotate,
    /// rollback and delete of an edge's secret each reach that edge, whether the secret names the
    /// edge in `ilk` or in the legacy `owner_ilk`.
    #[test]
    fn every_change_to_an_edges_secret_names_the_edge() {
        let (mut store, dir) = open_test_store([7u8; 32]);
        let registry = temp_hive_registry(&["ingress1"]);
        let edges = edge_nodes("motherbee", &registry);
        let admin = admin_caller();
        let admins: HashSet<String> = HashSet::from(["ilk:admin".to_string()]);
        let root = fluxbee_sdk::DEFAULT_ROOT_TENANT_ID;
        let edge_ilk = fluxbee_sdk::deterministic_system_ilk_id("SY.edge@ingress1");
        let to_the_edge = |out: HandlerOutcome| {
            let event = out.broadcast.expect("an event");
            secret_changed_notices(
                "vault-uuid",
                None,
                false,
                &event,
                out.owner.as_deref(),
                &edges,
            )
            .expect("notices")
            .iter()
            .any(|notice| {
                matches!(&notice.routing.dst, Destination::Unicast(dst) if dst == "SY.edge@ingress1")
            })
        };
        for (key, field) in [("edge_tls", "ilk"), ("edge_tls_legacy", "owner_ilk")] {
            let put = |value: Value, metadata: Value| {
                vault_request(
                    MSG_VAULT_PUT,
                    json!({"key": key, "value": value, "metadata": metadata}),
                )
            };
            let scoped = |action: &str, extra: Value| {
                let mut payload = json!({"key": key, "tenant_id": root});
                if let (Some(payload), Some(extra)) = (payload.as_object_mut(), extra.as_object()) {
                    payload.extend(extra.clone());
                }
                vault_request(action, payload)
            };
            let mut owned = json!({"tenant_id": root, "resource_type": "tls"});
            owned[field] = json!(edge_ilk);
            let out = handle_put(
                &mut store,
                &put(json!({"cert": 1}), owned),
                &admin,
                &admins,
                "motherbee",
            )
            .expect("put");
            assert!(to_the_edge(out), "{field}: put");
            // A new value that does not name the owner keeps it, and the edge is told again.
            let out = handle_put(
                &mut store,
                &put(
                    json!({"cert": 2}),
                    json!({"tenant_id": root, "resource_type": "tls"}),
                ),
                &admin,
                &admins,
                "motherbee",
            )
            .expect("put without the owner");
            assert!(to_the_edge(out), "{field}: put without the owner");
            let out = handle_rotate(
                &mut store,
                &scoped(MSG_VAULT_ROTATE, json!({"value": {"cert": 3}})),
                &admin,
                &admins,
                "motherbee",
            )
            .expect("rotate");
            assert!(to_the_edge(out), "{field}: rotate");
            let out = handle_rollback(
                &mut store,
                &scoped(MSG_VAULT_ROLLBACK, json!({})),
                &admin,
                &admins,
                "motherbee",
            )
            .expect("rollback");
            assert!(to_the_edge(out), "{field}: rollback");
            let out = handle_delete(
                &mut store,
                &scoped(MSG_VAULT_DELETE, json!({})),
                &admin,
                &admins,
                "motherbee",
            )
            .expect("delete");
            assert!(to_the_edge(out), "{field}: delete");
        }
        cleanup(registry.root().to_path_buf());
        cleanup(dir);
    }

    #[test]
    fn a_caller_proves_its_ilk_belongs_to_the_node_that_sent_the_request() {
        let registered = |ilk: &str, node: &str| fluxbee_sdk::identity::IdentityIlkOption {
            ilk_id: ilk.to_string(),
            tenant_id: "tnt:11111111-1111-4111-8111-111111111111".to_string(),
            display_name: None,
            handler_node: Some(node.to_string()),
            registration_status: "complete".to_string(),
            ilk_type: "agent".to_string(),
            role_hash: None,
            skill_hashes: Vec::new(),
            handbook_hashes: Vec::new(),
            personality_hash: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document_hash: None,
        };
        let admin = fluxbee_sdk::deterministic_system_ilk_id("SY.admin@motherbee");
        // A system node proves its derived ILK by its name alone: no SHM at boot.
        check_caller_binding(Some("SY.admin@motherbee"), &admin, None).expect("SY.admin at boot");
        // A node's ILK is the one identity registered for its name (any case of the name).
        let slack = registered("ilk:slack", "IO.slack.sales@motherbee");
        check_caller_binding(Some("IO.slack.sales@motherbee"), "ilk:slack", Some(&slack))
            .expect("its own");
        // A name that differs only in case is another node.
        let err = check_caller_binding(Some("io.SLACK.sales@motherbee"), "ilk:slack", Some(&slack))
            .expect_err("case");
        assert_eq!(err.code(), "UNAUTHORIZED");
        // Claiming another node's ILK, SY.admin's included, is refused.
        let err = check_caller_binding(Some("IO.slack.evil@motherbee"), "ilk:slack", Some(&slack))
            .expect_err("another node's");
        assert_eq!(err.code(), "UNAUTHORIZED");
        assert_eq!(audit_result_for_error(&err), "denied");
        let admin_entry = registered(&admin, "SY.admin@motherbee");
        let err = check_caller_binding(Some("IO.slack.evil@motherbee"), &admin, Some(&admin_entry))
            .expect_err("SY.admin's");
        assert_eq!(err.code(), "UNAUTHORIZED");
        let err = check_caller_binding(Some("SY.cognition@motherbee"), &admin, Some(&admin_entry))
            .expect_err("another system node's");
        assert_eq!(err.code(), "UNAUTHORIZED");
        for lookalike in [
            "sy.admin@motherbee",
            "SY.admin@Motherbee",
            " SY.admin@motherbee",
        ] {
            let err = check_caller_binding(Some(lookalike), &admin, Some(&admin_entry))
                .expect_err(lookalike);
            assert_eq!(err.code(), "UNAUTHORIZED", "{lookalike}");
        }
        // An ILK the SHM does not hold: retryable, still nothing read.
        let err = check_caller_binding(Some("IO.slack.new@motherbee"), "ilk:unknown", None)
            .expect_err("unknown");
        assert_eq!(err.code(), "IDENTITY_UNAVAILABLE");
        // No router-stamped name: refused.
        let err = check_caller_binding(None, "ilk:slack", Some(&slack)).expect_err("no name");
        assert_eq!(err.code(), "UNAUTHORIZED");
    }

    #[test]
    fn the_general_filter_leaves_out_assigned_secrets() {
        let (mut store, dir) = open_test_store([5u8; 32]);
        let admin = admin_caller();
        let mut assigned = metadata("tnt:client-a", None);
        assigned.assigned_ilks = vec!["ilk:sales".to_string()];
        store
            .put("pg:a:assigned", json!({"u": 1}), assigned, &admin)
            .expect("put assigned");
        store
            .put(
                "pg:a:general",
                json!({"u": 2}),
                metadata("tnt:client-a", None),
                &admin,
            )
            .expect("put general");
        let keys = |filter: VaultFilter| -> Vec<String> {
            let mut keys: Vec<String> = store
                .list(filter, &admin)
                .expect("list")
                .into_iter()
                .map(|summary| summary.key)
                .collect();
            keys.sort();
            keys
        };
        let general = VaultFilter {
            tenant_id: Some("tnt:client-a".to_string()),
            ilk: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(keys(general), vec!["pg:a:general"]);
        let mine = VaultFilter {
            tenant_id: Some("tnt:client-a".to_string()),
            assigned_ilk: Some("ilk:sales".to_string()),
            ..Default::default()
        };
        assert_eq!(keys(mine), vec!["pg:a:assigned"]);
        cleanup(dir);
    }

    fn admin_caller() -> Caller {
        caller(
            Some("ilk:admin"),
            Some(fluxbee_sdk::DEFAULT_ROOT_TENANT_ID),
            Some("system"),
        )
    }

    #[test]
    fn va_h1_validate_key_accepts_valid_rejects_invalid() {
        for k in [
            "pg:root:pool",
            "openai:tnt-1:pool",
            "ssh:worker-1",
            "a",
            "abc_123-x:y",
        ] {
            assert!(validate_key(k).is_ok(), "{k} should be valid");
        }
        for bad in [
            "",           // empty
            "Key",        // uppercase prefix
            ":leading",   // symbol prefix
            "-leading",   // symbol prefix
            "has space",  // space
            "UPPER",      // uppercase
            "slash/here", // '/' not allowed (this is why ssh:<id> is used, not ssh/<id>)
            "dot.here",   // '.' not allowed
        ] {
            assert!(
                matches!(validate_key(bad), Err(VaultError::InvalidRequest(_))),
                "{bad:?} should be rejected"
            );
        }
        assert!(
            validate_key(&"a".repeat(257)).is_err(),
            "over-256 key rejected"
        );
    }

    #[test]
    fn va_h2_encrypt_decrypt_roundtrip() {
        let (store, dir) = open_test_store([7u8; 32]);
        let value = json!({"url":"postgres://u:p@h:5432","n":42,"nested":{"a":[1,2,3]}});
        let (nonce, ciphertext) = store.encrypt_value(&value).expect("encrypt");
        assert_eq!(nonce.len(), 12, "GCM nonce is 12 bytes");
        assert_ne!(
            ciphertext,
            serde_json::to_vec(&value).unwrap(),
            "ciphertext must not equal plaintext"
        );
        let back = store.decrypt_value(&nonce, &ciphertext).expect("decrypt");
        assert_eq!(back, value);
        cleanup(dir);
    }

    #[test]
    fn va_h3_wrong_master_key_cannot_decrypt() {
        let (store_a, dir_a) = open_test_store([1u8; 32]);
        let value = json!({"secret":"do-not-leak"});
        let (nonce, ciphertext) = store_a.encrypt_value(&value).expect("encrypt with key A");
        let (store_b, dir_b) = open_test_store([2u8; 32]);
        assert!(
            matches!(
                store_b.decrypt_value(&nonce, &ciphertext),
                Err(VaultError::Encryption)
            ),
            "a store with a different master key must NOT decrypt (AEAD auth fails)"
        );
        cleanup(dir_a);
        cleanup(dir_b);
    }

    #[test]
    fn va_h4_put_get_roundtrip_and_idempotent_noop() {
        let (mut store, dir) = open_test_store([9u8; 32]);
        let c = admin_caller();
        let value = json!({"api_key":"sk-test"});
        let (version, changed) = store
            .put(
                "pg:root:pool",
                value.clone(),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put");
        assert_eq!(version, 1);
        assert!(changed, "first put is a change");
        let rec = store.get_record("pg:root:pool").expect("get").expect("row");
        let stored = store
            .decrypt_value(&rec.current_nonce, &rec.current_ciphertext)
            .expect("decrypt stored");
        assert_eq!(stored, value);
        // Identical re-put is a no-op: version unchanged, changed=false.
        let (v2, changed2) = store
            .put("pg:root:pool", value, metadata("tnt:root", None), &c)
            .expect("re-put");
        assert_eq!(v2, 1);
        assert!(!changed2, "identical re-put must be a no-op");
        cleanup(dir);
    }

    #[test]
    fn va_h5_rotate_keeps_previous_and_bumps_version() {
        let (mut store, dir) = open_test_store([3u8; 32]);
        let c = admin_caller();
        store
            .put(
                "pg:root:pool",
                json!({"v":1}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put v1");
        let res = store
            .rotate("pg:root:pool", json!({"v":2}), &c)
            .expect("rotate");
        assert_eq!(res.current_version, 2);
        assert_eq!(res.previous_version, 1);
        let rec = store.get_record("pg:root:pool").unwrap().unwrap();
        assert_eq!(
            store
                .decrypt_value(&rec.current_nonce, &rec.current_ciphertext)
                .unwrap(),
            json!({"v":2}),
            "current is the rotated value"
        );
        let pn = rec.previous_nonce.expect("previous nonce retained");
        let pc = rec
            .previous_ciphertext
            .expect("previous ciphertext retained");
        assert_eq!(
            store.decrypt_value(&pn, &pc).unwrap(),
            json!({"v":1}),
            "previous version is recoverable"
        );
        cleanup(dir);
    }

    #[test]
    fn va_h6_rollback_restores_previous_and_errors_without_previous() {
        let (mut store, dir) = open_test_store([4u8; 32]);
        let c = admin_caller();
        store
            .put(
                "pg:root:pool",
                json!({"v":1}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put v1");
        // No previous version yet -> rollback is rejected, not a silent no-op.
        assert!(matches!(
            store.rollback("pg:root:pool", &c),
            Err(VaultError::NoPreviousVersion)
        ));
        store
            .rotate("pg:root:pool", json!({"v":2}), &c)
            .expect("rotate to v2");
        let rb = store.rollback("pg:root:pool", &c).expect("rollback");
        assert_eq!(
            rb.current_version, 1,
            "rollback restores the previous version number"
        );
        let rec = store.get_record("pg:root:pool").unwrap().unwrap();
        assert_eq!(
            store
                .decrypt_value(&rec.current_nonce, &rec.current_ciphertext)
                .unwrap(),
            json!({"v":1}),
            "rollback restores the previous value"
        );
        cleanup(dir);
    }

    #[test]
    fn a_put_never_takes_over_another_tenants_key() {
        let (mut store, dir) = open_test_store([11u8; 32]);
        let c = admin_caller();
        let tenant_a = "tnt:11111111-1111-4111-8111-111111111111";
        let tenant_b = "tnt:22222222-2222-4222-8222-222222222222";
        store
            .put(
                "google:acme:sales",
                json!({"t":"a"}),
                metadata(tenant_a, None),
                &c,
            )
            .expect("first put");
        // Another tenant: refused, with a new value and with the very same one (no ok no-op).
        for value in [json!({"t":"b"}), json!({"t":"a"})] {
            let err = store
                .put("google:acme:sales", value, metadata(tenant_b, None), &c)
                .expect_err("another tenant's key is taken");
            assert!(matches!(err, VaultError::KeyTaken));
            assert_eq!(err.code(), "KEY_TAKEN");
        }
        let rec = store.get_record("google:acme:sales").unwrap().unwrap();
        assert_eq!(rec.metadata.tenant_id, tenant_a);
        assert_eq!(rec.version, 1);
        // Its own tenant still writes it.
        let (version, changed) = store
            .put(
                "google:acme:sales",
                json!({"t":"a2"}),
                metadata(tenant_a, None),
                &c,
            )
            .expect("own tenant rewrites");
        assert_eq!((version, changed), (2, true));
        cleanup(dir);
    }

    #[test]
    fn another_tenants_key_is_answered_as_missing() {
        let tenant_a = "tnt:11111111-1111-4111-8111-111111111111";
        let tenant_b = "tnt:22222222-2222-4222-8222-222222222222";
        let md = metadata(tenant_a, None);
        assert!(ensure_in_tenant(Some(&md), tenant_a).is_ok());
        // A missing key passes: delete/rotate/rollback then report it as before.
        assert!(ensure_in_tenant(None, tenant_b).is_ok());
        let err = ensure_in_tenant(Some(&md), tenant_b).expect_err("another tenant");
        // Indistinguishable from a missing key on the wire: same code, same text.
        assert_eq!(err.code(), VaultError::KeyNotFound.code());
        assert_eq!(err.to_string(), VaultError::KeyNotFound.to_string());
        // Only the audit row says it was a refusal.
        assert_eq!(audit_result_for_error(&err), "denied");
        assert_eq!(audit_result_for_error(&VaultError::KeyNotFound), "error");
    }

    #[test]
    fn every_scoped_request_names_a_canonical_tenant() {
        assert!(validate_request_tenant(" tnt:11111111-1111-4111-8111-111111111111 ").is_ok());
        for bad in ["", "  ", "sys", "11111111-1111-4111-8111-111111111111"] {
            assert!(validate_request_tenant(bad).is_err(), "{bad:?}");
        }
        // The wire refuses a delete, rotate or rollback without a tenant.
        assert!(serde_json::from_value::<VaultScopedKeyRequest>(json!({"key":"k"})).is_err());
        assert!(
            serde_json::from_value::<VaultRotateRequest>(json!({"key":"k","value":1})).is_err()
        );
    }

    #[test]
    fn va_h7_audit_log_records_operations_and_caller() {
        let (mut store, dir) = open_test_store([5u8; 32]);
        let c = admin_caller();
        store
            .put(
                "pg:root:pool",
                json!({"v":1}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put");
        store
            .rotate("pg:root:pool", json!({"v":2}), &c)
            .expect("rotate");
        let success_rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE operation IN (?1, ?2) AND result = 'success'",
                params![MSG_VAULT_PUT, MSG_VAULT_ROTATE],
                |row| row.get(0),
            )
            .expect("count audit rows");
        assert_eq!(
            success_rows, 2,
            "put + rotate each write a success audit row"
        );
        let recorded_ilk: Option<String> = store
            .conn
            .query_row(
                "SELECT caller_ilk FROM audit_log WHERE operation = ?1 LIMIT 1",
                params![MSG_VAULT_PUT],
                |row| row.get(0),
            )
            .expect("read audit caller");
        assert_eq!(recorded_ilk.as_deref(), Some("ilk:admin"));
        cleanup(dir);
    }

    #[test]
    fn va_f9b_db_file_is_owner_only_0600() {
        // The at-rest vault DB (and its WAL sidecars) must be 0600, not SQLite's default
        // 0644 — even though the rows are ciphertext, the encrypted blobs stay owner-only.
        let (mut store, dir) = open_test_store([8u8; 32]);
        // Force a write so the -wal/-shm sidecars exist and get tightened too.
        store
            .put(
                "pg:root:pool",
                json!({"v":1}),
                metadata("tnt:root", None),
                &admin_caller(),
            )
            .expect("put");
        for suffix in ["", "-wal", "-shm"] {
            let path = dir.join(format!("vault.db{suffix}"));
            if path.exists() {
                let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
                assert_eq!(
                    mode,
                    0o600,
                    "{} must be 0600, got {:o}",
                    path.display(),
                    mode
                );
            }
        }
        cleanup(dir);
    }

    #[test]
    fn va_j10c_list_returns_most_recently_written_pool_secret_first() {
        // The consumer-resolution contract (VaultClient::resolve_resource takes the FIRST
        // list match) requires list() to return the most-recently-WRITTEN secret first when
        // several share (resource_type, tenant, ilk=null). Guards ORDER BY updated_at DESC:
        // ordering by created_at alone would let a re-put/rotated key lose to an older-created
        // sibling (created_at is frozen at INSERT); ordering by key returns the wrong one too.
        let (mut store, dir) = open_test_store([6u8; 32]);
        let c = admin_caller();
        let set_times = |store: &VaultStore, key: &str, created: &str, updated: &str| {
            store
                .conn
                .execute(
                    "UPDATE secrets SET created_at = ?2, updated_at = ?3 WHERE key = ?1",
                    params![key, created, updated],
                )
                .unwrap();
        };
        let pool_filter = || VaultFilter {
            resource_type: Some("postgres".to_string()),
            tenant_id: Some("tnt:root".to_string()),
            ilk: Some(String::new()), // pool only (no owner ILK)
            ..Default::default()
        };
        let first_key = |store: &VaultStore| {
            store
                .list(pool_filter(), &c)
                .expect("list")
                .first()
                .map(|s| s.key.clone())
        };

        store
            .put(
                "pg:root:pool-a",
                json!({"which":"a"}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put a");
        store
            .put(
                "pg:root:pool-b",
                json!({"which":"b"}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("put b");
        // pool-a created+written older, pool-b newer. pool-b is alphabetically AFTER pool-a,
        // so ORDER BY key would wrongly return pool-a.
        set_times(
            &store,
            "pg:root:pool-a",
            "2020-01-01T00:00:00+00:00",
            "2020-01-01T00:00:00+00:00",
        );
        set_times(
            &store,
            "pg:root:pool-b",
            "2026-07-21T00:00:00+00:00",
            "2026-07-21T00:00:00+00:00",
        );
        assert_eq!(
            first_key(&store).as_deref(),
            Some("pg:root:pool-b"),
            "the newer sibling must win"
        );

        // Re-put pool-a with a NEW value: created_at stays 2020 but the write bumps updated_at.
        // Pin it explicitly to the newest time; most-recently-WRITTEN (pool-a) must now win even
        // though it was created FIRST — this is the created_at-vs-updated_at distinction.
        store
            .put(
                "pg:root:pool-a",
                json!({"which":"a2"}),
                metadata("tnt:root", None),
                &c,
            )
            .expect("re-put a");
        set_times(
            &store,
            "pg:root:pool-a",
            "2020-01-01T00:00:00+00:00",
            "2027-01-01T00:00:00+00:00",
        );
        assert_eq!(
            first_key(&store).as_deref(),
            Some("pg:root:pool-a"),
            "the most-recently-WRITTEN secret must win, not the most-recently-created"
        );
        cleanup(dir);
    }
}
