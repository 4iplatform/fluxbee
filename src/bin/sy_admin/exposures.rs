//! SY.web's exposures (docs/io-web-v2-stage-2-1.md §2, §5.1, §6): one host on the public edge,
//! `<label>.<main name>`, mapped to one fixed upstream, and opened for a window by an enablement
//! whose secret signs its links and sessions. Fluxbee Cloud alone asks for them, through its door,
//! SY.cloud (`CLOUD_DOOR_NODE`). SY.web is the SY service of the motherbee that serves them
//! (docs/io-to-sy-v1.md); the messages keep their protocol names (`IO_WEB_*`).
//!
//! - **The registry** ([`Exposures`]): `state_dir/sy-admin/exposures.json`, written as
//!   `publications.json` is, and held in memory. Opening (publish, enable) writes the file before
//!   it opens anything; closing (disable, unpublish, the operator's brake) acts first and writes
//!   after, a failed write retried every minute. Its `generation` never goes back, even when the
//!   file is lost (§2.3).
//! - **The pushes**: the edge's routes (`EDGE_WEB_ROUTES`, through [`super::WebRoutes`]) and
//!   SY.web's set (`IO_WEB_EXPOSURES`), at each change and every 60 s.
//! - **The actions**: `publish_exposure`, `enable_exposure`, `disable_exposure`,
//!   `unpublish_exposure` and `issue_exposure_link`, Fluxbee Cloud's alone, through its door
//!   ([`handle_exposure_write`]), and `list_exposures`, read by the door and Archi
//!   ([`handle_list_exposures`]).
//! - **The operator's brake**: `close_all_exposures` closes every enabled exposure at once, as a
//!   disable closes one, and leaves them published; the operator's alone, on loopback or as a step
//!   of a plan the operator confirms ([`handle_close_all_exposures`]).
//! - **Cloud's origins** (docs/io-web-v2-stage-2-2.md §2): the origins of the Fluxbee Cloud page
//!   that may frame the exposures, which the operator names in `publish_cloud_endpoint`
//!   ([`cloud_origins_param`], [`Exposures::set_cloud_origins`]). Both pushes carry them.
//!
//! No log line holds a key, a link or a code; each one about an exposure names it and its host
//! (§5.10).

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use fluxbee_sdk::mesh::{is_valid_hive_id, HiveRegistry, HiveRole, IO_WEB_PORT};
use fluxbee_sdk::protocol::{
    IoWebAccessLinkRequest, IoWebAccessLinkResponse, IoWebEnablement, IoWebEnablementKey,
    IoWebExposure, IoWebExposuresPayload, IoWebExposuresResponse, IoWebKeyState,
    WebExposureKeySlot, WebExposureUpstream, IO_WEB_ERROR_ENABLEMENT_UNKNOWN,
    IO_WEB_ERROR_EXPOSURE_UNKNOWN, IO_WEB_ERROR_STALE_GENERATION, MSG_IO_WEB_ACCESS_LINK,
    MSG_IO_WEB_ACCESS_LINK_RESPONSE, MSG_IO_WEB_EXPOSURES, MSG_IO_WEB_EXPOSURES_RESPONSE,
    WEB_ENABLEMENT_ID_PREFIX, WEB_EXPOSURE_ID_PREFIX,
};
use fluxbee_sdk::vault::{web_exposure_vault_key, WEB_SESSION_KEY_RESOURCE_TYPE};
use fluxbee_sdk::{
    RouterDispatcher, DEFAULT_ROOT_TENANT_ID, MSG_VAULT_DELETE, MSG_VAULT_DELETE_RESPONSE,
    MSG_VAULT_PUT, MSG_VAULT_PUT_RESPONSE,
};

use super::{
    acme, hive_registry, is_cloud_door_node, never_reached, no_answer_detail, payload_error_code,
    payload_error_detail, payload_is_ok, registry_hive_entries, send_system_request_with_meta,
    unexpected_parameter, unix_rfc3339, AdminContext, AdminOrigin, InternalAdminDispatchResult,
    WebRoutesOutcome, CLOUD_DOOR_NODE, SY_WEB_NODE,
};

/// The five actions that change an exposure or ask SY.web for a link: Fluxbee Cloud's alone,
/// through its door, SY.cloud (`CLOUD_DOOR_NODE`, §5.1).
pub(crate) const EXPOSURE_CLOUD_ACTIONS: &[&str] = &[
    "publish_exposure",
    "enable_exposure",
    "disable_exposure",
    "unpublish_exposure",
    "issue_exposure_link",
];

/// The read of every exposure: Fluxbee Cloud's, through its door, and Archi's over the mesh, the
/// operator's over HTTP (`GET /web/exposures`).
pub(crate) const LIST_EXPOSURES: &str = "list_exposures";

/// The operator's brake: every enabled exposure closed at once. Never Fluxbee Cloud's: on the
/// loopback HTTP API (`POST /web/exposures/close`), or as a step of a plan Archi stages and the
/// operator confirms; closed to the whole mesh, Archi included.
pub(crate) const CLOSE_ALL_EXPOSURES: &str = "close_all_exposures";

/// At most this many exposures (§2.1): each is a name on the one certificate the edge serves, and
/// Let's Encrypt allows 100.
pub(crate) const MAX_EXPOSURES: usize = 16;

/// An enablement's window, in seconds: one minute to 8 hours (§3, Q4).
pub(crate) const ENABLE_MIN_SECS: u64 = 60;
pub(crate) const ENABLE_MAX_SECS: u64 = 8 * 3_600;

/// Each call an exposure action makes (a vault put, a push, a link) waits this long at most
/// (§5.1): the action answers within the 30 s its caller waits, and an unanswered push comes back
/// `pending` for the 60 s loops to send again.
pub(crate) const EXPOSURE_CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// SY.web's set is pushed at each change and every 60 s (§2.3), so an SY.web that was stopped or
/// restarted holds it within a minute; a write a closing change left undone is tried again then.
pub(crate) const SY_WEB_PUSH_INTERVAL: Duration = Duration::from_secs(60);
/// One push of the loop waits this long, as one of the edge's routes does.
pub(crate) const SY_WEB_LOOP_CALL_TIMEOUT: Duration = Duration::from_secs(20);

/// Fluxbee's own ports, never an upstream's, whatever its kind (§2.2): where each is set.
pub(crate) const REFUSED_UPSTREAM_PORTS: &[(u16, &str)] = &[
    (22, "SSH"),
    (80, "the edge"),
    (443, "the edge"),
    // src/bin/sy_architect.rs: Archi's own listener.
    (3000, "Archi"),
    // SY.admin's HTTP API (`main`'s default listen).
    (8080, "SY.admin"),
    // src/bin/sy_orchestrator.rs: Syncthing's API.
    (8384, "Syncthing's API"),
    // src/config/mod.rs: the routers' WAN.
    (9000, "the WAN"),
    // src/bin/sy_identity.rs: identity's sync between hives.
    (9100, "identity sync"),
    (IO_WEB_PORT, "SY.web"),
    (21027, "Syncthing discovery"),
    // src/bin/sy_orchestrator.rs: Syncthing's sync.
    (22000, "Syncthing"),
];

/// The registry's schema.
const REGISTRY_SCHEMA_VERSION: u32 = 1;

/// Who published an exposure: only Fluxbee Cloud does (§2.3).
const PUBLISHED_BY_CLOUD: &str = "cloud";

/// Where SY.admin keeps the registry.
pub(crate) fn registry_path(state_dir: &Path) -> PathBuf {
    state_dir.join("sy-admin").join("exposures.json")
}

/// SY.web's node name on this motherbee, `SY.web@<hive>`.
pub(crate) fn sy_web_node(hive_id: &str) -> String {
    format!("{SY_WEB_NODE}@{hive_id}")
}

/// SY.web's ILK, which owns the key of each enablement (§3.1): the system ILK SY.identity seeds
/// from its name for every SY node of the motherbee's list (docs/io-to-sy-v1.md §2, decision 5),
/// so it always exists, and SY.web reads its keys with it.
pub(crate) fn sy_web_ilk(hive_id: &str) -> String {
    fluxbee_sdk::deterministic_system_ilk_id(&sy_web_node(hive_id))
}

// ---------------------------------------------------------------------------------------------
// The registry (§2.3)
// ---------------------------------------------------------------------------------------------

/// `exposures.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct RegistryFile {
    pub(crate) schema_version: u32,
    /// `max(previous + 1, now in ms)` at each write: it never goes back.
    pub(crate) generation: u64,
    #[serde(default)]
    pub(crate) exposures: Vec<ExposureRecord>,
    /// The origins of the Fluxbee Cloud page that may frame the exposures, as the operator named
    /// them in `publish_cloud_endpoint` (docs/io-web-v2-stage-2-2.md §2). None: nobody frames.
    /// A file written before 2.2 holds none, so the schema stays 1.
    #[serde(default)]
    pub(crate) cloud_origins: Vec<String>,
}

/// One exposure, as the registry keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ExposureRecord {
    /// `exp:<uuid v4>`, minted at publish and never reused.
    pub(crate) exposure_id: String,
    pub(crate) label: String,
    /// `<label>.<main name>`.
    pub(crate) host: String,
    pub(crate) upstream: WebExposureUpstream,
    /// Unix seconds.
    pub(crate) published_at: i64,
    pub(crate) published_by: String,
    /// The live enablements, newest last: at most two, the current one and the one it renewed. An
    /// ended one is pruned at the next write.
    #[serde(default)]
    pub(crate) enablements: Vec<EnablementRecord>,
}

/// One enablement: its window, and the vault slot and version of its key. Never the key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct EnablementRecord {
    /// `enb:<uuid v4>`.
    pub(crate) enablement_id: String,
    /// Unix seconds.
    pub(crate) from: u64,
    pub(crate) until: u64,
    pub(crate) slot: WebExposureKeySlot,
    pub(crate) key_version: i64,
}

impl ExposureRecord {
    /// The newest enablement still live at `now` (Unix seconds): the one an enable keeps and whose
    /// slot it leaves alone, and what a disable closes, with every other. None: none is live.
    pub(crate) fn current(&self, now: u64) -> Option<&EnablementRecord> {
        self.enablements
            .iter()
            .rev()
            .find(|enablement| enablement.until > now)
    }

    /// The enablement the exposure is open by at `now`, as SY.web judges it (§3.4): the last one,
    /// while it is live, from which alone SY.web mints new links. None: closed, the view says so
    /// and a link is `EXPOSURE_CLOSED`, though the enablement the last one renewed may run its
    /// sessions to its own end.
    pub(crate) fn open(&self, now: u64) -> Option<&EnablementRecord> {
        self.enablements
            .last()
            .filter(|enablement| enablement.until > now)
    }

    /// As SY.web holds it (§5.5): no secret.
    fn for_sy_web(&self) -> IoWebExposure {
        IoWebExposure {
            exposure_id: self.exposure_id.clone(),
            host: self.host.clone(),
            upstream: self.upstream.clone(),
            enablements: self
                .enablements
                .iter()
                .map(|enablement| IoWebEnablement {
                    enablement_id: enablement.enablement_id.clone(),
                    until: enablement.until,
                    slot: enablement.slot,
                    key_version: enablement.key_version,
                })
                .collect(),
        }
    }
}

