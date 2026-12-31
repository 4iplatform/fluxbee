//! SY.deploy's state, in plain files (docs/digital-executive-v1-stage-2.md §3):
//! - `deployments/<deployment_id>.json`, each deployment's record, written to a temporary file and
//!   renamed;
//! - `journal/<deployment_id>.jsonl`, appended before and after each step;
//! - `sources/<source_id>/<version>.json`, the packages' copies, each written once by the first
//!   order of its version (docs/package-catalog-one-store-v1.md §3.4), and kept while a record not
//!   forgotten holds it among its last three versions or runs to it
//!   (docs/deployment-versions-v1.md D7).
//!
//! A record keeps its deployment's versions (D1): each run that ended well made one, of its
//! package and its blanks' values. A record written before versions does not read, and is left
//! alone (D1, §9).
//!
//! No secret in any: a credential is its key's name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A grouping as a deployment names it: its kind (`ed` or `tenant`), its id (an ED's ILK, or the
/// tenant's id) and its short id; for a capability of one ED, the node name of the ED's conscious,
/// which its door starts from (`grouping.conscious`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupingRef {
    pub kind: String,
    pub id: String,
    pub short_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conscious: Option<String>,
}

/// The source a deployment runs, pinned with its content's hash.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceRef {
    pub id: String,
    pub version: String,
    pub hash: String,
}

/// A node a deployment made, with its ILK (§3.2). Its runtime version is its package's, `current`
/// unless the package names one, never pinned here (FINDINGS A-417). A WF node's ILK is the
/// orchestrator's: empty until SY.deploy reads it from the node's status, after its
/// `wf_rules_compile_apply`; its runtime is `wf.<workflow>`, which SY.wf-rules versions.
///
/// A node whose name a removed deployment of the same grouping left (FINDINGS A-373) takes back
/// that node's ILK, retired and not purged: `revived_from` names that deployment, and its steps
/// restore the ILK (`restore_ilk`) before the node is launched on it. An ILK found purged is
/// replaced by a new one, and `revived_from` goes.
///
/// `config` is what the node was last given (docs/deployment-versions-v1.md D8): an AI's or an
/// IO's config at its launch or its last config set, a WF's definition at its last compile; an
/// upgrade compares it with its target's. A node a version dropped is `retired`, its ILK marked
/// and never purged; a later version that brings its role back takes that ILK back, its
/// `revived_from` naming its own deployment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordNode {
    pub role: String,
    pub node_name: String,
    pub ilk_id: String,
    pub runtime: String,
    pub work_role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revived_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

impl RecordNode {
    pub fn is_wf(&self) -> bool {
        self.node_name.starts_with("WF.")
    }
}

/// The assets of one agent's definition, by hash.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordAssets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handbooks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<String>,
}

/// A key a deployment assigned, by name, and to which node.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordVault {
    pub key: String,
    pub resource_type: String,
    pub assigned_to: String,
}

/// A deployment's state (§2.2; docs/deployment-versions-v1.md D3): `deploying` → `active` or
/// `failed`; `active`, or `failed` by an upgrade or a going back, → `upgrading` → `active` or
/// `failed`; `active` or `failed` → `removing` → `removed`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentState {
    Deploying,
    Active,
    /// An upgrade or a going back runs, in place.
    Upgrading,
    Failed,
    Removing,
    Removed,
}

impl DeploymentState {
    pub fn as_str(self) -> &'static str {
        match self {
            DeploymentState::Deploying => "deploying",
            DeploymentState::Active => "active",
            DeploymentState::Upgrading => "upgrading",
            DeploymentState::Failed => "failed",
            DeploymentState::Removing => "removing",
            DeploymentState::Removed => "removed",
        }
    }

    /// Whether a run is under way: a deployment's first, or an upgrade's or a going back's.
    pub fn runs(self) -> bool {
        matches!(
            self,
            DeploymentState::Deploying | DeploymentState::Upgrading
        )
    }
}

