//! The package catalog from one store (docs/package-catalog-one-store-v1.md): the packages
//! SY.deploy deploys, read where they live, by Archi's listing and SY.deploy's catalog alike, so
//! what Archi lists as offered is what SY.deploy offers.
//!
//! - **Two stores, each with one writer.** The packages Fluxbee ships, which the .deb installs
//!   (`/usr/share/fluxbee/solutions/<id>/<version>.json`, `system`), and Archi's releases, each
//!   written once (`/var/lib/fluxbee/state/packages/<id>/<version>.json`, `own`).
//! - **A package is checked where it lives:** its file reads as a JSON object; its id and version
//!   are its place's; its origin is its store's (`system` for the shipped ones, `custom` or
//!   `catalog` for Archi's); it takes at most `PACKAGE_MAX_BYTES` compact; and it passes the
//!   package's check (`parse_package_value`). A release of an id and version Fluxbee ships is left
//!   out. A file is checked again only when its bytes change, and a refusal is logged once.
//! - **The withdrawals** are Archi's alone to write (`withdrawn.json` at the top of its store,
//!   written whole). A version withdrawn is not offered until it is offered again. A withdrawals'
//!   file that does not read offers nothing: the catalog fails closed, since reading none would
//!   offer again what was withdrawn, and nothing is written over it. A line of a version no store
//!   holds any more goes at the next write, and always before a release, which a line of a version
//!   gone never withdraws.
//! - **Offered** is a package that passes its check and is not withdrawn.
//! - **A release** is Archi's: checked whole, then written once at its place, never over another,
//!   and offered from that moment. Archi's store keeps three versions of a package
//!   (`OWN_VERSIONS_KEPT`): a release beyond them removes the oldest, with its withdrawal, and a
//!   release older than the three kept is refused (`VERSION_TOO_OLD`).
//! - **A deletion** takes one of Archi's releases, with its withdrawal. A version Fluxbee ships is
//!   never deleted: it is withdrawn, and it leaves with the .deb that stops shipping it.
//! - **SY.deploy's copies** (`/var/lib/fluxbee/state/sy-deploy/sources/<id>/<version>.json`,
//!   SY.deploy's alone to write) are read too (docs/deployment-versions-v1.md §3.5): the canonical
//!   bytes of each version a deployment runs, runs to, or can go back to. A version a store holds
//!   with another content than its copy is not offered, so Archi's listing and SY.deploy's catalog
//!   say the same; a release of an id and version a copy holds with another content is refused
//!   (`VERSION_IN_USE`), since a change is a new version, and one with the copy's own content is a
//!   restore, and is taken.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_assets::sha256_hex;
use crate::paths;
use crate::solution_package::{
    compare_versions, parse_package_value, ParsedPackage, PACKAGE_MAX_BYTES,
};

/// Where the .deb installs the packages Fluxbee ships: read-only for every node.
pub const SYSTEM_PACKAGES_DIR: &str = "/usr/share/fluxbee/solutions";

/// Archi's releases, under the state dir (`/var/lib/fluxbee/state/packages`).
pub const OWN_PACKAGES_SUBDIR: &str = "packages";

/// SY.deploy's copies of the versions its deployments run or can go back to, under the state dir.
pub const DEPLOY_COPIES_SUBDIR: &str = "sy-deploy/sources";

/// The withdrawals' file, at the top of Archi's store: a file there is never a package.
pub const WITHDRAWALS_FILE: &str = "withdrawn.json";

/// The origins of Archi's releases: `system` packages ship in the .deb.
pub const OWN_ORIGINS: &[&str] = &["custom", "catalog"];

/// The versions of a package Archi's store keeps: a release beyond them removes the oldest.
pub const OWN_VERSIONS_KEPT: usize = 3;

/// The refusal of a package too large.
pub const PACKAGE_TOO_LARGE: &str = "PACKAGE_TOO_LARGE";

/// The codes of a store's refusals, as an answer names them (`StoreError::code`).
pub const NOT_FOUND: &str = "NOT_FOUND";
pub const PACKAGE_SHIPPED: &str = "PACKAGE_SHIPPED";
pub const PACKAGE_INVALID: &str = "PACKAGE_INVALID";
pub const PACKAGE_EXISTS: &str = "PACKAGE_EXISTS";
pub const VERSION_TOO_OLD: &str = "VERSION_TOO_OLD";
pub const VERSION_IN_USE: &str = "VERSION_IN_USE";
pub const WITHDRAWALS_UNREADABLE: &str = "WITHDRAWALS_UNREADABLE";
pub const STORE_UNAVAILABLE: &str = "STORE_UNAVAILABLE";

/// The most bytes read of a package's file.
const PACKAGE_FILE_MAX_BYTES: u64 = 1024 * 1024;

/// An id or a version: 1 to 64 of `[a-z0-9._-]`, never `.` or `..`, so each is a plain name in a
/// store.
pub fn is_package_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value != "."
        && value != ".."
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b'_')
        })
}

/// Which store a package lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageStore {
    /// Shipped with Fluxbee by the .deb.
    System,
    /// Released by Archi, written once.
    Own,
}

impl PackageStore {
    pub fn as_str(self) -> &'static str {
        match self {
            PackageStore::System => "system",
            PackageStore::Own => "own",
        }
    }
}

/// A version withdrawn: by whom and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Withdrawal {
    pub id: String,
    pub version: String,
    pub by: String,
    pub at_ms: u64,
}

/// The withdrawals' file as written.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawalsFile {
    withdrawn: Vec<Withdrawal>,
}

/// A package as its store holds it.
#[derive(Debug, Clone)]
pub struct StoredPackage {
    pub store: PackageStore,
    /// Its id and version, as its place names them.
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    /// The SHA-256 of its file's bytes.
    pub file_sha256: String,
    /// The package as its file reads, when it is a JSON object.
    pub content: Option<Value>,
    /// The package checked, or why it is not offered.
    pub checked: Result<ParsedPackage, String>,
}

impl StoredPackage {
    /// A text field of the package, as its file reads.
    pub fn text(&self, field: &str) -> Option<&str> {
        self.content.as_ref()?.get(field)?.as_str()
    }

    /// Why the package is never offered as it is, if it is not.
    pub fn refusal(&self) -> Option<&str> {
        self.checked.as_ref().err().map(String::as_str)
    }
}

/// The two stores, the withdrawals and SY.deploy's copies, as read at one moment.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// Every package, the shipped ones first, each store's by id and version.
    pub packages: Vec<StoredPackage>,
    /// The versions withdrawn, or why their file does not read.
    pub withdrawals: Result<Vec<Withdrawal>, String>,
    /// SY.deploy's copies: each version's content hash (`sha256:` and its hex), by id and version.
    pub copies: BTreeMap<(String, String), String>,
}

impl Catalog {
    /// The package of an id and version: the shipped one when both stores hold it.
    pub fn find(&self, id: &str, version: &str) -> Option<&StoredPackage> {
        self.packages
            .iter()
            .find(|package| package.id == id && package.version == version)
    }