/// The other key slot.
fn other_slot(slot: WebExposureKeySlot) -> WebExposureKeySlot {
    match slot {
        WebExposureKeySlot::A => WebExposureKeySlot::B,
        WebExposureKeySlot::B => WebExposureKeySlot::A,
    }
}

/// The generation after `previous`: one more, or now in ms when that is later, so a registry
/// written again after its file was lost still goes past every set SY.web took (§2.3).
pub(crate) fn next_generation(previous: u64, now_ms: u64) -> u64 {
    previous.saturating_add(1).max(now_ms)
}

/// Unix milliseconds, from the clock SY.admin runs on (a test's own in the tests).
pub(crate) type ClockMs = Arc<dyn Fn() -> u64 + Send + Sync>;

/// What SY.admin holds of the registry.
struct Registry {
    file: RegistryFile,
    /// Why the file could not be read at boot: it is kept for the operator, the sets pushed are
    /// empty (they fail closed), and every exposure write answers `RECORD_FAILED`.
    unreadable: Option<String>,
    /// Why the last write of a closing change failed: memory holds a change the file does not
    /// yet, written again every minute.
    unpersisted: Option<String>,
}

/// The exposures, their file, the lock of their writes and what SY.web last answered.
pub(crate) struct Exposures {
    path: PathBuf,
    clock: ClockMs,
    /// The main name SY.admin started with, the host of `admin.public_base_url` (§2.1): every
    /// host served is its exposure's label under it. None: no exposure host is served.
    main: Option<String>,
    registry: RwLock<Registry>,
    /// One exposure write at a time (`exposure_lock`, §5.1): publish, enable, disable, unpublish
    /// and the operator's brake. Another one is refused at once, `409 BUSY`, nothing read. The
    /// link and the list take no lock.
    write_lock: tokio::sync::Mutex<()>,
    sy_web: Mutex<SyWebSync>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Exposures {
    /// The registry at `state_dir/sy-admin/exposures.json`. A missing file is an empty registry
    /// whose generation is now in ms, past every set pushed before; a file that cannot be read is
    /// logged as an ERROR, kept for the operator and held as an empty registry that refuses every
    /// write. Each host is derived again from its label and `main`, the main name now (§2.1), so
    /// a change of `admin.public_base_url` moves them all; the generation is the file's.
    pub(crate) fn load(state_dir: &Path, main: Option<&str>, clock: ClockMs) -> Arc<Self> {
        let path = registry_path(state_dir);
        let now_ms = clock();
        let (mut file, unreadable) = match read_registry(&path) {
            Ok(Some(file)) => (file, None),
            Ok(None) => (empty_registry(now_ms), None),
            Err(reason) => {
                tracing::error!(
                    path = %path.display(),
                    reason = %reason,
                    "the exposures registry cannot be read: kept as it is for the operator; \
                     SY.admin pushes empty sets and refuses every exposure write until the \
                     operator removes it and SY.admin restarts. Never repair it in place: it \
                     keeps its older generation, and SY.web refuses every set after the empty \
                     ones pushed meanwhile"
                );
                (empty_registry(now_ms), Some(reason))
            }
        };
        rederive_hosts(&mut file, main);
        if unreadable.is_none() {
            tracing::info!(
                path = %path.display(),
                exposures = file.exposures.len(),
                generation = file.generation,
                "exposures registry loaded"
            );
        }
        Arc::new(Self {
            path,
            clock,
            main: main.map(str::to_string),
            registry: RwLock::new(Registry {
                file,
                unreadable,
                unpersisted: None,
            }),
            write_lock: tokio::sync::Mutex::new(()),
            sy_web: Mutex::new(SyWebSync::default()),
        })
    }

    pub(crate) fn now_ms(&self) -> u64 {
        (self.clock)()
    }

    pub(crate) fn now_secs(&self) -> u64 {
        self.now_ms() / 1_000
    }

    fn read<T>(&self, f: impl FnOnce(&Registry) -> T) -> T {
        let registry = self
            .registry
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&registry)
    }

    /// What memory holds now.
    pub(crate) fn file(&self) -> RegistryFile {
        self.read(|registry| registry.file.clone())
    }

    /// Whether an exposure's host is served: it is the exposure's label under the main name now
    /// (§2.1). With no main name, none is.
    fn served(&self, exposure: &ExposureRecord) -> bool {
        self.main.as_deref().is_some_and(|main| {
            exposure_host(&exposure.label, main).is_ok_and(|host| host == exposure.host)
        })
    }

    /// The published hosts, sorted: the edge's routes and the certificate's added names. Only the
    /// ones served: none without a main name.
    pub(crate) fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = self.read(|registry| {
            registry
                .file
                .exposures
                .iter()
                .filter(|exposure| self.served(exposure))
                .map(|exposure| exposure.host.clone())
                .collect()
        });
        hosts.sort();
        hosts
    }

    /// Why the file could not be read at boot.
    pub(crate) fn unreadable(&self) -> Option<String> {
        self.read(|registry| registry.unreadable.clone())
    }

    /// Whether the file holds what memory holds.
    pub(crate) fn persisted(&self) -> bool {
        self.read(|registry| registry.unpersisted.is_none())
    }

    /// The set SY.web gets (§5.5), with no secret: the exposures served, none without a main name,
    /// and Cloud's origins (io-web-v2-stage-2-2 §2).
    pub(crate) fn sy_web_payload(&self) -> IoWebExposuresPayload {
        self.read(|registry| IoWebExposuresPayload {
            generation: registry.file.generation,
            exposures: registry
                .file
                .exposures
                .iter()
                .filter(|exposure| self.served(exposure))
                .map(ExposureRecord::for_sy_web)
                .collect(),
            cloud_origins: registry.file.cloud_origins.clone(),
        })
    }

    /// Cloud's origins as memory holds them (io-web-v2-stage-2-2 §2): the edge's `frame_origins`
    /// and SY.web's `cloud_origins`. None while the registry could not be read: nobody frames.
    pub(crate) fn cloud_origins(&self) -> Vec<String> {
        self.read(|registry| registry.file.cloud_origins.clone())
    }

    /// The exposure lock, if no other exposure write holds it.
    pub(crate) fn try_lock(&self) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        self.write_lock.try_lock().ok()
    }

    /// The exposure lock, waited for: `publish_cloud_endpoint`'s write of Cloud's origins, which
    /// comes once its token has rotated and so never gives them up as an exposure change does
    /// (`409 BUSY`). Each holder holds it for its own calls alone, 5 s each.
    pub(crate) async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.write_lock.lock().await
    }

    /// Cloud's origins (io-web-v2-stage-2-2 §2), as a run of `publish_cloud_endpoint` names them
    /// once its door is open: memory takes them with the ended enablements pruned and a new
    /// generation, so that SY.web's shortcut for an equal one never hides them, then the file.
    /// A write that fails is kept and tried again, as a closing change's is (the loop every
    /// minute, or the next write); the caller pushes after, and answers whether the file holds
    /// them. The caller holds the exposure lock. A registry that could not be read at the start
    /// changes nothing: its file is the operator's, never written over (the caller refuses such a
    /// run before anything is minted, `cloud_origins_registry_unreadable`).
    pub(crate) fn set_cloud_origins(&self, origins: Vec<String>) -> Result<(), String> {
        if let Some(reason) = self.unreadable() {
            return Err(format!(
                "the registry could not be read at SY.admin's start ({reason}), and is never \
                 written until the operator removes it"
            ));
        }
        self.close_change(|file| file.cloud_origins = origins);
        self.persist()
    }

    /// An opening change (§2.3): `change` on a copy, the ended enablements pruned and the
    /// generation moved on, then the file written; memory takes it only once the file holds it.
    /// The caller holds the exposure lock.
    fn open_change(&self, change: impl FnOnce(&mut RegistryFile)) -> Result<(), String> {
        let now_ms = self.now_ms();
        let mut next = self.file();
        change(&mut next);
        prune_ended(&mut next, now_ms / 1_000);
        next.generation = next_generation(next.generation, now_ms);
        write_registry(&self.path, &next)?;
        let mut registry = self
            .registry
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        registry.file = next;
        registry.unpersisted = None;
        Ok(())
    }

    /// A closing change (§2.3): `change` on memory now, the ended enablements pruned and the
    /// generation moved on. The caller pushes, then writes ([`Self::persist`]). The caller holds
    /// the exposure lock.
    fn close_change(&self, change: impl FnOnce(&mut RegistryFile)) {
        let now_ms = self.now_ms();
        let mut registry = self
            .registry
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        change(&mut registry.file);
        prune_ended(&mut registry.file, now_ms / 1_000);
        registry.file.generation = next_generation(registry.file.generation, now_ms);
        registry.unpersisted = Some("not written yet".to_string());
    }

    /// Write again what a closing change left unwritten: true when the file holds what memory
    /// holds. The caller holds the exposure lock, so no change is under way.
    pub(crate) fn retry_persist(&self) -> bool {
        if self.persisted() {
            return true;
        }
        let written = self.persist().is_ok();
        if written {
            tracing::info!(
                path = %self.path.display(),
                "the exposures registry is written: the file holds the last change again"
            );
        }
        written
    }

    /// The loop (§2.3, §5.1): every minute, the write a closing change left undone (under the
    /// exposure lock: a change under way writes and pushes for itself), then SY.web's whole set.
    pub(crate) async fn run_sy_web(
        self: Arc<Self>,
        client: Arc<RouterDispatcher>,
        hive_id: String,
    ) {
        let mut ticker = tokio::time::interval(SY_WEB_PUSH_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if let Some(_one_write) = self.try_lock() {
                self.retry_persist();
            }
            self.push_sy_web(&client, &hive_id, SY_WEB_LOOP_CALL_TIMEOUT)
                .await;
        }
    }

    /// Write what memory holds. A failure is kept, logged, and written again every minute.
    fn persist(&self) -> Result<(), String> {
        let file = self.file();
        let result = write_registry(&self.path, &file);
        let mut registry = self
            .registry
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match &result {
            Ok(()) if registry.file.generation == file.generation => registry.unpersisted = None,
            Ok(()) => {}
            Err(reason) => {
                tracing::error!(
                    path = %self.path.display(),
                    reason = %reason,
                    "the exposures registry could not be written: memory holds the change, and \
                     the write is tried again every minute"
                );
                registry.unpersisted = Some(reason.clone());
            }
        }
        result
    }
}

fn empty_registry(now_ms: u64) -> RegistryFile {
    RegistryFile {
        schema_version: REGISTRY_SCHEMA_VERSION,
        generation: now_ms,
        exposures: Vec::new(),
        cloud_origins: Vec::new(),
    }
}

/// An exposure's host (§2.1): its label under the main name, within a DNS name's 253 characters.
fn exposure_host(label: &str, main: &str) -> Result<String, String> {
    let host = format!("{label}.{main}");
    if host.len() > 253 {
        return Err(format!(
            "the host {host} is longer than a DNS name (253 characters)"
        ));
    }
    Ok(host)
}

