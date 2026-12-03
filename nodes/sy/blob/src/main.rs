#![forbid(unsafe_code)]

//! `SY.blob` is the motherbee's curator of public artifacts, an SY service of Fluxbee
//! (docs/io-to-sy-v1.md).
//!
//! It is intentionally not an authority and has no public channel. `SY.admin` authenticates the
//! producer, resolves publication ownership, and then sends one of the bounded worker commands
//! handled here. The worker validates a `BlobRef`, copies its bytes to `public/<full-sha256>`, and
//! maintains an idempotent publication/refcount ledger.
//!
//! It runs on the motherbee alone, as `SY.blob@motherbee` (`SyNode`), installed by the package with
//! a unit of its own. Its tunables (`max_bytes`, `admin_hive`: `sy_common::blob_config`) come only
//! by CONFIG_GET and CONFIG_SET from SY.admin@motherbee, kept in its own directory
//! (`sy_common::config`); the blob roots and the ledger are fixed paths. Its defaults cover
//! everything it does (the default cap, the local hive's SY.admin), so with no config it is
//! CONFIGURED on them, and NODE_STATUS_GET answers from the config state: HEALTHY while
//! CONFIGURED, DEGRADED with the contract's reason while a config it refused is on disk, which
//! CONFIG_GET then gives too, as its `error`.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fluxbee_sdk::blob::{
    safe_fs, BlobConfig as BlobToolkitConfig, BlobError, BlobRef, BlobToolkit,
    BLOB_DEFAULT_MAX_BYTES,
};
use fluxbee_sdk::node_config::build_node_config_response_message;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, MSG_BLOB_CURATE, MSG_BLOB_CURATE_RESPONSE,
    MSG_BLOB_RELEASE, MSG_BLOB_RELEASE_RESPONSE, MSG_BLOB_STATUS_GET, MSG_BLOB_STATUS_GET_RESPONSE,
    MSG_CONFIG_GET, MSG_CONFIG_SET, MSG_NODE_STATUS_GET, MSG_NODE_STATUS_GET_RESPONSE, SYSTEM_KIND,
};
use fluxbee_sdk::{OperationalRouteProfile, RouteMatch, RouteTarget, RouterDispatcher};
use nix::errno::Errno;
use nix::fcntl::AtFlags;
use nix::sys::stat::{fstat, SFlag};
use nix::unistd::{linkat, unlinkat, UnlinkatFlags};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::os::fd::AsRawFd;
use sy_common::blob_config::{configured_admin_hive, configured_max_bytes, BlobConfig};
use sy_common::config::{is_config_request, ConfigCommand, ConfigState, ConfigStore, NODES_ROOT};
use sy_common::node::SyNode;
use tokio::sync::Mutex;
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

type DynError = Box<dyn std::error::Error + Send + Sync>;

/// The name SY.blob connects under; it runs as `SY.blob@motherbee`.
const NODE_BASE_NAME: &str = "SY.blob";
const RPC_CH_CONTROL: &str = "control";
const LEDGER_SCHEMA_VERSION: u32 = 1;
// FIXED system design paths: NOT operator config and NOT ENV. The dirs are created at install;
// the node only uses these paths (with `ensure_dir` as a safety net at boot). The ledger keeps the
// path IO.blob kept, so the publications carry over to SY.blob by themselves (docs/io-to-sy-v1.md
// §2, decision 7); the SDK names it once, for the orchestrator's blob GC too.
const DEFAULT_BLOB_ROOT: &str = "/var/lib/fluxbee/blob";
const DEFAULT_PUBLIC_ROOT: &str = "/var/lib/fluxbee/blob/public";
const DEFAULT_LEDGER_PATH: &str = fluxbee_sdk::blob::PUBLICATION_LEDGER_PATH;

#[derive(Debug, Clone)]
struct BlobCurator {
    toolkit: BlobToolkit,
    public_root: PathBuf,
    ledger_path: PathBuf,
    max_bytes: u64,
}