    /// Whether a store holds the id and version, whatever its check says.
    pub fn holds(&self, id: &str, version: &str) -> bool {
        self.find(id, version).is_some()
    }

    /// A version's withdrawal, while the withdrawals' file reads.
    pub fn withdrawal(&self, id: &str, version: &str) -> Option<&Withdrawal> {
        self.withdrawals
            .as_ref()
            .ok()?
            .iter()
            .find(|withdrawal| withdrawal.id == id && withdrawal.version == version)
    }

    /// Whether a store holds a version with another content than the copy SY.deploy keeps of it:
    /// a change is a new version, and this one is not offered.
    pub fn differs_from_copy(&self, package: &StoredPackage) -> bool {
        let copy = self
            .copies
            .get(&(package.id.clone(), package.version.clone()));
        match (&package.checked, copy) {
            (Ok(parsed), Some(hash)) => parsed.hash != *hash,
            _ => false,
        }
    }

    /// Whether a package is offered: it passes its check, the withdrawals' file reads, the package
    /// is not withdrawn, and no copy SY.deploy keeps of its version holds another content.
    pub fn is_offered(&self, package: &StoredPackage) -> bool {
        package.checked.is_ok()
            && self.withdrawals.is_ok()
            && self.withdrawal(&package.id, &package.version).is_none()
            && !self.differs_from_copy(package)
    }

    /// Every package offered, with its check.
    pub fn offered(&self) -> impl Iterator<Item = (&StoredPackage, &ParsedPackage)> {
        self.packages
            .iter()
            .filter(|package| self.is_offered(package))
            .filter_map(|package| {
                package
                    .checked
                    .as_ref()
                    .ok()
                    .map(|parsed| (package, parsed))
            })
    }
}

/// Why a write to the stores was refused, or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// No store holds the version.
    NotFound(String),
    /// Fluxbee ships the version: it is withdrawn, never deleted, and a release takes another id.
    Shipped(String),
    /// The package does not pass its check.
    Invalid(String),
    /// Archi's store holds the version already: a version is released once.
    Exists(String),
    /// A release older than the versions Archi's store keeps.
    TooOld(String),
    /// A release of an id and version a deployment's copy holds with another content.
    InUse(String),
    /// The withdrawals' file does not read: nothing is written over it.
    WithdrawalsUnreadable(String),
    /// A file could not be written or removed.
    Unavailable(String),
}

impl StoreError {
    pub fn code(&self) -> &'static str {
        match self {
            StoreError::NotFound(_) => NOT_FOUND,
            StoreError::Shipped(_) => PACKAGE_SHIPPED,
            StoreError::Invalid(_) => PACKAGE_INVALID,
            StoreError::Exists(_) => PACKAGE_EXISTS,
            StoreError::TooOld(_) => VERSION_TOO_OLD,
            StoreError::InUse(_) => VERSION_IN_USE,
            StoreError::WithdrawalsUnreadable(_) => WITHDRAWALS_UNREADABLE,
            StoreError::Unavailable(_) => STORE_UNAVAILABLE,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            StoreError::NotFound(message)
            | StoreError::Shipped(message)
            | StoreError::Invalid(message)
            | StoreError::Exists(message)
            | StoreError::TooOld(message)
            | StoreError::InUse(message)
            | StoreError::WithdrawalsUnreadable(message)
            | StoreError::Unavailable(message) => message,
        }
    }
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

/// What a withdrawal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WithdrawOutcome {
    /// Withdrawn now.
    Withdrawn(Withdrawal),
    /// Withdrawn before, as it stays.
    AlreadyWithdrawn(Withdrawal),
}

/// What an offer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferOutcome {
    /// A withdrawn version, offered again now.
    Offered,
    /// A version no withdrawal named.
    AlreadyOffered,
}

/// A release checked against the stores, before it is written.
#[derive(Debug, Clone)]
pub struct ReleasePlan {
    pub id: String,
    pub version: String,
    pub parsed: ParsedPackage,
    /// The versions of the package the release removes, oldest first: Archi's store keeps
    /// `OWN_VERSIONS_KEPT`.
    pub removes: Vec<String>,
}

/// A release written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Released {
    pub path: PathBuf,
    /// The SHA-256 of the file's bytes.
    pub file_sha256: String,
    /// The versions it removed, oldest first.
    pub removed: Vec<String>,
    /// Why a version it was to remove stays, if one does.
    pub removal_errors: Vec<String>,
}

/// How a file is written: whole, over the one there, or once, never over another.
#[derive(Debug, Clone, Copy)]
enum Put {
    Whole,
    Once,
}

/// A file's check, by its store, its place and its bytes' SHA-256.
type CheckKey = (PackageStore, String, String, String);

/// What a file's bytes read as: the package, when it is a JSON object, and its check.
type Check = (Option<Value>, Result<ParsedPackage, String>);

/// The two stores, read through one reader.
pub struct PackageStores {
    system_dir: PathBuf,
    own_dir: PathBuf,
    /// SY.deploy's copies; none read when there is no such directory.
    copies_dir: Option<PathBuf>,
    /// Each file's check: a file is checked again only when its bytes change, and a refusal is
    /// logged once.
    checks: Mutex<BTreeMap<CheckKey, Check>>,
    /// One write at a time: a withdrawal, an offer, a deletion.
    writing: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl PackageStores {
    /// The stores where an installation keeps them, and SY.deploy's copies.
    pub fn installed() -> Self {
        Self::new(
            PathBuf::from(SYSTEM_PACKAGES_DIR),
            paths::state_dir().join(OWN_PACKAGES_SUBDIR),
        )
        .with_copies(paths::state_dir().join(DEPLOY_COPIES_SUBDIR))
    }

    pub fn new(system_dir: PathBuf, own_dir: PathBuf) -> Self {
        Self {
            system_dir,
            own_dir,
            copies_dir: None,
            checks: Mutex::new(BTreeMap::new()),
            writing: Mutex::new(()),
        }
    }

    /// The stores, read with SY.deploy's copies in `dir`.
    pub fn with_copies(mut self, dir: PathBuf) -> Self {
        self.copies_dir = Some(dir);
        self
    }

    pub fn system_dir(&self) -> &Path {
        &self.system_dir
    }

    pub fn own_dir(&self) -> &Path {
        &self.own_dir
    }

    /// Where a store keeps a version, whether or not it holds it.
    pub fn place(&self, store: PackageStore, id: &str, version: &str) -> PathBuf {
        let dir = match store {
            PackageStore::System => &self.system_dir,
            PackageStore::Own => &self.own_dir,
        };
        dir.join(id).join(format!("{version}.json"))
    }

    pub fn withdrawals_path(&self) -> PathBuf {
        self.own_dir.join(WITHDRAWALS_FILE)
    }

    /// Both stores and the withdrawals, as they are now.
    pub fn read(&self) -> Catalog {
        let mut checks = lock(&self.checks);
        let mut seen = BTreeSet::new();
        let mut packages = read_store(
            PackageStore::System,
            &self.system_dir,
            &mut checks,
            &mut seen,
        );
        let shipped: BTreeSet<(String, String)> = packages
            .iter()
            .map(|package| (package.id.clone(), package.version.clone()))
            .collect();
        for mut package in read_store(PackageStore::Own, &self.own_dir, &mut checks, &mut seen) {
            if shipped.contains(&(package.id.clone(), package.version.clone())) {
                package.checked = Err(format!(
                    "Fluxbee ships package {} {}: a release of the same id and version is left out",
                    package.id, package.version
                ));
            }
            packages.push(package);
        }
        checks.retain(|key, _| seen.contains(key));
        drop(checks);
        Catalog {
            packages,
            withdrawals: self.read_withdrawals(),
            copies: self.read_copies(),
        }
    }

    /// SY.deploy's copies, each version's content hash by id and version: none before SY.deploy
    /// keeps one. A copy that cannot be read is left out, with an ERROR.
    pub fn read_copies(&self) -> BTreeMap<(String, String), String> {
        let mut copies = BTreeMap::new();
        let Some(dir) = &self.copies_dir else {
            return copies;
        };
        let Ok(ids) = fs::read_dir(dir) else {
            return copies;
        };
        for entry in ids.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Some(id) = entry
                .file_name()
                .into_string()
                .ok()
                .filter(|id| visible(id))
            else {
                continue;
            };
            for (version, path) in versions_in(&entry.path()) {
                match fs::read(&path) {
                    Ok(bytes) => {
                        copies.insert((id.clone(), version), content_hash(&bytes));
                    }
                    Err(err) => tracing::error!(
                        package = %id,
                        version = %version,
                        error = %err,
                        "a copy SY.deploy keeps cannot be read: it is left out of the catalog's check"
                    ),
                }
            }
        }
        copies
    }