/// Each exposure's host derived again from its label and the main name SY.admin starts with
/// (§2.1), each change logged. With no main name, or a host too long under it, the stored host is
/// kept and the exposure is not served: neither routed, pushed to SY.web nor ordered.
fn rederive_hosts(file: &mut RegistryFile, main: Option<&str>) {
    let Some(main) = main else {
        if !file.exposures.is_empty() {
            tracing::warn!(
                exposures = file.exposures.len(),
                "the hive has no main name (admin.public_base_url): no exposure's host is routed, \
                 pushed to SY.web or ordered until it names one and SY.admin restarts"
            );
        }
        return;
    };
    for exposure in &mut file.exposures {
        match exposure_host(&exposure.label, main) {
            Ok(host) if host == exposure.host => {}
            Ok(host) => {
                tracing::info!(
                    exposure_id = %exposure.exposure_id,
                    from = %exposure.host,
                    host = %host,
                    "the exposure's host follows the main name"
                );
                exposure.host = host;
            }
            Err(reason) => tracing::error!(
                exposure_id = %exposure.exposure_id,
                host = %exposure.host,
                reason = %reason,
                "the exposure's host cannot follow the main name: it is not routed, pushed to \
                 SY.web or ordered"
            ),
        }
    }
}

/// Drop the enablements that ended by `now` (Unix seconds).
fn prune_ended(file: &mut RegistryFile, now: u64) {
    for exposure in &mut file.exposures {
        exposure
            .enablements
            .retain(|enablement| enablement.until > now);
    }
}

/// The file, `None` when there is none. Anything else that keeps it from being the registry is
/// the error.
fn read_registry(path: &Path) -> Result<Option<RegistryFile>, String> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{} cannot be read: {err}", path.display())),
    };
    let file: RegistryFile = serde_json::from_slice(&raw)
        .map_err(|err| format!("{} does not parse: {err}", path.display()))?;
    if file.schema_version != REGISTRY_SCHEMA_VERSION {
        return Err(format!(
            "{} has schema {} (expected {REGISTRY_SCHEMA_VERSION})",
            path.display(),
            file.schema_version
        ));
    }
    for exposure in &file.exposures {
        if web_exposure_vault_key(&exposure.exposure_id, WebExposureKeySlot::A).is_none() {
            return Err(format!(
                "{} holds an exposure id that is not exp:<uuid>: {}",
                path.display(),
                exposure.exposure_id
            ));
        }
    }
    Ok(Some(file))
}

