//! Archi's CI of deployable packages (docs/digital-executive-v1-stage-3.md §2, §11;
//! docs/package-catalog-one-store-v1.md): the packages SY.deploy deploys, in its format.
//!
//! - **Two stores, one reader.** The packages Fluxbee ships, which the .deb installs read-only
//!   (`/usr/share/fluxbee/solutions/<id>/<version>.json`, `system`), and Archi's releases, each
//!   written once (`<state dir>/packages/<id>/<version>.json`, `own`). Archi and SY.deploy read
//!   them through the core library's one reader (`json_router::package_store`), so what Archi
//!   lists as offered is what SY.deploy offers, read from the same files: nothing is published.
//!   SY.deploy copies a version only when an order takes it, for that order's deployment.
//! - **SY.deploy's copies** are read too (docs/deployment-versions-v1.md §3.5): the versions its
//!   deployments run or can go back to. A version a store holds with another content than its copy
//!   is not offered, and the listing says why; a release of an id and version a copy holds with
//!   another content is refused at its staging (`VERSION_IN_USE`, "a new content takes a new
//!   version"), and one with the copy's own content is a restore, and is taken.
//! - **A release** (`release_package`, from the chat): checked whole when it is staged, with the
//!   library's check, so a refusal comes with its reason before the operator's CONFIRM. CONFIRM
//!   writes it once, and SY.deploy offers it from that moment. Archi's store keeps three versions
//!   of a package: the CONFIRM names the oldest a release removes.
//! - **Withdraw, offer again, delete** are the operator's SCMDs, which Archi answers on its store
//!   and records in the chat's operations table, never the AI's (`sy_architect.rs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use json_router::package_store::{
    Catalog, OfferOutcome, PackageStore, PackageStores, Released, StoreError, StoredPackage,
    WithdrawOutcome, DEPLOY_COPIES_SUBDIR, OWN_PACKAGES_SUBDIR, OWN_VERSIONS_KEPT,
    SYSTEM_PACKAGES_DIR,
};
use serde_json::{json, Value};

/// The kinds a release takes (contracts §1): a connection is not released from the chat.
pub const RELEASE_KINDS: &[&str] = &["executive", "capability", "infrastructure"];

/// The operator's change to a version of the CI (docs/package-catalog-one-store-v1.md §5 P2), an
/// SCMD Archi answers on its own store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageChange {
    /// Offered no more, whatever restarts, until it is offered again.
    Withdraw,
    /// A withdrawn version offered again.
    Offer,
    /// One of Archi's releases deleted. A version Fluxbee ships is withdrawn instead.
    Delete,
}

impl PackageChange {
    /// The SCMD's action, as its answer and the chat's operations table name it.
    pub fn action(self) -> &'static str {
        match self {
            PackageChange::Withdraw => "architect_package_withdraw",
            PackageChange::Offer => "architect_package_offer",
            PackageChange::Delete => "architect_package_delete",
        }
    }
}

/// Whether SY.deploy offers a version the listing shows, and if not, why: what an offer says
/// after it.
fn offered_or_why_not(entry: &Value) -> String {
    let reason = entry["reason"].as_str().unwrap_or("no reason given");
    match entry["state"].as_str() {
        Some("offered") => "SY.deploy offers it from now on.".to_string(),
        Some("refused") => format!("SY.deploy still leaves it out: {reason}."),
        Some(_) => format!("SY.deploy does not offer it: {reason}."),
        None => "Its state is unknown.".to_string(),
    }
}

/// A package as the listing shows it: what it is, where it lives, and its state. `offered`, as
/// SY.deploy offers it; `withdrawn`, by the operator (by whom, when); `refused`, as it does not
/// pass its check (why); `not_offered`, while the withdrawals' file does not read, which offers
/// nothing, or when a deployment runs its version, or can go back to it, with another content.
fn listing_entry(catalog: &Catalog, package: &StoredPackage) -> Value {
    let mut entry = json!({
        "id": package.id,
        "version": package.version,
        "kind": package.text("kind"),
        "origin": package.text("origin"),
        "title": package.text("title"),
        "store": package.store,
        "path": package.path.display().to_string(),
    });
    if let Some(offered_to) = package
        .content
        .as_ref()
        .and_then(|content| content.get("offered_to"))
    {
        entry["offered_to"] = offered_to.clone();
    }
    if let Some(why) = package.refusal() {
        entry["state"] = json!("refused");
        entry["reason"] = json!(why);
    } else if catalog.withdrawals.is_err() {
        entry["state"] = json!("not_offered");
        entry["reason"] =
            json!("the withdrawals' file does not read: nothing is offered until it does");
    } else if catalog.differs_from_copy(package) {
        entry["state"] = json!("not_offered");
        entry["reason"] = json!(format!(
            "a deployment runs {} {}, or can go back to it, with another content than this file's: \
             a change is a new version",
            package.id, package.version
        ));
    } else if let Some(withdrawal) = catalog.withdrawal(&package.id, &package.version) {
        entry["state"] = json!("withdrawn");
        entry["withdrawn_by"] = json!(withdrawal.by);
        entry["withdrawn_at_ms"] = json!(withdrawal.at_ms);
    } else {
        entry["state"] = json!("offered");
    }
    entry
}