    /// The content hash of the copy SY.deploy keeps of a version, when it keeps one.
    fn copy_hash(&self, id: &str, version: &str) -> Option<String> {
        let path = self
            .copies_dir
            .as_ref()?
            .join(id)
            .join(format!("{version}.json"));
        fs::read(path).ok().map(|bytes| content_hash(&bytes))
    }

    /// The withdrawals: none while their file is not there, and why, when it does not read.
    pub fn read_withdrawals(&self) -> Result<Vec<Withdrawal>, String> {
        let path = self.withdrawals_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(format!("{} cannot be read: {err}", path.display())),
        };
        let file: WithdrawalsFile = serde_json::from_slice(&bytes)
            .map_err(|err| format!("{} does not read: {err}", path.display()))?;
        if file.withdrawn.iter().any(|withdrawal| {
            !is_package_token(&withdrawal.id) || !is_package_token(&withdrawal.version)
        }) {
            return Err(format!(
                "{} names a version that is no package's: an id and a version are 1 to 64 of \
                 [a-z0-9._-]",
                path.display()
            ));
        }
        Ok(file.withdrawn)
    }

    /// Withdraws a version a store holds: it is offered no more, whatever restarts, until it is
    /// offered again. One withdrawn already stays as it was. A version Fluxbee ships is withdrawn
    /// the same way.
    pub fn withdraw(
        &self,
        id: &str,
        version: &str,
        by: &str,
        at_ms: u64,
    ) -> Result<WithdrawOutcome, StoreError> {
        let _one_at_a_time = lock(&self.writing);
        let catalog = self.read();
        held(&catalog, id, version)?;
        let mut withdrawn = catalog
            .withdrawals
            .clone()
            .map_err(StoreError::WithdrawalsUnreadable)?;
        if let Some(before) = withdrawn
            .iter()
            .find(|withdrawal| withdrawal.id == id && withdrawal.version == version)
        {
            return Ok(WithdrawOutcome::AlreadyWithdrawn(before.clone()));
        }
        let withdrawal = Withdrawal {
            id: id.to_string(),
            version: version.to_string(),
            by: by.to_string(),
            at_ms,
        };
        withdrawn.push(withdrawal.clone());
        self.write_withdrawals(&catalog, withdrawn)?;
        Ok(WithdrawOutcome::Withdrawn(withdrawal))
    }

    /// Offers a withdrawn version again.
    pub fn offer(&self, id: &str, version: &str) -> Result<OfferOutcome, StoreError> {
        let _one_at_a_time = lock(&self.writing);
        let catalog = self.read();
        held(&catalog, id, version)?;
        let mut withdrawn = catalog
            .withdrawals
            .clone()
            .map_err(StoreError::WithdrawalsUnreadable)?;
        let before = withdrawn.len();
        withdrawn.retain(|withdrawal| !(withdrawal.id == id && withdrawal.version == version));
        if withdrawn.len() == before {
            return Ok(OfferOutcome::AlreadyOffered);
        }
        self.write_withdrawals(&catalog, withdrawn)?;
        Ok(OfferOutcome::Offered)
    }

    /// Deletes one of Archi's releases, and its withdrawal with it. A version Fluxbee ships is
    /// never deleted: it is withdrawn, and it leaves with the .deb that stops shipping it.
    pub fn delete_own(&self, id: &str, version: &str) -> Result<(), StoreError> {
        let _one_at_a_time = lock(&self.writing);
        let not_found =
            || StoreError::NotFound(format!("Archi's store holds no package {id} {version}"));
        if !is_package_token(id) || !is_package_token(version) {
            return Err(not_found());
        }
        let path = self.place(PackageStore::Own, id, version);
        match self.remove_own(id, version) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if self.place(PackageStore::System, id, version).is_file() {
                    return Err(StoreError::Shipped(format!(
                        "Fluxbee ships package {id} {version}: withdraw it; it leaves with the .deb \
                         that stops shipping it"
                    )));
                }
                return Err(not_found());
            }
            Err(err) => {
                return Err(StoreError::Unavailable(format!(
                    "{} cannot be removed: {err}",
                    path.display()
                )))
            }
        }
        // Deleted: its withdrawal goes with it. One that stays, as when its file cannot be
        // written, goes at the next write, and always before a release.
        if let Err(err) = self.drop_withdrawals_gone() {
            tracing::error!(
                package = %id,
                version = %version,
                error = %err,
                "a deleted version's withdrawal stays until the next write"
            );
        }
        Ok(())
    }

    /// A release checked against the stores, before it is written: the package's check where it
    /// would live, a version neither store holds, and the versions of it Archi's store would no
    /// longer keep. A release older than the versions kept is refused: it would be removed at once.
    /// So is any release while the withdrawals' file does not read, since nothing is offered then.
    pub fn check_release(&self, content: &Value) -> Result<ReleasePlan, StoreError> {
        if !content.is_object() {
            return Err(StoreError::Invalid(
                "a package is a JSON object".to_string(),
            ));
        }
        let named = |field: &str| {
            content
                .get(field)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let (id, version) = (named("id"), named("version"));
        if !is_package_token(id) || !is_package_token(version) {
            return Err(StoreError::Invalid(
                "a package's id and version are each 1 to 64 of [a-z0-9._-]".to_string(),
            ));
        }
        let parsed =
            check_in_place(PackageStore::Own, id, version, content).map_err(StoreError::Invalid)?;
        if self.place(PackageStore::System, id, version).exists() {
            return Err(StoreError::Shipped(format!(
                "Fluxbee ships package {id} {version}: a release takes another id"
            )));
        }
        if self.place(PackageStore::Own, id, version).exists() {
            return Err(StoreError::Exists(format!(
                "package {id} {version} is released already: a version is released once, and a \
                 new content takes a new version"
            )));
        }
        // A version a deployment runs or can go back to keeps its content: a change is a new
        // version, and the copy's own content is a restore.
        if self
            .copy_hash(id, version)
            .is_some_and(|copy| copy != parsed.hash)
        {
            return Err(StoreError::InUse(format!(
                "a deployment runs package {id} {version}, or can go back to it, with another \
                 content: a new content takes a new version"
            )));
        }
        let mut versions: Vec<String> = versions_in(&self.own_dir.join(id))
            .into_iter()
            .map(|(held, _)| held)
            .collect();
        versions.push(version.to_string());
        versions.sort_by(|a, b| compare_versions(a, b));
        let beyond = versions.len().saturating_sub(OWN_VERSIONS_KEPT);
        let kept = versions.split_off(beyond);
        if !kept.iter().any(|held| held == version) {
            return Err(StoreError::TooOld(format!(
                "Archi's store keeps {OWN_VERSIONS_KEPT} versions of a package, and {id} {version} is \
                 older than the ones it keeps ({}): a release takes a newer version",
                kept.join(", ")
            )));
        }
        self.read_withdrawals()
            .map_err(StoreError::WithdrawalsUnreadable)?;
        Ok(ReleasePlan {
            id: id.to_string(),
            version: version.to_string(),
            parsed,
            removes: versions,
        })
    }

    /// Writes a release once at its place, never over another, after checking it again: it is
    /// offered from that moment. Then it removes the oldest versions beyond the ones kept, with
    /// their withdrawals. Before the write, the withdrawals of versions no store holds go, so a
    /// release is never withdrawn by a line of a version gone.
    pub fn write_release(&self, content: &Value) -> Result<Released, StoreError> {
        let _one_at_a_time = lock(&self.writing);
        let plan = self.check_release(content)?;
        let (id, version) = (plan.id.as_str(), plan.version.as_str());
        self.drop_withdrawals_gone()?;
        let path = self.place(PackageStore::Own, id, version);
        let mut bytes = serde_json::to_vec_pretty(content).map_err(|err| {
            StoreError::Unavailable(format!("the package does not serialize: {err}"))
        })?;
        bytes.push(b'\n');
        match write_file(&path, &bytes, Put::Once) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(StoreError::Exists(format!(
                    "package {id} {version} is released already: a version is released once"
                )))
            }
            Err(err) => {
                return Err(StoreError::Unavailable(format!(
                    "{} cannot be written: {err}",
                    path.display()
                )))
            }
        }
        let mut removed = Vec::new();
        let mut removal_errors = Vec::new();
        for old in &plan.removes {
            match self.remove_own(id, old) {
                Ok(()) => removed.push(old.clone()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    let why = format!("{id} {old} stays: its file cannot be removed: {err}");
                    tracing::error!(package = %id, version = %old, error = %err, "{why}");
                    removal_errors.push(why);
                }
            }
        }
        if !removed.is_empty() {
            if let Err(err) = self.drop_withdrawals_gone() {
                tracing::error!(
                    package = %id,
                    error = %err,
                    "a removed version's withdrawal stays until the next write"
                );
            }
        }
        Ok(Released {
            path,
            file_sha256: sha256_hex(&bytes),
            removed,
            removal_errors,
        })
    }

    /// Removes one of Archi's releases' file, and its package's dir when it was the last.
    fn remove_own(&self, id: &str, version: &str) -> std::io::Result<()> {
        let path = self.place(PackageStore::Own, id, version);
        fs::remove_file(&path)?;
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir(dir);
        }
        Ok(())
    }

    /// Writes the withdrawals again without the lines of versions no store holds, when there are
    /// such lines and the file reads.
    fn drop_withdrawals_gone(&self) -> Result<(), StoreError> {
        let catalog = self.read();
        let withdrawn = catalog
            .withdrawals
            .clone()
            .map_err(StoreError::WithdrawalsUnreadable)?;
        if withdrawn
            .iter()
            .all(|withdrawal| catalog.holds(&withdrawal.id, &withdrawal.version))
        {
            return Ok(());
        }
        self.write_withdrawals(&catalog, withdrawn)
    }

    /// Writes the withdrawals whole, each of a version a store holds, by id and version.
    fn write_withdrawals(
        &self,
        catalog: &Catalog,
        mut withdrawn: Vec<Withdrawal>,
    ) -> Result<(), StoreError> {
        withdrawn.retain(|withdrawal| catalog.holds(&withdrawal.id, &withdrawal.version));
        withdrawn.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.version.cmp(&b.version)));
        let path = self.withdrawals_path();
        let mut bytes =
            serde_json::to_vec_pretty(&WithdrawalsFile { withdrawn }).map_err(|err| {
                StoreError::Unavailable(format!("the withdrawals do not serialize: {err}"))
            })?;
        bytes.push(b'\n');
        write_file(&path, &bytes, Put::Whole).map_err(|err| {
            StoreError::Unavailable(format!("{} cannot be written: {err}", path.display()))
        })
    }
}