/// Written as `publications.json` is: a temporary file of mode 0640 in a directory of mode 0750,
/// synced, then renamed over the file.
fn write_registry(path: &Path, file: &RegistryFile) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "the exposures registry has no directory".to_string())?;
    fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
    fs::set_permissions(parent, fs::Permissions::from_mode(0o750))
        .map_err(|err| format!("chmod {}: {err}", parent.display()))?;
    let temp = parent.join(format!(
        ".exposures-{}-{}.tmp",
        std::process::id(),
        Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<(), String> {
        let data = serde_json::to_vec_pretty(file).map_err(|err| err.to_string())?;
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o640)
            .open(&temp)
            .map_err(|err| format!("create {}: {err}", temp.display()))?;
        out.write_all(&data)
            .map_err(|err| format!("write {}: {err}", temp.display()))?;
        out.sync_all()
            .map_err(|err| format!("sync {}: {err}", temp.display()))?;
        drop(out);
        fs::rename(&temp, path).map_err(|err| format!("replace {}: {err}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o640))
            .map_err(|err| format!("chmod {}: {err}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// ---------------------------------------------------------------------------------------------
// What Cloud names (§2.1, §2.2)
// ---------------------------------------------------------------------------------------------

/// One DNS label: lowercase ASCII letters, digits and hyphens, 1 to 63 characters, starting and
/// ending with a letter or a digit, and never hyphens as its 3rd and 4th characters. Taken as
/// given: an uppercase label is refused, never folded.
pub(crate) fn check_label(label: &str) -> Result<(), String> {
    let edge_ok = |byte: Option<&u8>| {
        byte.is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    };
    let valid = (1..=63).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && edge_ok(label.as_bytes().first())
        && edge_ok(label.as_bytes().last());
    if valid {
        // A label shaped '??--' is a reserved LDH label (R-LDH, RFC 5890 §2.3.1; 'xn--' is one):
        // Let's Encrypt refuses it when the order is created, so one such host would fail every
        // order that carries it (§2.1, §5.2).
        if label.as_bytes().get(2..4) == Some(b"--".as_slice()) {
            return Err(format!(
                "label '{label}' has hyphens as its 3rd and 4th characters: a label shaped '??--' \
                 is a reserved LDH label (R-LDH, as 'xn--' is), which the CA refuses"
            ));
        }
        return Ok(());
    }
    let folded = label.to_ascii_lowercase();
    let hint = if folded != label && check_label(&folded).is_ok() {
        " (a label is taken as given, never folded: name it in lowercase)"
    } else {
        ""
    };
    Err(format!(
        "label '{label}' is not one DNS label: 1 to 63 lowercase letters, digits and hyphens, \
         starting and ending with a letter or a digit{hint}"
    ))
}

/// An upstream SY.admin takes (§2.2): Archi; a worker of the registry by its hive id; or a private
/// IP literal that is neither one of the motherbee's own addresses (`own_address`, the real one
/// [`host_holds_address`]) nor a hive of the registry, which must be readable. Never one of
/// Fluxbee's own ports. A worker's recorded address is checked after, by [`check_hive_address`]:
/// it may need a name resolved.
pub(crate) fn check_upstream(
    upstream: &WebExposureUpstream,
    admin_hive: &str,
    registry: &HiveRegistry,
    own_address: &dyn Fn(&IpAddr) -> bool,
) -> Result<(), String> {
    match upstream {
        WebExposureUpstream::Archi {} => Ok(()),
        WebExposureUpstream::Hive { hive, port } => {
            check_port(*port)?;
            if !is_valid_hive_id(hive) {
                return Err(format!("upstream.hive '{hive}' is not a hive id"));
            }
            if hive == admin_hive {
                return Err(format!(
                    "upstream.hive '{hive}' is the motherbee: only Archi is reached there \
                     (upstream {{\"kind\": \"archi\"}})"
                ));
            }
            match registry.role(hive) {
                Some(HiveRole::Worker) => Ok(()),
                Some(HiveRole::Ingress) => Err(format!(
                    "upstream.hive '{hive}' is an ingress: an upstream is a worker"
                )),
                Some(HiveRole::Egress) => Err(format!(
                    "upstream.hive '{hive}' is an egress: an upstream is a worker"
                )),
                None if registry.lists(hive) => Err(format!(
                    "upstream.hive '{hive}' is not a connected worker with its join done in the \
                     hive registry"
                )),
                None => Err(format!(
                    "upstream.hive '{hive}' is not a hive of the registry"
                )),
            }
        }
        WebExposureUpstream::Address { address, port } => {
            check_port(*port)?;
            check_address(address, own_address).map_err(|why| format!("upstream.address {why}"))?;
            match hive_at_address(registry, address) {
                Ok(None) => Ok(()),
                Ok(Some(hive)) => Err(format!(
                    "upstream.address {address} is the address of hive '{hive}': name the hive \
                     instead (upstream {{\"kind\": \"hive\", \"hive\": \"{hive}\", \"port\": \
                     {port}}})"
                )),
                Err(reason) => Err(format!(
                    "upstream.address {address} cannot be told from a hive's: {reason}; an address \
                     upstream is refused until the registry can be read"
                )),
            }
        }
    }
}

fn check_port(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("upstream.port 0 is no port".to_string());
    }
    if let Some((_, what)) = REFUSED_UPSTREAM_PORTS
        .iter()
        .find(|(refused, _)| *refused == port)
    {
        return Err(format!(
            "upstream.port {port} is {what}'s, one of Fluxbee's own ports: an exposure never leads \
             to a Fluxbee service"
        ));
    }
    Ok(())
}

/// An address, IPv4-mapped IPv6 judged as its IPv4.
fn canonical_ip(address: &IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map(IpAddr::V4)
            .unwrap_or(IpAddr::V6(*v6)),
        v4 => *v4,
    }
}

/// Whether an upstream may be dialled at `address`, whatever kind led there (§2.2): 10/8,
/// 172.16/12, 192.168/16 or fc00::/7, never loopback, link-local, unspecified, multicast or
/// broadcast, and never one of the motherbee's own addresses (`own_address`), which only Archi's
/// kind reaches. The error names the address and the rule. An `address` upstream is checked with
/// it, and a worker's recorded address too ([`check_hive_address`]); SY.web checks both again at
/// each request (nodes/sy/web/src/upstream.rs, `check_address`).
fn check_address(
    address: &IpAddr,
    own_address: &(dyn Fn(&IpAddr) -> bool + '_),
) -> Result<(), String> {
    let ip = canonical_ip(address);
    let refused = |what: &str| {
        Err(format!(
            "{address} is {what}: an upstream's address is a private one (10/8, 172.16/12, \
             192.168/16 or fc00::/7)"
        ))
    };
    if ip.is_loopback() {
        return refused("loopback");
    }
    if ip.is_unspecified() {
        return refused("unspecified");
    }
    if ip.is_multicast() {
        return refused("multicast");
    }
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_broadcast() {
                return refused("broadcast");
            }
            if v4.is_link_local() {
                return refused("link-local");
            }
            if !v4.is_private() {
                return refused("not private");
            }
        }
        IpAddr::V6(v6) => {
            let segment = v6.segments()[0];
            if segment & 0xffc0 == 0xfe80 {
                return refused("link-local");
            }
            if segment & 0xfe00 != 0xfc00 {
                return refused("not private");
            }
        }
    }
    // The hive registry never holds the motherbee (sdk/mesh/registry.rs), so its own addresses
    // (its LAN's, a second NIC's, docker0's) are judged by the host itself.
    if own_address(&ip) {
        return Err(format!(
            "{address} is one of the motherbee's own addresses: only Archi is reached there \
             (upstream {{\"kind\": \"archi\"}})"
        ));
    }
    Ok(())
}

/// A hive's `address` as the registry records it, read as SY.web reads it
/// (nodes/sy/web/src/upstream.rs, `Recorded`): an IP, written bare, bracketed, or with a port
/// (which is not the upstream's and is dropped), or a DNS name, resolved when it is dialled.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedAddress {
    Ip(IpAddr),
    Name(String),
}

impl RecordedAddress {
    fn parse(recorded: &str) -> Option<Self> {
        if let Ok(ip) = recorded.parse::<IpAddr>() {
            return Some(Self::Ip(ip));
        }
        if let Ok(socket) = recorded.parse::<std::net::SocketAddr>() {
            return Some(Self::Ip(socket.ip()));
        }
        if let Some(ip) = recorded
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .and_then(|inner| inner.parse::<IpAddr>().ok())
        {
            return Some(Self::Ip(ip));
        }
        is_dns_name(recorded).then(|| Self::Name(recorded.to_ascii_lowercase()))
    }
}

/// A DNS name as the orchestrator takes a hive's address (`valid_address`) and SY.web reads one:
/// labels of letters, digits and inner hyphens, 1 to 63 each, 253 characters at most.
fn is_dns_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// Why a worker's recorded address is refused at publish ([`check_hive_address`]): what to say,
/// and whether asking again may pass. Only DNS is transient: a name that does not resolve, or not
/// in time. An address the rules refuse, a missing one or one that is neither an IP nor a name
/// stays refused until the operator changes the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HiveAddressRefusal {
    pub(crate) detail: String,
    pub(crate) retryable: bool,
}

impl HiveAddressRefusal {
    fn lasting(detail: String) -> Self {
        Self {
            detail,
            retryable: false,
        }
    }

    fn transient(detail: String) -> Self {
        Self {
            detail,
            retryable: true,
        }
    }
}

/// A `hive` upstream's address at publish (FINDINGS A-358): SY.web dials a worker at the `address`
/// the registry records for it, read at each request, a name resolved then, and refuses one
/// [`check_address`] refuses (502, `address_refused`). The same address, read, resolved
/// (`resolver`, within [`EXPOSURE_CALL_TIMEOUT`]) and checked now, so such a worker is refused at
/// publish rather than published to answer 502. A name passes when one of its addresses passes,
/// since SY.web dials the first that does. The refusal says which hive, which address and which
/// rule, and whether it is DNS's, which may pass. SY.web keeps its own check: the registry's
/// address can change after publish.
pub(crate) async fn check_hive_address(
    hive: &str,
    registry: &HiveRegistry,
    own_address: &(dyn Fn(&IpAddr) -> bool + Sync),
    resolver: &dyn acme::NameResolver,
) -> Result<(), HiveAddressRefusal> {
    let entries = registry_hive_entries(registry).map_err(|err| {
        HiveAddressRefusal::lasting(format!(
            "upstream.hive '{hive}''s address cannot be read: the hive registry {} cannot be read \
             ({err})",
            registry.root().display()
        ))
    })?;
    let Some(entry) = entries.into_iter().find(|entry| entry.name() == hive) else {
        return Err(HiveAddressRefusal::lasting(format!(
            "upstream.hive '{hive}' is not a hive of the registry"
        )));
    };
    let recorded = entry
        .field("address")
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    let (at, candidates) = match RecordedAddress::parse(&recorded) {
        Some(RecordedAddress::Ip(ip)) => (recorded, vec![ip]),
        Some(RecordedAddress::Name(name)) => {
            // DNS: transient, so asking again may pass.
            let unresolved = |why: String| {
                HiveAddressRefusal::transient(format!(
                    "upstream.hive '{hive}' is recorded in the hive registry at '{name}', which \
                     {why}: SY.web resolves it at each request and would answer 502; ask again \
                     once it resolves"
                ))
            };
            match tokio::time::timeout(EXPOSURE_CALL_TIMEOUT, resolver.resolve(&name)).await {
                Ok(Ok(found)) if !found.is_empty() => {
                    let shown: Vec<String> = found.iter().map(IpAddr::to_string).collect();
                    (
                        format!("'{name}', which resolves to {}", shown.join(", ")),
                        found,
                    )
                }
                Ok(Ok(_)) => return Err(unresolved("resolves to no address".to_string())),
                Ok(Err(err)) => return Err(unresolved(format!("does not resolve ({err})"))),
                Err(_) => {
                    return Err(unresolved(format!(
                        "did not resolve within {EXPOSURE_CALL_TIMEOUT:?}"
                    )))
                }
            }
        }
        None => {
            return Err(HiveAddressRefusal::lasting(format!(
                "upstream.hive '{hive}' has no address an upstream can be dialled at in the hive \
                 registry ({recorded:?}: neither an IP nor a DNS name): SY.web would answer every \
                 request 502"
            )))
        }
    };
    let refusals: Vec<String> = candidates
        .iter()
        .filter_map(|ip| check_address(ip, own_address).err())
        .collect();
    if refusals.len() < candidates.len() {
        return Ok(());
    }
    Err(HiveAddressRefusal::lasting(format!(
        "upstream.hive '{hive}' is recorded in the hive registry at {at}, where SY.web never dials \
         an upstream and would answer every request 502: {}",
        refusals.join("; ")
    )))
}

/// The hive of the registry whose recorded `address` is `address`. An address the registry records
/// as a name is not compared: SY.admin resolves a hive's name only for that hive's own upstream
/// ([`check_hive_address`]). A registry that cannot be read is the error: it fails closed, since
/// any address might be a hive's.
fn hive_at_address(registry: &HiveRegistry, address: &IpAddr) -> Result<Option<String>, String> {
    let wanted = canonical_ip(address);
    let entries = registry_hive_entries(registry).map_err(|err| {
        format!(
            "the hive registry {} cannot be read ({err})",
            registry.root().display()
        )
    })?;
    Ok(entries
        .into_iter()
        .find(|entry| {
            entry
                .field("address")
                .map(str::trim)
                .and_then(RecordedAddress::parse)
                .is_some_and(|recorded| match recorded {
                    RecordedAddress::Ip(recorded) => canonical_ip(&recorded) == wanted,
                    RecordedAddress::Name(_) => false,
                })
        })
        .map(|entry| entry.name().to_string()))
}

/// Whether this host holds `address` on one of its interfaces: a UDP socket binds to it only
/// then (Linux answers EADDRNOTAVAIL otherwise). With `net.ipv4.ip_nonlocal_bind=1` every address
/// binds, and every address upstream is refused: it fails closed.
pub(crate) fn host_holds_address(address: &IpAddr) -> bool {
    std::net::UdpSocket::bind(std::net::SocketAddr::new(*address, 0)).is_ok()
}

/// An exposure id as SY.admin mints it, `exp:<uuid>` hyphenated and lowercase.
fn check_exposure_id(exposure_id: &str) -> Result<(), String> {
    match web_exposure_vault_key(exposure_id, WebExposureKeySlot::A) {
        Some(_) => Ok(()),
        None => Err(format!(
            "exposure_id '{exposure_id}' is not an exposure id ({WEB_EXPOSURE_ID_PREFIX}<uuid>)"
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// Cloud's origins (docs/io-web-v2-stage-2-2.md §2), which the operator names
// ---------------------------------------------------------------------------------------------

/// The most origins `publish_cloud_endpoint` keeps: two cover a move of Cloud's page, while
/// `cloud.fluxbee.ai` and the root live together (io-web-v2 §13.7), and every origin goes into the
/// `frame-ancestors` of each answer.
pub(crate) const MAX_CLOUD_ORIGINS: usize = 4;

/// `publish_cloud_endpoint`'s `cloud_origins`, checked before anything is read or minted: `None`
/// when absent or null, the origins kept staying (a run that only rotates a lost token names
/// none, and the executor gives null to an optional field a plan does not name); else the
/// origins to keep, `[]` clearing them. At most [`MAX_CLOUD_ORIGINS`], none twice, each as
/// [`check_cloud_origin`] takes it. The error names the origin and the rule.
pub(crate) fn cloud_origins_param(params: &Value) -> Result<Option<Vec<String>>, String> {
    let Some(value) = params.get("cloud_origins").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let Some(items) = value.as_array() else {
        return Err(format!(
            "cloud_origins is a list of origins, https://<host>[:<port>], not {value}"
        ));
    };
    if items.len() > MAX_CLOUD_ORIGINS {
        return Err(format!(
            "cloud_origins holds at most {MAX_CLOUD_ORIGINS} origins, got {}",
            items.len()
        ));
    }
    let mut origins: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let Some(origin) = item.as_str() else {
            return Err(format!(
                "cloud_origins: {item} is not an origin, https://<host>[:<port>]: an origin is a \
                 string"
            ));
        };
        check_cloud_origin(origin)?;
        if origins.iter().any(|known| known == origin) {
            return Err(format!(
                "cloud_origins: '{origin}' is named twice: each origin once"
            ));
        }
        origins.push(origin.to_string());
    }
    Ok(Some(origins))
}

/// One of Cloud's origins: `https://`, a DNS host and an optional port, written as a browser
/// writes an origin (RFC 6454 §6.1), so that each origin has one spelling and a duplicate is the
/// same text. Taken as given, never folded: lowercase; no user, path (not even `/`), query,
/// fragment or wildcard; never an IP literal, nor a host whose last label is a number, which a
/// browser reads as an IPv4 address; a port of 1 to 65535 with no leading zero, and never 443,
/// which an origin leaves out. The edge checks its `frame_origins` by the same rule
/// (io-web-v2-stage-2-2 §3.2), and an origin it refused would make it refuse the whole set: it
/// takes every origin this one takes.
pub(crate) fn check_cloud_origin(origin: &str) -> Result<(), String> {
    let refused = |rule: &str| {
        Err(format!(
            "cloud_origins: '{origin}' is not an origin, https://<host>[:<port>]: {rule}"
        ))
    };
    let Some(authority) = origin.strip_prefix("https://") else {
        return refused("it begins with https://, in lowercase");
    };
    if authority.contains('@') {
        return refused("it has no user");
    }
    if authority.contains('/') {
        return refused("it has no path, not even '/'");
    }
    if authority.contains('?') {
        return refused("it has no query");
    }
    if authority.contains('#') {
        return refused("it has no fragment");
    }
    if authority.contains('*') {
        return refused("it has no wildcard: name each host");
    }
    if authority.starts_with('[') {
        return refused("its host is a DNS name, never an IP literal");
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if host.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return refused("its host is lowercase, taken as given and never folded");
    }
    let last_is_a_number = host
        .rsplit('.')
        .next()
        .is_some_and(|label| !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_digit()));
    if host.parse::<IpAddr>().is_ok() || last_is_a_number {
        return refused("its host is a DNS name, never an IP literal");
    }
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    if host.len() > 253 || !host.split('.').all(label_ok) {
        return refused(
            "its host is a DNS name: labels of 1 to 63 lowercase letters, digits and hyphens, no \
             hyphen at either end, no trailing dot, 253 characters at most",
        );
    }
    if let Some(port) = port {
        if port == "443" {
            return refused("it leaves out the port 443, as an origin does: https://<host>");
        }
        // Digits alone: `u16`'s parse also takes a leading '+'.
        let digits = !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
        if !digits || port.starts_with('0') || port.parse::<u16>().is_err() {
            return refused("its port is 1 to 65535, with no leading zero");
        }
    }
    Ok(())
}

/// `publish_cloud_endpoint`'s answer when it names `cloud_origins` while the registry could not be
/// read at SY.admin's start: `500 RECORD_FAILED`, as every exposure change answers then, asked
/// before anything is read or minted, so no token rotates for origins that could not be kept. The
/// file is kept for the operator and never written until they remove it and restart SY.admin.
pub(crate) fn cloud_origins_registry_unreadable(
    state_dir: &Path,
    reason: &str,
) -> InternalAdminDispatchResult {
    answer_error(
        "publish_cloud_endpoint",
        500,
        "RECORD_FAILED",
        format!(
            "the exposures registry {} could not be read at SY.admin's start ({reason}), so it \
             keeps no cloud_origins: nothing was read or minted, and the token the Cloud holds \
             works as before. The operator removes the file, never repairs it, restarts \
             SY.admin, then runs publish_cloud_endpoint again with cloud_origins.",
            registry_path(state_dir).display()
        ),
    )
}

/// `publish_exposure`'s params.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishParams {
    label: String,
    upstream: WebExposureUpstream,
}

/// `enable_exposure`'s params.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnableParams {
    exposure_id: String,
    /// A whole number of seconds.
    duration_s: u64,
}

/// The params of `disable_exposure`, `unpublish_exposure` and `issue_exposure_link`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExposureParams {
    exposure_id: String,
}