/// How a version was made (D1): its deployment's first run, an upgrade, or a going back.
pub const HOW_DEPLOY: &str = "deploy";
pub const HOW_UPGRADE: &str = "upgrade";
pub const HOW_ROLLBACK: &str = "rollback";

/// How many of a deployment's versions it can go back to, and SY.deploy keeps the copies of
/// (§3.4, D7): its last three.
pub const KEPT_VERSIONS: usize = 3;

/// A version's hash (D2): the SHA-256 of the canonical JSON of its package's hash and its blanks'
/// values.
pub fn version_hash(package_hash: &str, blanks: &Value) -> String {
    json_router::agent_assets::sha256_hex(&json_router::solution_package::canonical_bytes(
        &serde_json::json!({"package_hash": package_hash, "blanks": blanks}),
    ))
}

/// One version of a deployment (docs/deployment-versions-v1.md §3.1, D1): its package and its
/// blanks' values (a credential by its key's name), which its hash covers (D2); made by a run that
/// ended well, its order's request key with it. A going back's names the version whose content it
/// took (`back_to`): 1 (A), 2 (B), 3 (A).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeploymentVersion {
    pub n: u32,
    pub hash: String,
    pub package: SourceRef,
    pub blanks: Value,
    pub at_ms: u64,
    pub by: String,
    /// `deploy`, `upgrade` or `rollback`.
    pub how: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<u32>,
    /// The group update that made it (Release 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_id: Option<String>,
    pub request_key: String,
    /// The hash of its order's content, for the request key's check.
    pub request_hash: String,
}

/// An upgrade's or a going back's run (D1, D3): the version it makes when it ends well, its order
/// and the keys and assets it gives; kept when it fails, so the same order again resumes it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunTarget {
    pub package: SourceRef,
    pub blanks: Value,
    /// `upgrade` or `rollback`.
    pub how: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_to: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_id: Option<String>,
    pub by: String,
    pub at_ms: u64,
    pub request_key: String,
    pub request_hash: String,
    /// The assets of each agent and the keys the target gives, which the record takes when the run
    /// ends well.
    #[serde(default)]
    pub assets: BTreeMap<String, RecordAssets>,
    #[serde(default)]
    pub vault: Vec<RecordVault>,
}

/// Why a deployment is `failed`: the operation, the step, its code and its detail.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Failure {
    /// `deploy`, `upgrade`, `rollback` or `remove`.
    pub operation: String,
    pub step: String,
    pub error_code: String,
    pub error_detail: String,
    pub at_ms: u64,
}

impl Failure {
    /// Whether it is an upgrade's or a going back's (D3): the deployment runs its current version
    /// still, and the same order again, another upgrade or a going back follows it.
    pub fn in_place(&self) -> bool {
        self.operation == HOW_UPGRADE || self.operation == HOW_ROLLBACK
    }
}

/// A connection's deployment's channel: its family and its address, as its blanks gave it; none
/// for a channel that learns it once connected, as an ED's Slack account (identity keeps that
/// one unique when the IO registers it).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordConnection {
    pub family: String,
    #[serde(default)]
    pub address: Option<String>,
}

/// A founding deployment's system mailbox (docs/ed-system-mailbox-v1.md), as its order fixed it:
/// its name (the part before the `@`, as Fluxbee Cloud gave it), its address, the tenant's vault
/// key its password goes to (`ed_mailbox:<short id>`, made by SY.admin at the birth's first step,
/// given to its IO alone), and the installation's mail server as SY.admin named it then
/// (`{imap_host, imap_port?, imap_security?, smtp_host, smtp_port?, smtp_security?,
/// tls_fingerprint?}`), which its IO's config takes. A restart computes the same.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecordMailbox {
    pub name: String,
    pub address: String,
    pub credential_key: String,
    pub server: Value,
}

/// A removal under way: whether it ends the whole grouping (and marks its person).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Removal {
    pub whole_grouping: bool,
    pub by: String,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub at_ms: u64,
    pub what: String,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A deployment's record (§3.1): what SY.deploy did, and with what. The ED's names are in its