/// A version a store holds, named by an id and a version that are packages' own.
fn held(catalog: &Catalog, id: &str, version: &str) -> Result<(), StoreError> {
    if is_package_token(id) && is_package_token(version) && catalog.holds(id, version) {
        Ok(())
    } else {
        Err(StoreError::NotFound(format!(
            "no store holds package {id} {version}"
        )))
    }
}

/// Writes a file so a reader never sees a part of it: its bytes go to a hidden temporary file
/// beside it, synced, which is then renamed over it (`Whole`) or linked in, which fails when the
/// place holds a file (`Once`).
fn write_file(path: &Path, bytes: &[u8], put: Put) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("the file has no directory"))?;
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temp = dir.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::set_permissions(&temp, fs::Permissions::from_mode(0o644))?;
        match put {
            Put::Whole => fs::rename(&temp, path),
            Put::Once => fs::hard_link(&temp, path),
        }
    })();
    if written.is_err() || matches!(put, Put::Once) {
        let _ = fs::remove_file(&temp);
    }
    written
}

fn too_large(bytes: usize) -> String {
    format!(
        "{PACKAGE_TOO_LARGE}: the package takes {bytes} bytes, more than the {PACKAGE_MAX_BYTES} a \
         package may take"
    )
}

/// The bytes a package takes serialized compact.
fn compact_len(package: &Value) -> usize {
    serde_json::to_vec(package)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX)
}