/// The fields Fluxbee Cloud's door may relay for each exposure action
/// (`enforce_cloud_relay_content`): its own, and never a tenant. `None`: not an exposure action.
pub(crate) fn relay_fields(action: &str) -> Option<&'static [&'static str]> {
    match action {
        "publish_exposure" => Some(&["label", "upstream"]),
        "enable_exposure" => Some(&["exposure_id", "duration_s"]),
        "disable_exposure" | "unpublish_exposure" | "issue_exposure_link" => Some(&["exposure_id"]),
        LIST_EXPOSURES => Some(&[]),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// SY.web's answers (§5.5)
// ---------------------------------------------------------------------------------------------

/// How SY.web answered an `IO_WEB_EXPOSURES`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SyWebAnswer {
    /// It holds the set: the generation it holds, whether the set changed, and each live
    /// enablement's key.
    Taken {
        generation: u64,
        changed: bool,
        keys: Vec<IoWebEnablementKey>,
    },
    /// It answered with an error code.
    Refused { code: String, detail: String },
    /// No answer in time, or another error on the way.
    NoAnswer(String),
    /// The router reached no SY.web: UNREACHABLE or TTL_EXCEEDED.
    Absent(String),
}

impl SyWebAnswer {
    pub(crate) fn state(&self) -> &'static str {
        match self {
            SyWebAnswer::Taken { .. } => "taken",
            SyWebAnswer::Refused { .. } => "refused",
            SyWebAnswer::NoAnswer(_) => "no_answer",
            SyWebAnswer::Absent(_) => "absent",
        }
    }

    /// What a change is judged by (`log_change`'s rule): the answer's kind and detail, and, for a
    /// taken set, which keys SY.web lacks. A new generation alone is no news.
    fn news_key(&self) -> String {
        match self {
            SyWebAnswer::Taken { keys, .. } => {
                let unavailable: Vec<&str> = keys
                    .iter()
                    .filter(|key| key.key == IoWebKeyState::Unavailable)
                    .map(|key| key.enablement_id.as_str())
                    .collect();
                format!("taken; unavailable: {}", unavailable.join(","))
            }
            SyWebAnswer::Refused { code, detail } => format!("refused: {code}: {detail}"),
            SyWebAnswer::NoAnswer(detail) => format!("no_answer: {detail}"),
            SyWebAnswer::Absent(detail) => format!("absent: {detail}"),
        }
    }

    fn status(&self) -> Value {
        match self {
            SyWebAnswer::Taken {
                generation,
                changed,
                keys,
            } => json!({
                "state": self.state(),
                "generation": generation,
                "changed": changed,
                "keys": keys,
            }),
            SyWebAnswer::Refused { code, detail } => json!({
                "state": self.state(),
                "error_code": code,
                "detail": detail,
            }),
            SyWebAnswer::NoAnswer(detail) | SyWebAnswer::Absent(detail) => json!({
                "state": self.state(),
                "detail": detail,
            }),
        }
    }
}

/// What SY.admin last pushed to SY.web and how SY.web answered.
#[derive(Debug, Default)]
struct SyWebSync {
    pushed_generation: Option<u64>,
    acknowledged_generation: Option<u64>,
    last: Option<SyWebAnswer>,
    /// Since when SY.web answers this way (Unix seconds).
    since: Option<i64>,
}

impl Exposures {
    /// One `IO_WEB_EXPOSURES` of the whole set, waited for `timeout`, its answer kept. An answer to
    /// a push that a newer one overtook is not kept: the newer push's answer names what SY.web
    /// holds.
    pub(crate) async fn push_sy_web(
        &self,
        client: &RouterDispatcher,
        hive_id: &str,
        timeout: Duration,
    ) -> SyWebAnswer {
        let payload = self.sy_web_payload();
        let generation = payload.generation;
        {
            let mut sync = locked(&self.sy_web);
            sync.pushed_generation = Some(sync.pushed_generation.unwrap_or(0).max(generation));
        }
        let target = sy_web_node(hive_id);
        let body = match serde_json::to_value(&payload) {
            Ok(body) => body,
            Err(err) => return SyWebAnswer::NoAnswer(format!("the set does not serialize: {err}")),
        };
        let sent = send_system_request_with_meta(
            client,
            &target,
            MSG_IO_WEB_EXPOSURES,
            MSG_IO_WEB_EXPOSURES_RESPONSE,
            body,
            16,
            None,
            None,
            Some(target.clone()),
            None,
            None,
            timeout,
        )
        .await;
        let answer = match sent {
            Ok(value) => match serde_json::from_value::<IoWebExposuresResponse>(value.clone()) {
                Ok(IoWebExposuresResponse::Ok {
                    generation,
                    changed,
                    enablements,
                }) => SyWebAnswer::Taken {
                    generation,
                    changed,
                    keys: enablements,
                },
                Ok(IoWebExposuresResponse::Error {
                    error_code,
                    error_detail,
                }) => SyWebAnswer::Refused {
                    code: error_code,
                    detail: error_detail,
                },
                Err(err) => SyWebAnswer::Refused {
                    code: payload_error_code(&value)
                        .unwrap_or_else(|| "INVALID_ANSWER".to_string()),
                    detail: payload_error_detail(&value)
                        .unwrap_or_else(|| format!("an answer SY.admin cannot read: {err}")),
                },
            },
            Err(err) if never_reached(&err) => SyWebAnswer::Absent(err.to_string()),
            Err(err) => SyWebAnswer::NoAnswer(no_answer_detail(&err, timeout)),
        };
        self.record_sy_web(generation, &answer);
        answer
    }

    /// Keep SY.web's answer to the push of `generation`, and log it when it changed.
    fn record_sy_web(&self, generation: u64, answer: &SyWebAnswer) {
        let now = (self.now_ms() / 1_000) as i64;
        let previous = {
            let mut sync = locked(&self.sy_web);
            if sync
                .pushed_generation
                .is_some_and(|newest| newest > generation)
            {
                return;
            }
            if let SyWebAnswer::Taken { generation, .. } = answer {
                sync.acknowledged_generation =
                    Some(sync.acknowledged_generation.unwrap_or(0).max(*generation));
            }
            let previous = sync.last.replace(answer.clone());
            let same = previous
                .as_ref()
                .is_some_and(|previous| previous.news_key() == answer.news_key());
            if same {
                return;
            }
            sync.since = Some(now);
            previous
        };
        self.log_sy_web_change(generation, answer, previous.as_ref());
    }

    /// One line for SY.web's new answer, and one per enablement whose key SY.web lacks now or held
    /// before, named by its exposure and host. Never a key.
    fn log_sy_web_change(
        &self,
        generation: u64,
        answer: &SyWebAnswer,
        previous: Option<&SyWebAnswer>,
    ) {
        let before = previous.map_or("the first push", SyWebAnswer::state);
        match answer {
            SyWebAnswer::Taken { changed, .. } => tracing::info!(
                generation,
                changed = *changed,
                before = %before,
                "SY.web took the exposures"
            ),
            // SY.web holds a newer set than the registry's: a file repaired or restored in place
            // keeps its older generation, while SY.admin pushed newer (empty) sets when it could
            // not read it. The generation is never moved at load: the remedy is the operator's.
            SyWebAnswer::Refused { code, detail } if code == IO_WEB_ERROR_STALE_GENERATION => {
                tracing::error!(
                    generation,
                    error_code = %code,
                    detail = %detail,
                    before = %before,
                    path = %self.path.display(),
                    "SY.web holds a newer set of exposures than SY.admin's registry and refuses \
                     every push until a newer one: the registry file carries an older generation, \
                     as one repaired or restored in place does. An unreadable registry is \
                     removed, never repaired; Fluxbee Cloud's next exposure change pushes a newer \
                     set"
                )
            }
            SyWebAnswer::Refused { code, detail } => tracing::warn!(
                generation,
                error_code = %code,
                detail = %detail,
                before = %before,
                "SY.web refused the exposures; pushed again every minute"
            ),
            SyWebAnswer::NoAnswer(detail) => tracing::warn!(
                generation,
                detail = %detail,
                before = %before,
                "SY.web did not answer the exposures; pushed again every minute"
            ),
            SyWebAnswer::Absent(detail)
                if self.read(|registry| registry.file.exposures.is_empty()) =>
            {
                tracing::info!(
                    generation,
                    detail = %detail,
                    before = %before,
                    "no SY.web to push the (empty) exposures to"
                )
            }
            SyWebAnswer::Absent(detail) => tracing::warn!(
                generation,
                detail = %detail,
                before = %before,
                "no SY.web to push the exposures to: it runs with the motherbee's core (its unit \
                 sy-web); pushed again every minute"
            ),
        }
        let keys = |answer: Option<&SyWebAnswer>| -> BTreeMap<String, IoWebKeyState> {
            match answer {
                Some(SyWebAnswer::Taken { keys, .. }) => keys
                    .iter()
                    .map(|key| (key.enablement_id.clone(), key.key))
                    .collect(),
                _ => BTreeMap::new(),
            }
        };
        let then = keys(previous);
        let SyWebAnswer::Taken { keys: now, .. } = answer else {
            return;
        };
        let file = self.file();
        for key in now {
            if then.get(&key.enablement_id) == Some(&key.key) {
                continue;
            }
            let Some(exposure) = file.exposures.iter().find(|exposure| {
                exposure
                    .enablements
                    .iter()
                    .any(|enablement| enablement.enablement_id == key.enablement_id)
            }) else {
                continue;
            };
            match key.key {
                IoWebKeyState::Ready => tracing::info!(
                    exposure_id = %exposure.exposure_id,
                    host = %exposure.host,
                    enablement_id = %key.enablement_id,
                    "SY.web holds the enablement's key"
                ),
                IoWebKeyState::Unavailable => tracing::warn!(
                    exposure_id = %exposure.exposure_id,
                    host = %exposure.host,
                    enablement_id = %key.enablement_id,
                    detail = %key.detail.as_deref().unwrap_or(""),
                    "SY.web cannot use the enablement's key: its links and sessions fail closed"
                ),
            }
        }
    }

    /// Whether SY.web's last answer took the set of `generation` or a later one (§6). A stopped,
    /// restarting or slow SY.web has not: its last answer is no answer, or an older set's.
    pub(crate) fn sy_web_acknowledged(&self, generation: u64) -> bool {
        let sync = locked(&self.sy_web);
        matches!(
            &sync.last,
            Some(SyWebAnswer::Taken { generation: held, .. }) if *held >= generation
        )
    }

    /// SY.web's part of `web_status` (§5.1): the generation pushed last, the one SY.web holds,
    /// its last answer and since when it answers that way.
    pub(crate) fn sy_web_status(&self) -> Value {
        let sync = locked(&self.sy_web);
        json!({
            "pushed_generation": sync.pushed_generation,
            "acknowledged_generation": sync.acknowledged_generation,
            "last_answer": sync.last.as_ref().map(SyWebAnswer::status),
            "since": sync.since.map(unix_rfc3339),
        })
    }
}

// ---------------------------------------------------------------------------------------------
// The answers (§6)
// ---------------------------------------------------------------------------------------------

/// SY.web's state in a view or an answer (§6): `acknowledged` once SY.web answered ok at the
/// current generation; `pending` otherwise (stopped, restarting, or slow). SY.web runs with the
/// motherbee's core and its ILK is a system one (docs/io-to-sy-v1.md), so no state stands for a
/// web node with no identity: IO.web, launched by hand, had `absent` for that.
fn sy_web_state(acknowledged: bool) -> &'static str {
    if acknowledged {
        "acknowledged"
    } else {
        "pending"
    }
}

/// What every view of one answer is judged against: the registry's generation and now (Unix
/// seconds), read once per answer.
pub(crate) struct ViewFacts {
    generation: u64,
    now: u64,
}

impl ViewFacts {
    /// The facts of the registry at `generation`, now.
    pub(crate) fn of(ctx: &AdminContext, generation: u64) -> Self {
        Self {
            generation,
            now: ctx.exposures.now_secs(),
        }
    }
}