/// The node's runtime state. The curator lives behind a `Mutex` because a CONFIG_SET of
/// `max_bytes` rebuilds it hot (fixed paths, no process restart).
struct RuntimeState {
    node: SyNode,
    config: ConfigStore,
    curator: Mutex<BlobCurator>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct CurateRequest {
    publication_id: String,
    tenant_id: String,
    publisher_l2_name: String,
    blob_ref: BlobRef,
}

#[derive(Debug, Clone, Deserialize)]
struct ReleaseRequest {
    publication_id: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct StatusRequest {
    #[serde(default)]
    publication_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct PublicationRecord {
    publication_id: String,
    tenant_id: String,
    publisher_l2_name: String,
    blob_ref: BlobRef,
    public_name: String,
    sha256: String,
    size: u64,
    created_at_ms: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct PublicationLedger {
    schema_version: u32,
    publications: BTreeMap<String, PublicationRecord>,
}

impl Default for PublicationLedger {
    fn default() -> Self {
        Self {
            schema_version: LEDGER_SCHEMA_VERSION,
            publications: BTreeMap::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum CuratorError {
    #[error("unauthorized worker caller: {0}")]
    Unauthorized(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("publication conflict: {0}")]
    Conflict(String),
    #[error("blob not found: {0}")]
    NotFound(String),
    #[error("blob is too large: size={size} max={max}")]
    TooLarge { size: u64, max: u64 },
    #[error("blob integrity error: {0}")]
    Integrity(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("blob error: {0}")]
    Blob(#[from] BlobError),
    #[error("system error: {0}")]
    System(String),
}

impl CuratorError {
    fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized(_) => "UNAUTHORIZED",
            Self::InvalidRequest(_) => "INVALID_REQUEST",
            Self::Conflict(_) => "PUBLICATION_CONFLICT",
            Self::NotFound(_) => "BLOB_NOT_FOUND",
            Self::TooLarge { .. } => "BLOB_TOO_LARGE",
            Self::Integrity(_) => "BLOB_INTEGRITY_ERROR",
            Self::Blob(BlobError::NotFound(_)) => "BLOB_NOT_FOUND",
            Self::Blob(BlobError::InvalidName(_) | BlobError::InvalidRef(_)) => "INVALID_REQUEST",
            Self::Blob(BlobError::TooLarge { .. }) => "BLOB_TOO_LARGE",
            Self::Io(_) | Self::Json(_) | Self::Blob(_) | Self::System(_) => "SERVICE_FAILED",
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), DynError> {
    let log_level = std::env::var("JSR_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_level))
        .init();

    // The motherbee alone: on another role SY.blob does not run.
    let Some(node) = SyNode::on_the_motherbee(NODE_BASE_NAME)? else {
        return Ok(());
    };
    let config = ConfigStore::open(&node.name, Path::new(NODES_ROOT), BlobConfig);
    let boot = config.state();

    let profile = OperationalRouteProfile::builder()
        .command_channel(RPC_CH_CONTROL)
        .post_pending_rule(
            RouteMatch::exact(SYSTEM_KIND, MSG_BLOB_CURATE),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        .post_pending_rule(
            RouteMatch::exact(SYSTEM_KIND, MSG_BLOB_RELEASE),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        .post_pending_rule(
            RouteMatch::exact(SYSTEM_KIND, MSG_BLOB_STATUS_GET),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        .post_pending_rule(
            RouteMatch::exact(SYSTEM_KIND, MSG_NODE_STATUS_GET),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        // CONFIG_GET/SET come in through the same channel.
        .post_pending_rule(
            RouteMatch::one_of(SYSTEM_KIND, [MSG_CONFIG_GET, MSG_CONFIG_SET]),
            RouteTarget::Command(RPC_CH_CONTROL),
        )
        .build()?;

    let dispatcher = RouterDispatcher::connect_with_retry(
        node.router_config(env!("CARGO_PKG_VERSION")),
        Duration::from_secs(1),
        profile,
    )
    .await?;
    let sender = dispatcher.sender_snapshot();

    // The initial cap comes from the config in use (the default without one).
    let initial_max_bytes =
        configured_max_bytes(boot.effective.as_ref()).unwrap_or(BLOB_DEFAULT_MAX_BYTES);
    let curator = build_curator(initial_max_bytes)?;

    tracing::info!(
        node = %sender.full_name(),
        lifecycle = %boot.lifecycle.as_str(),
        config_version = boot.config_version,
        last_error = ?boot.last_error,
        config = %config.path().display(),
        max_bytes = initial_max_bytes,
        public_root = %curator.public_root.display(),
        ledger_path = %curator.ledger_path.display(),
        "SY.blob curator ready"
    );

    let state = RuntimeState {
        node,
        config,
        curator: Mutex::new(curator),
    };

    let mut incoming = dispatcher.take_command_receiver(RPC_CH_CONTROL).await?;

    while let Some(message) = incoming.recv().await {
        if is_node_status_request(&message) {
            let reply = node_status_reply(sender.uuid(), &message, &state.config.state());
            sender.send(reply).await?;
            continue;
        }

        // CONFIG_GET/SET go BEFORE the curator's admin gate: they are SY.admin@motherbee's alone
        // (`ConfigStore::take`), whatever hive `admin_hive` names for the curator's commands.
        if is_config_request(&message) {
            let payload = handle_config(&state, &message).await;
            sender
                .send(build_node_config_response_message(
                    &message,
                    sender.uuid(),
                    payload,
                ))
                .await?;
            continue;
        }

        let response_msg = response_message_for(message.meta.msg.as_deref());
        // `expected_admin` is read from the config in use, so a CONFIG_SET of `admin_hive` takes
        // effect without a restart.
        let expected_admin = current_expected_admin(&state);
        let result = match authorize_admin_message(&message, &expected_admin) {
            Err(err) => Err(err),
            Ok(()) => {
                let curator = state.curator.lock().await.clone();
                let command = message.meta.msg.clone().unwrap_or_default();
                let payload = message.payload.clone();
                tokio::task::spawn_blocking(move || curator.handle(&command, payload))
                    .await
                    .map_err(|err| CuratorError::System(format!("curator worker failed: {err}")))?
            }
        };

        let payload = match result {
            Ok(payload) => payload,
            Err(err) => {
                tracing::warn!(
                    trace_id = %message.routing.trace_id,
                    caller = ?message.routing.src_l2_name,
                    command = ?message.meta.msg,
                    error_code = err.code(),
                    error = %err,
                    "SY.blob command rejected"
                );
                json!({
                    "status": "error",
                    "error_code": err.code(),
                    "error_detail": err.to_string(),
                })
            }
        };
        sender
            .send(build_reply(sender.uuid(), &message, response_msg, payload))
            .await?;
    }

    Ok(())
}

fn is_node_status_request(message: &Message) -> bool {
    is_system_kind(&message.meta.msg_type)
        && message.meta.msg.as_deref() == Some(MSG_NODE_STATUS_GET)
}

/// The answer to NODE_STATUS_GET (FINDINGS A-91): the status of the config in use
/// (`ConfigState::status_payload`: HEALTHY while CONFIGURED, which SY.blob is on its defaults;
/// otherwise DEGRADED, never ERROR, with the reason as `last_error`), to whoever asked, on its
/// trace. The receive loop gives it before anything else, never through the SDK's default
/// handler, which says HEALTHY whatever the state
/// (`the_receive_loop_answers_node_status_from_the_config_state`).
fn node_status_reply(own_uuid: &str, request: &Message, config: &ConfigState) -> Message {
    build_reply(
        own_uuid,
        request,
        MSG_NODE_STATUS_GET_RESPONSE,
        config.status_payload(),
    )
}

/// `SY.admin@{admin_hive}`, from the config in use (default: the local hive): the one sender of
/// the curator's commands.
fn current_expected_admin(state: &RuntimeState) -> String {
    let hive = configured_admin_hive(state.config.state().effective.as_ref())
        .unwrap_or_else(|| state.node.hive_id.clone());
    format!("SY.admin@{hive}")
}

/// CONFIG_GET and CONFIG_SET (`ConfigStore::take`), each answer with the curator's runtime view.
async fn handle_config(state: &RuntimeState, message: &Message) -> Value {
    let mut answer = match state.config.take(message) {
        ConfigCommand::Get => state.config.get_answer(&state.config.state()),
        ConfigCommand::Set { before, after } => {
            let hot_applied = apply_config(state, &before, &after).await;
            state.config.set_answer(&after, &hot_applied)
        }
        ConfigCommand::Refused(answer) => return answer,
    };
    inject_runtime_status(&mut answer, state).await;
    answer
}

/// What a CONFIG_SET changed, applied at once: a new `max_bytes` rebuilds the curator (its paths
/// are FIXED, so it only rereads the ledger; the node never needs a restart), and `admin_hive` is
/// read from the config in use on every command. The fields applied, for the answer.
async fn apply_config(
    state: &RuntimeState,
    before: &ConfigState,
    after: &ConfigState,
) -> Vec<String> {
    let old_max = configured_max_bytes(before.effective.as_ref()).unwrap_or(BLOB_DEFAULT_MAX_BYTES);
    let new_max = configured_max_bytes(after.effective.as_ref()).unwrap_or(BLOB_DEFAULT_MAX_BYTES);
    let mut hot_applied = Vec::new();
    if new_max != old_max {
        match build_curator(new_max) {
            Ok(rebuilt) => {
                *state.curator.lock().await = rebuilt;
                hot_applied.push("io.max_bytes".to_string());
            }
            Err(err) => {
                tracing::error!(
                    error = %err,
                    "validated SY.blob max_bytes failed to hot-apply; keeping previous curator"
                );
            }
        }
    }
    if configured_admin_hive(before.effective.as_ref())
        != configured_admin_hive(after.effective.as_ref())
    {
        hot_applied.push("io.admin_hive".to_string());
    }
    hot_applied
}

async fn inject_runtime_status(payload: &mut Value, state: &RuntimeState) {
    let (public_root, ledger_path, max_bytes) = {
        let curator = state.curator.lock().await;
        (
            curator.public_root.display().to_string(),
            curator.ledger_path.display().to_string(),
            curator.max_bytes,
        )
    };
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            "runtime".to_string(),
            json!({
                "transport":"router_socket",
                "role":"public-artifact-curator",
                "public_root":public_root,
                "ledger_path":ledger_path,
                "max_bytes":max_bytes,
            }),
        );
    }
}

/// Builds a curator with the FIXED design paths and the given cap. The only place it is created in
/// production (boot + the hot-apply of `max_bytes`).
fn build_curator(max_bytes: u64) -> Result<BlobCurator, CuratorError> {
    BlobCurator::new(
        PathBuf::from(DEFAULT_BLOB_ROOT),
        PathBuf::from(DEFAULT_PUBLIC_ROOT),
        PathBuf::from(DEFAULT_LEDGER_PATH),
        max_bytes,
    )
}

impl BlobCurator {
    fn new(
        blob_root: PathBuf,
        public_root: PathBuf,
        ledger_path: PathBuf,
        max_bytes: u64,
    ) -> Result<Self, CuratorError> {
        ensure_public_dir(&public_root)?;
        remove_stale_curate_temps(&public_root)?;
        if let Some(parent) = ledger_path.parent() {
            ensure_dir(parent, 0o750)?;
        }
        let toolkit = BlobToolkit::new(BlobToolkitConfig {
            blob_root,
            max_blob_bytes: Some(max_bytes),
            ..BlobToolkitConfig::default()
        })?;
        let curator = Self {
            toolkit,
            public_root,
            ledger_path,
            max_bytes,
        };
        curator.load_ledger()?;
        Ok(curator)
    }

    fn handle(&self, command: &str, payload: Value) -> Result<Value, CuratorError> {
        match command {
            MSG_BLOB_CURATE => self.curate(decode_request(payload)?),
            MSG_BLOB_RELEASE => self.release(decode_request(payload)?),
            MSG_BLOB_STATUS_GET => self.status(decode_request(payload)?),
            other => Err(CuratorError::InvalidRequest(format!(
                "unsupported worker command '{other}'"
            ))),
        }
    }

    fn curate(&self, request: CurateRequest) -> Result<Value, CuratorError> {
        validate_publication_id(&request.publication_id)?;
        validate_tenant_id(&request.tenant_id)?;
        if request.publisher_l2_name.trim().is_empty() {
            return Err(CuratorError::InvalidRequest(
                "publisher_l2_name is required".to_string(),
            ));
        }
        BlobToolkit::validate_blob_ref(&request.blob_ref)?;
        if request.blob_ref.size > self.max_bytes {
            return Err(CuratorError::TooLarge {
                size: request.blob_ref.size,
                max: self.max_bytes,
            });
        }

        let mut ledger = self.load_ledger()?;
        if let Some(existing) = ledger.publications.get(&request.publication_id) {
            if existing.tenant_id != request.tenant_id
                || existing.publisher_l2_name != request.publisher_l2_name
                || existing.blob_ref != request.blob_ref
            {
                return Err(CuratorError::Conflict(format!(
                    "publication_id '{}' already exists with different facts",
                    request.publication_id
                )));
            }
            self.verify_or_repair_public_file(existing)?;
            let ref_count = ref_count(&ledger, &existing.public_name);
            return Ok(curate_response(existing, false, false, ref_count));
        }

        let (sha256, size, file_created) = self.materialize_public_file(&request.blob_ref)?;
        let record = PublicationRecord {
            publication_id: request.publication_id.clone(),
            tenant_id: request.tenant_id,
            publisher_l2_name: request.publisher_l2_name,
            blob_ref: request.blob_ref,
            public_name: sha256.clone(),
            sha256,
            size,
            created_at_ms: now_epoch_ms(),
        };
        ledger
            .publications
            .insert(request.publication_id, record.clone());
        self.persist_ledger(&ledger)?;
        let count = ref_count(&ledger, &record.public_name);
        Ok(curate_response(&record, true, file_created, count))
    }

    fn release(&self, request: ReleaseRequest) -> Result<Value, CuratorError> {
        validate_publication_id(&request.publication_id)?;
        let mut ledger = self.load_ledger()?;
        let Some(record) = ledger.publications.remove(&request.publication_id) else {
            return Ok(json!({
                "status": "ok",
                "publication_id": request.publication_id,
                "released": false,
                "file_deleted": false,
                "ref_count": 0,
            }));
        };
        let remaining = ref_count(&ledger, &record.public_name);
        self.persist_ledger(&ledger)?;

        let mut file_deleted = false;
        if remaining == 0 {
            let path = self.public_path(&record.public_name)?;
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
                    return Err(CuratorError::Integrity(format!(
                        "refusing to remove non-regular public path '{}'",
                        path.display()
                    )))
                }
                Ok(_) => {
                    fs::remove_file(path)?;
                    file_deleted = true;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        Ok(json!({
            "status": "ok",
            "publication_id": request.publication_id,
            "released": true,
            "file_deleted": file_deleted,
            "ref_count": remaining,
        }))
    }

    fn status(&self, request: StatusRequest) -> Result<Value, CuratorError> {
        let ledger = self.load_ledger()?;
        if let Some(publication_id) = request.publication_id {
            validate_publication_id(&publication_id)?;
            return match ledger.publications.get(&publication_id) {
                Some(record) => Ok(json!({ "status": "ok", "publication": record })),
                None => Err(CuratorError::NotFound(format!(
                    "publication '{}' does not exist",
                    publication_id
                ))),
            };
        }
        let unique_blobs = ledger
            .publications
            .values()
            .map(|record| record.public_name.as_str())
            .collect::<HashSet<_>>()
            .len();
        Ok(json!({
            "status": "ok",
            "publication_count": ledger.publications.len(),
            "unique_blob_count": unique_blobs,
            "public_root": self.public_root,
        }))
    }

    fn materialize_public_file(
        &self,
        blob_ref: &BlobRef,
    ) -> Result<(String, u64, bool), CuratorError> {
        // Opened by descriptor without following a link anywhere under blob/ (FINDINGS A-56): a
        // regular file of the BlobRef's size. Its bytes are checked below, against the full hash.
        let source = self.toolkit.open_blob(blob_ref).map_err(|err| match err {
            BlobError::NotFound(_) => CuratorError::NotFound(blob_ref.blob_name.clone()),
            BlobError::Integrity(detail) => CuratorError::Integrity(detail),
            other => CuratorError::Blob(other),
        })?;
        let meta = source.metadata()?;
        if meta.len() > self.max_bytes {
            return Err(CuratorError::TooLarge {
                size: meta.len(),
                max: self.max_bytes,
            });
        }

        // The public folder is the Syncthing user's (FINDINGS A-56): the copy is created
        // exclusively inside it by descriptor, takes the folder's owner so that Syncthing can read
        // it, and is linked to its final name by descriptor. Nothing here acts through a name that
        // user could plant.
        let public = safe_fs::open_dir_no_follow(None, &self.public_root)?;
        let owner = safe_fs::owner_of(&public)?;
        let temp_name = format!(".curate-{}-{}", std::process::id(), Uuid::new_v4());
        let unlink_temp = || {
            let _ = unlinkat(
                Some(public.as_raw_fd()),
                temp_name.as_str(),
                UnlinkatFlags::NoRemoveDir,
            );
        };
        let mut temp = safe_fs::create_file_exclusive(&public, &temp_name)?;
        let copied = hash_file(source, self.max_bytes, |chunk| {
            temp.write_all(chunk)?;
            Ok(())
        })
        .and_then(|result| {
            temp.flush()?;
            temp.sync_all()?;
            Ok(result)
        });
        let (sha256, size) = match copied {
            Ok(result) => result,
            Err(err) => {
                unlink_temp();
                return Err(err);
            }
        };
        if size != blob_ref.size {
            unlink_temp();
            return Err(CuratorError::Integrity(format!(
                "copied size {size} does not match BlobRef size {}",
                blob_ref.size
            )));
        }
        let expected_hash16 = embedded_hash16(&blob_ref.blob_name).ok_or_else(|| {
            CuratorError::Integrity("BlobRef name has no embedded hash16".to_string())
        })?;
        if !sha256[..16].eq_ignore_ascii_case(expected_hash16) {
            unlink_temp();
            return Err(CuratorError::Integrity(format!(
                "BlobRef hash16 '{}' does not match content SHA-256",
                expected_hash16
            )));
        }
        if let Err(err) = safe_fs::give_to(&temp, owner)
            .and_then(|()| temp.set_permissions(fs::Permissions::from_mode(0o640)))
        {
            unlink_temp();
            return Err(err.into());
        }

        let final_path = self.public_path(&sha256)?;
        let file_created = match linkat(
            Some(public.as_raw_fd()),
            temp_name.as_str(),
            Some(public.as_raw_fd()),
            sha256.as_str(),
            AtFlags::empty(),
        ) {
            Ok(()) => true,
            Err(Errno::EEXIST) => {
                unlink_temp();
                verify_file_hash(&final_path, &sha256, size, self.max_bytes)?;
                false
            }
            Err(err) => {
                unlink_temp();
                return Err(std::io::Error::from(err).into());
            }
        };
        unlink_temp();
        Ok((sha256, size, file_created))
    }

    fn verify_or_repair_public_file(&self, record: &PublicationRecord) -> Result<(), CuratorError> {
        let path = self.public_path(&record.public_name)?;
        match verify_file_hash(&path, &record.sha256, record.size, self.max_bytes) {
            Ok(()) => Ok(()),
            Err(CuratorError::NotFound(_)) => {
                let (sha256, size, _) = self.materialize_public_file(&record.blob_ref)?;
                if sha256 != record.sha256 || size != record.size {
                    return Err(CuratorError::Integrity(
                        "repaired public file differs from ledger".to_string(),
                    ));
                }
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    fn public_path(&self, public_name: &str) -> Result<PathBuf, CuratorError> {
        if !is_full_sha256(public_name) {
            return Err(CuratorError::Integrity(format!(
                "invalid public_name '{public_name}'"
            )));
        }
        Ok(self.public_root.join(public_name))
    }

    fn load_ledger(&self) -> Result<PublicationLedger, CuratorError> {
        let raw = match fs::read(&self.ledger_path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(PublicationLedger::default())
            }
            Err(err) => return Err(err.into()),
        };
        let ledger: PublicationLedger = serde_json::from_slice(&raw)?;
        if ledger.schema_version != LEDGER_SCHEMA_VERSION {
            return Err(CuratorError::Integrity(format!(
                "unsupported ledger schema_version {}",
                ledger.schema_version
            )));
        }
        for (id, record) in &ledger.publications {
            if id != &record.publication_id || !is_full_sha256(&record.public_name) {
                return Err(CuratorError::Integrity(format!(
                    "invalid ledger record '{id}'"
                )));
            }
        }
        Ok(ledger)
    }

    fn persist_ledger(&self, ledger: &PublicationLedger) -> Result<(), CuratorError> {
        let parent = self
            .ledger_path
            .parent()
            .ok_or_else(|| CuratorError::InvalidRequest("ledger path has no parent".to_string()))?;
        ensure_dir(parent, 0o750)?;
        let temp_path = parent.join(format!(
            ".publications-{}-{}.tmp",
            std::process::id(),
            Uuid::new_v4()
        ));
        let result = (|| -> Result<(), CuratorError> {
            let data = serde_json::to_vec_pretty(ledger)?;
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o640)
                .open(&temp_path)?;
            file.write_all(&data)?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp_path, &self.ledger_path)?;
            fs::set_permissions(&self.ledger_path, fs::Permissions::from_mode(0o640))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp_path);
        }
        result
    }
}

/// Hashes the file at `path` without following a link at its last component and without blocking
/// on a FIFO planted there. Used for the public copies: `public/` sits under the root-owned `blob/`,
/// so only the last component is the Syncthing user's.
fn hash_no_follow<F>(
    source: &Path,
    max_bytes: u64,
    consume: F,
) -> Result<(String, u64), CuratorError>
where
    F: FnMut(&[u8]) -> Result<(), CuratorError>,
{
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(source)?;
    hash_file(file, max_bytes, consume)
}

/// Streams an open file through SHA-256, refusing anything but a regular file within `max_bytes`.
fn hash_file<F>(
    mut file: fs::File,
    max_bytes: u64,
    mut consume: F,
) -> Result<(String, u64), CuratorError>
where
    F: FnMut(&[u8]) -> Result<(), CuratorError>,
{
    let stat = fstat(file.as_raw_fd())
        .map_err(|err| CuratorError::System(format!("fstat source: {err}")))?;
    if SFlag::from_bits_truncate(stat.st_mode) & SFlag::S_IFMT != SFlag::S_IFREG {
        return Err(CuratorError::Integrity(
            "source blob is not a regular file".to_string(),
        ));
    }
    if stat.st_size < 0 || stat.st_size as u64 > max_bytes {
        return Err(CuratorError::TooLarge {
            size: stat.st_size.max(0) as u64,
            max: max_bytes,
        });
    }

    let mut hasher = Sha256::new();
    let mut total = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = std::io::Read::read(&mut file, &mut buffer)?;
        if count == 0 {
            break;
        }
        total = total.saturating_add(count as u64);
        if total > max_bytes {
            return Err(CuratorError::TooLarge {
                size: total,
                max: max_bytes,
            });
        }
        hasher.update(&buffer[..count]);
        consume(&buffer[..count])?;
    }
    Ok((format!("{:x}", hasher.finalize()), total))
}

fn verify_file_hash(
    path: &Path,
    expected_sha256: &str,
    expected_size: u64,
    max_bytes: u64,
) -> Result<(), CuratorError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            CuratorError::NotFound(path.display().to_string())
        } else {
            CuratorError::Io(err)
        }
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(CuratorError::Integrity(format!(
            "public path '{}' is not a regular file",
            path.display()
        )));
    }
    let (actual_sha256, actual_size) = hash_no_follow(path, max_bytes, |_| Ok(()))?;
    if actual_size != expected_size || actual_sha256 != expected_sha256 {
        return Err(CuratorError::Integrity(format!(
            "public file verification failed for '{}'",
            path.display()
        )));
    }
    Ok(())
}

fn curate_response(
    record: &PublicationRecord,
    publication_created: bool,
    file_created: bool,
    ref_count: usize,
) -> Value {
    json!({
        "status": "ok",
        "publication_id": record.publication_id,
        "public_name": record.public_name,
        "sha256": record.sha256,
        "size": record.size,
        "created": publication_created,
        "file_created": file_created,
        "ref_count": ref_count,
    })
}

fn ref_count(ledger: &PublicationLedger, public_name: &str) -> usize {
    ledger
        .publications
        .values()
        .filter(|record| record.public_name == public_name)
        .count()
}

fn decode_request<T: DeserializeOwned>(payload: Value) -> Result<T, CuratorError> {
    serde_json::from_value(payload)
        .map_err(|err| CuratorError::InvalidRequest(format!("invalid command payload: {err}")))
}

fn authorize_admin_message(message: &Message, expected_admin: &str) -> Result<(), CuratorError> {
    if !message.meta.msg_type.eq_ignore_ascii_case(SYSTEM_KIND) {
        return Err(CuratorError::Unauthorized(
            "worker commands must use SYSTEM kind".to_string(),
        ));
    }
    if message.routing.src_l2_name.as_deref().map(str::trim) != Some(expected_admin) {
        return Err(CuratorError::Unauthorized(format!(
            "expected router-stamped caller {expected_admin}"
        )));
    }
    Ok(())
}

fn response_message_for(request: Option<&str>) -> &'static str {
    match request {
        Some(MSG_BLOB_CURATE) => MSG_BLOB_CURATE_RESPONSE,
        Some(MSG_BLOB_RELEASE) => MSG_BLOB_RELEASE_RESPONSE,
        Some(MSG_BLOB_STATUS_GET) => MSG_BLOB_STATUS_GET_RESPONSE,
        _ => MSG_BLOB_STATUS_GET_RESPONSE,
    }
}

fn build_reply(own_uuid: &str, request: &Message, response_msg: &str, payload: Value) -> Message {
    Message {
        routing: Routing {
            src: own_uuid.to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(request.routing.src.clone()),
            ttl: request.routing.ttl.max(1),
            trace_id: request.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(response_msg.to_string()),
            action: Some(response_msg.to_string()),
            ..Meta::default()
        },
        payload,
    }
}

fn validate_publication_id(value: &str) -> Result<(), CuratorError> {
    validate_prefixed_uuid(value, "pub", "publication_id")
}

fn validate_tenant_id(value: &str) -> Result<(), CuratorError> {
    validate_prefixed_uuid(value, "tnt", "tenant_id")
}

fn validate_prefixed_uuid(value: &str, prefix: &str, field: &str) -> Result<(), CuratorError> {
    let raw = value
        .trim()
        .strip_prefix(&format!("{prefix}:"))
        .ok_or_else(|| CuratorError::InvalidRequest(format!("{field} must be {prefix}:<uuid>")))?;
    Uuid::parse_str(raw)
        .map(|_| ())
        .map_err(|_| CuratorError::InvalidRequest(format!("{field} must be {prefix}:<uuid>")))
}

fn embedded_hash16(blob_name: &str) -> Option<&str> {
    let (stem, _) = blob_name.rsplit_once('.')?;
    let (_, hash) = stem.rsplit_once('_')?;
    (hash.len() == 16 && hash.chars().all(|ch| ch.is_ascii_hexdigit())).then_some(hash)
}

fn is_full_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

/// The public folder belongs to the Syncthing user, and the orchestrator sets its owner and mode
/// (FINDINGS A-56): SY.blob only makes sure it exists and is a directory, never through a link.
fn ensure_public_dir(path: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(path)?;
    safe_fs::open_dir_no_follow(None, path).map(drop)
}

/// A curate that crashed leaves its `.curate-*` temporary in the public folder, root's, so the
/// Syncthing serving the folder can never read it. They go at start, before any curate runs, each
/// removed by name relative to the folder: unlinkat removes the name, never what a link points at.
fn remove_stale_curate_temps(public_root: &Path) -> Result<(), std::io::Error> {
    let public = safe_fs::open_dir_no_follow(None, public_root)?;
    for entry in fs::read_dir(public_root)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str().filter(|name| name.starts_with(".curate-")) else {
            continue;
        };
        match unlinkat(Some(public.as_raw_fd()), name, UnlinkatFlags::NoRemoveDir) {
            Ok(()) => tracing::warn!(name, "removed a stale curate temporary"),
            Err(err) => {
                tracing::warn!(name, error = %err, "could not remove a stale curate temporary")
            }
        }
    }
    Ok(())
}

fn ensure_dir(path: &Path, mode: u32) -> Result<(), std::io::Error> {
    fs::create_dir_all(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::managed_control_plane::ManagedNodeLifecycleState;
    use sy_common::config::{node_dir, CONFIG_AUTHORITY};

    const NODE: &str = "SY.blob@motherbee";

    fn temp_root(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "sy-blob-{label}-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("create temp root");
        path
    }

    /// Writes the node's `config.json` under a nodes root of the test's own.
    fn write_config(root: &Path, file: &Value) {
        let dir = node_dir(root, NODE);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.json"), file.to_string()).unwrap();
    }

    fn store(root: &Path) -> ConfigStore {
        ConfigStore::open(NODE, root, BlobConfig)
    }

    /// FINDINGS A-91: with no config.json SY.blob is CONFIGURED on its defaults, which cover
    /// everything it does: the default cap, and the local hive's SY.admin. What a CONFIG_SET
    /// persists boots with its values.
    #[test]
    fn no_config_boots_configured_on_the_defaults() {
        let root = temp_root("defaults");
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Configured);
        assert_eq!(state.effective, Some(json!({"io": {}})));
        assert_eq!(state.config_version, 0);
        assert_eq!(state.last_error, None);
        assert_eq!(
            configured_max_bytes(state.effective.as_ref()),
            None,
            "the default cap"
        );
        assert_eq!(
            configured_admin_hive(state.effective.as_ref()),
            None,
            "the local hive's SY.admin"
        );

        write_config(
            &root,
            &json!({"schema_version": 1, "config_version": 4, "config": {"io": {"max_bytes": 1024}}}),
        );
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Configured);
        assert_eq!(state.config_version, 4);
        assert_eq!(configured_max_bytes(state.effective.as_ref()), Some(1024));
        let _ = fs::remove_dir_all(root);
    }

    /// A config the contract refuses is FAILED_CONFIG with the contract's reason and no config in
    /// use (the curator then runs on its defaults), and so is a config.json that is not JSON.
    #[test]
    fn a_config_the_contract_refuses_boots_failed_config() {
        let root = temp_root("refused");
        write_config(
            &root,
            &json!({"schema_version": 1, "config_version": 2, "config": {"io": {"max_bytes": 0}}}),
        );
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(state.effective, None);
        assert_eq!(state.config_version, 2);
        let error = state.last_error.expect("why");
        assert_eq!(error.code, "invalid_config");
        assert!(error.message.contains("io.max_bytes"), "{}", error.message);

        fs::write(node_dir(&root, NODE).join("config.json"), "not json").unwrap();
        let state = store(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(state.effective, None);
        let _ = fs::remove_dir_all(root);
    }

    /// FINDINGS A-91: HEALTHY only while the config is in use; DEGRADED with the reason while a
    /// config the contract refused is on disk, where the SDK's default handler said HEALTHY always.
    /// CONFIG_GET says what the status says: not `ok` then, with the refusal as `error`, though
    /// SY.blob curates on its defaults; on its config, `ok`, with no error.
    #[test]
    fn the_status_and_the_config_answer_say_the_same() {
        let root = temp_root("answers");
        let configured = store(&root);
        let healthy = configured.state().status_payload();
        assert_eq!(healthy["status"], "ok");
        assert_eq!(healthy["health_state"], "HEALTHY");
        assert_eq!(healthy["lifecycle_state"], "CONFIGURED");
        assert!(healthy.get("last_error").is_none());
        let answer = configured.get_answer(&configured.state());
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["state"], "CONFIGURED");
        assert_eq!(answer["error"], Value::Null);
        assert_eq!(answer["effective_config"], json!({"io": {}}));
        assert_eq!(answer["contract"]["node_kind"], "SY.blob");

        write_config(
            &root,
            &json!({"schema_version": 1, "config_version": 2, "config": {"io": {"max_bytes": 0}}}),
        );
        let refused = store(&root);
        let _ = fs::remove_dir_all(root);
        let status = refused.state().status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["lifecycle_state"], "FAILED_CONFIG");
        assert_eq!(status["last_error"]["code"], "invalid_config");
        let answer = refused.get_answer(&refused.state());
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["state"], "FAILED_CONFIG");
        assert_eq!(answer["config_version"], 2);
        assert_eq!(answer["error"], status["last_error"]);
    }

    /// FINDINGS A-91's review: NODE_STATUS_GET is answered to whoever asked, on its trace, as
    /// NODE_STATUS_GET_RESPONSE, with the status of the config it is given.
    #[test]
    fn node_status_is_answered_to_the_asker_from_the_live_state() {
        let request = Message {
            routing: Routing {
                src: "uuid-of-the-orchestrator".to_string(),
                src_l2_name: Some("SY.orchestrator@motherbee".to_string()),
                dst: Destination::Unicast(NODE.to_string()),
                ttl: 16,
                trace_id: "trace-status-1".to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_NODE_STATUS_GET.to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        };
        assert!(is_node_status_request(&request));
        let root = temp_root("status-reply");
        let configured = store(&root).state();
        write_config(&root, &json!({"config": {"io": {"max_bytes": 0}}}));
        let refused = store(&root).state();
        let _ = fs::remove_dir_all(root);

        let reply = node_status_reply("uuid-of-sy-blob", &request, &configured);
        assert_eq!(reply.routing.src, "uuid-of-sy-blob");
        let Destination::Unicast(dst) = &reply.routing.dst else {
            panic!("a reply goes to whoever asked: {:?}", reply.routing.dst);
        };
        assert_eq!(dst, "uuid-of-the-orchestrator");
        assert_eq!(reply.routing.trace_id, "trace-status-1");
        assert_eq!(reply.meta.msg_type, SYSTEM_KIND);
        assert_eq!(
            reply.meta.msg.as_deref(),
            Some(MSG_NODE_STATUS_GET_RESPONSE)
        );
        assert_eq!(reply.payload, configured.status_payload());
        assert_eq!(reply.payload["health_state"], "HEALTHY");

        let reply = node_status_reply("uuid-of-sy-blob", &request, &refused);
        assert_eq!(reply.payload["health_state"], "DEGRADED");
        assert_eq!(reply.payload["last_error"]["code"], "invalid_config");
    }

    /// A CONFIG_SET from SY.admin@motherbee is in use at once: a new `admin_hive` names the
    /// SY.admin the curator takes its commands from on the next one, and the answer says it was
    /// applied. Whatever hive `admin_hive` names, the config is SY.admin@motherbee's alone.
    #[tokio::test]
    async fn a_config_set_is_in_use_at_once_and_only_sy_admin_at_the_motherbee_sets_it() {
        use fluxbee_sdk::node_config::{
            build_node_config_set_message, NodeConfigEnvelopeOptions, NodeConfigSetPayload,
        };
        let root = temp_root("hot-apply");
        let curator = test_curator(&root);
        let max_bytes = curator.max_bytes;
        let state = RuntimeState {
            node: SyNode::on_hive(NODE_BASE_NAME, "motherbee"),
            config: store(&root),
            curator: Mutex::new(curator),
        };
        let set_from = |caller: &str, config_version: u64, config: Value| {
            let mut message = build_node_config_set_message(
                "uuid-of-the-caller",
                NODE,
                &NodeConfigSetPayload {
                    node_name: NODE.to_string(),
                    config_version,
                    config,
                    ..NodeConfigSetPayload::default()
                },
                &NodeConfigEnvelopeOptions::default(),
                "trace-set",
            )
            .expect("a CONFIG_SET");
            message.routing.src_l2_name = Some(caller.to_string());
            message
        };
        assert_eq!(current_expected_admin(&state), "SY.admin@motherbee");

        let answer = handle_config(
            &state,
            &set_from(
                CONFIG_AUTHORITY,
                1,
                json!({"io": {"admin_hive": "worker1"}}),
            ),
        )
        .await;
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(answer["state"], "CONFIGURED");
        assert_eq!(answer["apply"]["hot_applied"], json!(["io.admin_hive"]));
        assert_eq!(answer["runtime"]["max_bytes"], max_bytes);
        assert_eq!(current_expected_admin(&state), "SY.admin@worker1");

        // SY.admin of the hive `admin_hive` names takes the curator's commands, never the config.
        let answer = handle_config(&state, &set_from("SY.admin@worker1", 2, json!({}))).await;
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["error"]["code"], "unauthorized");
        assert_eq!(state.config.state().config_version, 1);
        assert_eq!(current_expected_admin(&state), "SY.admin@worker1");
        let _ = fs::remove_dir_all(root);
    }

    /// FINDINGS A-91's review: the receive loop answers NODE_STATUS_GET from the config state, as
    /// its first branch, ahead of the config commands and the curator's admin gate, and the SDK's
    /// default handler, which says HEALTHY whatever the state, is called nowhere.
    ///
    /// It is pinned by reading the source because the property is one of ORDER: a test on
    /// `node_status_reply` alone passes just as happily with the default handler put back ahead
    /// of it. The literals are split with `concat!` so this test cannot find ITSELF.
    #[test]
    fn the_receive_loop_answers_node_status_from_the_config_state() {
        let src = include_str!("main.rs");
        assert!(
            !src.contains(concat!("try_handle_default_", "node_status(")),
            "the SDK's default handler says HEALTHY whatever the config state"
        );
        let receive = src
            .find(concat!(
                "while let Some(message) = incoming.",
                "recv().await {"
            ))
            .expect("the receive loop");
        let in_loop = |what: &str| {
            receive
                + src[receive..]
                    .find(what)
                    .unwrap_or_else(|| panic!("the receive loop has {what}"))
        };
        let status = in_loop(concat!("if is_node_status_", "request(&message) {"));
        let reply = in_loop(concat!("node_status_", "reply(sender.uuid(), &message, "));
        let config = in_loop(concat!("if is_config_", "request(&message) {"));
        let admin_gate = in_loop(concat!("match authorize_admin_", "message(&message, "));
        assert!(
            status < reply && reply < config && config < admin_gate,
            "broken order: status={status} reply={reply} config={config} admin_gate={admin_gate}"
        );
        assert!(
            !src[receive..status].contains("\n        if "),
            "nothing is decided between the receive and the status branch"
        );
    }

    fn test_curator(root: &Path) -> BlobCurator {
        let blob_root = root.join("blob");
        ensure_dir(&blob_root.join("active"), 0o750).expect("active root");
        BlobCurator::new(
            blob_root.clone(),
            root.join("blob/public"),
            root.join("state/io-blob/publications.json"),
            1024 * 1024,
        )
        .expect("curator")
    }

    fn create_blob(curator: &BlobCurator, data: &[u8], filename: &str, mime: &str) -> BlobRef {
        let blob_ref = curator
            .toolkit
            .put_bytes(data, filename, mime)
            .expect("put bytes");
        curator.toolkit.promote(&blob_ref).expect("promote");
        blob_ref
    }

    fn request(publication_id: &str, blob_ref: BlobRef) -> CurateRequest {
        CurateRequest {
            publication_id: publication_id.to_string(),
            tenant_id: "tnt:11111111-1111-4111-8111-111111111111".to_string(),
            publisher_l2_name: "AI.report@motherbee".to_string(),
            blob_ref,
        }
    }

    #[test]
    fn curate_is_idempotent_and_uses_full_sha256() {
        let root = temp_root("idempotent");
        let curator = test_curator(&root);
        let blob_ref = create_blob(&curator, b"interactive report", "report.html", "text/html");
        let req = request("pub:22222222-2222-4222-8222-222222222222", blob_ref);

        let first = curator.curate(req.clone()).expect("first curate");
        assert_eq!(first["status"], "ok");
        assert_eq!(first["created"], true);
        assert_eq!(first["file_created"], true);
        let sha = first["sha256"].as_str().expect("sha");
        assert!(is_full_sha256(sha));
        assert_eq!(
            fs::read(curator.public_root.join(sha)).unwrap(),
            b"interactive report"
        );

        let second = curator.curate(req).expect("idempotent curate");
        assert_eq!(second["created"], false);
        assert_eq!(second["ref_count"], 1);
        let ledger = curator.load_ledger().expect("ledger");
        assert_eq!(ledger.publications.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    /// A-56: a link planted in the public folder under the final name is refused, never written
    /// through; a curated copy has the public folder's owner and mode 0640, and no temporary is
    /// left behind.
    #[test]
    fn curate_never_writes_through_a_planted_public_link() {
        use std::os::unix::fs::MetadataExt;
        let root = temp_root("planted");
        let curator = test_curator(&root);
        let blob_ref = create_blob(&curator, b"public bytes", "doc.pdf", "application/pdf");
        let sha = format!("{:x}", Sha256::digest(b"public bytes"));
        let victim = root.join("victim");
        fs::write(&victim, b"untouched").expect("victim");
        std::os::unix::fs::symlink(&victim, curator.public_root.join(&sha)).expect("plant link");
        let req = request("pub:55555555-5555-4555-8555-555555555555", blob_ref.clone());
        assert!(
            curator.curate(req).is_err(),
            "a planted link must be refused"
        );
        assert_eq!(fs::read(&victim).unwrap(), b"untouched");

        fs::remove_file(curator.public_root.join(&sha)).expect("remove link");
        let req = request("pub:66666666-6666-4666-8666-666666666666", blob_ref);
        let done = curator.curate(req).expect("curate");
        assert_eq!(done["sha256"], sha);
        let public = fs::metadata(&curator.public_root).expect("public");
        let file = fs::symlink_metadata(curator.public_root.join(&sha)).expect("public file");
        assert!(file.file_type().is_file());
        assert_eq!((file.uid(), file.gid()), (public.uid(), public.gid()));
        assert_eq!(file.mode() & 0o777, 0o640);
        let leftovers: Vec<_> = fs::read_dir(&curator.public_root)
            .expect("list public")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".curate-"))
            .collect();
        assert!(leftovers.is_empty(), "temporaries left: {leftovers:?}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_stale_curate_temporary_is_removed_at_start() {
        let root = temp_root("stale-temp");
        let public = root.join("blob/public");
        fs::create_dir_all(&public).expect("public");
        fs::write(public.join(".curate-1-left-by-a-crash"), b"partial").expect("temp");
        fs::write(public.join("keep-me"), b"public copy").expect("other entry");
        let _curator = test_curator(&root);
        assert!(!public.join(".curate-1-left-by-a-crash").exists());
        assert!(public.join("keep-me").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn release_keeps_deduplicated_file_until_last_publication() {
        let root = temp_root("refcount");
        let curator = test_curator(&root);
        let first_ref = create_blob(&curator, b"same bytes", "one.pdf", "application/pdf");
        let second_ref = create_blob(&curator, b"same bytes", "two.pdf", "application/pdf");
        let first = curator
            .curate(request(
                "pub:33333333-3333-4333-8333-333333333333",
                first_ref,
            ))
            .expect("first");
        let second = curator
            .curate(request(
                "pub:44444444-4444-4444-8444-444444444444",
                second_ref,
            ))
            .expect("second");
        assert_eq!(first["sha256"], second["sha256"]);
        assert_eq!(second["ref_count"], 2);
        let path = curator.public_root.join(first["sha256"].as_str().unwrap());

        let released = curator
            .release(ReleaseRequest {
                publication_id: "pub:33333333-3333-4333-8333-333333333333".to_string(),
            })
            .expect("release first");
        assert_eq!(released["ref_count"], 1);
        assert!(path.exists());

        let released = curator
            .release(ReleaseRequest {
                publication_id: "pub:44444444-4444-4444-8444-444444444444".to_string(),
            })
            .expect("release second");
        assert_eq!(released["ref_count"], 0);
        assert_eq!(released["file_deleted"], true);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn publication_id_cannot_be_reused_with_different_facts() {
        let root = temp_root("conflict");
        let curator = test_curator(&root);
        let one = create_blob(&curator, b"one", "one.txt", "text/plain");
        let two = create_blob(&curator, b"two", "two.txt", "text/plain");
        let id = "pub:55555555-5555-4555-8555-555555555555";
        curator.curate(request(id, one)).expect("first");
        let err = curator.curate(request(id, two)).expect_err("conflict");
        assert_eq!(err.code(), "PUBLICATION_CONFLICT");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn curate_rejects_content_that_no_longer_matches_blob_ref() {
        let root = temp_root("tampered");
        let curator = test_curator(&root);
        let blob_ref = create_blob(&curator, b"safe bytes", "report.txt", "text/plain");
        fs::write(curator.toolkit.resolve(&blob_ref), b"evil bytes").expect("tamper blob");

        let err = curator
            .curate(request(
                "pub:66666666-6666-4666-8666-666666666666",
                blob_ref,
            ))
            .expect_err("integrity error");
        assert_eq!(err.code(), "BLOB_INTEGRITY_ERROR");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn malformed_status_payload_is_an_invalid_request() {
        let root = temp_root("invalid-status");
        let curator = test_curator(&root);
        let err = curator
            .handle(MSG_BLOB_STATUS_GET, json!({ "publication_id": 42 }))
            .expect_err("invalid payload");
        assert_eq!(err.code(), "INVALID_REQUEST");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn worker_accepts_only_exact_same_hive_admin() {
        let mut message = Message {
            routing: Routing {
                src: Uuid::new_v4().to_string(),
                src_l2_name: Some("SY.admin@motherbee".to_string()),
                dst: Destination::Unicast("SY.blob@motherbee".to_string()),
                ttl: 16,
                trace_id: Uuid::new_v4().to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_BLOB_CURATE.to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        };
        assert!(authorize_admin_message(&message, "SY.admin@motherbee").is_ok());
        message.routing.src_l2_name = Some("SY.admin@worker1".to_string());
        assert!(authorize_admin_message(&message, "SY.admin@motherbee").is_err());
        message.routing.src_l2_name = Some("SY.cloud@motherbee".to_string());
        assert!(authorize_admin_message(&message, "SY.admin@motherbee").is_err());
    }
}