/// Every package of a store, each `<id>/<version>.json`, by id and version. A hidden file or dir,
/// a file that is not `.json`, a file at the store's top and a dir that cannot be read are not
/// packages.
fn read_store(
    store: PackageStore,
    dir: &Path,
    checks: &mut BTreeMap<CheckKey, Check>,
    seen: &mut BTreeSet<CheckKey>,
) -> Vec<StoredPackage> {
    let mut packages = Vec::new();
    let Ok(ids) = fs::read_dir(dir) else {
        return packages;
    };
    let mut id_dirs = ids
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .filter(|(name, _)| visible(name))
        .collect::<Vec<_>>();
    id_dirs.sort();
    for (id, id_dir) in id_dirs {
        for (version, path) in versions_in(&id_dir) {
            packages.push(read_package(store, &id, &version, &path, checks, seen));
        }
    }
    packages
}

/// A copy's content hash, as a package's: `sha256:` and the hex of its canonical bytes, which a
/// copy is.
fn content_hash(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

/// A name a store reads: never a hidden one.
fn visible(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.')
}

/// The versions in a package's dir, each a `<version>.json` file, by version as text.
fn versions_in(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(files) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut versions = files
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".json")?.to_string();
            visible(&stem).then(|| (stem, entry.path()))
        })
        .collect::<Vec<_>>();
    versions.sort();
    versions
}

/// Reads one package's file, and checks it once per content: a refusal is logged once.
fn read_package(
    store: PackageStore,
    id: &str,
    version: &str,
    path: &Path,
    checks: &mut BTreeMap<CheckKey, Check>,
    seen: &mut BTreeSet<CheckKey>,
) -> StoredPackage {
    let len = fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let bytes = if len > PACKAGE_FILE_MAX_BYTES {
        Err(too_large(usize::try_from(len).unwrap_or(usize::MAX)))
    } else {
        fs::read(path).map_err(|err| format!("the file cannot be read: {err}"))
    };
    let file_sha256 = match &bytes {
        Ok(bytes) => sha256_hex(bytes),
        Err(_) if len > PACKAGE_FILE_MAX_BYTES => format!("len:{len}"),
        Err(_) => "unreadable".to_string(),
    };
    let key = (
        store,
        id.to_string(),
        version.to_string(),
        file_sha256.clone(),
    );
    seen.insert(key.clone());
    let (content, checked) = match checks.get(&key) {
        Some(check) => check.clone(),
        None => {
            let check = match &bytes {
                Ok(bytes) => check_bytes(store, id, version, bytes),
                Err(why) => (None, Err(why.clone())),
            };
            if let Err(why) = &check.1 {
                tracing::warn!(
                    store = store.as_str(),
                    package = %id,
                    version = %version,
                    reason = %why,
                    "a package is left out of the catalog"
                );
            }
            checks.insert(key, check.clone());
            check
        }
    };
    StoredPackage {
        store,
        id: id.to_string(),
        version: version.to_string(),
        path: path.to_path_buf(),
        file_sha256,
        content,
        checked,
    }
}

/// What a package's bytes read as, and its check where it lives.
fn check_bytes(store: PackageStore, id: &str, version: &str, bytes: &[u8]) -> Check {
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(err) => return (None, Err(format!("the file is not JSON: {err}"))),
    };
    if !value.is_object() {
        return (None, Err("a package is a JSON object".to_string()));
    }
    let checked = check_in_place(store, id, version, &value);
    (Some(value), checked)
}