/// The exposure view, in every action's answer (§6).
pub(crate) fn exposure_view(
    ctx: &AdminContext,
    exposure: &ExposureRecord,
    facts: &ViewFacts,
) -> Value {
    // Enabled while SY.web mints links (§3.4): by the last enablement, while it is live.
    let open = exposure.open(facts.now);
    let acknowledged = ctx.exposures.sy_web_acknowledged(facts.generation);
    json!({
        "exposure_id": exposure.exposure_id,
        "label": exposure.label,
        "host": exposure.host,
        "url": format!("https://{}/", exposure.host),
        "upstream": exposure.upstream,
        "state": if open.is_some() { "enabled" } else { "closed" },
        "enabled_until": open.map(|open| unix_rfc3339(open.until as i64)),
        "published_at": unix_rfc3339(exposure.published_at),
        "certificate": ctx.acme.host_certificate(&exposure.host),
        "route": { "state": ctx.web.route_state(&exposure.host) },
        "io_web": { "state": sy_web_state(acknowledged) },
    })
}

/// Every exposure's view, in the order they were published.
pub(crate) fn exposure_views(ctx: &AdminContext) -> Vec<Value> {
    let file = ctx.exposures.file();
    let facts = ViewFacts::of(ctx, file.generation);
    file.exposures
        .iter()
        .map(|exposure| exposure_view(ctx, exposure, &facts))
        .collect()
}

fn answer_ok(action: &str, payload: Value) -> InternalAdminDispatchResult {
    InternalAdminDispatchResult {
        http_status: 200,
        envelope: json!({
            "status": "ok",
            "action": action,
            "payload": payload,
            "error_code": Value::Null,
            "error_detail": Value::Null,
        }),
    }
}

fn answer_error(
    action: &str,
    http_status: u16,
    error_code: &str,
    detail: impl Into<String>,
) -> InternalAdminDispatchResult {
    let retryable = matches!(error_code, "BUSY" | "IO_WEB_UNAVAILABLE");
    InternalAdminDispatchResult {
        http_status,
        envelope: json!({
            "status": "error",
            "action": action,
            "payload": if retryable { json!({ "retryable": true }) } else { Value::Null },
            "error_code": error_code,
            "error_detail": detail.into(),
        }),
    }
}

fn invalid(action: &str, detail: impl Into<String>) -> InternalAdminDispatchResult {
    answer_error(action, 400, "INVALID_REQUEST", detail)
}

fn not_found(action: &str, exposure_id: &str) -> InternalAdminDispatchResult {
    answer_error(
        action,
        404,
        "EXPOSURE_NOT_FOUND",
        format!("no exposure {exposure_id} is published"),
    )
}

/// `409 HIVE_ADDRESS_REFUSED` (FINDINGS A-358), with `payload.retryable: true` when it is DNS's
/// and asking again may pass.
fn hive_address_refused(action: &str, refusal: HiveAddressRefusal) -> InternalAdminDispatchResult {
    let mut answer = answer_error(action, 409, "HIVE_ADDRESS_REFUSED", refusal.detail);
    if refusal.retryable {
        answer.envelope["payload"] = json!({ "retryable": true });
    }
    answer
}

/// `409 BUSY`, `payload.retryable: true`: another exposure write holds the lock, and nothing was
/// read.
fn busy(action: &str) -> InternalAdminDispatchResult {
    answer_error(
        action,
        409,
        "BUSY",
        "another exposure change (publish, enable, disable, unpublish or close_all_exposures) is \
         running, one at a time: nothing was read or changed. Ask again once it has answered.",
    )
}

/// `500 RECORD_FAILED` while the registry on disk could not be read at boot: nothing opens or
/// closes until the operator removes the file and SY.admin restarts.
fn registry_unreadable(action: &str, path: &Path, reason: &str) -> InternalAdminDispatchResult {
    answer_error(
        action,
        500,
        "RECORD_FAILED",
        format!(
            "the exposures registry {} could not be read at SY.admin's start ({reason}): nothing \
             was changed. The operator removes the file, never repairs it, then restarts \
             SY.admin.",
            path.display()
        ),
    )
}

fn parse<T: serde::de::DeserializeOwned>(
    action: &str,
    params: &Value,
) -> Result<T, InternalAdminDispatchResult> {
    let params = if params.is_null() {
        json!({})
    } else {
        params.clone()
    };
    serde_json::from_value(params).map_err(|err| invalid(action, format!("{action}: {err}")))
}