/// A release staged for the operator's CONFIRM (`PackageCi::stage_release`).
#[derive(Debug, Clone)]
pub struct PendingRelease {
    pub package: Value,
    pub id: String,
    pub version: String,
    pub kind: String,
    pub origin: String,
    pub bytes: usize,
    /// Where CONFIRM writes it.
    pub path: PathBuf,
    /// The versions of the package CONFIRM removes, oldest first: Archi's store keeps three.
    pub removes: Vec<String>,
}

impl PendingRelease {
    /// What the release is, for the chat: its id, version, kind, origin, title, whom it is
    /// offered to, its nodes, where it goes and the versions it removes.
    pub fn view(&self) -> Value {
        let nodes = self
            .package
            .get("nodes")
            .and_then(Value::as_array)
            .map(|nodes| {
                nodes
                    .iter()
                    .map(|node| {
                        json!({
                            "role": node.get("role"),
                            "kind": node.get("kind"),
                            "work_role": node.get("work_role"),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        json!({
            "id": self.id,
            "version": self.version,
            "kind": self.kind,
            "origin": self.origin,
            "title": self.package.get("title"),
            "offered_to": self.package.get("offered_to"),
            "nodes": nodes,
            "bytes": self.bytes,
            "path": self.path.display().to_string(),
            "removes": self.removes,
        })
    }

    /// The chat's line for the staged release, ending with how to confirm it.
    pub fn staged_message(&self) -> String {
        let offered = match self.package.get("offered_to") {
            Some(offered) => offered.to_string(),
            None => "nobody named".to_string(),
        };
        let nodes = self
            .package
            .get("nodes")
            .and_then(Value::as_array)
            .map(|nodes| {
                nodes
                    .iter()
                    .map(|node| {
                        let field = |name: &str| node.get(name).and_then(Value::as_str);
                        format!(
                            "{} ({} {})",
                            field("role").unwrap_or("?"),
                            field("kind").unwrap_or("?"),
                            field("work_role").unwrap_or("?")
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let removes = if self.removes.is_empty() {
            String::new()
        } else {
            format!(
                " Archi's store keeps {OWN_VERSIONS_KEPT} versions of a package, so CONFIRM also \
                 removes {id} {versions}: SY.deploy offers it no more, and the deployments that \
                 run it keep running on their copies.",
                id = self.id,
                versions = self.removes.join(", "),
            )
        };
        format!(
            "Package {id} {version} is ready to release: a {kind} of origin {origin}, offered to \
             {offered}, with {count} node(s): {nodes}. It passes the package's check. CONFIRM \
             writes it once to {path}, and SY.deploy offers it from that moment.{removes} Reply \
             CONFIRM to release it or CANCEL to discard.",
            id = self.id,
            version = self.version,
            kind = self.kind,
            origin = self.origin,
            count = nodes.len(),
            nodes = if nodes.is_empty() {
                "none".to_string()
            } else {
                nodes.join(", ")
            },
            path = self.path.display(),
        )
    }
}

/// What a confirmed release did (`PackageCi::confirm_release`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseResult {
    /// Not written: nothing was released.
    NotWritten(String),
    /// Written once: SY.deploy offers it.
    Released(Released),
}

impl ReleaseResult {
    /// The chat's status and line for it.
    pub fn message(&self, id: &str, version: &str) -> (&'static str, String) {
        match self {
            ReleaseResult::NotWritten(why) => (
                "error",
                format!("Package {id} {version} was not released: {why}."),
            ),
            ReleaseResult::Released(released) => {
                let mut message = format!(
                    "Package {id} {version} is released: written to {}, and SY.deploy offers it \
                     from now on.",
                    released.path.display()
                );
                if !released.removed.is_empty() {
                    message.push_str(&format!(
                        " Archi's store keeps {OWN_VERSIONS_KEPT} versions of a package: {id} {} \
                         was removed, and the deployments that run it keep running on their \
                         copies.",
                        released.removed.join(", ")
                    ));
                }
                for error in &released.removal_errors {
                    message.push_str(&format!(" {error}."));
                }
                ("ok", message)
            }
        }
    }
}

/// Archi's CI: the package stores, as Archi and SY.deploy read them, and the releases staged in
/// the chat.
pub struct PackageCi {
    stores: PackageStores,
    /// A release staged for the operator's CONFIRM, by chat session.
    pending: std::sync::Mutex<HashMap<String, PendingRelease>>,
}

impl PackageCi {
    pub fn new(system_dir: PathBuf, own_dir: PathBuf) -> Self {
        Self {
            stores: PackageStores::new(system_dir, own_dir),
            pending: std::sync::Mutex::new(HashMap::new()),
        }
    }

    /// The CI of an Archi whose state dir is `state_dir`: the shipped packages where the .deb
    /// installs them, and SY.deploy's copies under the same state dir.
    pub fn for_state_dir(state_dir: &Path) -> Self {
        Self::new(
            PathBuf::from(SYSTEM_PACKAGES_DIR),
            state_dir.join(OWN_PACKAGES_SUBDIR),
        )
        .with_copies(state_dir.join(DEPLOY_COPIES_SUBDIR))
    }

    /// The CI, read with SY.deploy's copies in `dir`.
    pub fn with_copies(mut self, dir: PathBuf) -> Self {
        self.stores = self.stores.with_copies(dir);
        self
    }

    /// The CI's listing (the tool's and the SCMD's): both stores, each package with its state.
    pub fn listing(&self) -> Value {
        let catalog = self.stores.read();
        let packages = catalog
            .packages
            .iter()
            .map(|package| listing_entry(&catalog, package))
            .collect::<Vec<_>>();
        let mut listing = json!({
            "status": "ok",
            "system_dir": self.stores.system_dir().display().to_string(),
            "own_dir": self.stores.own_dir().display().to_string(),
            "count": packages.len(),
            "packages": packages,
        });
        if let Err(why) = &catalog.withdrawals {
            listing["withdrawals_error"] = json!(why);
        }
        listing
    }

    /// One package of the CI as the listing shows it, by id and version: the shipped one first.
    pub fn entry(&self, id: &str, version: &str) -> Option<Value> {
        let catalog = self.stores.read();
        let package = catalog.find(id, version)?;
        Some(listing_entry(&catalog, package))
    }

    /// The operator's change to a version, by `by` at `at_ms`, answered as an SCMD is: `status`
    /// (`ok`, `not_found`, `error`) and `action`, with the `payload` (whether it changed anything,
    /// what it did, and the version as the listing shows it after, null once deleted), or the
    /// store's `error_code` and `error_detail`.
    pub fn change(
        &self,
        change: PackageChange,
        id: &str,
        version: &str,
        by: &str,
        at_ms: u64,
    ) -> Value {
        let done = match change {
            PackageChange::Withdraw => {
                self.stores
                    .withdraw(id, version, by, at_ms)
                    .map(|outcome| match outcome {
                        WithdrawOutcome::Withdrawn(_) => (
                            true,
                            format!(
                                "{id} {version} is withdrawn: SY.deploy offers it no more, \
                                 whatever restarts, until it is offered again, and the \
                                 deployments that run it keep running on their copies."
                            ),
                        ),
                        WithdrawOutcome::AlreadyWithdrawn(before) => (
                            false,
                            format!(
                                "{id} {version} was withdrawn already, by {} at {} ms: nothing \
                                 changed.",
                                before.by, before.at_ms
                            ),
                        ),
                    })
            }
            PackageChange::Offer => self.stores.offer(id, version).map(|outcome| match outcome {
                OfferOutcome::Offered => (true, format!("{id} {version} is withdrawn no more.")),
                OfferOutcome::AlreadyOffered => (
                    false,
                    format!("No withdrawal names {id} {version}: nothing changed."),
                ),
            }),
            PackageChange::Delete => self.stores.delete_own(id, version).map(|()| {
                (
                    true,
                    format!(
                        "Archi's release {id} {version} is deleted: SY.deploy offers it no more, \
                         and the deployments that run it keep running on their copies."
                    ),
                )
            }),
        };
        match done {
            Ok((changed, mut message)) => {
                let entry = self.entry(id, version);
                if change == PackageChange::Offer {
                    message.push(' ');
                    message.push_str(&match entry.as_ref() {
                        Some(entry) => offered_or_why_not(entry),
                        None => "No store holds it any more.".to_string(),
                    });
                }
                json!({
                    "status": "ok",
                    "action": change.action(),
                    "payload": {
                        "id": id,
                        "version": version,
                        "changed": changed,
                        "message": message,
                        "package": entry,
                    },
                })
            }
            Err(err) => json!({
                "status": if matches!(err, StoreError::NotFound(_)) { "not_found" } else { "error" },
                "action": change.action(),
                "error_code": err.code(),
                "error_detail": err.message(),
            }),
        }
    }

    /// One package of the CI, whole, by id and version: the shipped one first.
    pub fn package(&self, id: &str, version: &str) -> Option<Value> {
        let catalog = self.stores.read();
        let package = catalog.find(id, version)?;
        let mut entry = listing_entry(&catalog, package);
        entry["content"] = package.content.clone().unwrap_or(Value::Null);
        Some(entry)
    }

    /// What Archi's status keeps of its CI: how many packages SY.deploy offers and how many are
    /// withdrawn, each refused with why, and why the withdrawals' file does not read, if it does
    /// not.
    pub fn summary(&self) -> Value {
        let catalog = self.stores.read();
        let mut offered = 0;
        let mut withdrawn = 0;
        let mut refused = Vec::new();
        for package in &catalog.packages {
            if let Some(why) = package.refusal() {
                refused.push(json!({
                    "store": package.store,
                    "id": package.id,
                    "version": package.version,
                    "reason": why,
                }));
            } else if catalog.withdrawal(&package.id, &package.version).is_some() {
                withdrawn += 1;
            } else if catalog.withdrawals.is_ok() {
                offered += 1;
            }
        }
        json!({
            "offered": offered,
            "withdrawn": withdrawn,
            "refused": refused,
            "withdrawals_error": catalog.withdrawals.err(),
        })
    }

    /// Checks a package for a release and stages it for `session_id`'s CONFIRM, in place of any
    /// release staged there before: the library's whole check where it would live (an object
    /// whose id and version are 1 to 64 of `[a-z0-9._-]`, its origin `custom` or `catalog`, at
    /// most 128 KiB, and the package's check), a version neither store holds, one not older than
    /// the three Archi's store keeps, and a kind a release takes.
    pub fn stage_release(
        &self,
        session_id: &str,
        package: Value,
    ) -> Result<PendingRelease, String> {
        self.discard_release(session_id);
        let release = self.release_candidate(package)?;
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(session_id.to_string(), release.clone());
        Ok(release)
    }

    fn release_candidate(&self, package: Value) -> Result<PendingRelease, String> {
        let plan = self
            .stores
            .check_release(&package)
            .map_err(|err| err.to_string())?;
        let kind = plan.parsed.package.kind.as_str();
        if !RELEASE_KINDS.contains(&kind) {
            return Err(format!(
                "a release's kind is one of {}, not '{kind}'",
                RELEASE_KINDS.join(", ")
            ));
        }
        Ok(PendingRelease {
            kind: kind.to_string(),
            origin: plan.parsed.package.offer.origin.as_str().to_string(),
            bytes: serde_json::to_vec(&package)
                .map(|bytes| bytes.len())
                .unwrap_or_default(),
            path: self
                .stores
                .place(PackageStore::Own, &plan.id, &plan.version),
            removes: plan.removes,
            id: plan.id,
            version: plan.version,
            package,
        })
    }

    /// The release staged for `session_id`, if any, taken out for its CONFIRM.
    pub fn take_release(&self, session_id: &str) -> Option<PendingRelease> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session_id)
    }

    /// Drops the release staged for `session_id`; true when there was one.
    pub fn discard_release(&self, session_id: &str) -> bool {
        self.take_release(session_id).is_some()
    }

    /// The release staged for `session_id`, as the chat shows it.
    pub fn staged_release(&self, session_id: &str) -> Option<PendingRelease> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session_id)
            .cloned()
    }

    /// A confirmed release: checked again, written once to Archi's store, and offered from that
    /// moment; the oldest versions beyond the three kept removed.
    pub fn confirm_release(&self, release: &PendingRelease) -> ReleaseResult {
        match self.stores.write_release(&release.package) {
            Ok(released) => ReleaseResult::Released(released),
            Err(err) => ReleaseResult::NotWritten(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    const PLAIN_ED_4: &str = include_str!("../../../packaging/solutions/plain-ed/4.json");
    const EMAIL_IMAP_2: &str = include_str!("../../../packaging/solutions/email-imap/2.json");

    /// A scratch dir with a system store and an own store.
    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "fluxbee-package-ci-{}",
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(root.join("system")).expect("system dir");
            fs::create_dir_all(root.join("state")).expect("state dir");
            Self { root }
        }
        fn system(&self) -> PathBuf {
            self.root.join("system")
        }
        fn own(&self) -> PathBuf {
            self.root.join("state").join(OWN_PACKAGES_SUBDIR)
        }
        fn ci(&self) -> PackageCi {
            PackageCi::new(self.system(), self.own())
        }
        fn put(&self, dir: &Path, id: &str, version: &str, package: &Value) -> PathBuf {
            let path = dir.join(id).join(format!("{version}.json"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, serde_json::to_vec_pretty(package).unwrap()).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// plain-ed 4, as the .deb ships it.
    fn shipped() -> Value {
        serde_json::from_str(PLAIN_ED_4).expect("plain-ed 4 is JSON")
    }

    /// A release Archi derives from plain-ed 4: its own id and version, of origin catalog.
    fn derived(id: &str, version: &str) -> Value {
        let mut package = shipped();
        package["id"] = json!(id);
        package["version"] = json!(version);
        package["origin"] = json!("catalog");
        package
    }

    fn tree_bytes(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    files.insert(path.clone(), fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    /// The listing (contracts §2): the shipped packages and Archi's own, each with its id,
    /// version, kind, origin, title, where it lives and its state: offered, withdrawn (by whom,
    /// when) or refused (why). Reading the CI, whole or one package, never writes to the system
    /// store; the summary counts the same.
    #[test]
    fn the_listing_says_what_each_package_is_and_never_writes_the_system_one() {
        let scratch = Scratch::new();
        let system = scratch.system();
        scratch.put(&system, "plain-ed", "4", &shipped());
        let mut rogue = derived("rogue", "1");
        rogue["origin"] = json!("custom");
        scratch.put(&system, "rogue", "1", &rogue);
        scratch.put(&system, "moved", "1", &derived("other", "1"));
        fs::write(system.join("plain-ed").join("README.md"), "not a package").unwrap();
        fs::write(system.join("plain-ed").join(".5.json.tmp"), "{").unwrap();
        let own = scratch.own();
        scratch.put(&own, "billing", "1", &derived("billing", "1"));
        scratch.put(&own, "agenda", "1", &derived("agenda", "1"));
        let mut faked = derived("faked", "1");
        faked["origin"] = json!("system");
        scratch.put(&own, "faked", "1", &faked);
        fs::create_dir_all(own.join("broken")).unwrap();
        fs::write(own.join("broken").join("1.json"), "{not json").unwrap();
        let before = tree_bytes(&system);

        let ci = scratch.ci();
        ci.stores
            .withdraw("agenda", "1", "operator", 7)
            .expect("withdrawn");
        let listing = ci.listing();
        let packages = listing["packages"].as_array().unwrap();
        let named = |id: &str, version: &str| {
            packages
                .iter()
                .find(|entry| entry["id"] == id && entry["version"] == version)
                .unwrap_or_else(|| panic!("{id} {version} in {listing}"))
        };
        assert_eq!(listing["count"], 7, "{listing}");
        let plain = named("plain-ed", "4");
        assert_eq!(plain["store"], "system");
        assert_eq!(plain["kind"], "executive");
        assert_eq!(plain["origin"], "system");
        assert_eq!(plain["title"], "A plain Digital Executive");
        assert_eq!(plain["offered_to"], json!({"tenants": "all"}));
        assert_eq!(
            plain["path"],
            system.join("plain-ed/4.json").display().to_string()
        );
        assert_eq!(plain["state"], "offered", "{plain}");
        let billing = named("billing", "1");
        assert_eq!(
            (billing["store"].clone(), billing["state"].clone()),
            (json!("own"), json!("offered"))
        );
        let agenda = named("agenda", "1");
        assert_eq!(
            (
                agenda["state"].clone(),
                agenda["withdrawn_by"].clone(),
                agenda["withdrawn_at_ms"].clone()
            ),
            (json!("withdrawn"), json!("operator"), json!(7))
        );
        for (id, why) in [
            ("rogue", "a package Fluxbee ships is of origin system"),
            ("moved", "its id and version are not its place's"),
            ("faked", "system packages ship in the .deb"),
            ("broken", "the file is not JSON"),
        ] {
            let entry = named(id, "1");
            assert_eq!(entry["state"], "refused", "{id}: {entry}");
            let reason = entry["reason"].as_str().unwrap_or_default();
            assert!(reason.contains(why), "{id}: {entry}");
        }
        let summary = ci.summary();
        assert_eq!(
            (summary["offered"].clone(), summary["withdrawn"].clone()),
            (json!(2), json!(1)),
            "{summary}"
        );
        assert_eq!(summary["refused"].as_array().map(Vec::len), Some(4));
        assert_eq!(summary["withdrawals_error"], Value::Null);

        let one = ci.package("billing", "1").expect("billing 1");
        assert_eq!(one["content"], derived("billing", "1"));
        assert!(ci.package("billing", "2").is_none());

        // A withdrawals' file that does not read offers nothing, and says so.
        fs::write(ci.stores.withdrawals_path(), "{").unwrap();
        let listing = ci.listing();
        assert!(listing["withdrawals_error"].is_string(), "{listing}");
        assert!(listing["packages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["state"] == "not_offered" || entry["state"] == "refused"));
        assert_eq!(ci.summary()["offered"], 0);
        assert_eq!(
            tree_bytes(&system),
            before,
            "the system store is never written"
        );
    }

    /// A release (stage 3 §11 call 3): checked whole when it is staged, so a refusal says why
    /// before CONFIRM; CONFIRM writes it once, and it is offered from that moment. A version is
    /// released once. The system store is never written.
    #[test]
    fn a_release_is_checked_when_staged_and_written_once_on_confirm() {
        let scratch = Scratch::new();
        let system = scratch.system();
        scratch.put(&system, "plain-ed", "4", &shipped());
        let before = tree_bytes(&system);
        let ci = scratch.ci();

        // What a release cannot be.
        let mut huge = derived("huge", "1");
        huge["description"] = json!("x".repeat(json_router::solution_package::PACKAGE_MAX_BYTES));
        let mut system_origin = derived("billing", "1");
        system_origin["origin"] = json!("system");
        let mut kindless = derived("billing", "1");
        kindless.as_object_mut().unwrap().remove("kind");
        let mut connection: Value = serde_json::from_str(EMAIL_IMAP_2).expect("email-imap 2");
        connection["id"] = json!("mailbox");
        connection["origin"] = json!("catalog");
        for (candidate, why) in [
            (json!([]), "a package is a JSON object"),
            (derived("../up", "1"), "[a-z0-9._-]"),
            (derived("billing", ".."), "[a-z0-9._-]"),
            (kindless, "PACKAGE_INVALID"),
            (system_origin, "system packages ship in the .deb"),
            (derived("plain-ed", "4"), "Fluxbee ships package plain-ed 4"),
            (huge, "PACKAGE_TOO_LARGE"),
            (connection, "a release's kind is one of"),
        ] {
            let err = ci.stage_release("s1", candidate).expect_err(why);
            assert!(err.contains(why), "{why}: {err}");
        }
        assert!(ci.staged_release("s1").is_none());

        // Staged, then confirmed: written once, and offered.
        let billing = derived("billing", "1");
        let staged = ci.stage_release("s1", billing.clone()).expect("staged");
        assert_eq!(staged.path, scratch.own().join("billing/1.json"));
        assert!(!staged.path.exists(), "staging writes nothing");
        assert!(staged.removes.is_empty());
        let message = staged.staged_message();
        assert!(
            message.contains("Package billing 1 is ready to release"),
            "{message}"
        );
        assert!(message.contains("conscious (AI conscious)"), "{message}");
        assert!(message.ends_with("Reply CONFIRM to release it or CANCEL to discard."));
        assert_eq!(staged.view()["nodes"][0]["work_role"], "conscious");
        let release = ci.take_release("s1").expect("the staged release");
        assert!(ci.take_release("s1").is_none(), "taken once");
        let result = ci.confirm_release(&release);
        let ReleaseResult::Released(released) = &result else {
            panic!("{result:?}")
        };
        assert_eq!(released.path, release.path);
        assert!(released.removed.is_empty());
        let (status, message) = result.message("billing", "1");
        assert_eq!(status, "ok");
        assert!(message.contains("SY.deploy offers it"), "{message}");
        let written: Value = serde_json::from_slice(&fs::read(&release.path).unwrap()).unwrap();
        assert_eq!(written, billing);
        assert_eq!(
            fs::metadata(&release.path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        assert_eq!(
            ci.package("billing", "1").expect("listed")["state"],
            "offered"
        );

        // A version is released once.
        let err = ci.stage_release("s1", billing.clone()).expect_err("once");
        assert!(err.contains("released already"), "{err}");
        let again = ci.confirm_release(&release);
        assert!(
            matches!(&again, ReleaseResult::NotWritten(why) if why.contains("released already")),
            "{again:?}"
        );
        assert_eq!(
            written,
            serde_json::from_slice::<Value>(&fs::read(&release.path).unwrap()).unwrap()
        );

        // A staged release is dropped on CANCEL, and a new one takes its place.
        ci.stage_release("s4", derived("one", "1")).expect("staged");
        ci.stage_release("s4", derived("two", "1")).expect("staged");
        assert_eq!(ci.staged_release("s4").unwrap().id, "two");
        assert!(ci.discard_release("s4"));
        assert!(!ci.discard_release("s4"));

        assert_eq!(
            tree_bytes(&system),
            before,
            "the system store is never written"
        );
    }

    /// Archi's store keeps three versions of a package (§5 P4): the CONFIRM of a fourth names the
    /// oldest it removes, and a release older than the three kept is refused.
    #[test]
    fn a_fourth_version_names_the_oldest_it_removes_before_confirm() {
        let scratch = Scratch::new();
        let ci = scratch.ci();
        for version in ["1", "2", "3"] {
            let release = ci
                .stage_release("s1", derived("billing", version))
                .expect("staged");
            assert!(matches!(
                ci.confirm_release(&release),
                ReleaseResult::Released(_)
            ));
        }
        let fourth = ci
            .stage_release("s1", derived("billing", "4"))
            .expect("staged");
        assert_eq!(fourth.removes, ["1"]);
        assert_eq!(fourth.view()["removes"], json!(["1"]));
        let message = fourth.staged_message();
        assert!(
            message.contains("CONFIRM also removes billing 1"),
            "{message}"
        );
        let result = ci.confirm_release(&fourth);
        let (status, message) = result.message("billing", "4");
        assert_eq!(status, "ok");
        assert!(message.contains("billing 1 was removed"), "{message}");
        let versions: Vec<String> = ci.listing()["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["version"].as_str().unwrap_or_default().to_string())
            .collect();
        assert_eq!(versions, ["2", "3", "4"]);
        let err = ci
            .stage_release("s1", derived("billing", "1"))
            .expect_err("too old");
        assert!(err.contains("VERSION_TOO_OLD"), "{err}");
    }

    /// The operator's changes (§5 P2), each answered as an SCMD with what it did and the
    /// version's state after: a withdrawal (once: a second names the first), an offer again, and
    /// a deletion of one of Archi's releases, its withdrawal with it. A shipped version is
    /// withdrawn, never deleted, and a version no store holds is not found.
    #[test]
    fn the_operators_changes_say_what_they_did_and_the_state_after() {
        let scratch = Scratch::new();
        scratch.put(&scratch.system(), "plain-ed", "4", &shipped());
        let ci = scratch.ci();
        let release = ci
            .stage_release("s1", derived("billing", "1"))
            .expect("staged");
        assert!(matches!(
            ci.confirm_release(&release),
            ReleaseResult::Released(_)
        ));

        let withdrawn = ci.change(PackageChange::Withdraw, "plain-ed", "4", "operator", 7);
        assert_eq!(withdrawn["status"], "ok", "{withdrawn}");
        assert_eq!(withdrawn["action"], "architect_package_withdraw");
        assert_eq!(withdrawn["payload"]["changed"], true);
        assert_eq!(withdrawn["payload"]["package"]["state"], "withdrawn");
        assert_eq!(withdrawn["payload"]["package"]["withdrawn_at_ms"], 7);
        let again = ci.change(PackageChange::Withdraw, "plain-ed", "4", "operator", 9);
        assert_eq!(again["payload"]["changed"], false, "{again}");
        let told = again["payload"]["message"].as_str().unwrap();
        assert!(told.contains("by operator at 7 ms"), "{told}");

        let offered = ci.change(PackageChange::Offer, "plain-ed", "4", "operator", 11);
        assert_eq!(offered["action"], "architect_package_offer");
        assert_eq!(offered["payload"]["changed"], true, "{offered}");
        assert_eq!(offered["payload"]["package"]["state"], "offered");
        let told = offered["payload"]["message"].as_str().unwrap();
        assert!(
            told.ends_with("is withdrawn no more. SY.deploy offers it from now on."),
            "{told}"
        );
        let again = ci.change(PackageChange::Offer, "plain-ed", "4", "operator", 13);
        assert_eq!(again["payload"]["changed"], false, "{again}");

        let shipped = ci.change(PackageChange::Delete, "plain-ed", "4", "operator", 15);
        assert_eq!(
            (shipped["status"].clone(), shipped["error_code"].clone()),
            (json!("error"), json!("PACKAGE_SHIPPED")),
            "{shipped}"
        );
        assert!(shipped["error_detail"]
            .as_str()
            .unwrap()
            .contains("withdraw it"));
        assert!(scratch.system().join("plain-ed/4.json").is_file());

        ci.change(PackageChange::Withdraw, "billing", "1", "operator", 17);
        let deleted = ci.change(PackageChange::Delete, "billing", "1", "operator", 19);
        assert_eq!(deleted["status"], "ok", "{deleted}");
        assert_eq!(deleted["action"], "architect_package_delete");
        assert_eq!(deleted["payload"]["package"], Value::Null);
        assert!(!release.path.exists());
        assert_eq!(
            ci.stores.read_withdrawals(),
            Ok(Vec::new()),
            "its withdrawal went with it"
        );

        for change in [
            PackageChange::Withdraw,
            PackageChange::Offer,
            PackageChange::Delete,
        ] {
            let missing = ci.change(change, "billing", "1", "operator", 21);
            assert_eq!(
                (missing["status"].clone(), missing["error_code"].clone()),
                (json!("not_found"), json!("NOT_FOUND")),
                "{missing}"
            );
        }
    }

    /// An offer of a version the package's check refuses says it is still left out, and why.
    #[test]
    fn an_offer_of_a_refused_version_says_why_it_stays_out() {
        let scratch = Scratch::new();
        let own = scratch.own();
        fs::create_dir_all(own.join("broken")).unwrap();
        fs::write(own.join("broken").join("1.json"), "{not json").unwrap();
        let ci = scratch.ci();
        ci.change(PackageChange::Withdraw, "broken", "1", "operator", 1);
        let offered = ci.change(PackageChange::Offer, "broken", "1", "operator", 2);
        assert_eq!(
            offered["payload"]["package"]["state"], "refused",
            "{offered}"
        );
        let told = offered["payload"]["message"].as_str().unwrap();
        assert!(told.contains("SY.deploy still leaves it out"), "{told}");
        assert!(told.contains("the file is not JSON"), "{told}");
    }

    /// The catalog's corner (docs/deployment-versions-v1.md §3.5): a version a deployment runs,
    /// or can go back to, on SY.deploy's copy keeps its content. Its file with another content is
    /// not offered, and the listing says why; a release of it with another content is refused at
    /// its staging, and its own content is a restore, staged.
    #[test]
    fn a_version_a_deployment_runs_keeps_its_content_in_the_listing_and_at_the_staging() {
        let scratch = Scratch::new();
        let copies = scratch.root.join("state").join(DEPLOY_COPIES_SUBDIR);
        let copy = |id: &str, version: &str, package: &Value| {
            let canonical = json_router::solution_package::parse_package_value(package)
                .expect("a package")
                .canonical;
            let path = copies.join(id).join(format!("{version}.json"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, canonical).unwrap();
        };
        let ci = scratch.ci().with_copies(copies.clone());
        let billing = derived("billing", "1");
        let mut changed = billing.clone();
        changed["title"] = json!("Billing, changed");
        copy("billing", "1", &billing);
        scratch.put(&scratch.own(), "billing", "1", &changed);

        let shown = ci.entry("billing", "1").expect("listed");
        assert_eq!(shown["state"], "not_offered", "{shown}");
        assert!(
            shown["reason"]
                .as_str()
                .is_some_and(|why| why.starts_with("a deployment runs billing 1")),
            "{shown}"
        );

        copy("agenda", "1", &derived("agenda", "1"));
        let mut other = derived("agenda", "1");
        other["title"] = json!("Agenda, changed");
        let refused = ci.stage_release("s1", other).expect_err("refused");
        assert!(refused.starts_with("VERSION_IN_USE"), "{refused}");
        assert!(ci.staged_release("s1").is_none());
        let restore = ci
            .stage_release("s1", derived("agenda", "1"))
            .expect("a restore is staged");
        assert!(matches!(
            ci.confirm_release(&restore),
            ReleaseResult::Released(_)
        ));
        assert_eq!(ci.entry("agenda", "1").expect("listed")["state"], "offered");
    }
}