/// document; its parts and its channels, in identity (their `works_for`). One order, one
/// deployment: an ED is born alone, and each connection is a later order into its grouping
/// (docs/digital-executive-v1.md §61). An upgrade or a going back runs on the same deployment, in
/// place (docs/deployment-versions-v1.md §3.2, §3.4).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeploymentRecord {
    pub deployment_id: String,
    pub grouping: GroupingRef,
    pub tenant_id: String,
    pub request_key: String,
    /// The hash of the order's content, for the request key's check (§2.1).
    pub request_hash: String,
    /// The package its current version runs; its first order's until that run ends well.
    pub source: SourceRef,
    /// Whether this deployment founded its grouping (made its person).
    pub founding: bool,
    /// A founding deployment's: the email that identifies its ED, its system mailbox's address
    /// (docs/ed-system-mailbox-v1.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// A founding deployment's system mailbox (docs/ed-system-mailbox-v1.md), made at its birth's
    /// first step and deleted with its ED.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mailbox: Option<RecordMailbox>,
    /// A connection's: its family and its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<RecordConnection>,
    /// A connection's: what its run's check read of it (`check_connection`,
    /// docs/io/io-email-imap-v1.md §4), `{at_ms, state, detail?, fingerprint?, subject?, issuer?}`:
    /// the first state its IO's status said that is not `connecting`, else what it last said
    /// within the wait, or `unknown` when it said nothing of its connection. Whatever it says, the
    /// run goes on. Each run checks once, so a retry or a restart does not check again; an
    /// upgrade's or a going back's start clears it, and its run checks again (FINDINGS A-429).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_check: Option<Value>,
    /// Its current version's blanks; its first order's until that run ends well.
    pub blanks: Value,
    pub hive: String,
    pub nodes: Vec<RecordNode>,
    /// The assets of each agent, by its role, and the keys its current version gives.
    #[serde(default)]
    pub assets: BTreeMap<String, RecordAssets>,
    #[serde(default)]
    pub vault: Vec<RecordVault>,
    /// Its versions, oldest first (D1): no field of a record written before them, which does not
    /// read.
    pub versions: Vec<DeploymentVersion>,
    /// The version it runs, its last one; none until its first run ends well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<u32>,
    /// An upgrade's or a going back's run, under way or failed: what it goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<RunTarget>,
    pub state: DeploymentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal: Option<Removal>,
    pub requested_by: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

impl DeploymentRecord {
    /// The key of its grouping's lock: its short id, unique for every grouping.
    pub fn grouping_key(&self) -> &str {
        &self.grouping.short_id
    }

    pub fn node(&self, role: &str) -> Option<&RecordNode> {
        self.nodes.iter().find(|node| node.role == role)
    }

    /// Its nodes that are there: none a version dropped.
    pub fn live_nodes(&self) -> impl Iterator<Item = &RecordNode> {
        self.nodes.iter().filter(|node| !node.retired)
    }

    pub fn current_version(&self) -> Option<&DeploymentVersion> {
        let n = self.current?;
        self.versions.iter().find(|version| version.n == n)
    }

    /// The versions it can go back to (§3.4, D5): its last three, but its current one and those
    /// with its current one's content, newest first. A going back to the content it runs would
    /// change nothing: after a going back, the version it took (1 (A), 2 (B), 3 (A)), and after the
    /// way out of a failed upgrade, an upgrade to the version it runs, the version it ran
    /// (FINDINGS A-434, A-435).
    pub fn earlier_versions(&self) -> impl Iterator<Item = &DeploymentVersion> {
        let current = self
            .current_version()
            .map(|version| (version.n, version.hash.as_str()));
        self.versions
            .iter()
            .rev()
            .take(KEPT_VERSIONS)
            .filter(move |version| {
                current.is_none_or(|(n, hash)| version.n != n && version.hash != hash)
            })
    }