/// §5.1 (2): the five actions are Fluxbee Cloud's alone, through its door, `CLOUD_DOOR_NODE` by
/// its exact name, whatever the mesh's table says; the HTTP API and the executor included.
fn cloud_alone(action: &str, origin: AdminOrigin<'_>) -> Result<(), String> {
    match origin {
        AdminOrigin::Mesh(caller) if is_cloud_door_node(caller) => Ok(()),
        AdminOrigin::Mesh(caller) => Err(format!(
            "{action} is Fluxbee Cloud's alone, through {CLOUD_DOOR_NODE}: {} may not ask for it",
            if caller.is_empty() {
                "a caller with no name"
            } else {
                caller
            }
        )),
        AdminOrigin::Http => Err(format!(
            "{action} is Fluxbee Cloud's alone, through {CLOUD_DOOR_NODE}: the HTTP API may not \
             ask for it"
        )),
        AdminOrigin::Executor => Err(format!(
            "{action} is Fluxbee Cloud's alone, through {CLOUD_DOOR_NODE}: the executor may not \
             run it"
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// The actions (§5.1)
// ---------------------------------------------------------------------------------------------

/// The five actions only Fluxbee Cloud's door may ask for, each after its origin is checked.
pub(crate) async fn handle_exposure_write(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    action: &str,
    params: &Value,
    origin: AdminOrigin<'_>,
) -> InternalAdminDispatchResult {
    if let Err(detail) = cloud_alone(action, origin) {
        tracing::warn!(
            action = %action,
            origin = %origin.audit_label(),
            "an exposure action refused: it is Fluxbee Cloud's alone"
        );
        return answer_error(action, 403, "UNAUTHORIZED", detail);
    }
    match action {
        "publish_exposure" => publish(ctx, client, params).await,
        "enable_exposure" => enable(ctx, client, params).await,
        "disable_exposure" => disable(ctx, client, params).await,
        "unpublish_exposure" => unpublish(ctx, client, params).await,
        "issue_exposure_link" => issue_link(ctx, client, params).await,
        _ => invalid(action, format!("{action} is not an exposure action")),
    }
}

/// `list_exposures`: every exposure's view (§6). A read: no lock, no call.
pub(crate) fn handle_list_exposures(
    ctx: &AdminContext,
    params: &Value,
) -> InternalAdminDispatchResult {
    if let Some(field) = unexpected_parameter(params) {
        return invalid(
            LIST_EXPOSURES,
            format!("{LIST_EXPOSURES} takes no parameters (got {field})"),
        );
    }
    let views = exposure_views(ctx);
    answer_ok(
        LIST_EXPOSURES,
        json!({
            "count": views.len(),
            "max": MAX_EXPOSURES,
            "exposures": views,
        }),
    )
}

/// `close_all_exposures`, the operator's brake (no parameters): every exposure with a live
/// enablement closed at once, as `disable_exposure` closes one ([`close_enablements`]): one change
/// and one push of SY.web's set for them all, so SY.web cuts every link and session of them at
/// once. They stay published, closed until Fluxbee Cloud enables them again. With none enabled,
/// nothing is pushed or written. `{closed: [view], count, persisted}`. The operator's alone, on
/// loopback or as a step of a plan Archi stages and the operator confirms: the mesh table closes it
/// to every caller, Archi and Fluxbee Cloud's door included (`MeshAccess::Nobody`).
pub(crate) async fn handle_close_all_exposures(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = CLOSE_ALL_EXPOSURES;
    if let Some(field) = unexpected_parameter(params) {
        return invalid(
            action,
            format!(
                "{action} takes no parameters: it closes every enabled exposure, none by name (got \
                 {field})"
            ),
        );
    }
    let Some(_one_write) = ctx.exposures.try_lock() else {
        return busy(action);
    };
    if let Some(reason) = ctx.exposures.unreadable() {
        return registry_unreadable(action, &registry_path(&ctx.state_dir), &reason);
    }
    let now = ctx.exposures.now_secs();
    let enabled: Vec<ExposureRecord> = ctx
        .exposures
        .file()
        .exposures
        .into_iter()
        .filter(|exposure| exposure.current(now).is_some())
        .collect();
    let ids: Vec<&str> = enabled
        .iter()
        .map(|exposure| exposure.exposure_id.as_str())
        .collect();
    if !ids.is_empty() {
        close_enablements(ctx, client, &ids).await;
        let hosts: Vec<&str> = enabled
            .iter()
            .map(|exposure| exposure.host.as_str())
            .collect();
        tracing::warn!(
            count = ids.len(),
            exposure_ids = %ids.join(","),
            hosts = %hosts.join(","),
            "the operator's brake: every enabled exposure closed at once, their links and sessions \
             cut; they stay published, closed until Fluxbee Cloud enables them again"
        );
    }
    let file = ctx.exposures.file();
    let facts = ViewFacts::of(ctx, file.generation);
    let closed: Vec<Value> = file
        .exposures
        .iter()
        .filter(|record| ids.contains(&record.exposure_id.as_str()))
        .map(|record| exposure_view(ctx, record, &facts))
        .collect();
    let count = closed.len();
    answer_ok(
        action,
        json!({
            "closed": closed,
            "count": count,
            "persisted": ctx.exposures.persisted(),
        }),
    )
}

/// A disable's closing change (§2.3) for each exposure of `ids`: its enablements cleared in memory,
/// in one change for them all, SY.web's set pushed once, then the file written (a failed write is
/// kept and tried again every minute). The caller holds the exposure lock.
async fn close_enablements(ctx: &AdminContext, client: &RouterDispatcher, ids: &[&str]) {
    ctx.exposures.close_change(|file| {
        for record in file
            .exposures
            .iter_mut()
            .filter(|record| ids.contains(&record.exposure_id.as_str()))
        {
            record.enablements.clear();
        }
    });
    ctx.exposures
        .push_sy_web(client, &ctx.hive_id, EXPOSURE_CALL_TIMEOUT)
        .await;
    let _ = ctx.exposures.persist();
}

/// The route's state in an answer, from the push that answer made: `acknowledged`, `no_edge` or
/// `pending`.
fn route_state_of(outcome: &WebRoutesOutcome) -> &'static str {
    match outcome {
        WebRoutesOutcome::Acknowledged => "acknowledged",
        WebRoutesOutcome::NoEdge(_) => "no_edge",
        WebRoutesOutcome::Refused(_) | WebRoutesOutcome::NoAnswer(_) => "pending",
    }
}

/// Whether the push an unpublish made was taken at its `generation` or a later one.
fn taken_at(answer: &SyWebAnswer, generation: u64) -> bool {
    matches!(answer, SyWebAnswer::Taken { generation: held, .. } if *held >= generation)
}

/// `publish_exposure {label, upstream}` (§5.1): the field checks, a worker's recorded address
/// (`409 HIVE_ADDRESS_REFUSED`) unless the same exposure is published already, the lock, (1) the
/// host under the main name, (2) the label's rules, (3) the file, (4) the edge's routes and
/// SY.web's set pushed, (5) the ACME client woken, (6) the answer, `{exposure, created}`.
async fn publish(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = "publish_exposure";
    let request: PublishParams = match parse(action, params) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    if let Err(detail) = check_label(&request.label) {
        return invalid(action, detail);
    }
    if let Err(detail) = check_upstream(
        &request.upstream,
        &ctx.hive_id,
        &hive_registry(ctx),
        &host_holds_address,
    ) {
        return invalid(action, detail);
    }
    // A worker whose recorded address SY.web would refuse at every request (FINDINGS A-358): the
    // operator's, as the main name is. Not for the same exposure again (a retry after a lost
    // answer), which (2) answers `created: false` under the lock as before: a DNS failure or an
    // address changed since must not refuse what is published already.
    if let WebExposureUpstream::Hive { hive, .. } = &request.upstream {
        let published = ctx.exposures.file().exposures.iter().any(|exposure| {
            exposure.label == request.label && exposure.upstream == request.upstream
        });
        if !published {
            if let Err(refusal) = check_hive_address(
                hive,
                &hive_registry(ctx),
                &host_holds_address,
                ctx.name_resolver.as_ref(),
            )
            .await
            {
                return hive_address_refused(action, refusal);
            }
        }
    }
    let Some(_one_write) = ctx.exposures.try_lock() else {
        return busy(action);
    };
    if let Some(reason) = ctx.exposures.unreadable() {
        return registry_unreadable(action, &registry_path(&ctx.state_dir), &reason);
    }
    // (1) The host, under the main name the certificate carries.
    let main = match acme::certified_name(ctx.public_base_url.as_deref()) {
        Ok(main) => main,
        Err(reason) => {
            return answer_error(
                action,
                409,
                "NO_MAIN_HOST",
                format!(
                    "the hive's admin.public_base_url gives no host to publish under: {reason}"
                ),
            )
        }
    };
    let host = match exposure_host(&request.label, &main) {
        Ok(host) => host,
        Err(detail) => return invalid(action, detail),
    };
    // (2) One label, one exposure; one exposure of Archi; at most MAX_EXPOSURES.
    let file = ctx.exposures.file();
    let now = ctx.exposures.now_secs();
    if let Some(existing) = file
        .exposures
        .iter()
        .find(|exposure| exposure.label == request.label)
    {
        if existing.upstream == request.upstream {
            let facts = ViewFacts::of(ctx, file.generation);
            return answer_ok(
                action,
                json!({
                    "exposure": exposure_view(ctx, existing, &facts),
                    "created": false,
                }),
            );
        }
        return answer_error(
            action,
            409,
            "EXPOSURE_EXISTS",
            format!(
                "the label {} is published already ({}), with another upstream",
                request.label, existing.exposure_id
            ),
        );
    }
    if matches!(request.upstream, WebExposureUpstream::Archi {}) {
        if let Some(archi) = file
            .exposures
            .iter()
            .find(|exposure| matches!(exposure.upstream, WebExposureUpstream::Archi {}))
        {
            return answer_error(
                action,
                409,
                "EXPOSURE_EXISTS",
                format!(
                    "Archi is exposed already, as {} ({}): one exposure leads to Archi",
                    archi.label, archi.exposure_id
                ),
            );
        }
    }
    if file.exposures.len() >= MAX_EXPOSURES {
        return answer_error(
            action,
            409,
            "EXPOSURE_LIMIT",
            format!("{MAX_EXPOSURES} exposures are published, the most a hive holds"),
        );
    }
    // (3) The file first: nothing opens before it holds the exposure.
    let record = ExposureRecord {
        exposure_id: format!("{WEB_EXPOSURE_ID_PREFIX}{}", Uuid::new_v4()),
        label: request.label,
        host,
        upstream: request.upstream,
        published_at: now as i64,
        published_by: PUBLISHED_BY_CLOUD.to_string(),
        enablements: Vec::new(),
    };
    if let Err(reason) = ctx
        .exposures
        .open_change(|file| file.exposures.push(record.clone()))
    {
        return answer_error(
            action,
            500,
            "RECORD_FAILED",
            format!("the exposures registry could not be written: {reason}; nothing was published"),
        );
    }
    // (4) The edge's routes and SY.web's set, together.
    let ((routes, _), _) = tokio::join!(
        ctx.web.push_once(client, EXPOSURE_CALL_TIMEOUT),
        ctx.exposures
            .push_sy_web(client, &ctx.hive_id, EXPOSURE_CALL_TIMEOUT)
    );
    // (5) The certificate's names follow the published hosts.
    ctx.acme.names_changed();
    tracing::info!(
        exposure_id = %record.exposure_id,
        host = %record.host,
        upstream = %serde_json::to_string(&record.upstream).unwrap_or_default(),
        route = %route_state_of(&routes.outcome),
        "exposure published"
    );
    let facts = ViewFacts::of(ctx, ctx.exposures.file().generation);
    answer_ok(
        action,
        json!({
            "exposure": exposure_view(ctx, &record, &facts),
            "created": true,
        }),
    )
}

/// A new key, 32 bytes from the OS, as 64 hex. SY.admin keeps no copy past the vault's put.
fn mint_key() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// The vault put of a slot's key (§3.1): `{secret}`, resource type `web_session_key`, the root
/// tenant, owned by SY.web's system ILK (`sy_web_ilk`). Returns the version the put wrote.
async fn put_key(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    vault_key: &str,
    owner_ilk: &str,
    key: String,
) -> Result<i64, String> {
    let target = format!("SY.vault@{}", ctx.hive_id);
    let answer = send_system_request_with_meta(
        client,
        &target,
        MSG_VAULT_PUT,
        MSG_VAULT_PUT_RESPONSE,
        json!({
            "key": vault_key,
            "value": { "secret": key },
            "metadata": {
                "tenant_id": DEFAULT_ROOT_TENANT_ID,
                "resource_type": WEB_SESSION_KEY_RESOURCE_TYPE,
                "ilk": owner_ilk,
                "description": "SY.web's key of an exposure's enablement",
            },
        }),
        16,
        Some(ctx.self_ilk_id.clone()),
        None,
        Some(target.clone()),
        Some("vault_put".to_string()),
        None,
        EXPOSURE_CALL_TIMEOUT,
    )
    .await
    .map_err(|err| {
        format!(
            "SY.vault did not answer: {}",
            no_answer_detail(&err, EXPOSURE_CALL_TIMEOUT)
        )
    })?;
    if !payload_is_ok(&answer) {
        return Err(format!(
            "SY.vault refused the put ({}): {}",
            payload_error_code(&answer).unwrap_or_else(|| "ERROR".to_string()),
            payload_error_detail(&answer).unwrap_or_default()
        ));
    }
    answer
        .get("version")
        .and_then(Value::as_i64)
        .ok_or_else(|| "SY.vault's answer named no version".to_string())
}

/// The vault delete of one of an unpublished exposure's key slots (FINDINGS A-426), in the root
/// tenant, where [`put_key`] wrote it. A slot never written answers `KEY_NOT_FOUND`: done too.
async fn delete_key(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    vault_key: &str,
) -> Result<(), String> {
    let target = format!("SY.vault@{}", ctx.hive_id);
    let answer = send_system_request_with_meta(
        client,
        &target,
        MSG_VAULT_DELETE,
        MSG_VAULT_DELETE_RESPONSE,
        json!({ "key": vault_key, "tenant_id": DEFAULT_ROOT_TENANT_ID }),
        16,
        Some(ctx.self_ilk_id.clone()),
        None,
        Some(target.clone()),
        Some("vault_delete".to_string()),
        None,
        EXPOSURE_CALL_TIMEOUT,
    )
    .await
    .map_err(|err| {
        format!(
            "SY.vault did not answer: {}",
            no_answer_detail(&err, EXPOSURE_CALL_TIMEOUT)
        )
    })?;
    let code = payload_error_code(&answer);
    if payload_is_ok(&answer) || code.as_deref() == Some("KEY_NOT_FOUND") {
        return Ok(());
    }
    Err(format!(
        "SY.vault refused the delete ({}): {}",
        code.unwrap_or_else(|| "ERROR".to_string()),
        payload_error_detail(&answer).unwrap_or_default()
    ))
}

/// An unpublished exposure's two key slots deleted from the vault, together (FINDINGS A-426): only
/// its enablements used them, and nothing else ever will. Answers each slot whose key stays, with
/// why; the exposure is gone either way.
async fn delete_keys(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    exposure_id: &str,
) -> Vec<(WebExposureKeySlot, String)> {
    let delete = |slot: WebExposureKeySlot| async move {
        let outcome = match web_exposure_vault_key(exposure_id, slot) {
            Some(vault_key) => delete_key(ctx, client, &vault_key).await,
            None => Err(format!("{exposure_id} is not an exposure id")),
        };
        outcome.err().map(|detail| (slot, detail))
    };
    let (a, b) = tokio::join!(delete(WebExposureKeySlot::A), delete(WebExposureKeySlot::B));
    a.into_iter().chain(b).collect()
}

/// `enable_exposure {exposure_id, duration_s}` (§5.1): (1) the window, the lock, (2) a new key put
/// in the free slot, owned by SY.web's system ILK, (3) the file, (4) SY.web's set pushed, (5) the
/// answer, `{exposure, renewed}`. With at most two enablements live, a retried enable (after a
/// lost answer) makes one more, and the one before the enablement it renews ends at once.
async fn enable(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = "enable_exposure";
    let request: EnableParams = match parse(action, params) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    if let Err(detail) = check_exposure_id(&request.exposure_id) {
        return invalid(action, detail);
    }
    // (1) The window.
    if !(ENABLE_MIN_SECS..=ENABLE_MAX_SECS).contains(&request.duration_s) {
        return invalid(
            action,
            format!(
                "duration_s {} is outside {ENABLE_MIN_SECS}..{ENABLE_MAX_SECS} seconds (one minute \
                 to 8 hours); renew before the end for more",
                request.duration_s
            ),
        );
    }
    let Some(_one_write) = ctx.exposures.try_lock() else {
        return busy(action);
    };
    if let Some(reason) = ctx.exposures.unreadable() {
        return registry_unreadable(action, &registry_path(&ctx.state_dir), &reason);
    }
    let now = ctx.exposures.now_secs();
    let Some(exposure) = ctx
        .exposures
        .file()
        .exposures
        .into_iter()
        .find(|exposure| exposure.exposure_id == request.exposure_id)
    else {
        return not_found(action, &request.exposure_id);
    };
    // (2) A new key in the slot the current enablement does not use, owned by SY.web's system
    // ILK: a put that fails or goes unanswered touches no live key but, at most, the one of the
    // enablement it renewed.
    let owner = sy_web_ilk(&ctx.hive_id);
    let kept = exposure.current(now).cloned();
    let slot = kept
        .as_ref()
        .map_or(WebExposureKeySlot::A, |kept| other_slot(kept.slot));
    let Some(vault_key) = web_exposure_vault_key(&exposure.exposure_id, slot) else {
        return invalid(
            action,
            format!("{} is not an exposure id", exposure.exposure_id),
        );
    };
    let key_version = match put_key(ctx, client, &vault_key, &owner, mint_key()).await {
        Ok(version) => version,
        Err(detail) => {
            tracing::warn!(
                exposure_id = %exposure.exposure_id,
                host = %exposure.host,
                slot = %slot.as_str(),
                detail = %detail,
                "an enable's key was not stored: nothing changed"
            );
            return answer_error(
                action,
                502,
                "VAULT_UNAVAILABLE",
                format!("{detail}: nothing changed, the exposure is as it was"),
            );
        }
    };
    // (3) The file, with the new enablement after the one it renews; an older one goes.
    let enablement = EnablementRecord {
        enablement_id: format!("{WEB_ENABLEMENT_ID_PREFIX}{}", Uuid::new_v4()),
        from: now,
        until: now + request.duration_s,
        slot,
        key_version,
    };
    let exposure_id = exposure.exposure_id.clone();
    let recorded = ctx.exposures.open_change(|file| {
        if let Some(record) = file
            .exposures
            .iter_mut()
            .find(|record| record.exposure_id == exposure_id)
        {
            record.enablements = kept.iter().cloned().chain([enablement.clone()]).collect();
        }
    });
    if let Err(reason) = recorded {
        return answer_error(
            action,
            500,
            "RECORD_FAILED",
            format!(
                "the exposures registry could not be written: {reason}; the exposure is as it was, \
                 and the key just stored is used by nothing"
            ),
        );
    }
    // (4) SY.web answers once it holds the new key.
    ctx.exposures
        .push_sy_web(client, &ctx.hive_id, EXPOSURE_CALL_TIMEOUT)
        .await;
    tracing::info!(
        exposure_id = %exposure.exposure_id,
        host = %exposure.host,
        enablement_id = %enablement.enablement_id,
        until = %unix_rfc3339(enablement.until as i64),
        slot = %slot.as_str(),
        key_version,
        renewed = kept.is_some(),
        "exposure enabled"
    );
    let file = ctx.exposures.file();
    let Some(record) = file
        .exposures
        .iter()
        .find(|record| record.exposure_id == exposure.exposure_id)
    else {
        return not_found(action, &exposure.exposure_id);
    };
    let facts = ViewFacts::of(ctx, file.generation);
    answer_ok(
        action,
        json!({
            "exposure": exposure_view(ctx, record, &facts),
            "renewed": kept.is_some(),
        }),
    )
}

/// `disable_exposure {exposure_id}` (§5.1): the enablements cleared in memory, SY.web's set
/// pushed, then the file written ([`close_enablements`]); `{exposure, was_enabled, persisted}`.
async fn disable(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = "disable_exposure";
    let request: ExposureParams = match parse(action, params) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    if let Err(detail) = check_exposure_id(&request.exposure_id) {
        return invalid(action, detail);
    }
    let Some(_one_write) = ctx.exposures.try_lock() else {
        return busy(action);
    };
    if let Some(reason) = ctx.exposures.unreadable() {
        return registry_unreadable(action, &registry_path(&ctx.state_dir), &reason);
    }
    let now = ctx.exposures.now_secs();
    let Some(exposure) = ctx
        .exposures
        .file()
        .exposures
        .into_iter()
        .find(|exposure| exposure.exposure_id == request.exposure_id)
    else {
        return not_found(action, &request.exposure_id);
    };
    let was_enabled = exposure.current(now).is_some();
    if was_enabled {
        close_enablements(ctx, client, &[request.exposure_id.as_str()]).await;
        tracing::info!(
            exposure_id = %exposure.exposure_id,
            host = %exposure.host,
            "exposure disabled"
        );
    }
    let file = ctx.exposures.file();
    let Some(record) = file
        .exposures
        .iter()
        .find(|record| record.exposure_id == request.exposure_id)
    else {
        return not_found(action, &request.exposure_id);
    };
    let facts = ViewFacts::of(ctx, file.generation);
    answer_ok(
        action,
        json!({
            "exposure": exposure_view(ctx, record, &facts),
            "was_enabled": was_enabled,
            "persisted": ctx.exposures.persisted(),
        }),
    )
}

/// `unpublish_exposure {exposure_id}` (§5.1): the exposure removed in memory, the edge's routes
/// and SY.web's set pushed and its two keys deleted from the vault, together (FINDINGS A-426), then
/// the file written. A key the vault did not delete stays for the operator (`vault_delete`), named
/// in a WARN; the answer is the same. Nothing is ordered: the name stays on the certificate until
/// its renewal.
async fn unpublish(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = "unpublish_exposure";
    let request: ExposureParams = match parse(action, params) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    if let Err(detail) = check_exposure_id(&request.exposure_id) {
        return invalid(action, detail);
    }
    let Some(_one_write) = ctx.exposures.try_lock() else {
        return busy(action);
    };
    if let Some(reason) = ctx.exposures.unreadable() {
        return registry_unreadable(action, &registry_path(&ctx.state_dir), &reason);
    }
    let Some(exposure) = ctx
        .exposures
        .file()
        .exposures
        .into_iter()
        .find(|exposure| exposure.exposure_id == request.exposure_id)
    else {
        return not_found(action, &request.exposure_id);
    };
    ctx.exposures.close_change(|file| {
        file.exposures
            .retain(|record| record.exposure_id != request.exposure_id)
    });
    let generation = ctx.exposures.file().generation;
    let ((routes, _), sy_web, keys_left) = tokio::join!(
        ctx.web.push_once(client, EXPOSURE_CALL_TIMEOUT),
        ctx.exposures
            .push_sy_web(client, &ctx.hive_id, EXPOSURE_CALL_TIMEOUT),
        delete_keys(ctx, client, &exposure.exposure_id)
    );
    let _ = ctx.exposures.persist();
    for (slot, detail) in &keys_left {
        tracing::warn!(
            exposure_id = %exposure.exposure_id,
            host = %exposure.host,
            slot = %slot.as_str(),
            detail = %detail,
            "an unpublished exposure's key stays in the vault: the operator deletes it (vault_delete)"
        );
    }
    tracing::info!(
        exposure_id = %exposure.exposure_id,
        host = %exposure.host,
        route = %route_state_of(&routes.outcome),
        "exposure unpublished"
    );
    answer_ok(
        action,
        json!({
            "exposure_id": exposure.exposure_id,
            "host": exposure.host,
            "removed": true,
            "route": { "state": route_state_of(&routes.outcome) },
            "io_web": { "state": sy_web_state(taken_at(&sy_web, generation)) },
            "persisted": ctx.exposures.persisted(),
        }),
    )
}

/// SY.web's answer to one `IO_WEB_ACCESS_LINK`, or why there is none.
async fn ask_link(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    request: &IoWebAccessLinkRequest,
) -> Result<IoWebAccessLinkResponse, String> {
    let target = sy_web_node(&ctx.hive_id);
    let body = serde_json::to_value(request).map_err(|err| err.to_string())?;
    let answer = send_system_request_with_meta(
        client,
        &target,
        MSG_IO_WEB_ACCESS_LINK,
        MSG_IO_WEB_ACCESS_LINK_RESPONSE,
        body,
        16,
        None,
        None,
        Some(target.clone()),
        None,
        None,
        EXPOSURE_CALL_TIMEOUT,
    )
    .await
    .map_err(|err| {
        format!(
            "SY.web did not answer: {}",
            no_answer_detail(&err, EXPOSURE_CALL_TIMEOUT)
        )
    })?;
    serde_json::from_value::<IoWebAccessLinkResponse>(answer)
        .map_err(|err| format!("SY.web's answer cannot be read: {err}"))
}

/// SY.web's set is older than SY.admin's: it does not know the exposure or the enablement yet.
fn set_older(answer: &IoWebAccessLinkResponse) -> bool {
    match answer {
        IoWebAccessLinkResponse::Error { error_code, .. } => [
            IO_WEB_ERROR_ENABLEMENT_UNKNOWN,
            IO_WEB_ERROR_EXPOSURE_UNKNOWN,
        ]
        .contains(&error_code.as_str()),
        IoWebAccessLinkResponse::Ok { .. } => false,
    }
}

/// `issue_exposure_link {exposure_id}` (§5.1, §3.2): the exposure must be open, its last
/// enablement live ([`ExposureRecord::open`]); SY.web mints the link of that enablement. When
/// SY.web's set is older, it gets the set and is asked
/// once more. The link is answered once, `expires_at` in RFC 3339, and logged by its `link_id`
/// alone. It takes no exposure lock, so it never answers `BUSY`.
async fn issue_link(
    ctx: &AdminContext,
    client: &RouterDispatcher,
    params: &Value,
) -> InternalAdminDispatchResult {
    let action = "issue_exposure_link";
    let request: ExposureParams = match parse(action, params) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    if let Err(detail) = check_exposure_id(&request.exposure_id) {
        return invalid(action, detail);
    }
    // No exposure lock: a link reads the registry, and its one push on ENABLEMENT_UNKNOWN is the
    // set as it is, which SY.web takes or holds already.
    let now = ctx.exposures.now_secs();
    let file = ctx.exposures.file();
    let Some(exposure) = file
        .exposures
        .iter()
        .find(|exposure| exposure.exposure_id == request.exposure_id)
    else {
        return not_found(action, &request.exposure_id);
    };
    // SY.web mints links from the last enablement alone, while it is live (§3.4): after a renewal
    // that ended before the enablement it renewed, the exposure is closed to new links.
    let Some(current) = exposure.open(now) else {
        return answer_error(
            action,
            409,
            "EXPOSURE_CLOSED",
            format!("{} is closed: enable it first", exposure.exposure_id),
        );
    };
    let ask = IoWebAccessLinkRequest {
        exposure_id: exposure.exposure_id.clone(),
        enablement_id: current.enablement_id.clone(),
        generation: file.generation,
    };
    let mut answer = ask_link(ctx, client, &ask).await;
    if answer.as_ref().is_ok_and(set_older) {
        ctx.exposures
            .push_sy_web(client, &ctx.hive_id, EXPOSURE_CALL_TIMEOUT)
            .await;
        answer = ask_link(ctx, client, &ask).await;
    }
    match answer {
        Ok(IoWebAccessLinkResponse::Ok {
            url,
            expires_at,
            link_id,
        }) => {
            tracing::info!(
                exposure_id = %exposure.exposure_id,
                host = %exposure.host,
                enablement_id = %current.enablement_id,
                link_id = %link_id,
                expires_at = %unix_rfc3339(expires_at as i64),
                "link issued"
            );
            answer_ok(
                action,
                json!({
                    "exposure_id": exposure.exposure_id,
                    "url": url,
                    "expires_at": unix_rfc3339(expires_at as i64),
                    "link_id": link_id,
                }),
            )
        }
        Ok(IoWebAccessLinkResponse::Error {
            error_code,
            error_detail,
        }) => {
            tracing::warn!(
                exposure_id = %exposure.exposure_id,
                host = %exposure.host,
                enablement_id = %current.enablement_id,
                error_code = %error_code,
                detail = %error_detail,
                "SY.web issued no link"
            );
            answer_error(
                action,
                503,
                "IO_WEB_UNAVAILABLE",
                format!("SY.web issued no link ({error_code}: {error_detail}); ask again"),
            )
        }
        Err(detail) => {
            tracing::warn!(
                exposure_id = %exposure.exposure_id,
                host = %exposure.host,
                enablement_id = %current.enablement_id,
                detail = %detail,
                "SY.web issued no link"
            );
            answer_error(
                action,
                503,
                "IO_WEB_UNAVAILABLE",
                format!("{detail}; ask again"),
            )
        }
    }
}

#[cfg(test)]
#[path = "exposures_tests.rs"]
pub(crate) mod tests;