/// A package checked where it lives: its place, its origin, its size, and the package's check.
fn check_in_place(
    store: PackageStore,
    id: &str,
    version: &str,
    content: &Value,
) -> Result<ParsedPackage, String> {
    let named = |field: &str| content.get(field).and_then(Value::as_str);
    if named("id") != Some(id) || named("version") != Some(version) {
        return Err(format!(
            "its id and version are not its place's: a package lives at <id>/<version>.json, this \
             one at {id}/{version}.json"
        ));
    }
    if !is_package_token(id) || !is_package_token(version) {
        return Err("a package's id and version are 1 to 64 of [a-z0-9._-]".to_string());
    }
    let origin = named("origin").unwrap_or_default();
    match store {
        PackageStore::System if origin != "system" => {
            return Err(format!(
                "a package Fluxbee ships is of origin system, not '{origin}'"
            ))
        }
        PackageStore::Own if !OWN_ORIGINS.contains(&origin) => {
            return Err(format!(
                "a package Archi released is of origin custom or catalog, not '{origin}': system \
                 packages ship in the .deb"
            ))
        }
        _ => {}
    }
    let bytes = compact_len(content);
    if bytes > PACKAGE_MAX_BYTES {
        return Err(too_large(bytes));
    }
    parse_package_value(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PLAIN_ED: &str = include_str!("../packaging/solutions/plain-ed/7.json");

    /// A temporary root, removed at the test's end.
    struct Root(PathBuf);

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn stores() -> (Root, PackageStores) {
        let root = std::env::temp_dir().join(format!(
            "fb-package-store-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let stores = PackageStores::new(root.join("solutions"), root.join("state/packages"));
        (Root(root), stores)
    }

    fn shipped(version: &str) -> Value {
        let mut package: Value = serde_json::from_str(PLAIN_ED).expect("plain-ed is JSON");
        package["version"] = json!(version);
        package
    }

    fn release(id: &str, version: &str) -> Value {
        let mut package = shipped(version);
        package["id"] = json!(id);
        package["origin"] = json!("catalog");
        package
    }

    fn put(dir: &Path, id: &str, version: &str, package: &Value) {
        put_bytes(
            dir,
            id,
            version,
            &serde_json::to_vec_pretty(package).expect("serializes"),
        );
    }

    fn put_bytes(dir: &Path, id: &str, version: &str, bytes: &[u8]) {
        let path = dir.join(id).join(format!("{version}.json"));
        fs::create_dir_all(path.parent().expect("a dir")).expect("the dir");
        fs::write(&path, bytes).expect("written");
    }

    fn offered(catalog: &Catalog) -> Vec<(PackageStore, String, String)> {
        catalog
            .offered()
            .map(|(package, _)| (package.store, package.id.clone(), package.version.clone()))
            .collect()
    }

    fn entry(store: PackageStore, id: &str, version: &str) -> (PackageStore, String, String) {
        (store, id.to_string(), version.to_string())
    }

    fn code<T>(result: Result<T, StoreError>) -> Result<(), &'static str> {
        result.map(|_| ()).map_err(|err| err.code())
    }

    fn refusal<'a>(catalog: &'a Catalog, store: PackageStore, id: &str, version: &str) -> &'a str {
        catalog
            .packages
            .iter()
            .find(|package| {
                package.store == store && package.id == id && package.version == version
            })
            .and_then(StoredPackage::refusal)
            .unwrap_or_else(|| panic!("{id} {version} in {} is refused", store.as_str()))
    }

    #[test]
    fn an_installation_keeps_its_stores_where_both_nodes_read_them() {
        let stores = PackageStores::installed();
        assert_eq!(
            stores.system_dir(),
            Path::new("/usr/share/fluxbee/solutions")
        );
        assert_eq!(
            stores.own_dir(),
            Path::new("/var/lib/fluxbee/state/packages")
        );
        assert_eq!(
            stores.withdrawals_path(),
            PathBuf::from("/var/lib/fluxbee/state/packages/withdrawn.json")
        );
        assert_eq!(
            stores.place(PackageStore::Own, "billing", "2"),
            PathBuf::from("/var/lib/fluxbee/state/packages/billing/2.json")
        );
    }

    /// Every file the .deb installs at /usr/share/fluxbee/solutions is a package at its place, and
    /// the catalog offers each.
    #[test]
    fn every_package_the_deb_ships_is_offered() {
        let solutions = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/solutions");
        let mut files = Vec::new();
        for id_dir in fs::read_dir(&solutions)
            .expect("packaging/solutions")
            .flatten()
        {
            assert!(id_dir.path().is_dir(), "{}", id_dir.path().display());
            for file in fs::read_dir(id_dir.path())
                .expect("a package's dir")
                .flatten()
            {
                let name = file.file_name().into_string().expect("a name");
                assert!(
                    visible(&name) && name.ends_with(".json"),
                    "{}",
                    file.path().display()
                );
                files.push(format!("{}/{name}", id_dir.file_name().to_string_lossy()));
            }
        }
        files.sort();
        let (root, _) = stores();
        let shipped = PackageStores::new(solutions, root.0.join("state/packages"));
        let catalog = shipped.read();
        for package in &catalog.packages {
            assert_eq!(
                package.refusal(),
                None,
                "{} {}",
                package.id,
                package.version
            );
        }
        let mut offered: Vec<String> = catalog
            .offered()
            .map(|(package, _)| format!("{}/{}.json", package.id, package.version))
            .collect();
        offered.sort();
        assert_eq!(offered, files);
        assert_eq!(
            offered,
            ["chat-slack/1.json", "email-imap/2.json", "plain-ed/7.json"]
        );
    }

    #[test]
    fn both_stores_are_read_the_shipped_first_and_only_packages_count() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.own_dir(), "billing", "2", &release("billing", "2"));
        put(stores.own_dir(), "billing", "1", &release("billing", "1"));
        // Not packages: a file at the store's top (the withdrawals' among them), a hidden dir, a
        // hidden file, a file that is not .json.
        fs::write(stores.withdrawals_path(), b"{\"withdrawn\": []}\n").expect("written");
        put(stores.own_dir(), ".staging", "1", &release("staging", "1"));
        fs::write(stores.own_dir().join("billing/.3.json.x.tmp"), b"{}").expect("written");
        fs::write(stores.own_dir().join("billing/notes.txt"), b"notes").expect("written");

        let catalog = stores.read();
        let read: Vec<_> = catalog
            .packages
            .iter()
            .map(|package| (package.store, package.id.clone(), package.version.clone()))
            .collect();
        assert_eq!(
            read,
            vec![
                entry(PackageStore::System, "plain-ed", "6"),
                entry(PackageStore::Own, "billing", "1"),
                entry(PackageStore::Own, "billing", "2"),
            ]
        );
        assert_eq!(offered(&catalog), read);
        let plain = catalog.find("plain-ed", "6").expect("found");
        assert_eq!(plain.text("origin"), Some("system"));
        assert_eq!(
            plain.file_sha256,
            sha256_hex(&fs::read(stores.place(PackageStore::System, "plain-ed", "6")).unwrap())
        );
        assert!(plain
            .checked
            .as_ref()
            .is_ok_and(|parsed| parsed.hash.starts_with("sha256:")));
    }

    #[test]
    fn a_version_the_deb_drops_leaves_the_catalog() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.system_dir(), "plain-ed", "7", &shipped("7"));
        assert_eq!(offered(&stores.read()).len(), 2);

        fs::remove_file(stores.place(PackageStore::System, "plain-ed", "6")).expect("removed");
        assert_eq!(
            offered(&stores.read()),
            vec![entry(PackageStore::System, "plain-ed", "7")]
        );
    }

    #[test]
    fn a_withdrawn_version_stays_withdrawn_until_it_is_offered_again() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.own_dir(), "billing", "1", &release("billing", "1"));

        let withdrawal = Withdrawal {
            id: "billing".to_string(),
            version: "1".to_string(),
            by: "operator".to_string(),
            at_ms: 1000,
        };
        assert_eq!(
            stores.withdraw("billing", "1", "operator", 1000),
            Ok(WithdrawOutcome::Withdrawn(withdrawal.clone()))
        );
        assert_eq!(
            stores.withdraw("billing", "1", "someone else", 2000),
            Ok(WithdrawOutcome::AlreadyWithdrawn(withdrawal.clone()))
        );
        // A reader of its own, as after a restart, finds it withdrawn.
        let again = PackageStores::new(
            stores.system_dir().to_path_buf(),
            stores.own_dir().to_path_buf(),
        );
        let catalog = again.read();
        assert_eq!(catalog.withdrawal("billing", "1"), Some(&withdrawal));
        assert_eq!(
            offered(&catalog),
            vec![entry(PackageStore::System, "plain-ed", "6")]
        );
        // A shipped version is withdrawn the same way.
        assert!(matches!(
            stores.withdraw("plain-ed", "6", "operator", 3000),
            Ok(WithdrawOutcome::Withdrawn(_))
        ));
        assert!(offered(&stores.read()).is_empty());

        assert_eq!(stores.offer("billing", "1"), Ok(OfferOutcome::Offered));
        assert_eq!(
            stores.offer("billing", "1"),
            Ok(OfferOutcome::AlreadyOffered)
        );
        assert_eq!(
            offered(&again.read()),
            vec![entry(PackageStore::Own, "billing", "1")]
        );
        // Written whole: no temporary file is left beside it.
        let mut top: Vec<String> = fs::read_dir(stores.own_dir())
            .expect("read")
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        top.sort();
        assert_eq!(
            top,
            vec!["billing".to_string(), WITHDRAWALS_FILE.to_string()]
        );
    }

    #[test]
    fn a_withdrawal_or_an_offer_names_a_version_a_store_holds() {
        let (_root, stores) = stores();
        put(stores.own_dir(), "billing", "1", &release("billing", "1"));
        for (id, version) in [
            ("billing", "2"),
            ("nothing", "1"),
            ("..", "1"),
            ("billing", ""),
        ] {
            assert_eq!(
                stores
                    .withdraw(id, version, "operator", 1)
                    .map_err(|err| err.code()),
                Err(NOT_FOUND),
                "{id} {version}"
            );
            assert_eq!(
                stores.offer(id, version).map_err(|err| err.code()),
                Err(NOT_FOUND),
                "{id} {version}"
            );
        }
        assert!(!stores.withdrawals_path().exists());
    }

    #[test]
    fn a_withdrawals_file_that_does_not_read_offers_nothing_and_takes_no_write() {
        for bad in [
            &b"{not json"[..],
            &b"{\"withdrawn\": [], \"more\": 1}"[..],
            &b"{\"withdrawn\": [{\"id\": \"Billing\", \"version\": \"1\", \"by\": \"x\", \"at_ms\": 1}]}"[..],
        ] {
            let (_root, stores) = stores();
            put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
            put(stores.own_dir(), "billing", "1", &release("billing", "1"));
            fs::write(stores.withdrawals_path(), bad).expect("written");

            let catalog = stores.read();
            assert!(catalog.withdrawals.is_err());
            assert!(offered(&catalog).is_empty());
            assert_eq!(
                stores.withdraw("billing", "1", "operator", 1).map_err(|err| err.code()),
                Err(WITHDRAWALS_UNREADABLE)
            );
            assert_eq!(
                stores.offer("billing", "1").map_err(|err| err.code()),
                Err(WITHDRAWALS_UNREADABLE)
            );
            assert_eq!(
                code(stores.write_release(&release("billing", "2"))),
                Err(WITHDRAWALS_UNREADABLE)
            );
            assert!(!stores.place(PackageStore::Own, "billing", "2").exists());
            assert_eq!(fs::read(stores.withdrawals_path()).expect("read"), bad);
        }
    }

    #[test]
    fn a_package_that_does_not_pass_is_left_out_with_why() {
        let (_root, stores) = stores();
        let own = stores.own_dir().to_path_buf();
        put_bytes(&own, "notjson", "1", b"{");
        put_bytes(&own, "array", "1", b"[]");
        put(&own, "elsewhere", "1", &release("billing", "1"));
        // Archi's release of origin system, and a shipped package of origin catalog.
        let mut posing = shipped("1");
        posing["id"] = json!("posing");
        put(&own, "posing", "1", &posing);
        put(
            stores.system_dir(),
            "plain-ed",
            "9",
            &release("plain-ed", "9"),
        );
        let mut large = release("large", "1");
        large["description"] = json!("x".repeat(PACKAGE_MAX_BYTES));
        put(&own, "large", "1", &large);
        let mut unknown = release("unknown", "1");
        unknown["kind"] = json!("nope");
        put(&own, "unknown", "1", &unknown);
        put(&own, "Upper", "1", &release("Upper", "1"));
        let huge = PACKAGE_FILE_MAX_BYTES as usize + 1;
        put_bytes(&own, "huge", "1", &vec![b' '; huge]);

        let catalog = stores.read();
        assert!(offered(&catalog).is_empty());
        assert_eq!(
            catalog
                .find("huge", "1")
                .map(|package| package.file_sha256.as_str()),
            Some(format!("len:{huge}").as_str())
        );
        assert!(refusal(&catalog, PackageStore::Own, "huge", "1").starts_with(PACKAGE_TOO_LARGE));
        let own_refusal = |id: &str| refusal(&catalog, PackageStore::Own, id, "1").to_string();
        assert!(own_refusal("notjson").contains("not JSON"));
        assert!(own_refusal("array").contains("a JSON object"));
        assert!(own_refusal("elsewhere").contains("not its place's"));
        assert!(own_refusal("posing").contains("custom or catalog, not 'system'"));
        assert!(refusal(&catalog, PackageStore::System, "plain-ed", "9")
            .contains("of origin system, not 'catalog'"));
        assert!(own_refusal("large").starts_with(PACKAGE_TOO_LARGE));
        assert!(!own_refusal("unknown").is_empty());
        assert!(own_refusal("Upper").contains("1 to 64 of [a-z0-9._-]"));
    }

    #[test]
    fn a_release_of_an_id_and_version_fluxbee_ships_is_left_out() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.own_dir(), "plain-ed", "6", &release("plain-ed", "6"));

        let catalog = stores.read();
        assert!(refusal(&catalog, PackageStore::Own, "plain-ed", "6").contains("Fluxbee ships"));
        assert_eq!(
            catalog.find("plain-ed", "6").map(|package| package.store),
            Some(PackageStore::System)
        );
        assert_eq!(
            offered(&catalog),
            vec![entry(PackageStore::System, "plain-ed", "6")]
        );
    }

    #[test]
    fn a_file_is_checked_again_when_its_bytes_change() {
        let (_root, stores) = stores();
        let own = stores.own_dir().to_path_buf();
        put(&own, "billing", "1", &release("billing", "1"));
        assert_eq!(offered(&stores.read()).len(), 1);

        let mut broken = release("billing", "1");
        broken["kind"] = json!("nope");
        put(&own, "billing", "1", &broken);
        assert!(offered(&stores.read()).is_empty());

        put(&own, "billing", "1", &release("billing", "1"));
        assert_eq!(offered(&stores.read()).len(), 1);
        assert_eq!(
            lock(&stores.checks).len(),
            1,
            "only what was read now is kept"
        );
    }

    #[test]
    fn a_deletion_takes_one_of_archis_releases_and_its_withdrawal() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.own_dir(), "billing", "1", &release("billing", "1"));
        put(stores.own_dir(), "billing", "2", &release("billing", "2"));
        stores
            .withdraw("billing", "1", "operator", 1)
            .expect("withdrawn");
        stores
            .withdraw("billing", "2", "operator", 2)
            .expect("withdrawn");

        assert_eq!(stores.delete_own("billing", "1"), Ok(()));
        assert!(!stores.place(PackageStore::Own, "billing", "1").exists());
        let catalog = stores.read();
        assert!(!catalog.holds("billing", "1"));
        assert_eq!(
            catalog
                .withdrawals
                .as_ref()
                .expect("reads")
                .iter()
                .map(|withdrawal| withdrawal.version.as_str())
                .collect::<Vec<_>>(),
            vec!["2"]
        );
        assert_eq!(
            stores.delete_own("billing", "1").map_err(|err| err.code()),
            Err(NOT_FOUND)
        );
        assert_eq!(
            stores.delete_own("plain-ed", "6").map_err(|err| err.code()),
            Err(PACKAGE_SHIPPED)
        );
        assert_eq!(
            stores.delete_own("..", "1").map_err(|err| err.code()),
            Err(NOT_FOUND)
        );
        assert!(stores.place(PackageStore::System, "plain-ed", "6").exists());

        assert_eq!(stores.delete_own("billing", "2"), Ok(()));
        assert!(!stores.own_dir().join("billing").exists());
        assert_eq!(stores.read().withdrawals, Ok(Vec::new()));
    }

    #[test]
    fn a_release_is_written_once_and_offered_from_that_moment() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        let billing = release("billing", "1");
        let plan = stores.check_release(&billing).expect("passes");
        assert_eq!((plan.id.as_str(), plan.version.as_str()), ("billing", "1"));
        assert!(plan.removes.is_empty());
        assert!(plan.parsed.hash.starts_with("sha256:"));

        let released = stores.write_release(&billing).expect("written");
        assert_eq!(
            released.path,
            stores.place(PackageStore::Own, "billing", "1")
        );
        assert_eq!(
            released.file_sha256,
            sha256_hex(&fs::read(&released.path).expect("read"))
        );
        assert!(released.removed.is_empty() && released.removal_errors.is_empty());
        assert!(offered(&stores.read()).contains(&entry(PackageStore::Own, "billing", "1")));

        // Never over another, the same content or not.
        let mut changed = billing.clone();
        changed["description"] = json!("Billing, changed");
        assert_eq!(code(stores.write_release(&billing)), Err(PACKAGE_EXISTS));
        assert_eq!(code(stores.check_release(&changed)), Err(PACKAGE_EXISTS));
        // An id and version Fluxbee ships takes another id.
        assert_eq!(
            code(stores.check_release(&release("plain-ed", "6"))),
            Err(PACKAGE_SHIPPED)
        );
        // A package that does not pass its check is never written.
        let mut system = release("other", "1");
        system["origin"] = json!("system");
        let mut unknown = release("other", "1");
        unknown["kind"] = json!("nope");
        let mut nameless = release("other", "1");
        nameless.as_object_mut().expect("an object").remove("id");
        let mut large = release("other", "1");
        large["description"] = json!("x".repeat(PACKAGE_MAX_BYTES));
        for bad in [system, unknown, nameless, large, json!([])] {
            assert_eq!(code(stores.write_release(&bad)), Err(PACKAGE_INVALID));
        }
        assert!(!stores.own_dir().join("other").exists());
        // No temporary file is left beside it.
        let names: Vec<String> = fs::read_dir(stores.own_dir().join("billing"))
            .expect("read")
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        assert_eq!(names, vec!["1.json".to_string()]);
    }

    #[test]
    fn archis_store_keeps_three_versions_and_a_fourth_removes_the_oldest() {
        let (_root, stores) = stores();
        for version in ["8", "9", "10"] {
            stores
                .write_release(&release("billing", version))
                .expect("written");
        }
        stores
            .withdraw("billing", "8", "operator", 1)
            .expect("withdrawn");
        // Versions compare as numbers: 8 is the oldest, not 10.
        assert_eq!(
            stores
                .check_release(&release("billing", "11"))
                .expect("passes")
                .removes,
            vec!["8".to_string()]
        );
        // One older than the three kept would be removed at once.
        assert_eq!(
            code(stores.check_release(&release("billing", "7"))),
            Err(VERSION_TOO_OLD)
        );

        let released = stores
            .write_release(&release("billing", "11"))
            .expect("written");
        assert_eq!(released.removed, vec!["8".to_string()]);
        assert!(released.removal_errors.is_empty());
        let catalog = stores.read();
        assert_eq!(
            offered(&catalog),
            vec![
                entry(PackageStore::Own, "billing", "10"),
                entry(PackageStore::Own, "billing", "11"),
                entry(PackageStore::Own, "billing", "9"),
            ]
        );
        assert_eq!(catalog.withdrawals, Ok(Vec::new()));
        // Each package keeps its own three.
        assert!(stores
            .check_release(&release("other", "1"))
            .expect("passes")
            .removes
            .is_empty());
    }

    #[test]
    fn a_release_is_never_withdrawn_by_a_line_of_a_version_gone() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        stores
            .withdraw("plain-ed", "6", "operator", 1)
            .expect("withdrawn");
        // The .deb stops shipping it, and Archi releases the same id and version.
        fs::remove_file(stores.place(PackageStore::System, "plain-ed", "6")).expect("removed");
        stores
            .write_release(&release("plain-ed", "6"))
            .expect("written");

        let catalog = stores.read();
        assert_eq!(catalog.withdrawals, Ok(Vec::new()));
        assert_eq!(
            offered(&catalog),
            vec![entry(PackageStore::Own, "plain-ed", "6")]
        );
    }

    #[test]
    fn a_withdrawal_of_a_version_no_store_holds_goes_at_the_next_write() {
        let (_root, stores) = stores();
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        put(stores.own_dir(), "billing", "1", &release("billing", "1"));
        stores
            .withdraw("plain-ed", "6", "operator", 1)
            .expect("withdrawn");

        // The .deb stops shipping it.
        fs::remove_file(stores.place(PackageStore::System, "plain-ed", "6")).expect("removed");
        stores
            .withdraw("billing", "1", "operator", 2)
            .expect("withdrawn");
        let withdrawn = stores.read_withdrawals().expect("reads");
        assert_eq!(
            withdrawn
                .iter()
                .map(|withdrawal| (withdrawal.id.as_str(), withdrawal.version.as_str()))
                .collect::<Vec<_>>(),
            vec![("billing", "1")]
        );
    }

    /// The catalog's corner (docs/deployment-versions-v1.md §3.5): a version SY.deploy keeps a
    /// copy of keeps its content. A release of its id and version with another content is
    /// refused, the copy's own content is a restore and is taken, and a store's file that holds
    /// another content than the copy (an old corner, or a .deb's) is not offered.
    #[test]
    fn a_version_a_copy_holds_keeps_its_content() {
        let (root, stores) = stores();
        let copies = root.0.join("state/sy-deploy/sources");
        let stores = stores.with_copies(copies.clone());
        let kept = release("billing", "1");
        let canonical = crate::solution_package::parse_package_value(&kept)
            .expect("a package")
            .canonical;
        put_bytes(&copies, "billing", "1", &canonical);
        stores.write_release(&kept).expect("released");
        assert_eq!(
            offered(&stores.read()),
            vec![entry(PackageStore::Own, "billing", "1")]
        );

        // Deleted, then released again with another content: refused, nothing written.
        stores.delete_own("billing", "1").expect("deleted");
        let mut changed = kept.clone();
        changed["title"] = json!("Billing, changed");
        let refused = stores.write_release(&changed).expect_err("refused");
        assert_eq!(refused.code(), VERSION_IN_USE, "{refused}");
        assert!(!stores.place(PackageStore::Own, "billing", "1").exists());
        assert!(matches!(
            stores.check_release(&changed),
            Err(StoreError::InUse(_))
        ));
        // Its own content again: a restore.
        stores.write_release(&kept).expect("restored");
        assert_eq!(
            offered(&stores.read()),
            vec![entry(PackageStore::Own, "billing", "1")]
        );

        // A file put by hand with another content, and a shipped one: neither is offered.
        put(stores.own_dir(), "billing", "1", &changed);
        put(stores.system_dir(), "plain-ed", "6", &shipped("6"));
        let mut other_ed = shipped("6");
        other_ed["title"] = json!("Another plain ED");
        let other = crate::solution_package::parse_package_value(&other_ed)
            .expect("a package")
            .canonical;
        put_bytes(&copies, "plain-ed", "6", &other);
        let catalog = stores.read();
        assert!(offered(&catalog).is_empty(), "{:?}", offered(&catalog));
        assert!(catalog
            .packages
            .iter()
            .all(|package| catalog.differs_from_copy(package)));
        assert_eq!(catalog.copies.len(), 2);
    }
}