    /// The package and the blanks a run goes to: its target's, else its first order's.
    pub fn run_source(&self) -> (&SourceRef, &Value) {
        match &self.target {
            Some(target) => (&target.package, &target.blanks),
            None => (&self.source, &self.blanks),
        }
    }

    /// The package copies it holds (D7): its current one (its first order's while that runs), the
    /// one its run goes to, and those of its last three versions.
    pub fn held_copies(&self) -> BTreeSet<(String, String)> {
        let mut held = BTreeSet::new();
        held.insert((self.source.id.clone(), self.source.version.clone()));
        if let Some(target) = &self.target {
            held.insert((target.package.id.clone(), target.package.version.clone()));
        }
        for version in self.versions.iter().rev().take(KEPT_VERSIONS) {
            held.insert((version.package.id.clone(), version.package.version.clone()));
        }
        held
    }

    /// The keys it gives, its current version's and its run's target's: none another deployment
    /// of the tenant may take (FINDINGS A-395).
    pub fn held_keys(&self) -> impl Iterator<Item = &str> {
        self.vault
            .iter()
            .chain(self.target.iter().flat_map(|target| target.vault.iter()))
            .map(|entry| entry.key.as_str())
    }

    /// Its run ended well (D1, D3): a new version, the next number, of what the run ran (its
    /// target's package and values, else its first order's), its current one; the record active
    /// on it, with the target's assets and keys. Its number.
    pub fn version_made(&mut self, at_ms: u64) -> u32 {
        let n = self.versions.last().map_or(1, |last| last.n + 1);
        let version = match self.target.take() {
            Some(target) => {
                self.assets = target.assets;
                self.vault = target.vault;
                DeploymentVersion {
                    n,
                    hash: version_hash(&target.package.hash, &target.blanks),
                    package: target.package,
                    blanks: target.blanks,
                    at_ms,
                    by: target.by,
                    how: target.how,
                    back_to: target.back_to,
                    update_id: target.update_id,
                    request_key: target.request_key,
                    request_hash: target.request_hash,
                }
            }
            None => DeploymentVersion {
                n,
                hash: version_hash(&self.source.hash, &self.blanks),
                package: self.source.clone(),
                blanks: self.blanks.clone(),
                at_ms,
                by: self.requested_by.clone(),
                how: HOW_DEPLOY.to_string(),
                back_to: None,
                update_id: None,
                request_key: self.request_key.clone(),
                request_hash: self.request_hash.clone(),
            },
        };
        self.source = version.package.clone();
        self.blanks = version.blanks.clone();
        self.versions.push(version);
        self.current = Some(n);
        self.state = DeploymentState::Active;
        self.failure = None;
        n
    }

    /// Whether it holds what its blanks gave it (a connection's address, its ED's email, a
    /// credential key), its package in its grouping and its nodes' names: every deployment that is
    /// not removed.
    pub fn holds(&self) -> bool {
        self.state != DeploymentState::Removed
    }

    pub fn note(&mut self, at_ms: u64, what: &str, by: &str, detail: Option<String>) {
        self.updated_at_ms = at_ms;
        self.history.push(HistoryEntry {
            at_ms,
            what: what.to_string(),
            by: by.to_string(),
            detail,
        });
    }
}

/// SY.deploy's files under its state directory, `/var/lib/fluxbee/state/sy-deploy`.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// Writes `bytes` to `path` whole: to a temporary file beside it, synced, then renamed.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp"));
    let written = fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
        && !name.starts_with('.')
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Store {
        Store { root: root.into() }
    }

    #[cfg(test)]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn deployments_dir(&self) -> PathBuf {
        self.root.join("deployments")
    }

    fn journal_dir(&self) -> PathBuf {
        self.root.join("journal")
    }

    /// The packages' copies (`sources/`), which the stores' reader reads too (§3.5).
    pub fn sources_dir(&self) -> PathBuf {
        self.root.join("sources")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        fs::create_dir_all(self.deployments_dir())?;
        fs::create_dir_all(self.journal_dir())?;
        fs::create_dir_all(self.sources_dir())
    }

    /// Every record on disk; one that does not read is named in the second list and left alone.
    pub fn load_deployments(&self) -> (Vec<DeploymentRecord>, Vec<String>) {
        let mut records = Vec::new();
        let mut unreadable = Vec::new();
        let Ok(entries) = fs::read_dir(self.deployments_dir()) else {
            return (records, unreadable);
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension().and_then(|ext| ext.to_str()) == Some("json")
                    && !path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with('.'))
            })
            .collect();
        paths.sort();
        for path in paths {
            match fs::read(&path)
                .map_err(|err| err.to_string())
                .and_then(|raw| {
                    serde_json::from_slice::<DeploymentRecord>(&raw).map_err(|err| err.to_string())
                }) {
                Ok(record) => records.push(record),
                Err(err) => unreadable.push(format!("{}: {err}", path.display())),
            }
        }
        (records, unreadable)
    }

    pub fn save_deployment(&self, record: &DeploymentRecord) -> Result<(), String> {
        if !safe_name(&record.deployment_id) {
            return Err("a deployment id names no file".to_string());
        }
        let bytes = serde_json::to_vec_pretty(record).map_err(|err| err.to_string())?;
        write_whole(
            &self
                .deployments_dir()
                .join(format!("{}.json", record.deployment_id)),
            &bytes,
        )
        .map_err(|err| format!("the deployment's record could not be written: {err}"))
    }

    /// Appends one line to a deployment's journal.
    pub fn append_journal(&self, deployment_id: &str, entry: &Value) -> Result<(), String> {
        if !safe_name(deployment_id) {
            return Err("a deployment id names no file".to_string());
        }
        fs::create_dir_all(self.journal_dir()).map_err(|err| err.to_string())?;
        let mut line = serde_json::to_vec(entry).map_err(|err| err.to_string())?;
        line.push(b'\n');
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.journal_dir().join(format!("{deployment_id}.jsonl")))
            .and_then(|mut file| file.write_all(&line).and_then(|()| file.sync_data()))
            .map_err(|err| format!("the deployment's journal could not be written: {err}"))
    }

    /// Forgets a deployment: its record, then its journal (none is fine). A record left because its
    /// file could not be removed is an error, and the journal stays with it.
    pub fn forget_deployment(&self, deployment_id: &str) -> Result<(), String> {
        if !safe_name(deployment_id) {
            return Err("a deployment id names no file".to_string());
        }
        for path in [
            self.deployments_dir().join(format!("{deployment_id}.json")),
            self.journal_dir().join(format!("{deployment_id}.jsonl")),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(format!("{} could not be removed: {err}", path.display())),
            }
        }
        Ok(())
    }

    /// A deployment's journal, its lines in order; a line that does not read is left out.
    pub fn read_journal(&self, deployment_id: &str) -> Vec<Value> {
        if !safe_name(deployment_id) {
            return Vec::new();
        }
        fs::read_to_string(self.journal_dir().join(format!("{deployment_id}.jsonl")))
            .map(|raw| {
                raw.lines()
                    .filter_map(|line| serde_json::from_str(line).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn source_path(&self, id: &str, version: &str) -> Option<PathBuf> {
        (safe_name(id) && safe_name(version))
            .then(|| self.sources_dir().join(id).join(format!("{version}.json")))
    }

    /// Keeps a source's copy: written once, never changed. A copy already there with other bytes
    /// is an error, and stays as it is.
    pub fn keep_source_copy(
        &self,
        id: &str,
        version: &str,
        canonical: &[u8],
    ) -> Result<bool, String> {
        let path = self
            .source_path(id, version)
            .ok_or("a source's id or version names no file")?;
        match fs::read(&path) {
            Ok(existing) if existing == canonical => Ok(false),
            Ok(_) => Err(format!(
                "the copy of {id} version {version} differs from the source of the same version: it is kept as it is"
            )),
            Err(_) => write_whole(&path, canonical)
                .map(|()| true)
                .map_err(|err| format!("the source's copy could not be written: {err}")),
        }
    }

    /// Every source copy: its id, its version and its bytes.
    pub fn source_copies(&self) -> Vec<(String, String, Vec<u8>)> {
        versioned_files(&self.sources_dir())
    }

    /// Removes a version's copy, when it is there.
    pub fn remove_source_copy(&self, id: &str, version: &str) -> Result<(), String> {
        let path = self
            .source_path(id, version)
            .ok_or("a source's id or version names no file")?;
        match fs::remove_file(&path) {
            Ok(()) => {
                remove_if_empty(&path);
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("{} could not be removed: {err}", path.display())),
        }
    }
}

/// A package's folder (`sources/<id>`) goes with its last version.
fn remove_if_empty(file: &Path) {
    if let Some(folder) = file.parent() {
        let _ = fs::remove_dir(folder);
    }
}

/// Every `<dir>/<id>/<version>.json`: its id, its version and its bytes.
fn versioned_files(dir: &Path) -> Vec<(String, String, Vec<u8>)> {
    let mut out = Vec::new();
    let Ok(ids) = fs::read_dir(dir) else {
        return out;
    };
    for id_entry in ids.flatten() {
        let id = id_entry.file_name().to_string_lossy().into_owned();
        if !safe_name(&id) || !id_entry.path().is_dir() {
            continue;
        }
        let Ok(versions) = fs::read_dir(id_entry.path()) else {
            continue;
        };
        for version_entry in versions.flatten() {
            let file = version_entry.file_name().to_string_lossy().into_owned();
            let Some(version) = file.strip_suffix(".json") else {
                continue;
            };
            if !safe_name(version) {
                continue;
            }
            if let Ok(bytes) = fs::read(version_entry.path()) {
                out.push((id.clone(), version.to_string(), bytes));
            }
        }
    }
    out.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn temp_store() -> Store {
        let root =
            std::env::temp_dir().join(format!("fb-sy-deploy-{}", uuid::Uuid::new_v4().simple()));
        let store = Store::new(root);
        store.ensure_dirs().expect("dirs");
        store
    }

    #[test]
    fn the_journal_is_appended_and_read_in_order() {
        let store = temp_store();
        for n in 0..3 {
            store
                .append_journal("dp2abcdefg", &json!({"n": n}))
                .expect("appended");
        }
        let lines = store.read_journal("dp2abcdefg");
        assert_eq!(lines, [json!({"n": 0}), json!({"n": 1}), json!({"n": 2})]);
        assert!(store.read_journal("../etc").is_empty());
        assert!(store.append_journal("../x", &json!({})).is_err());
        let _ = fs::remove_dir_all(store.root());
    }

    /// A record's first run that ends well makes its version 1, of its order's package and
    /// values; an upgrade's makes the next one, of its target's, which the record then runs; a
    /// going back's, a new version with an old one's content and hash (D1, D2, D3).
    #[test]
    fn each_run_that_ends_well_makes_the_next_version() {
        let mut record = crate::desired::tests::founding_record();
        assert!(record.versions.is_empty() && record.current.is_none());
        let first_hash = version_hash(&record.source.hash, &record.blanks);
        assert_eq!(record.version_made(10), 1);
        assert_eq!(record.state, DeploymentState::Active);
        let first = record.current_version().expect("version 1").clone();
        assert_eq!(
            (first.n, first.hash.as_str(), first.how.as_str()),
            (1, first_hash.as_str(), HOW_DEPLOY)
        );
        assert_eq!(first.request_key, record.request_key);
        assert_eq!(first.by, "cloud");

        // An upgrade with one blank changed: the same package, another version's hash.
        let mut blanks = record.blanks.clone();
        blanks["company_name"] = json!("Acme SA");
        record.state = DeploymentState::Upgrading;
        record.target = Some(RunTarget {
            package: record.source.clone(),
            blanks: blanks.clone(),
            how: HOW_UPGRADE.to_string(),
            back_to: None,
            update_id: None,
            by: "operator".to_string(),
            at_ms: 20,
            request_key: "up-1".to_string(),
            request_hash: "h".to_string(),
            assets: BTreeMap::new(),
            vault: vec![RecordVault {
                key: "acme-crm".to_string(),
                resource_type: "api_key".to_string(),
                assigned_to: "AI.ed4qm7k2xa@worker1".to_string(),
            }],
        });
        assert_eq!(
            record.held_keys().collect::<Vec<_>>(),
            ["acme-crm"],
            "the target's keys are held while it runs"
        );
        assert_eq!(record.version_made(30), 2);
        let second = record.current_version().expect("version 2").clone();
        assert_eq!(second.package, first.package);
        assert_ne!(second.hash, first.hash);
        assert_eq!(second.hash, version_hash(&first.package.hash, &blanks));
        assert_eq!(record.blanks, blanks);
        assert!(record.target.is_none());
        assert_eq!(record.vault.len(), 1, "the record takes the target's keys");

        // Back to 1: version 3, with 1's hash.
        record.target = Some(RunTarget {
            package: first.package.clone(),
            blanks: first.blanks.clone(),
            how: HOW_ROLLBACK.to_string(),
            back_to: Some(1),
            update_id: None,
            by: "operator".to_string(),
            at_ms: 40,
            request_key: "back-1".to_string(),
            request_hash: "h".to_string(),
            assets: BTreeMap::new(),
            vault: Vec::new(),
        });
        assert_eq!(record.version_made(50), 3);
        let third = record.current_version().expect("version 3");
        assert_eq!(
            (third.hash.as_str(), third.back_to),
            (first.hash.as_str(), Some(1))
        );
        let earlier = |record: &DeploymentRecord| -> Vec<u32> {
            record.earlier_versions().map(|version| version.n).collect()
        };
        // 1 holds the content 3 runs: going back to it would change nothing (A-435).
        assert_eq!(earlier(&record), [2]);

        // The way out of a failed upgrade, an upgrade to the version it runs: version 4, with
        // 3's content, and still 2 alone to go back to (A-434, A-435).
        record.target = Some(RunTarget {
            package: first.package.clone(),
            blanks: first.blanks.clone(),
            how: HOW_UPGRADE.to_string(),
            back_to: None,
            update_id: None,
            by: "operator".to_string(),
            at_ms: 60,
            request_key: "out-1".to_string(),
            request_hash: "h".to_string(),
            assets: BTreeMap::new(),
            vault: Vec::new(),
        });
        assert_eq!(record.version_made(70), 4);
        assert_eq!(
            record
                .current_version()
                .map(|version| version.hash.as_str()),
            Some(first.hash.as_str())
        );
        assert_eq!(earlier(&record), [2]);
    }

    /// The copies a record holds (D7): its current one, its run's target's, and those of its last
    /// three versions; the older ones go.
    #[test]
    fn a_record_holds_the_copies_of_its_last_three_versions() {
        let mut record = crate::desired::tests::founding_record();
        record.version_made(1);
        for (n, version) in ["8", "9", "10"].into_iter().enumerate() {
            let package = SourceRef {
                id: "plain-ed".to_string(),
                version: version.to_string(),
                hash: format!("hash-{version}"),
            };
            record.target = Some(RunTarget {
                package,
                blanks: record.blanks.clone(),
                how: HOW_UPGRADE.to_string(),
                back_to: None,
                update_id: None,
                by: "operator".to_string(),
                at_ms: n as u64,
                request_key: format!("up-{n}"),
                request_hash: "h".to_string(),
                assets: BTreeMap::new(),
                vault: Vec::new(),
            });
            record.version_made(n as u64 + 2);
        }
        let held = |record: &DeploymentRecord| -> Vec<String> {
            record
                .held_copies()
                .into_iter()
                .map(|(_, version)| version)
                .collect()
        };
        // Version 1 ran plain-ed 7: no longer among the last three. (A set of (id, version) texts:
        // "10" sorts before "8".)
        assert_eq!(held(&record), ["10", "8", "9"]);
        assert_eq!(
            record
                .earlier_versions()
                .map(|version| version.n)
                .collect::<Vec<_>>(),
            [3, 2]
        );
        record.target = Some(RunTarget {
            package: SourceRef {
                id: "plain-ed".to_string(),
                version: "11".to_string(),
                hash: "hash-11".to_string(),
            },
            blanks: record.blanks.clone(),
            how: HOW_UPGRADE.to_string(),
            back_to: None,
            update_id: None,
            by: "operator".to_string(),
            at_ms: 9,
            request_key: "up-11".to_string(),
            request_hash: "h".to_string(),
            assets: BTreeMap::new(),
            vault: Vec::new(),
        });
        assert_eq!(held(&record), ["10", "11", "8", "9"]);
    }

    /// A record written before versions does not read (D1, §9): SY.deploy leaves it alone.
    #[test]
    fn a_record_written_before_versions_does_not_read() {
        let store = temp_store();
        let mut old = serde_json::to_value(crate::desired::tests::founding_record()).expect("json");
        old.as_object_mut().expect("object").remove("versions");
        fs::write(
            store.root().join("deployments/dp7xk3m2qa.json"),
            serde_json::to_vec(&old).expect("bytes"),
        )
        .expect("written");
        let (records, unreadable) = store.load_deployments();
        assert!(records.is_empty());
        assert_eq!(unreadable.len(), 1);
        assert!(unreadable[0].contains("versions"), "{}", unreadable[0]);
        let _ = fs::remove_dir_all(store.root());
    }

    #[test]
    fn a_source_copy_is_immutable() {
        let store = temp_store();
        assert_eq!(store.keep_source_copy("plain-ed", "1", b"{}"), Ok(true));
        assert_eq!(store.keep_source_copy("plain-ed", "1", b"{}"), Ok(false));
        assert!(store
            .keep_source_copy("plain-ed", "1", b"{\"x\":1}")
            .is_err());
        assert_eq!(
            store.source_copies(),
            [("plain-ed".to_string(), "1".to_string(), b"{}".to_vec())]
        );
        store.remove_source_copy("plain-ed", "1").expect("removed");
        assert!(store.source_copies().is_empty());
        let _ = fs::remove_dir_all(store.root());
    }

    #[test]
    fn a_removed_copy_and_a_forgotten_deployment_leave_no_file() {
        let store = temp_store();
        store
            .keep_source_copy("billing", "1", b"{not a package")
            .expect("kept");
        assert_eq!(store.remove_source_copy("billing", "1"), Ok(()));
        assert!(store.source_copies().is_empty());
        assert!(!store.root().join("sources/billing").exists());
        // Removed again: nothing there, nothing wrong.
        assert_eq!(store.remove_source_copy("billing", "1"), Ok(()));
        assert!(store.remove_source_copy("../x", "1").is_err());

        let record = crate::desired::tests::founding_record();
        store.save_deployment(&record).expect("saved");
        store
            .append_journal(&record.deployment_id, &json!({"event": "accepted"}))
            .expect("journaled");
        store
            .forget_deployment(&record.deployment_id)
            .expect("forgotten");
        let (records, unreadable) = store.load_deployments();
        assert!(records.is_empty() && unreadable.is_empty());
        assert!(store.read_journal(&record.deployment_id).is_empty());
        assert!(!store
            .root()
            .join(format!("journal/{}.jsonl", record.deployment_id))
            .exists());
        // Forgotten again: nothing left, nothing wrong.
        store
            .forget_deployment(&record.deployment_id)
            .expect("again");
        assert!(store.forget_deployment("../x").is_err());
        let _ = fs::remove_dir_all(store.root());
    }
}
