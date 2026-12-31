//! SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2, §3, §5.1, §9; stage 3 §4): the
//! nine `cd_*` actions SY.admin forwards, each checked and answered at once. A write that is taken
//! is recorded and journaled first, answered *accepted*, and run in the background by the runner
//! (`runner.rs`), one deployment at a time, with a lock per grouping.
//!
//! Its catalog is the package stores (docs/package-catalog-one-store-v1.md), read at each
//! `cd_catalog` and `cd_deploy` through the core library's one reader (`package_store`): every
//! package the .deb ships and Archi released that passes its check, less the versions Archi
//! withdrew. An order pins its version: the package's copy, written once under `sources/` when the
//! order is taken, which its deployment runs on whatever the stores do after. A copy stays while a
//! record not forgotten holds it among its last three versions or runs to it
//! (docs/deployment-versions-v1.md D7): it goes with the last record that holds it (`cd_forget`),
//! and at SY.deploy's start when no record holds it. The stores' reader reads the copies too
//! (§3.5): a version the stores hold with another content than a copy SY.deploy keeps is left out
//! of the catalog, with an ERROR, as Archi's listing says, and Archi refuses such a release at its
//! staging (`VERSION_IN_USE`): a change is a new version.
//!
//! A deployment's versions (docs/deployment-versions-v1.md §3.1): each run that ends well makes
//! one, of its package and its blanks' values; `cd_get` shows them, `cd_list` each by its number and
//! hash. `cd_upgrade` takes one deployment to a version of its package offered to it, or to the
//! version it runs with other blanks (its own copy), in place (§3.2, D4): the same deployment, its
//! ED and its nodes' names and ILKs; a blank not sent keeps its value, and none that goes into an
//! executive's person changes, since identity holds it. Its checks are a new order's, and a failed
//! run is resumed by the same order again. `cd_rollback` takes one deployment back to one of its
//! last three versions, the previous one by default, as a new version with that one's content: its
//! package on SY.deploy's copy, whatever the catalog says of it (the answer warns when it is
//! withdrawn or gone), and its blanks (§3.4, D5). It runs in place as an upgrade does, and its
//! checks run again.
//!
//! An ED is born with its system mailbox (docs/ed-system-mailbox-v1.md): an executive's order
//! makes the ED, its mailbox at the installation's mail domain and the IO that reads it, its
//! person born with that address. Every connection is a later order into the ED's grouping, as a
//! capability of one ED is (stage 4 §2.4); an email connection is a customer's own mailbox, one
//! per address, as many as the ED has (FINDINGS A-516). The IO an address names carries it in its
//! node's name (`ids::node_name`). The ED's email and a connection's address are checked before
//! anything against SY.deploy's own deployments (`ADDRESS_TAKEN`). SY.deploy reads no address in identity
//! (docs/ich-and-identifiers-v1.md §5.6): SY.identity, which holds every person's identifiers,
//! answers for the rest. At a birth, `create_virtual_person` refuses an email somebody holds, and
//! the run fails at that step with identity's code; for a connection, identity refuses the address
//! when its IO registers the channel, and the IO's status says so. Fluxbee Cloud proves the user
//! holds the email before it orders the birth; SY.deploy trusts its order.
//!
//! A deployment into a grouping that is there already whose node names only removed deployments
//! of the grouping left (a capability or a connection removed and added again, FINDINGS A-373)
//! takes back their nodes' retired ILKs, which its steps restore before the nodes are launched.
//!
//! A credential key the blanks give a node is that node's alone (FINDINGS A-395): SY.vault's
//! assignment names the node and replaces the one before it, so a key another deployment of the
//! tenant holds, or two blanks of one order name, is refused before anything
//! (`CREDENTIAL_IN_USE`). Every key a deployment gives a node is a blank's, of the blank's
//! `resource_type` and never an AI provider's, the package's check (FINDINGS A-400..A-402).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::stream::{FuturesUnordered, StreamExt};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;

use fluxbee_sdk::shared_door;
use fluxbee_sdk::vault::ED_MAILBOX_KEY_PREFIX;
use json_router::agent_assets::sha256_hex;
use json_router::package_store::PackageStores;

use json_router::solution_package::{
    agent_providers, blank_value, catalog_blanks, catalog_connection, catalog_parts, check_blanks,
    compare_versions, connection_address, key_requirements, mailbox_name, parse_package,
    person_blanks, template_blanks, without_nulls, NodeSpec, Offer, Package, PackageKind,
    ParsedPackage, FAMILY_EMAIL, GROUPING_ED, GROUPING_TENANT, RUNTIME_VERSION_CURRENT,
    WORK_ROLE_CONSCIOUS,
};

use crate::desired::{desired_state, record_parts, DesiredState};
use crate::ids;
use crate::steps::MOTHERBEE;
use crate::store::{
    DeploymentRecord, DeploymentState, DeploymentVersion, GroupingRef, RecordAssets,
    RecordConnection, RecordMailbox, RecordNode, Removal, RunTarget, SourceRef, Store, HOW_DEPLOY,
    HOW_ROLLBACK, HOW_UPGRADE,
};
use crate::tree::assemble_tree;
use crate::world::{
    AdminApi, AdminCall, AdminOutcome, World, MAX_NODES_PER_HIVE, MAX_REMOTE_NODES,
};

/// The error codes SY.deploy answers with (docs: the 2D contracts §1); SY.admin maps each to HTTP.
pub const NOT_FOUND: &str = "NOT_FOUND";
pub const REQUEST_KEY_REUSED: &str = "REQUEST_KEY_REUSED";
pub const SOURCE_NOT_FOUND: &str = "SOURCE_NOT_FOUND";
/// A run's desired state its package's copy and its record do not make (FINDINGS A-501): a value
/// the package's own checks refuse, a template that does not resolve, a node its record lacks. An
/// order's checks refuse a bad value first (`BLANK_INVALID`), so a run meets it rarely. A run's
/// failure code alone, never an order's answer.
pub const DESIRED_STATE_INVALID: &str = "DESIRED_STATE_INVALID";
pub const INVALID_REQUEST: &str = "INVALID_REQUEST";
pub const BLANK_INVALID: &str = "BLANK_INVALID";
pub const AI_KEY_MISSING: &str = "AI_KEY_MISSING";
pub const CREDENTIAL_MISSING: &str = "CREDENTIAL_MISSING";
/// A credential key the blanks give a node that another deployment of the tenant holds, or that
/// two blanks of the order name (FINDINGS A-395): a key is one node's.
pub const CREDENTIAL_IN_USE: &str = "CREDENTIAL_IN_USE";
pub const HIVE_UNAVAILABLE: &str = "HIVE_UNAVAILABLE";
/// A package's node runs a runtime the hive's manifest has no current version of (FINDINGS
/// A-414): one the package no longer brings, or never published. Waiting does not bring it, so it
/// is not retryable.
pub const RUNTIME_NOT_AVAILABLE: &str = "RUNTIME_NOT_AVAILABLE";
pub const BUSY: &str = "BUSY";
pub const DEPLOYMENT_NOT_REMOVABLE: &str = "DEPLOYMENT_NOT_REMOVABLE";
/// An address another deployment holds (docs/digital-executive-v1-stage-4.md §2.4,
/// docs/digital-executive-v1.md §61: the system mailbox an ED is born with, a connection's
/// address, the same ED's included), in SY.deploy's own records, which are all it checks
/// (docs/ich-and-identifiers-v1.md §5.6); the ED's own system mailbox named as one of its
/// connections; or an address whose node's name another deployment of the ED holds (FINDINGS
/// A-516). An ED holds as many email connections as it has mailboxes, each its own node.
pub const ADDRESS_TAKEN: &str = "ADDRESS_TAKEN";
/// An executive's order in an installation whose SY.admin names no mail server for the EDs'
/// system mailboxes (docs/ed-system-mailbox-v1.md §3): an ED is always born with one, so none is
/// born there. Not retryable: the installation's configuration brings it.
pub const MAILBOX_NOT_CONFIGURED: &str = "MAILBOX_NOT_CONFIGURED";
/// A connection's own credential named by a key the tenant holds of another resource type
/// (docs/io/io-email-imap-v1.md §4): SY.vault's code for the same fact, at the order.
pub const RESOURCE_TYPE_MISMATCH: &str = "RESOURCE_TYPE_MISMATCH";
/// A deployment that is not removed, or one whose grouping still holds a deployment: its record is
/// not forgotten (`cd_forget`).
pub const DEPLOYMENT_NOT_FORGETTABLE: &str = "DEPLOYMENT_NOT_FORGETTABLE";

/// The actions, by kind: SY.admin sends a write as a `command`, a read as a `query`.
pub const COMMANDS: &[&str] = &[
    "cd_deploy",
    "cd_upgrade",
    "cd_rollback",
    "cd_remove",
    "cd_forget",
];
pub const QUERIES: &[&str] = &["cd_get", "cd_list", "cd_catalog", "cd_tree"];

/// A listing's page: 100 deployments without a limit, 200 at most.
const LIST_DEFAULT_LIMIT: usize = 100;
const LIST_MAX_LIMIT: usize = 200;

/// A deployment id's form, as a refusal names it.
const DEPLOYMENT_ID_FORM: &str =
    "deployment_id is a deployment's id: dp, a digit from 2 to 7 and 7 of [a-z2-7]";

/// Whether `id` names a grouping: its ED's ILK, its tenant's id (the tenant's grouping), or a short
/// id of any kind.
fn is_grouping_id(id: &str) -> bool {
    ids::is_ilk_id(id)
        || ids::is_tenant_id(id)
        || ["ed", "tenant", "test"]
            .iter()
            .any(|kind| ids::is_short_id(id, kind))
}

/// How many times an id is minted again when the SHM or a record holds it.
const MINT_TRIES: usize = 8;

/// An error answer: `{"status":"error","error_code","message"}`, and `retryable` for the ones
/// that changed nothing and may pass when asked again.
pub fn error_answer(code: &str, message: impl Into<String>) -> Value {
    let mut answer = json!({"status": "error", "error_code": code, "message": message.into()});
    if matches!(code, BUSY | HIVE_UNAVAILABLE) {
        answer["retryable"] = json!(true);
    }
    answer
}

/// Who asked: what SY.admin adds to every order (`_caller`), never a caller's own field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub by: String,
    /// The tenant Fluxbee Cloud claims: with one, nothing of another tenant is found.
    pub tenant_id: Option<String>,
}

/// The timings of the runner and of the reads behind an answer.
#[derive(Debug, Clone)]
pub struct Timings {
    /// The waits between a step's tries; one more try than waits.
    pub retry_backoff: Vec<Duration>,
    /// What a listing gives its nodes' status reads in all, within SY.admin's 10 s.
    pub status_budget: Duration,
    /// One status read's wait. And what `cd_get` gives its reads of a channel's door in all, after
    /// the statuses: the two together stay within SY.admin's 10 s.
    pub status_call: Duration,
    /// One key read's wait in an order's checks.
    pub check_call: Duration,
    /// How long a connection's check waits for its IO's status to say a state of its connection
    /// that is not `connecting` (docs/io/io-email-imap-v1.md §4: 90 s); past it, the check records
    /// what the IO last said, or `unknown`.
    pub connection_wait: Duration,
    /// How often the check reads the IO's status.
    pub connection_poll: Duration,
    /// How long a person's check waits for an IO's status to say identity confirms the person it
    /// carries (FINDINGS A-382: 30 s; the IO checks every second); past it, the step is tried
    /// again.
    pub person_wait: Duration,
    /// How often the person's check reads the IO's status.
    pub person_poll: Duration,
}

impl Timings {
    pub fn production() -> Timings {
        Timings {
            retry_backoff: vec![
                Duration::from_secs(3),
                Duration::from_secs(10),
                Duration::from_secs(30),
            ],
            status_budget: Duration::from_secs(5),
            status_call: Duration::from_secs(3),
            check_call: Duration::from_secs(3),
            connection_wait: Duration::from_secs(90),
            connection_poll: Duration::from_secs(2),
            person_wait: Duration::from_secs(30),
            person_poll: Duration::from_secs(2),
        }
    }
}

/// A run the runner takes, one at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Deploy(String),
    /// A removal: its deployments newest first, and the person it marks when it ends the whole
    /// grouping.
    Remove {
        grouping_key: String,
        deployment_ids: Vec<String>,
        person: Option<String>,
        tenant_id: String,
    },
}

/// A grouping a deployment goes into that is there already, and its hive; an ED's with the email
/// that identifies it.
struct Existing {
    grouping: GroupingRef,
    hive: String,
    email: Option<String>,
}

/// What an order deploys: its package and its blanks' values.
struct Part {
    parsed: ParsedPackage,
    blanks: Value,
}

impl Part {
    /// The credential keys its deployment gives its nodes (FINDINGS A-395): each vault entry's,
    /// a `$blank` by the package's check (FINDINGS A-401), with that blank's path
    /// (`credential_key`) and the key, as its record keeps it; a blank once.
    fn credential_blanks(&self) -> Vec<(String, String)> {
        let mut named: Vec<(String, String)> = Vec::new();
        for entry in &self.parsed.package.vault {
            let Some(path) = entry.key.get("$blank").and_then(Value::as_str) else {
                continue;
            };
            let Some(key) = blank_value(&self.blanks, path)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|key| !key.is_empty())
            else {
                continue;
            };
            if !named.iter().any(|(blank, _)| blank == path) {
                named.push((path.to_string(), key.to_string()));
            }
        }
        named
    }
}

#[derive(Debug, Default)]
pub struct Inner {
    pub records: BTreeMap<String, DeploymentRecord>,
    /// The groupings with a run queued or under way: their lock.
    pub busy: BTreeSet<String>,
    /// The copies SY.deploy keeps, by id and version: each version a deployment's record names,
    /// pinned at its order.
    pub sources: BTreeMap<(String, String), ParsedPackage>,
}

pub struct Deployer {
    pub admin: Arc<dyn AdminApi>,
    pub world: Arc<dyn World>,
    pub store: Store,
    /// The package stores, the catalog's one reader.
    pub packages: PackageStores,
    pub timings: Timings,
    pub inner: Mutex<Inner>,
    jobs: mpsc::UnboundedSender<Job>,
}

type Answer = Result<Value, Value>;

fn text_field(fields: &Map<String, Value>, name: &str) -> Result<Option<String>, Value> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_string()))
        }
        Some(_) => Err(error_answer(
            INVALID_REQUEST,
            format!("{name} must be a string"),
        )),
    }
}

/// The list and tree read each node's live status unless asked to skip it. As with the list's
/// limit, the operator's HTTP query carries the value as text.
fn wants_node_status(fields: &Map<String, Value>) -> Result<bool, Value> {
    match fields.get("node_status") {
        None | Some(Value::Null) => Ok(true),
        Some(Value::Bool(value)) => Ok(*value),
        Some(Value::String(text)) if text == "true" => Ok(true),
        Some(Value::String(text)) if text == "false" => Ok(false),
        Some(_) => Err(error_answer(
            INVALID_REQUEST,
            "node_status must be true or false",
        )),
    }
}

fn only_fields(fields: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), Value> {
    match fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(extra) => Err(error_answer(
            INVALID_REQUEST,
            format!("{what} takes only {allowed:?}, not '{extra}'"),
        )),
        None => Ok(()),
    }
}

/// Splits an order into who asked and its own fields.
fn split_order(payload: Value) -> Result<(Caller, Map<String, Value>), Value> {
    let mut fields = match payload {
        Value::Object(fields) => fields,
        Value::Null => Map::new(),
        _ => return Err(error_answer(INVALID_REQUEST, "an order is a JSON object")),
    };
    let caller = match fields.remove("_caller") {
        None | Some(Value::Null) => Caller {
            by: "SY.admin".to_string(),
            tenant_id: None,
        },
        Some(Value::Object(caller)) => Caller {
            by: caller
                .get("by")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|by| !by.is_empty())
                .unwrap_or("SY.admin")
                .to_string(),
            tenant_id: caller
                .get("tenant_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|tenant| !tenant.is_empty())
                .map(str::to_string),
        },
        Some(_) => return Err(error_answer(INVALID_REQUEST, "_caller is an object")),
    };
    Ok((caller, fields))
}

/// The hash of an order's content, for its request key's check (§2.1).
fn order_hash(content: &Value) -> String {
    sha256_hex(&json_router::solution_package::canonical_bytes(content))
}

/// An order's request key: required, 1 to 64 of `[A-Za-z0-9._:-]`.
fn request_key_field(fields: &Map<String, Value>) -> Result<String, Value> {
    let request_key = text_field(fields, "request_key")?
        .ok_or_else(|| error_answer(INVALID_REQUEST, "request_key is required"))?;
    if !ids::is_request_key(&request_key) {
        return Err(error_answer(
            INVALID_REQUEST,
            "request_key is 1 to 64 of [A-Za-z0-9._:-]",
        ));
    }
    Ok(request_key)
}

/// An order's deployment: its id, required.
fn deployment_id_field(fields: &Map<String, Value>) -> Result<String, Value> {
    let deployment_id = text_field(fields, "deployment_id")?
        .ok_or_else(|| error_answer(INVALID_REQUEST, "deployment_id is required"))?;
    if !ids::is_deployment_id(&deployment_id) {
        return Err(error_answer(INVALID_REQUEST, DEPLOYMENT_ID_FORM));
    }
    Ok(deployment_id)
}

/// What a request key names in a deployment's record: its first order (`cd_deploy`, whose own
/// replay checks its content), or, with that order's content hash, a version an upgrade or a going
/// back made, or the target of one under way or failed.
enum KeyUse {
    Birth,
    Version(String),
    Target(String),
}

fn key_use(record: &DeploymentRecord, request_key: &str) -> Option<KeyUse> {
    if record.request_key == request_key {
        return Some(KeyUse::Birth);
    }
    if let Some(target) = record
        .target
        .as_ref()
        .filter(|target| target.request_key == request_key)
    {
        return Some(KeyUse::Target(target.request_hash.clone()));
    }
    record
        .versions
        .iter()
        .filter(|version| version.how != HOW_DEPLOY)
        .find(|version| version.request_key == request_key)
        .map(|version| KeyUse::Version(version.request_hash.clone()))
}

/// An upgrade's blanks (D4): each one sent, and each other blank the target declares that the
/// deployment fills now, its value kept. A blank the target no longer declares goes, unless it is
/// sent, which the blanks' check refuses.
fn merged_blanks(package: &Package, current: &Value, sent: &Map<String, Value>) -> Value {
    let mut blanks = sent.clone();
    for blank in &package.blanks {
        if blanks.contains_key(&blank.name) {
            continue;
        }
        if let Some(value) = current.get(&blank.name).filter(|value| !value.is_null()) {
            blanks.insert(blank.name.clone(), value.clone());
        }
    }
    Value::Object(blanks)
}

/// A version deploys the part the deployment is (§3.2: the deployment stays itself): into its
/// grouping's kind, founding its person or not, with its channel's family.
fn same_part(record: &DeploymentRecord, package: &Package) -> Result<(), Value> {
    let family = package
        .connection
        .as_ref()
        .map(|connection| connection.family.as_str());
    let held = record
        .connection
        .as_ref()
        .map(|connection| connection.family.as_str());
    if package.deploys_into() != record.grouping.kind
        || package.founds.is_some() != record.founding
        || family != held
    {
        return Err(error_answer(
            INVALID_REQUEST,
            format!(
                "{} version {} deploys another kind of part than the deployment is: a version keeps the part's kind, its person and its channel",
                package.id, package.version
            ),
        ));
    }
    Ok(())
}

/// An executive's person as identity holds it (D4): no blank that goes into it (its names, its
/// system mailbox's name, its document's) changes in a version, since the ED's information is
/// edited in identity (docs/digital-executive-v1-cloud-asks.md §1).
fn person_kept(record: &DeploymentRecord, package: &Package, blanks: &Value) -> Result<(), Value> {
    if package.founds.is_none() {
        return Ok(());
    }
    match person_blanks(package)
        .into_iter()
        .find(|path| blank_value(blanks, path) != blank_value(&record.blanks, path))
    {
        Some(path) => Err(error_answer(
            BLANK_INVALID,
            format!(
                "the blank '{path}' goes into the ED's person, which identity holds since its birth: it is edited there (the person's names, its settings), never by a version"
            ),
        )),
        None => Ok(()),
    }
}

/// An executive's personality as its birth made it (FINDINGS A-431): its first and second layers,
/// written from Cloud's blanks, which a version never changes; what a version changes is its texts
/// and its functions, and its capabilities' (their own personalities included) are its third. No
/// blank its personality reads (its description, its biography, its narrative; its name is its
/// person's) changes in a version, and `personality_built_alike` checks the version builds it the
/// same.
fn personality_kept(
    record: &DeploymentRecord,
    package: &Package,
    blanks: &Value,
) -> Result<(), Value> {
    if package.founds.is_none() {
        return Ok(());
    }
    match package
        .nodes
        .iter()
        .filter_map(|node| node.assets.as_ref()?.personality.as_ref())
        .flat_map(template_blanks)
        .find(|path| blank_value(blanks, path) != blank_value(&record.blanks, path))
    {
        Some(path) => Err(error_answer(
            BLANK_INVALID,
            format!(
                "the blank '{path}' goes into the ED's personality, which its birth set: a version never changes it"
            ),
        )),
        None => Ok(()),
    }
}

/// An executive's version builds the personality its ED was born with (FINDINGS A-431): with its
/// blanks kept (`personality_kept`), a version whose template makes another asset of them would
/// change it, so the version is refused for that deployment, and the person's document keeps
/// naming the personality its conscious loads.
fn personality_built_alike(
    record: &DeploymentRecord,
    package: &Package,
    assets: &BTreeMap<String, RecordAssets>,
) -> Result<(), Value> {
    if package.founds.is_none() {
        return Ok(());
    }
    let changed = assets.iter().find(|(role, target)| {
        record
            .assets
            .get(role.as_str())
            .and_then(|now| now.personality.as_ref())
            .is_some_and(|now| target.personality.as_ref() != Some(now))
    });
    match changed {
        Some((role, _)) => Err(error_answer(
            INVALID_REQUEST,
            format!(
                "version {} builds the personality of the ED's '{role}' otherwise than its birth did: a version never changes an ED's personality",
                package.version
            ),
        )),
        None => Ok(()),
    }
}

/// A node's name in a deployment (`ids::node_name`): the address names the node its package says
/// (`Package::addressed_role`), the system mailbox's IO or an addressed connection's, so each
/// mailbox of an ED runs its own node (FINDINGS A-516); every other node takes the name its short
/// id gives.
fn node_name_of(
    package: &Package,
    node: &NodeSpec,
    short_id: &str,
    address: Option<&str>,
    hive: &str,
) -> String {
    let address = address.filter(|_| package.addressed_role() == Some(node.role.as_str()));
    ids::node_name(&node.kind, node.middle.as_deref(), short_id, address, hive)
}

/// The address a deployment holds that names a node: its ED's system mailbox's, or its
/// connection's; `None` for any other, and for a connection that learns its address once
/// connected.
fn record_address(record: &DeploymentRecord) -> Option<&str> {
    match (&record.mailbox, &record.connection) {
        (Some(mailbox), _) => Some(mailbox.address.as_str()),
        (None, Some(connection)) => connection.address.as_deref(),
        (None, None) => None,
    }
}

/// A connection's address as its channel holds it since its birth (docs/io/io-email-imap-v1.md
/// §4): no version changes it, since the IO registers it on the ED once and identity removes no
/// channel; a new address is a new connection, this one removed and another added. Letter case is
/// not a change, as identity compares an address. A connection whose channel learns its address
/// once connected holds none here, and a version names none either.
fn address_kept(record: &DeploymentRecord, package: &Package, blanks: &Value) -> Result<(), Value> {
    let (Some(held), Some(connection)) = (&record.connection, &package.connection) else {
        return Ok(());
    };
    let kept = match (connection_address(package, blanks), held.address.as_deref()) {
        (None, None) => connection.address.is_none(),
        (Some(given), Some(held)) => given.eq_ignore_ascii_case(held),
        _ => false,
    };
    if kept {
        return Ok(());
    }
    let what = match connection.address.as_deref() {
        Some(path) => format!("the blank '{path}' holds the connection's address"),
        None => "the version names no blank for the connection's address".to_string(),
    };
    Err(error_answer(
        BLANK_INVALID,
        format!(
            "{what}, which its channel holds since its birth: a version keeps it, and a new address is a new connection (this one removed, another added)"
        ),
    ))
}

/// The version a going back takes (§3.4, D5): one of the deployment's last three, other than the
/// one it runs and those with its content; the previous one by default. A failed run with none is
/// left by an upgrade to the version it runs (FINDINGS A-434), and its refusal says so.
fn version_back(record: &DeploymentRecord, to: Option<u32>) -> Result<DeploymentVersion, Value> {
    let earlier: Vec<&DeploymentVersion> = record.earlier_versions().collect();
    let Some(previous) = earlier.first() else {
        let why = if record.versions.len() > 1 {
            "its last three versions hold no content but the one it runs"
        } else {
            "it has run one version only"
        };
        let way_out = if record.state == DeploymentState::Failed {
            "; a failed run is left by cd_upgrade to the version it runs, no blank changed"
        } else {
            ""
        };
        return Err(error_answer(
            INVALID_REQUEST,
            format!("the deployment has no version to go back to: {why}{way_out}"),
        ));
    };
    let Some(n) = to else {
        return Ok((*previous).clone());
    };
    earlier
        .iter()
        .find(|version| version.n == n)
        .map(|version| (*version).clone())
        .ok_or_else(|| {
            let numbers: Vec<String> = earlier.iter().map(|version| version.n.to_string()).collect();
            error_answer(
                INVALID_REQUEST,
                format!(
                    "the deployment goes back to one of its last three versions with a content other than the one it runs: {}",
                    numbers.join(", ")
                ),
            )
        })
}

/// An upgrade's or a going back's order, as its run's target records it.
struct InPlaceOrder {
    how: &'static str,
    back_to: Option<u32>,
    request_key: String,
    request_hash: String,
    by: String,
}

/// The tenant an order is scoped to: the one Cloud claims, or the one the order names; when both
/// are there they must be one, or nothing is found.
fn scoped_tenant(caller: &Caller, named: Option<String>) -> Result<Option<String>, Value> {
    match (&caller.tenant_id, named) {
        (Some(claimed), Some(named)) if *claimed != named => {
            Err(error_answer(NOT_FOUND, "nothing of that tenant is found"))
        }
        (Some(claimed), _) => Ok(Some(claimed.clone())),
        (None, named) => Ok(named),
    }
}

/// A deployment's whole record as `cd_get` shows it: its versions, its current one and its run's
/// target among it (docs/deployment-versions-v1.md D9), but no order's content hash.
fn record_view(record: &DeploymentRecord) -> Value {
    let mut view = serde_json::to_value(record).unwrap_or(Value::Null);
    if let Some(fields) = view.as_object_mut() {
        fields.remove("request_hash");
    }
    if let Some(versions) = view.get_mut("versions").and_then(Value::as_array_mut) {
        for version in versions {
            if let Some(fields) = version.as_object_mut() {
                fields.remove("request_hash");
            }
        }
    }
    if let Some(fields) = view.get_mut("target").and_then(Value::as_object_mut) {
        fields.remove("request_hash");
    }
    view
}

/// A version as a listing shows it: its number, hash, package, how and when, no values.
fn version_line(version: &crate::store::DeploymentVersion) -> Value {
    let mut line = json!({
        "n": version.n,
        "hash": version.hash,
        "package": version.package,
        "how": version.how,
        "at_ms": version.at_ms,
        "by": version.by,
    });
    if let Some(back_to) = version.back_to {
        line["back_to"] = json!(back_to);
    }
    line
}

/// A run's target as an answer shows it: the package it goes to, how, and the version it goes
/// back to.
fn target_line(target: &crate::store::RunTarget) -> Value {
    let mut line = json!({"package": target.package, "how": target.how, "by": target.by, "at_ms": target.at_ms});
    if let Some(back_to) = target.back_to {
        line["back_to"] = json!(back_to);
    }
    line
}

fn summary_view(record: &DeploymentRecord) -> Value {
    let mut view = json!({
        "deployment_id": record.deployment_id,
        "grouping": record.grouping,
        "tenant_id": record.tenant_id,
        "source": record.source,
        "state": record.state.as_str(),
        "hive": record.hive,
        "nodes": record.nodes,
        "current": record.current,
        "versions": record.versions.iter().map(version_line).collect::<Vec<_>>(),
        "created_at_ms": record.created_at_ms,
        "updated_at_ms": record.updated_at_ms,
    });
    if let Some(target) = &record.target {
        view["target"] = target_line(target);
    }
    if let Some(failure) = &record.failure {
        view["failure"] = json!(failure);
    }
    // A connection's channel, and what its run's check read.
    if let Some(connection) = &record.connection {
        view["connection"] = json!(connection);
    }
    if let Some(check) = &record.connection_check {
        view["connection_check"] = check.clone();
    }
    view
}

/// A node's status as an answer shows it: what `get_node_status` says of its lifecycle, its health,
/// its runtime and its extensions (the conscious's `speaks_as`, the IO's `person_ilk`). A node its
/// hive holds no instance of, as the runs read it (`runner::node_absent`), shows
/// `lifecycle_state` `NOT_FOUND`: SY.deploy's word, which no orchestrator answers.
fn status_view(outcome: &AdminOutcome) -> Value {
    if crate::runner::node_absent(outcome) {
        return json!({"lifecycle_state": "NOT_FOUND"});
    }
    match outcome {
        AdminOutcome::Ok(payload) => {
            let status = &payload["node_status"];
            let mut view = json!({
                "lifecycle_state": status["lifecycle_state"],
                "health_state": status["health_state"],
                "runtime_version": status["runtime"]["resolved_version"],
            });
            for field in ["extensions", "last_error", "launched_by"] {
                if let Some(value) = status.get(field).filter(|value| !value.is_null()) {
                    view[field] = value.clone();
                }
            }
            view
        }
        AdminOutcome::Refused { code, detail, .. } => {
            json!({"lifecycle_state": null, "error_code": code, "error": detail})
        }
        AdminOutcome::Unanswered(why) => json!({"lifecycle_state": null, "error": why}),
    }
}

/// Whether a node's status, as an answer shows it, says the node sits behind its channel's shared
/// door: the IO skeleton's `extensions.door` of a channel that is called in.
fn says_a_door(status: &Value) -> bool {
    status["extensions"]["door"].is_object()
}

/// A channel's door as `cd_get` shows it beside a node's status: what SY.admin's
/// `get_channel_door` says of it (whether it is open, its path on the edge and its public
/// address), or why it was not read.
fn door_view(channel: &str, outcome: &AdminOutcome) -> Value {
    match outcome {
        AdminOutcome::Ok(payload) => json!({
            "channel": channel,
            "open": payload["open"],
            "url": payload["url"],
            "public_url": payload["public_url"],
        }),
        AdminOutcome::Refused { code, detail, .. } => {
            json!({"channel": channel, "open": null, "error_code": code, "error": detail})
        }
        AdminOutcome::Unanswered(why) => json!({"channel": channel, "open": null, "error": why}),
    }
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A secret as `vault_list` shows it: its key, the metadata SY.deploy reads, and whether it holds
/// a value (a key reserved for its node holds none until a put gives it one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretView {
    pub key: String,
    pub resource_type: String,
    pub owner: Option<String>,
    pub assigned_ilks: Vec<String>,
    pub has_value: bool,
}

impl SecretView {
    /// A tenant's general secret: no owner and no node assigned, which any node of the tenant
    /// reads.
    pub fn is_general(&self) -> bool {
        self.owner.is_none() && self.assigned_ilks.is_empty()
    }
}

pub fn secrets_of(payload: &Value) -> Vec<SecretView> {
    payload["secrets"]
        .as_array()
        .map(|secrets| {
            secrets
                .iter()
                .filter_map(|secret| {
                    let metadata = &secret["metadata"];
                    Some(SecretView {
                        key: secret["key"].as_str()?.to_string(),
                        resource_type: metadata["resource_type"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                        owner: metadata["ilk"]
                            .as_str()
                            .map(str::to_string)
                            .filter(|ilk| !ilk.is_empty()),
                        assigned_ilks: metadata["assigned_ilks"]
                            .as_array()
                            .map(|ilks| {
                                ilks.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        has_value: secret["has_value"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A `vault_list` of one tenant's keys of one type (of every type without one), the ones that
/// start with `prefix`.
pub fn vault_list_call(
    tenant_id: &str,
    resource_type: Option<&str>,
    prefix: Option<&str>,
    timeout: Duration,
) -> AdminCall {
    let mut filter = json!({"tenant_id": tenant_id, "limit": 200});
    if let Some(resource_type) = resource_type {
        filter["resource_type"] = json!(resource_type);
    }
    if let Some(prefix) = prefix {
        filter["prefix"] = json!(prefix);
    }
    AdminCall {
        action: "vault_list".to_string(),
        target: MOTHERBEE.to_string(),
        params: json!({"filter": filter}),
        timeout,
    }
}

impl Deployer {
    /// Opens SY.deploy's state: its records, the copies they name (a copy no record names goes),
    /// and the runs to resume: every deployment left `deploying` or `removing`. The catalog is the
    /// package stores, read at each call.
    pub fn open(
        admin: Arc<dyn AdminApi>,
        world: Arc<dyn World>,
        store: Store,
        packages: PackageStores,
        timings: Timings,
        jobs: mpsc::UnboundedSender<Job>,
    ) -> Result<Arc<Deployer>, String> {
        store
            .ensure_dirs()
            .map_err(|err| format!("SY.deploy's state directory: {err}"))?;
        // The stores' reader reads SY.deploy's copies too (docs/deployment-versions-v1.md §3.5).
        let packages = packages.with_copies(store.sources_dir());
        let (records, unreadable) = store.load_deployments();
        for what in unreadable {
            tracing::error!(record = %what, "a deployment's record does not read; it is left alone");
        }
        let deployer = Arc::new(Deployer {
            admin,
            world,
            store,
            packages,
            timings,
            inner: Mutex::new(Inner {
                records: records
                    .into_iter()
                    .map(|record| (record.deployment_id.clone(), record))
                    .collect(),
                ..Inner::default()
            }),
            jobs,
        });
        deployer.load_sources();
        deployer.resume();
        Ok(deployer)
    }

    /// The copies, as SY.deploy starts: each one a record holds (D7: its current version's, its
    /// run's target's, and those of its last three versions), read. A copy no record holds goes:
    /// its last record was forgotten while it could not be removed, its order took nothing, or
    /// it fell out of every record's last three versions. A record whose copy is missing, or does
    /// not read, cannot converge or go back to it, and is logged.
    fn load_sources(&self) {
        let mut inner = lock(&self.inner);
        let named: BTreeSet<(String, String)> = inner
            .records
            .values()
            .flat_map(DeploymentRecord::held_copies)
            .collect();
        for (id, version, bytes) in self.store.source_copies() {
            let key = (id.clone(), version.clone());
            if !named.contains(&key) {
                match self.store.remove_source_copy(&id, &version) {
                    Ok(()) => {
                        tracing::info!(package = %id, version = %version, "a package copy no record holds was removed")
                    }
                    Err(err) => {
                        tracing::error!(package = %id, version = %version, error = %err, "a package copy no record holds could not be removed")
                    }
                }
                continue;
            }
            match std::str::from_utf8(&bytes)
                .map_err(|err| err.to_string())
                .and_then(parse_package)
            {
                Ok(parsed) if parsed.package.id == id && parsed.package.version == version => {
                    inner.sources.insert(key, parsed);
                }
                Ok(_) => {
                    tracing::error!(package = %id, version = %version, "a package copy names another package; it is left out")
                }
                Err(err) => {
                    tracing::error!(package = %id, version = %version, error = %err, "a package copy does not read; it is left out")
                }
            }
        }
        for (id, version) in named {
            if !inner.sources.contains_key(&(id.clone(), version.clone())) {
                tracing::error!(package = %id, version = %version, "SY.deploy holds no copy of a version a deployment's record holds: that deployment cannot converge on it, nor go back to it");
            }
        }
    }

    /// The catalog, read from the package stores now (docs/package-catalog-one-store-v1.md §3.2):
    /// every package that passes its check and is not withdrawn. A withdrawals' file that does not
    /// read offers nothing. A version the stores hold with another content than the copy
    /// SY.deploy keeps of it is left out, by the stores' reader, which reads the copies too
    /// (docs/deployment-versions-v1.md §3.5): a change is a new version.
    pub fn catalog(&self) -> Vec<ParsedPackage> {
        let catalog = self.packages.read();
        if let Err(why) = &catalog.withdrawals {
            tracing::error!(error = %why, "the withdrawals' file does not read: SY.deploy offers no package until it reads");
            return Vec::new();
        }
        for stored in catalog
            .packages
            .iter()
            .filter(|stored| catalog.differs_from_copy(stored))
        {
            tracing::error!(package = %stored.id, version = %stored.version, store = stored.store.as_str(), "the stores hold a version with another content than the copy its deployments run: a change is a new version, and this one is left out of the catalog");
        }
        catalog
            .offered()
            .map(|(_, parsed)| parsed.clone())
            .collect()
    }

    /// The runs left under way go on: every deployment left `deploying` or `upgrading` (an
    /// upgrade's or a going back's run, to its target), and every removal.
    fn resume(&self) {
        let mut jobs = Vec::new();
        {
            let mut inner = lock(&self.inner);
            let mut removals: BTreeMap<String, Vec<DeploymentRecord>> = BTreeMap::new();
            for record in inner.records.values() {
                match record.state {
                    DeploymentState::Deploying | DeploymentState::Upgrading => jobs.push((
                        record.grouping_key().to_string(),
                        Job::Deploy(record.deployment_id.clone()),
                    )),
                    DeploymentState::Removing => removals
                        .entry(record.grouping_key().to_string())
                        .or_default()
                        .push(record.clone()),
                    _ => {}
                }
            }
            for (key, mut records) in removals {
                records.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
                let whole = records.iter().any(|record| {
                    record
                        .removal
                        .as_ref()
                        .is_some_and(|removal| removal.whole_grouping)
                });
                let person = records
                    .iter()
                    .find(|record| record.founding && whole)
                    .map(|record| record.grouping.id.clone());
                jobs.push((
                    key.clone(),
                    Job::Remove {
                        grouping_key: key,
                        tenant_id: records[0].tenant_id.clone(),
                        deployment_ids: records
                            .iter()
                            .map(|record| record.deployment_id.clone())
                            .collect(),
                        person,
                    },
                ));
            }
            for (key, _) in &jobs {
                inner.busy.insert(key.clone());
            }
        }
        for (_, job) in jobs {
            tracing::info!(job = ?job, "a run left under way resumes");
            let _ = self.jobs.send(job);
        }
    }

    pub fn record(&self, deployment_id: &str) -> Option<DeploymentRecord> {
        lock(&self.inner).records.get(deployment_id).cloned()
    }

    /// Changes a record and writes it.
    pub fn update_record(
        &self,
        deployment_id: &str,
        change: impl FnOnce(&mut DeploymentRecord),
    ) -> Option<DeploymentRecord> {
        let mut inner = lock(&self.inner);
        let record = inner.records.get_mut(deployment_id)?;
        change(record);
        if let Err(err) = self.store.save_deployment(record) {
            tracing::error!(deployment_id = %deployment_id, error = %err, "a deployment's record could not be written");
        }
        Some(record.clone())
    }

    pub fn journal(&self, deployment_id: &str, mut entry: Value) {
        entry["at_ms"] = json!(self.world.now_ms());
        if let Err(err) = self.store.append_journal(deployment_id, &entry) {
            tracing::error!(deployment_id = %deployment_id, error = %err, "a journal line could not be written");
        }
    }

    pub fn release(&self, grouping_key: &str) {
        lock(&self.inner).busy.remove(grouping_key);
    }

    /// A package a deployment runs or ran, offered or not: its copy, pinned by its hash at its
    /// order.
    pub fn copy_of(&self, source: &SourceRef) -> Result<ParsedPackage, String> {
        let inner = lock(&self.inner);
        let parsed = inner
            .sources
            .get(&(source.id.clone(), source.version.clone()))
            .cloned()
            .ok_or_else(|| {
                format!(
                    "SY.deploy holds no copy of the source {} version {}",
                    source.id, source.version
                )
            })?;
        if parsed.hash != source.hash {
            return Err(format!(
                "the copy of the source {} version {} is not the one the deployment pinned",
                source.id, source.version
            ));
        }
        Ok(parsed)
    }

    /// What a deployment's run converges on: its target's package and values while an upgrade or
    /// a going back runs (D1), else its first order's. Or a run's failure, a code and its detail:
    /// `SOURCE_NOT_FOUND` when SY.deploy holds no copy of the package, `DESIRED_STATE_INVALID`
    /// when the copy and the record make none (FINDINGS A-501).
    pub fn desired_for(&self, record: &DeploymentRecord) -> Result<DesiredState, (String, String)> {
        let (source, _) = record.run_source();
        let copy = self
            .copy_of(source)
            .map_err(|err| (SOURCE_NOT_FOUND.to_string(), err))?;
        desired_state(&copy, record).map_err(|err| (DESIRED_STATE_INVALID.to_string(), err))
    }

    /// Serves one order: a write as a `command`, a read as a `query` (the 2D contracts §1, §2).
    pub async fn handle(&self, kind: &str, action: &str, payload: Value) -> Value {
        let answer = match (kind, action) {
            ("command", "cd_deploy") => self.cd_deploy(payload).await,
            ("command", "cd_upgrade") => self.cd_upgrade(payload).await,
            ("command", "cd_rollback") => self.cd_rollback(payload).await,
            ("command", "cd_remove") => self.cd_remove(payload),
            ("command", "cd_forget") => self.cd_forget(payload),
            ("query", "cd_get") => self.cd_get(payload).await,
            ("query", "cd_list") => self.cd_list(payload).await,
            ("query", "cd_catalog") => self.cd_catalog(payload),
            ("query", "cd_tree") => self.cd_tree(payload).await,
            (_, action) if COMMANDS.contains(&action) => Err(error_answer(
                INVALID_REQUEST,
                format!("{action} is a command"),
            )),
            (_, action) if QUERIES.contains(&action) => Err(error_answer(
                INVALID_REQUEST,
                format!("{action} is a query"),
            )),
            _ => Err(error_answer(
                INVALID_REQUEST,
                format!("SY.deploy has no action '{action}'"),
            )),
        };
        answer.unwrap_or_else(|refusal| refusal)
    }

    // --- cd_deploy (§2.1, §5.1) -----------------------------------------------------------------

    async fn cd_deploy(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(
            &fields,
            &[
                "tenant_id",
                "request_key",
                "source",
                "grouping",
                "blanks",
                "hive",
            ],
            "cd_deploy",
        )?;
        // The tenant: a user tenant, active, in the identity SHM.
        let tenant_id = text_field(&fields, "tenant_id")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "tenant_id is required, tnt:<uuid>"))?;
        if !ids::is_tenant_id(&tenant_id) {
            return Err(error_answer(
                INVALID_REQUEST,
                "tenant_id is a tenant, tnt:<uuid>",
            ));
        }
        scoped_tenant(&caller, Some(tenant_id.clone()))?;
        if tenant_id == fluxbee_sdk::identity::DEFAULT_ROOT_TENANT_ID {
            return Err(error_answer(
                INVALID_REQUEST,
                "a deployment is a user tenant's, never the root tenant's",
            ));
        }
        match self.world.tenant_status(&tenant_id) {
            Ok(Some(status)) if status == "active" => {}
            Ok(Some(status)) => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!("the tenant is {status}, not active"),
                ))
            }
            Ok(None) => return Err(error_answer(NOT_FOUND, "no such tenant")),
            Err(err) => {
                return Err(error_answer(
                    BUSY,
                    format!("the identity SHM cannot be read now: {err}"),
                ))
            }
        }
        let request_key = request_key_field(&fields)?;
        let source_ask = fields
            .get("source")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                error_answer(INVALID_REQUEST, "source is required: {\"id\", \"version\"}")
            })?;
        only_fields(source_ask, &["id", "version"], "source")?;
        let source_id = text_field(source_ask, "id")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "source.id is required"))?;
        let source_version = text_field(source_ask, "version")?;
        let grouping_ask = fields
            .get("grouping")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                error_answer(INVALID_REQUEST, "grouping is required: {\"kind\", \"id\"}")
            })?;
        only_fields(grouping_ask, &["kind", "id"], "grouping")?;
        let grouping_kind = text_field(grouping_ask, "kind")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "grouping.kind is required"))?;
        let grouping_id = text_field(grouping_ask, "id")?;
        let blanks = match fields.get("blanks") {
            // A null is an absent field, at every depth: SY.admin drops the top-level ones.
            Some(Value::Object(blanks)) => without_nulls(&Value::Object(blanks.clone())),
            _ => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    "blanks is required, an object",
                ))
            }
        };
        let hive_ask = text_field(&fields, "hive")?;
        // The order's content as read, so a field sent as null and one left out are the same.
        let content = json!({
            "tenant_id": tenant_id,
            "source": {"id": source_id, "version": source_version},
            "grouping": {"kind": grouping_kind, "id": grouping_id},
            "blanks": blanks,
            "hive": hive_ask,
        });
        let request_hash = order_hash(&content);

        // The request key: new in this tenant, or the same content as before. One an upgrade or a
        // going back holds names another order.
        let (existing, in_place) = {
            let inner = lock(&self.inner);
            let mine = inner
                .records
                .values()
                .filter(|record| record.tenant_id == tenant_id);
            let mut existing = None;
            let mut in_place = false;
            for record in mine {
                match key_use(record, &request_key) {
                    Some(KeyUse::Birth) => existing = Some(record.clone()),
                    Some(KeyUse::Version(_) | KeyUse::Target(_)) => in_place = true,
                    None => {}
                }
            }
            (existing, in_place)
        };
        if in_place {
            return Err(error_answer(
                REQUEST_KEY_REUSED,
                "the request_key names another order of this tenant",
            ));
        }
        if let Some(existing) = existing {
            if existing.request_hash != request_hash {
                return Err(error_answer(
                    REQUEST_KEY_REUSED,
                    "the request_key names another order of this tenant",
                ));
            }
            return self.replay(existing, &caller);
        }

        // The package: a version the catalog offers the tenant.
        let (parsed, offer) =
            self.offered_package(&tenant_id, &source_id, source_version.as_deref())?;
        let package = &parsed.package;

        // The grouping: of the kind the package deploys into. An executive makes a new ED's; a
        // capability of one ED and a connection go into that ED's; infrastructure and a capability
        // of every ED into the tenant's, made by the first deployment that needs it.
        let into = package.deploys_into();
        if grouping_kind != into {
            return Err(error_answer(
                INVALID_REQUEST,
                format!(
                    "the package {} ({}) deploys into a grouping of kind {into}",
                    package.id,
                    package.kind.as_str()
                ),
            ));
        }
        let mut hive_of_grouping = None;
        let mut ed_email = None;
        let grouping = if package.kind == PackageKind::Executive {
            if grouping_id.is_some() {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!(
                        "the package {} founds a new grouping: name no grouping id",
                        package.id
                    ),
                ));
            }
            None
        } else {
            let existing = if into == GROUPING_ED {
                let id = grouping_id.as_ref().ok_or_else(|| {
                    error_answer(
                        INVALID_REQUEST,
                        format!(
                            "a {} of one ED names its ED: grouping.id, its ILK or its short id",
                            package.kind.as_str()
                        ),
                    )
                })?;
                Some(self.ed_grouping(&tenant_id, id, &offer)?)
            } else {
                self.tenant_grouping(&tenant_id, grouping_id.as_deref())?
            };
            match existing {
                Some(existing) => {
                    if hive_ask.as_ref().is_some_and(|hive| *hive != existing.hive) {
                        return Err(error_answer(
                            INVALID_REQUEST,
                            "a grouping's deployments go to its hive",
                        ));
                    }
                    let inner = lock(&self.inner);
                    // The grouping's deployments that hold what they were given: never one
                    // removed.
                    let held = |record: &&DeploymentRecord| {
                        record.grouping_key() == existing.grouping.short_id && record.holds()
                    };
                    // A package runs once in a grouping; a connection whose order carries its
                    // address runs again with another one, each mailbox its own node (FINDINGS
                    // A-516), and the same address is the address check's (`ADDRESS_TAKEN`).
                    let again_by_address = package
                        .connection
                        .as_ref()
                        .is_some_and(|connection| connection.address.is_some());
                    if let Some(running) = inner
                        .records
                        .values()
                        .filter(held)
                        .find(|record| record.source.id == package.id && !again_by_address)
                    {
                        return Err(error_answer(
                            INVALID_REQUEST,
                            format!(
                                "the grouping runs the package {} already, in the deployment {}",
                                package.id, running.deployment_id
                            ),
                        ));
                    }
                    drop(inner);
                    hive_of_grouping = Some(existing.hive);
                    ed_email = existing.email;
                    Some(existing.grouping)
                }
                None => None,
            }
        };

        // The blanks: exactly the package's, each by its type.
        let part = Part { parsed, blanks };
        let package = &part.parsed.package;
        check_blanks(package, &part.blanks)
            .map_err(|err| error_answer(BLANK_INVALID, err.to_string()))?;
        // The credential keys: each one the blanks give a node, that node's alone (FINDINGS
        // A-395).
        self.check_credentials(&tenant_id, &part, None)?;

        // The hive: a live worker with room under the router's 1024.
        let node_count = package.nodes.len();
        let hive = match hive_of_grouping {
            Some(hive) => {
                self.room_on(&hive, node_count)?;
                hive
            }
            None => self.pick_hive(hive_ask.as_deref(), node_count)?,
        };
        self.check_runtimes(package)?;

        // The keys: each agent's provider key, and each credential the blanks name.
        self.check_keys(&tenant_id, &part).await?;

        // The system mailbox an ED is born with: its name as Cloud gives it, at the installation's
        // mail domain (docs/ed-system-mailbox-v1.md §1.6).
        let mailbox = self.order_mailbox(&part).await?;
        if let Some(mailbox) = &mailbox {
            ed_email = Some(mailbox.address.clone());
        }

        // The address: the system mailbox an ED is born with, or a connection's; free in
        // SY.deploy's deployments (identity answers for whoever else holds it, at the step that
        // writes it); an email connection of an ED carries another address than its system
        // mailbox's.
        let ed = grouping.as_ref().map(|grouping| grouping.id.clone());
        let address = self.check_address(&part, ed.as_deref(), ed_email.as_deref(), None)?;

        // The ids: minted, and held by no SHM entry and no record.
        let (deployment_id, grouping, nodes) =
            self.mint_ids(&part, &hive, grouping, &tenant_id, address.as_deref())?;
        // The mailbox's password: its ED's key in the vault, named by the ED's short id, which
        // SY.admin fills at the birth's first step, assigned to the mailbox's IO already.
        let mailbox = mailbox.map(|mailbox| RecordMailbox {
            credential_key: format!("{ED_MAILBOX_KEY_PREFIX}{}", grouping.short_id),
            ..mailbox
        });
        let now = self.world.now_ms();
        let founding = package.founds.is_some();
        let (email, connection) = match (founding, &package.connection, address) {
            (true, _, Some(email)) => (Some(email.to_ascii_lowercase()), None),
            // A channel that learns its address once connected holds none (`None`).
            (false, Some(spec), address) => (
                None,
                Some(RecordConnection {
                    family: spec.family.clone(),
                    address,
                }),
            ),
            _ => (None, None),
        };
        let mut record = DeploymentRecord {
            deployment_id,
            grouping,
            tenant_id,
            request_key,
            request_hash,
            source: SourceRef {
                id: package.id.clone(),
                version: package.version.clone(),
                hash: part.parsed.hash.clone(),
            },
            founding,
            email,
            mailbox,
            connection,
            connection_check: None,
            blanks: part.blanks.clone(),
            hive,
            nodes,
            assets: BTreeMap::new(),
            vault: Vec::new(),
            versions: Vec::new(),
            current: None,
            target: None,
            state: DeploymentState::Deploying,
            failure: None,
            removal: None,
            requested_by: caller.by.clone(),
            created_at_ms: now,
            updated_at_ms: now,
            history: Vec::new(),
        };
        let desired =
            desired_state(&part.parsed, &record).map_err(|err| error_answer(BLANK_INVALID, err))?;
        let (assets, vault) = record_parts(&desired);
        record.assets = assets;
        record.vault = vault;
        record.note(now, "accepted", &caller.by, None);
        self.store
            .save_deployment(&record)
            .map_err(|err| error_answer(BUSY, err))?;
        self.journal(
            &record.deployment_id,
            json!({
                "event": "accepted",
                "by": caller.by,
                "source": record.source,
                "grouping": record.grouping,
                "hive": record.hive,
                "nodes": record.nodes,
            }),
        );
        for node in &record.nodes {
            if let Some(from) = &node.revived_from {
                tracing::info!(deployment_id = %record.deployment_id, node_name = %node.node_name, ilk_id = %node.ilk_id, revived_from = %from, "a deployment takes back the retired ILK a node of one that holds nothing left");
            }
        }
        let answer = self.accepted_answer(&record);
        let deployment_id = record.deployment_id.clone();
        {
            let mut inner = lock(&self.inner);
            // The order pins its version; one that pins none takes nothing, and what it wrote goes.
            if let Err(refusal) = self.pin_copy(&mut inner, &part.parsed) {
                drop(inner);
                tracing::error!(deployment_id = %deployment_id, package = %record.source.id, version = %record.source.version, refusal = %refusal, "an order pinned no copy of its version: it takes nothing");
                if let Err(err) = self.store.forget_deployment(&deployment_id) {
                    tracing::error!(deployment_id = %deployment_id, error = %err, "an order that pinned no copy left its record");
                }
                return Err(refusal);
            }
            inner.busy.insert(record.grouping_key().to_string());
            inner.records.insert(deployment_id.clone(), record);
        }
        let _ = self.jobs.send(Job::Deploy(deployment_id));
        Ok(answer)
    }

    /// The version of a package the catalog offers the tenant: the one named, or the newest.
    fn offered_package(
        &self,
        tenant_id: &str,
        source_id: &str,
        version: Option<&str>,
    ) -> Result<(ParsedPackage, Offer), Value> {
        let mut versions: Vec<ParsedPackage> = self
            .catalog()
            .into_iter()
            .filter(|parsed| {
                parsed.package.id == source_id && parsed.package.offer.tenants.admits(tenant_id)
            })
            .collect();
        versions.sort_by(|a, b| compare_versions(&b.package.version, &a.package.version));
        match version {
            Some(version) => versions
                .into_iter()
                .find(|parsed| parsed.package.version == version),
            None => versions.into_iter().next(),
        }
        .map(|parsed| {
            let offer = parsed.package.offer.clone();
            (parsed, offer)
        })
        .ok_or_else(|| {
            error_answer(
                SOURCE_NOT_FOUND,
                "SY.deploy offers the tenant no such package, or no such version of it",
            )
        })
    }

    /// The runtimes a package's nodes run, each at the version its package names, `current` unless
    /// it names one (FINDINGS A-417), never pinned by SY.deploy; a WF's is SY.wf-rules'.
    fn check_runtimes(&self, package: &Package) -> Result<(), Value> {
        for node in package.nodes.iter().filter(|node| !node.is_wf()) {
            match self
                .world
                .runtime_has_version(&node.runtime, &node.runtime_version)
            {
                Ok(true) => {}
                Ok(false) => {
                    let version = if node.runtime_version == RUNTIME_VERSION_CURRENT {
                        "a current version".to_string()
                    } else {
                        format!("the version {}", node.runtime_version)
                    };
                    return Err(error_answer(
                        RUNTIME_NOT_AVAILABLE,
                        format!(
                            "the runtime {} has no {version} in this installation: the package cannot be deployed here",
                            node.runtime
                        ),
                    ));
                }
                Err(err) => {
                    return Err(error_answer(
                        HIVE_UNAVAILABLE,
                        format!("the runtimes manifest cannot be read: {err}"),
                    ))
                }
            }
        }
        Ok(())
    }

    /// An order pins its version (D7): its copy, written once, under the lock a record is taken
    /// and forgotten under, so no `cd_forget` removes it meanwhile. A copy of the version kept
    /// with another content (the stores changed while the order was checked, and another order
    /// pinned the change), or one that cannot be written, refuses the order.
    fn pin_copy(&self, inner: &mut Inner, parsed: &ParsedPackage) -> Result<(), Value> {
        let source = (parsed.package.id.clone(), parsed.package.version.clone());
        match inner.sources.get(&source).map(|copy| copy.hash.clone()) {
            Some(hash) if hash == parsed.hash => Ok(()),
            Some(_) => Err(error_answer(
                SOURCE_NOT_FOUND,
                format!(
                    "{} version {} changed while the order was checked: a change is a new version",
                    source.0, source.1
                ),
            )),
            None => match self
                .store
                .keep_source_copy(&source.0, &source.1, &parsed.canonical)
            {
                Ok(_) => {
                    inner.sources.insert(source, parsed.clone());
                    Ok(())
                }
                Err(err) => Err(error_answer(BUSY, err)),
            },
        }
    }

    /// The address an order holds, before anything (stage 4 §2.4, docs/digital-executive-v1.md
    /// §61, docs/ed-system-mailbox-v1.md §1.8): an executive's, the system mailbox its ED is born
    /// with (`ed_email`: its name at the installation's mail domain); a connection's, its address,
    /// and an email connection of an ED carries another than the ED's system mailbox
    /// (`ADDRESS_TAKEN`: the customer's own mailbox). One rule for both, in SY.deploy's own
    /// records: no other deployment that holds one has the address in its family, nor another ED
    /// as its system mailbox (`ADDRESS_TAKEN`). Who else holds it is identity's to say, never read
    /// here (docs/ich-and-identifiers-v1.md §5.6): at a birth `create_virtual_person` refuses it,
    /// and identity keeps a connection's address unique when its IO registers the channel
    /// (FINDINGS A-512). `ed` is the ED a connection is for, whose system mailbox is no other's;
    /// none at a birth. A connection's address is checked against every other deployment, the
    /// same ED's too, since an ED holds several mailboxes (FINDINGS A-516); `own` is the
    /// deployment a version goes to in place, which holds its own. `ed_email` is that ED's system
    /// mailbox, or the one the order's executive is born with. The address, for the record and
    /// for its node's name; `None` for a package that holds none, as a connection whose channel
    /// learns it once connected.
    fn check_address(
        &self,
        part: &Part,
        ed: Option<&str>,
        ed_email: Option<&str>,
        own: Option<&str>,
    ) -> Result<Option<String>, Value> {
        let package = &part.parsed.package;
        let (family, address) = if package.founds.is_some() {
            let email = ed_email.ok_or_else(|| {
                error_answer(INVALID_REQUEST, "the ED's system mailbox names no address")
            })?;
            (FAMILY_EMAIL, email.to_string())
        } else if let Some(connection) = &package.connection {
            if connection.address.is_none() {
                return Ok(None);
            }
            let address = connection_address(package, &part.blanks).ok_or_else(|| {
                error_answer(
                    BLANK_INVALID,
                    "the blank that holds the connection's address is not filled",
                )
            })?;
            if connection.family == FAMILY_EMAIL
                && ed_email.is_some_and(|ed_email| address.eq_ignore_ascii_case(ed_email))
            {
                return Err(error_answer(
                    ADDRESS_TAKEN,
                    "that address is the ED's system mailbox, which its own IO reads: an email connection of the ED carries another",
                ));
            }
            (connection.family.as_str(), address)
        } else {
            return Ok(None);
        };
        let email = family == FAMILY_EMAIL;
        let held_by_a_deployment = {
            let inner = lock(&self.inner);
            inner
                .records
                .values()
                .filter(|record| record.holds() && Some(record.deployment_id.as_str()) != own)
                .any(|record| {
                    let as_connection = record.connection.as_ref().is_some_and(|held| {
                        held.family == family
                            && held
                                .address
                                .as_deref()
                                .is_some_and(|held| held.eq_ignore_ascii_case(&address))
                    });
                    let as_an_eds_email = email
                        && Some(record.grouping.id.as_str()) != ed
                        && record
                            .email
                            .as_deref()
                            .is_some_and(|held| held.eq_ignore_ascii_case(&address));
                    as_connection || as_an_eds_email
                })
        };
        if held_by_a_deployment {
            return Err(error_answer(
                ADDRESS_TAKEN,
                "another deployment holds that address",
            ));
        }
        Ok(Some(address))
    }

    /// The system mailbox an executive's order names (docs/ed-system-mailbox-v1.md §1.6, §3): its
    /// name as its blank holds it, Cloud's, taken as given, at the domain of the mail server the
    /// installation's SY.admin names (`ed_mailbox_status`, from its configuration), whose data the
    /// record keeps for the mailbox's IO, so a run computes the same. Its credential key is named
    /// once the order's ids are minted. `None` for a package with no mailbox. An installation with
    /// no mail server refuses an executive (`MAILBOX_NOT_CONFIGURED`); a SY.admin that does not
    /// answer refuses it for now (`BUSY`). Whether the mail server takes the name is its own to
    /// say, at the birth's first step.
    async fn order_mailbox(&self, part: &Part) -> Result<Option<RecordMailbox>, Value> {
        let package = &part.parsed.package;
        if package.mailbox.is_none() {
            return Ok(None);
        }
        let name = mailbox_name(package, &part.blanks).ok_or_else(|| {
            error_answer(
                BLANK_INVALID,
                "the blank that holds the name of the ED's system mailbox is not filled",
            )
        })?;
        let call = AdminCall {
            action: "ed_mailbox_status".to_string(),
            target: MOTHERBEE.to_string(),
            params: json!({}),
            timeout: self.timings.check_call,
        };
        let status = match self.admin.call(&call).await {
            AdminOutcome::Ok(payload) => payload,
            AdminOutcome::Refused { code, detail, .. } => {
                return Err(error_answer(
                    BUSY,
                    format!("the mail server's data could not be read through SY.admin's ed_mailbox_status: {code}: {detail}"),
                ))
            }
            AdminOutcome::Unanswered(why) => {
                return Err(error_answer(
                    BUSY,
                    format!("the mail server's data could not be read through SY.admin's ed_mailbox_status: {why}"),
                ))
            }
        };
        let server = &status["server"];
        let named = |field: &str| {
            server[field]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty())
        };
        let domain = status["domain"]
            .as_str()
            .map(str::trim)
            .filter(|domain| !domain.is_empty());
        let configured = status["configured"].as_bool() == Some(true)
            && named("imap_host")
            && named("smtp_host");
        let (true, Some(domain)) = (configured, domain) else {
            return Err(error_answer(
                MAILBOX_NOT_CONFIGURED,
                "this installation names no mail server for the EDs' system mailboxes (SY.admin's ed_mailbox configuration), and an ED is born with one",
            ));
        };
        Ok(Some(RecordMailbox {
            address: format!("{name}@{}", domain.to_ascii_lowercase()),
            name,
            credential_key: String::new(),
            server: server.clone(),
        }))
    }

    /// An ED's grouping a capability or a connection goes into: its founding deployment, active,
    /// of the tenant; the package offered to that ED; its conscious, which a door starts from and
    /// a connection's IO sends to; and the email it was born with.
    fn ed_grouping(&self, tenant_id: &str, id: &str, offer: &Offer) -> Result<Existing, Value> {
        let inner = lock(&self.inner);
        let founding = inner
            .records
            .values()
            .find(|record| {
                record.founding
                    && record.tenant_id == tenant_id
                    && record.state != DeploymentState::Removed
                    && record.grouping.kind == GROUPING_ED
                    && (record.grouping.id == id || record.grouping.short_id == id)
            })
            .cloned()
            .ok_or_else(|| error_answer(NOT_FOUND, "no such ED in the tenant"))?;
        if inner.busy.contains(founding.grouping_key()) {
            return Err(error_answer(BUSY, "the grouping has a run under way"));
        }
        drop(inner);
        if founding.state != DeploymentState::Active {
            return Err(error_answer(
                INVALID_REQUEST,
                format!(
                    "the ED's founding deployment is {}, not active",
                    founding.state.as_str()
                ),
            ));
        }
        if !offer.eds.admits(&founding.grouping.short_id) {
            return Err(error_answer(
                SOURCE_NOT_FOUND,
                "SY.deploy offers that ED no such package",
            ));
        }
        let conscious = founding
            .nodes
            .iter()
            .find(|node| node.work_role == WORK_ROLE_CONSCIOUS)
            .map(|node| node.node_name.clone())
            .ok_or_else(|| error_answer(INVALID_REQUEST, "the ED has no conscious"))?;
        Ok(Existing {
            grouping: GroupingRef {
                conscious: Some(conscious),
                ..founding.grouping.clone()
            },
            hive: founding.hive,
            email: founding.email,
        })
    }

    /// The tenant's grouping (stage 3 §4): the one its deployments that are not removed name, or
    /// none yet, when the first deployment that needs it makes it. An id names it: the tenant's
    /// id or its short id.
    fn tenant_grouping(
        &self,
        tenant_id: &str,
        id: Option<&str>,
    ) -> Result<Option<Existing>, Value> {
        let inner = lock(&self.inner);
        let live = inner
            .records
            .values()
            .find(|record| {
                record.tenant_id == tenant_id
                    && record.grouping.kind == GROUPING_TENANT
                    && record.state != DeploymentState::Removed
            })
            .cloned();
        match (live, id) {
            (Some(record), Some(id)) if record.grouping.id != id && record.grouping.short_id != id => {
                Err(error_answer(NOT_FOUND, "no such grouping in the tenant"))
            }
            (None, Some(_)) => Err(error_answer(
                NOT_FOUND,
                "the tenant has no grouping of its own yet: name no grouping id, and the first deployment makes it",
            )),
            (Some(record), _) => {
                if inner.busy.contains(record.grouping_key()) {
                    return Err(error_answer(BUSY, "the grouping has a run under way"));
                }
                Ok(Some(Existing {
                    grouping: GroupingRef {
                        conscious: None,
                        ..record.grouping.clone()
                    },
                    hive: record.hive,
                    email: None,
                }))
            }
            (None, None) => Ok(None),
        }
    }

    /// The same order again (§2.1, §2.2): the same deployment; a failed one resumes where it
    /// stopped. One whose first run ended well (it has a version) is done, whatever its later
    /// upgrades did: an upgrade's failure is its own order's.
    fn replay(&self, existing: DeploymentRecord, caller: &Caller) -> Answer {
        match existing.state {
            DeploymentState::Deploying => Ok(self.accepted_answer(&existing)),
            DeploymentState::Failed if existing.current.is_none() => {
                if existing
                    .failure
                    .as_ref()
                    .is_some_and(|failure| failure.operation == "remove")
                {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        "the deployment's removal failed: ask for its removal again",
                    ));
                }
                if lock(&self.inner).busy.contains(existing.grouping_key()) {
                    return Err(error_answer(BUSY, "the grouping has a run under way"));
                }
                let now = self.world.now_ms();
                let by = caller.by.clone();
                let resumed = self
                    .update_record(&existing.deployment_id, |record| {
                        if record.state == DeploymentState::Failed {
                            record.state = DeploymentState::Deploying;
                            let step = record.failure.take().map(|failure| failure.step);
                            record.note(now, "resumed", &by, step);
                        }
                    })
                    .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
                self.journal(
                    &existing.deployment_id,
                    json!({"event": "resumed", "by": caller.by}),
                );
                lock(&self.inner)
                    .busy
                    .insert(resumed.grouping_key().to_string());
                let _ = self.jobs.send(Job::Deploy(resumed.deployment_id.clone()));
                Ok(self.accepted_answer(&resumed))
            }
            _ => {
                let mut answer = self.accepted_answer(&existing);
                answer["accepted"] = json!(false);
                Ok(answer)
            }
        }
    }

    /// The answer to a write that is taken: SY.admin turns `accepted` into HTTP 202. An ED's
    /// founding deployment's names the email it is born with.
    pub fn accepted_answer(&self, record: &DeploymentRecord) -> Value {
        let mut answer = accepted_view(record);
        if let Some(email) = &record.email {
            answer["email"] = json!(email);
        }
        answer
    }

    /// The nodes a hive's deployments under way will add, not counted by its router yet.
    fn pending_nodes(&self, hive: Option<&str>) -> u32 {
        lock(&self.inner)
            .records
            .values()
            .filter(|record| record.state == DeploymentState::Deploying)
            .filter(|record| hive.is_none_or(|hive| record.hive == hive))
            .map(|record| record.nodes.len() as u32)
            .sum()
    }

    fn room_on(&self, hive: &str, nodes: usize) -> Result<(), Value> {
        let capacity = self.world.capacity().map_err(|err| {
            error_answer(
                HIVE_UNAVAILABLE,
                format!("the hives cannot be read now: {err}"),
            )
        })?;
        let nodes = nodes as u32;
        if capacity.total_remote_nodes + self.pending_nodes(None) + nodes > MAX_REMOTE_NODES {
            return Err(error_answer(
                HIVE_UNAVAILABLE,
                format!("the installation holds its {MAX_REMOTE_NODES} remote nodes"),
            ));
        }
        let worker = capacity
            .workers
            .iter()
            .find(|worker| worker.hive_id == hive && worker.alive)
            .ok_or_else(|| {
                error_answer(HIVE_UNAVAILABLE, format!("{hive} is not a live worker"))
            })?;
        if worker.node_count + self.pending_nodes(Some(hive)) + nodes > MAX_NODES_PER_HIVE {
            return Err(error_answer(
                HIVE_UNAVAILABLE,
                format!("{hive} has no room for {nodes} more nodes under its router's {MAX_NODES_PER_HIVE}"),
            ));
        }
        Ok(())
    }

    /// The hive of a new grouping: the one asked, if it is a live worker with room, else the
    /// live worker with the most room.
    fn pick_hive(&self, asked: Option<&str>, nodes: usize) -> Result<String, Value> {
        if let Some(hive) = asked {
            self.room_on(hive, nodes)?;
            return Ok(hive.to_string());
        }
        let capacity = self.world.capacity().map_err(|err| {
            error_answer(
                HIVE_UNAVAILABLE,
                format!("the hives cannot be read now: {err}"),
            )
        })?;
        let mut best: Option<(u32, String)> = None;
        for worker in capacity.workers.iter().filter(|worker| worker.alive) {
            let used = worker.node_count + self.pending_nodes(Some(&worker.hive_id));
            let room = MAX_NODES_PER_HIVE.saturating_sub(used);
            if best.as_ref().is_none_or(|(most, hive)| {
                room > *most || (room == *most && worker.hive_id < *hive)
            }) {
                best = Some((room, worker.hive_id.clone()));
            }
        }
        let (_, hive) = best.ok_or_else(|| error_answer(HIVE_UNAVAILABLE, "no worker is alive"))?;
        self.room_on(&hive, nodes)?;
        Ok(hive)
    }

    /// The credential keys the order's blanks give its nodes (FINDINGS A-395), before anything: a
    /// key is one node's, since SY.vault's assignment names the node and replaces the one before
    /// it. So none is held by another deployment of the tenant that holds what its blanks gave it
    /// (not removed: a connection removed and added again takes its key back), and no two blanks
    /// of the order name one. The refusal (`CREDENTIAL_IN_USE`) names the blank, by its place in
    /// the order (`blank`), and the deployment that holds the key (`held_by`) or the other blank
    /// (`same_key_as`); never the key. The replay of an order is no new one, and an upgrade's or a
    /// going back's deployment (`own`) holds its own keys. A key a run's target gives is held
    /// while it runs. Every vault entry names a blank, and none an AI provider's key, so the
    /// tenant's general AI key is no blank's (the package's check, FINDINGS A-400..A-402).
    fn check_credentials(
        &self,
        tenant_id: &str,
        part: &Part,
        own: Option<&str>,
    ) -> Result<(), Value> {
        let inner = lock(&self.inner);
        let mut named: BTreeMap<String, String> = BTreeMap::new();
        for (blank, key) in part.credential_blanks() {
            let path = format!("blanks.{blank}");
            if let Some(holder) = inner.records.values().find(|record| {
                record.tenant_id == tenant_id
                    && Some(record.deployment_id.as_str()) != own
                    && record.holds()
                    && record.held_keys().any(|held| held == key)
            }) {
                let mut answer = error_answer(
                    CREDENTIAL_IN_USE,
                    format!(
                        "the blank '{blank}' names a key the deployment {} holds: a key goes to one node, so this credential needs a key of its own",
                        holder.deployment_id
                    ),
                );
                answer["blank"] = json!(path);
                answer["held_by"] = json!(holder.deployment_id);
                return Err(answer);
            }
            if let Some(first) = named.get(&key) {
                let mut answer = error_answer(
                    CREDENTIAL_IN_USE,
                    format!(
                        "the blank '{blank}' names the key {first} names too: a key goes to one node, so each credential needs a key of its own"
                    ),
                );
                answer["blank"] = json!(path);
                answer["same_key_as"] = json!(first);
                return Err(answer);
            }
            named.insert(key, path);
        }
        Ok(())
    }

    /// §5.1's key checks, through SY.admin's `vault_list` (metadata only): for each agent, a
    /// general key of its provider in the tenant, with a value (`AI_KEY_MISSING`); each credential
    /// the blanks name, of its resource type, in the tenant, with a value (`CREDENTIAL_MISSING`).
    /// A connection's own credential is none of these (docs/io/io-email-imap-v1.md §4): its IO
    /// waits for its value, so its key may be missing (the run reserves it) or hold no value yet;
    /// only a key of its name of another resource type refuses the order
    /// (`RESOURCE_TYPE_MISMATCH`, which names the blank by its place in the order, never the key).
    async fn check_keys(&self, tenant_id: &str, part: &Part) -> Result<(), Value> {
        let providers = agent_providers(&part.parsed.package);
        let credentials = key_requirements(&part.parsed.package, &part.blanks);
        let mut reads = Vec::new();
        for provider in &providers {
            reads.push(vault_list_call(
                tenant_id,
                Some(provider),
                None,
                self.timings.check_call,
            ));
        }
        for credential in &credentials {
            // A connection's own is read of every type, so a key of its name of another shows.
            let resource_type =
                (!credential.connection_credential).then_some(credential.resource_type.as_str());
            reads.push(vault_list_call(
                tenant_id,
                resource_type,
                Some(&credential.key),
                self.timings.check_call,
            ));
        }
        let answers =
            futures::future::join_all(reads.iter().map(|call| self.admin.call(call))).await;
        let mut answers = answers.into_iter();
        for provider in &providers {
            let secrets = match answers.next() {
                Some(AdminOutcome::Ok(payload)) => secrets_of(&payload),
                Some(other) => return Err(key_read_refusal(&other)),
                None => Vec::new(),
            };
            if !secrets.iter().any(|secret| {
                secret.resource_type == *provider && secret.is_general() && secret.has_value
            }) {
                return Err(error_answer(
                    AI_KEY_MISSING,
                    format!("the tenant holds no general key of resource_type {provider} with a value for its agents"),
                ));
            }
        }
        for credential in &credentials {
            let secrets = match answers.next() {
                Some(AdminOutcome::Ok(payload)) => secrets_of(&payload),
                Some(other) => return Err(key_read_refusal(&other)),
                None => Vec::new(),
            };
            let mut named = secrets.iter().filter(|secret| secret.key == credential.key);
            if credential.connection_credential {
                if let Some(other) =
                    named.find(|secret| secret.resource_type != credential.resource_type)
                {
                    let mut answer = error_answer(
                        RESOURCE_TYPE_MISMATCH,
                        format!(
                            "the blank '{}' names a key of resource_type {}, and the connection's credential is of {}",
                            credential.blank, other.resource_type, credential.resource_type
                        ),
                    );
                    answer["blank"] = json!(format!("blanks.{}", credential.blank));
                    return Err(answer);
                }
                continue;
            }
            if !named
                .any(|secret| secret.resource_type == credential.resource_type && secret.has_value)
            {
                return Err(error_answer(
                    CREDENTIAL_MISSING,
                    format!(
                        "the tenant holds no key of resource_type {} with a value by the name the blanks give",
                        credential.resource_type
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The ids of a new order's deployment: its id, its grouping's (for a new ED's: its short id
    /// and its person's ILK; for a new tenant's: its short id), and each node's name and ILK (a
    /// WF's is the orchestrator's), none held by an SHM entry or a record (the package names each
    /// node once). In a grouping that is there already the names are fixed: one that is taken
    /// refuses the deployment (`INVALID_REQUEST`): by an ILK the identity SHM holds active, or by
    /// a node of a deployment that holds its names (not removed). A name only removed deployments
    /// of the grouping left (FINDINGS A-373) takes back the ILK of the newest one's node: retired,
    /// it is restored at its step; purged, a new one is minted then.
    fn mint_ids(
        &self,
        part: &Part,
        hive: &str,
        grouping: Option<GroupingRef>,
        tenant_id: &str,
        address: Option<&str>,
    ) -> Result<(String, GroupingRef, Vec<RecordNode>), Value> {
        let ilks = self.world.identity().map_err(|err| {
            error_answer(BUSY, format!("the identity SHM cannot be read now: {err}"))
        })?;
        let held_ilks: BTreeSet<String> = ilks
            .iter()
            .map(|ilk| ilk.ilk_id.to_ascii_lowercase())
            .collect();
        let held_names: BTreeSet<String> = ilks
            .iter()
            .filter_map(|ilk| ilk.handler_node.clone())
            .collect();
        let inner = lock(&self.inner);
        let recorded_ids: BTreeSet<String> = inner.records.keys().cloned().collect();
        let recorded_names: BTreeSet<String> = inner
            .records
            .values()
            .flat_map(|record| record.nodes.iter().map(|node| node.node_name.clone()))
            .collect();
        // The names the deployments that hold their names hold: the ones not removed.
        let live_names: BTreeSet<String> = inner
            .records
            .values()
            .filter(|record| record.holds())
            .flat_map(|record| record.nodes.iter().map(|node| node.node_name.clone()))
            .collect();
        // In a grouping that is there already, each name its removed deployments left (FINDINGS
        // A-373), with the ILK and the deployment of the newest that had it.
        let mut revivable: BTreeMap<String, (u64, String, String)> = BTreeMap::new();
        if let Some(grouping) = &grouping {
            for record in inner
                .records
                .values()
                .filter(|record| !record.holds() && record.grouping.short_id == grouping.short_id)
            {
                for node in &record.nodes {
                    let newer = revivable
                        .get(&node.node_name)
                        .is_none_or(|(at, _, _)| record.created_at_ms > *at);
                    if newer {
                        revivable.insert(
                            node.node_name.clone(),
                            (
                                record.created_at_ms,
                                node.ilk_id.clone(),
                                record.deployment_id.clone(),
                            ),
                        );
                    }
                }
            }
        }
        let recorded_ilks: BTreeSet<String> = inner
            .records
            .values()
            .flat_map(|record| {
                record
                    .nodes
                    .iter()
                    .map(|node| node.ilk_id.clone())
                    .chain(std::iter::once(record.grouping.id.clone()))
            })
            .collect();
        let recorded_shorts: BTreeSet<String> = inner
            .records
            .values()
            .map(|record| record.grouping.short_id.clone())
            .collect();
        drop(inner);
        let ilk_free = |ilk: &str| !held_ilks.contains(ilk) && !recorded_ilks.contains(ilk);
        let package = &part.parsed.package;
        let kind = package.deploys_into();
        let fixed = grouping.is_some();
        let mut rng = rand::thread_rng();
        let deployment_id = (0..MINT_TRIES)
            .map(|_| ids::mint_deployment_id(&mut rng))
            .find(|id| !recorded_ids.contains(id))
            .ok_or_else(|| error_answer(BUSY, "no free deployment id was minted"))?;
        for _ in 0..MINT_TRIES {
            let grouping = match &grouping {
                Some(grouping) => grouping.clone(),
                None => {
                    let short_id = ids::mint_short_id(&mut rng, kind).ok_or_else(|| {
                        error_answer(INVALID_REQUEST, "the grouping kind has no short id")
                    })?;
                    if recorded_shorts.contains(&short_id) {
                        continue;
                    }
                    // An ED's grouping is its person; a tenant's is the tenant.
                    let id = if kind == GROUPING_ED {
                        let person = ids::mint_ilk_id();
                        if !ilk_free(&person) {
                            continue;
                        }
                        person
                    } else {
                        tenant_id.to_string()
                    };
                    GroupingRef {
                        kind: kind.to_string(),
                        id,
                        short_id,
                        conscious: None,
                    }
                }
            };
            let nodes: Vec<RecordNode> = package
                .nodes
                .iter()
                .map(|node| {
                    let node_name = node_name_of(package, node, &grouping.short_id, address, hive);
                    // A name only removed deployments of the grouping left takes back the ILK of
                    // the newest one's node (FINDINGS A-373); a WF's whose ILK was never known has
                    // none to take back.
                    let (ilk_id, revived_from) = match revivable.get(&node_name) {
                        Some((_, ilk, from)) if fixed && !ilk.is_empty() => {
                            (ilk.clone(), Some(from.clone()))
                        }
                        _ if node.is_wf() => (String::new(), None),
                        _ => (ids::mint_ilk_id(), None),
                    };
                    match ids::workflow_name(&node_name).map(str::to_string) {
                        Some(workflow) if node.is_wf() => RecordNode {
                            role: node.role.clone(),
                            node_name,
                            ilk_id,
                            runtime: format!("wf.{workflow}"),
                            work_role: node.work_role.clone(),
                            revived_from,
                            config: None,
                            retired: false,
                        },
                        _ => RecordNode {
                            role: node.role.clone(),
                            node_name,
                            ilk_id,
                            runtime: node.runtime.clone(),
                            work_role: node.work_role.clone(),
                            revived_from,
                            config: None,
                            retired: false,
                        },
                    }
                })
                .collect();
            // Taken: a name an active ILK of the SHM holds (a revived ILK included, whatever name
            // it holds), and in a grouping there already one a deployment that holds its names
            // holds; in a new grouping, any recorded name.
            let taken = nodes.iter().find(|node| {
                held_names.contains(&node.node_name)
                    || (node.revived_from.is_some()
                        && held_ilks.contains(&node.ilk_id.to_ascii_lowercase()))
                    || if fixed {
                        live_names.contains(&node.node_name)
                            || (recorded_names.contains(&node.node_name)
                                && !revivable.contains_key(&node.node_name))
                    } else {
                        recorded_names.contains(&node.node_name)
                    }
            });
            // An address too long for its node's name: identity holds a node's name in 128
            // bytes, and only the address grows a name (its short id's length is fixed).
            if let Some(long) = nodes
                .iter()
                .find(|node| node.node_name.len() > ids::NODE_NAME_MAX_BYTES)
            {
                return Err(error_answer(
                    BLANK_INVALID,
                    format!(
                        "the address names its node {}, of {} bytes, past the {} a node's name holds: a shorter address is needed",
                        long.node_name,
                        long.node_name.len(),
                        ids::NODE_NAME_MAX_BYTES
                    ),
                ));
            }
            if let Some(taken) = taken {
                // Another mailbox of the ED whose address gives the same name (they differ only
                // in characters a name turns into `-`, FINDINGS A-516).
                if fixed && package.addressed_role() == Some(taken.role.as_str()) {
                    return Err(error_answer(
                        ADDRESS_TAKEN,
                        format!(
                            "the address names its node {}, which another deployment of the ED holds: an address's characters a node name does not take turn into '-', so a different address is needed",
                            taken.node_name
                        ),
                    ));
                }
                if fixed {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        format!(
                            "the node name {} is taken in the grouping: by a node of a deployment that holds its names (not removed), or by an ILK identity holds active",
                            taken.node_name
                        ),
                    ));
                }
                continue;
            }
            let minted: Vec<&String> = nodes
                .iter()
                .filter(|node| node.revived_from.is_none())
                .map(|node| &node.ilk_id)
                .filter(|ilk| !ilk.is_empty())
                .collect();
            let every: Vec<&String> = nodes
                .iter()
                .map(|node| &node.ilk_id)
                .filter(|ilk| !ilk.is_empty())
                .collect();
            let distinct: BTreeSet<&String> = every.iter().copied().collect();
            if distinct.len() == every.len()
                && minted.iter().all(|ilk| ilk_free(ilk))
                && every.iter().all(|ilk| **ilk != grouping.id)
            {
                return Ok((deployment_id, grouping, nodes));
            }
        }
        Err(error_answer(BUSY, "no free names were minted: ask again"))
    }

    /// A new ILK id no ILK of the identity SHM and no record holds: for a revived node whose
    /// retired ILK was purged (FINDINGS A-373). An error is a code and its detail, for a retry.
    pub fn mint_free_ilk(&self) -> Result<String, (String, String)> {
        let ilks = self
            .world
            .identity()
            .map_err(|err| ("IDENTITY_UNAVAILABLE".to_string(), err))?;
        let held: BTreeSet<String> = ilks
            .iter()
            .map(|ilk| ilk.ilk_id.to_ascii_lowercase())
            .collect();
        let recorded: BTreeSet<String> = lock(&self.inner)
            .records
            .values()
            .flat_map(|record| {
                record
                    .nodes
                    .iter()
                    .map(|node| node.ilk_id.to_ascii_lowercase())
                    .chain(std::iter::once(record.grouping.id.to_ascii_lowercase()))
            })
            .collect();
        (0..MINT_TRIES)
            .map(|_| ids::mint_ilk_id())
            .find(|ilk| !held.contains(ilk) && !recorded.contains(ilk))
            .ok_or_else(|| (BUSY.to_string(), "no free ILK was minted".to_string()))
    }

    // --- cd_upgrade (docs/deployment-versions-v1.md §3.2, D4) ------------------------------------

    /// One deployment's upgrade, in place (§3.2, D4): to a version of its package offered to it, or
    /// to the version it runs (its own copy, offered or not) with other blanks; a blank not sent
    /// keeps its value. Checked as a new order is, then taken: its target recorded, the deployment
    /// `upgrading`, answered *accepted*, and its run queued. A connection's, to the version it
    /// runs with no blank changed, is the order to try its connection again (`start_in_place`).
    async fn cd_upgrade(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(
            &fields,
            &[
                "deployment_id",
                "version",
                "blanks",
                "request_key",
                "tenant_id",
            ],
            "cd_upgrade",
        )?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?;
        let deployment_id = deployment_id_field(&fields)?;
        let request_key = request_key_field(&fields)?;
        let version = text_field(&fields, "version")?.ok_or_else(|| {
            error_answer(
                INVALID_REQUEST,
                "version is required: the version of its package the deployment goes to",
            )
        })?;
        let sent = match fields.get("blanks").map(without_nulls) {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(blanks)) => blanks,
            Some(_) => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    "blanks is an object: the blanks that change",
                ))
            }
        };
        let request_hash = order_hash(&json!({
            "operation": HOW_UPGRADE,
            "deployment_id": deployment_id,
            "version": version,
            "blanks": sent,
        }));
        let record = self.in_scope_record(&deployment_id, tenant.as_deref())?;
        if let Some(answer) = self.replay_in_place(&record, &request_key, &request_hash, &caller)? {
            return Ok(answer);
        }
        self.may_run_in_place(&record)?;
        // The version: the one it runs, on its own copy, for its blanks alone; else one offered to
        // it (§3.5).
        let parsed = if version == record.source.version {
            self.copy_of(&record.source)
                .map_err(|err| error_answer(SOURCE_NOT_FOUND, err))?
        } else {
            self.offered_to(&record, &version)?
        };
        let blanks = merged_blanks(&parsed.package, &record.blanks, &sent);
        let order = InPlaceOrder {
            how: HOW_UPGRADE,
            back_to: None,
            request_key,
            request_hash,
            by: caller.by,
        };
        self.start_in_place(record, Part { parsed, blanks }, order)
            .await
    }

    /// cd_rollback (§3.4, D5): the deployment goes back to one of its last three versions, the
    /// previous one unless `to` names another, as a new version with that one's content: its
    /// package, on SY.deploy's copy, and its blanks. It runs in place as an upgrade does, and the
    /// order's checks run again: a key no longer there refuses it. It does not depend on the
    /// catalog: a version withdrawn or no longer there is gone back to all the same, and the answer
    /// warns of it.
    async fn cd_rollback(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(
            &fields,
            &["deployment_id", "to", "request_key", "tenant_id"],
            "cd_rollback",
        )?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?;
        let deployment_id = deployment_id_field(&fields)?;
        let request_key = request_key_field(&fields)?;
        let to = match fields.get("to") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|n| *n >= 1)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| {
                        error_answer(
                            INVALID_REQUEST,
                            "to is the number of the version the deployment goes back to",
                        )
                    })?,
            ),
        };
        let request_hash = order_hash(&json!({
            "operation": HOW_ROLLBACK,
            "deployment_id": deployment_id,
            "to": to,
        }));
        let record = self.in_scope_record(&deployment_id, tenant.as_deref())?;
        if let Some(answer) = self.replay_in_place(&record, &request_key, &request_hash, &caller)? {
            return Ok(answer);
        }
        self.may_run_in_place(&record)?;
        let version = version_back(&record, to)?;
        let parsed = self
            .copy_of(&version.package)
            .map_err(|err| error_answer(SOURCE_NOT_FOUND, err))?;
        let warning = self.no_longer_offered(&version.package);
        let order = InPlaceOrder {
            how: HOW_ROLLBACK,
            back_to: Some(version.n),
            request_key,
            request_hash,
            by: caller.by,
        };
        let part = Part {
            parsed,
            blanks: version.blanks,
        };
        let mut answer = self.start_in_place(record, part, order).await?;
        if let Some(warning) = warning {
            answer["warning"] = json!(warning);
        }
        Ok(answer)
    }

    /// A going back's warning (D5): the version it takes is withdrawn, or no longer in the
    /// catalog. The deployment goes back to it on SY.deploy's copy all the same.
    fn no_longer_offered(&self, package: &SourceRef) -> Option<String> {
        let catalog = self.packages.read();
        let why = if catalog.withdrawal(&package.id, &package.version).is_some() {
            "is withdrawn"
        } else if !catalog.holds(&package.id, &package.version) {
            "is no longer in the catalog"
        } else {
            return None;
        };
        Some(format!(
            "{} version {} {why}: the deployment goes back to it on SY.deploy's copy, and no new deployment or upgrade takes it",
            package.id, package.version
        ))
    }

    /// A deployment as an order names it: of the tenant Cloud claims, when it claims one.
    fn in_scope_record(
        &self,
        deployment_id: &str,
        tenant: Option<&str>,
    ) -> Result<DeploymentRecord, Value> {
        lock(&self.inner)
            .records
            .get(deployment_id)
            .filter(|record| tenant.is_none_or(|tenant| record.tenant_id == tenant))
            .cloned()
            .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))
    }

    /// An upgrade's or a going back's request key (§2.1's rule): new in its tenant, or its own order
    /// again. That order's run that made its version is done (`accepted` false); one under way is
    /// answered as it was; one that failed resumes where it stopped, the order that converges
    /// (§3.2). A key that names another order of the tenant, or this one with another content, is
    /// refused. `None`: a new order.
    fn replay_in_place(
        &self,
        record: &DeploymentRecord,
        request_key: &str,
        request_hash: &str,
        caller: &Caller,
    ) -> Result<Option<Value>, Value> {
        let named = lock(&self.inner)
            .records
            .values()
            .filter(|other| other.tenant_id == record.tenant_id)
            .find_map(|other| key_use(other, request_key).map(|used| (other.clone(), used)));
        let Some((holder, used)) = named else {
            return Ok(None);
        };
        let reused = || {
            error_answer(
                REQUEST_KEY_REUSED,
                "the request_key names another order of this tenant",
            )
        };
        if holder.deployment_id != record.deployment_id {
            return Err(reused());
        }
        match used {
            KeyUse::Version(hash) if hash == request_hash => {
                let mut answer = self.accepted_answer(&holder);
                answer["accepted"] = json!(false);
                Ok(Some(answer))
            }
            KeyUse::Target(hash) if hash == request_hash => match holder.state {
                DeploymentState::Failed => self.resume_in_place(holder, caller).map(Some),
                _ => Ok(Some(self.accepted_answer(&holder))),
            },
            _ => Err(reused()),
        }
    }

    /// A failed upgrade or going back, its own order again (§3.2): it resumes where it stopped,
    /// `upgrading` to the same target, and converges.
    fn resume_in_place(&self, existing: DeploymentRecord, caller: &Caller) -> Answer {
        if lock(&self.inner).busy.contains(existing.grouping_key()) {
            return Err(error_answer(BUSY, "the grouping has a run under way"));
        }
        let now = self.world.now_ms();
        let by = caller.by.clone();
        let resumed = self
            .update_record(&existing.deployment_id, |record| {
                if record.state == DeploymentState::Failed && record.target.is_some() {
                    record.state = DeploymentState::Upgrading;
                    let step = record.failure.take().map(|failure| failure.step);
                    record.note(now, "resumed", &by, step);
                }
            })
            .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
        self.journal(
            &existing.deployment_id,
            json!({"event": "resumed", "by": caller.by}),
        );
        lock(&self.inner)
            .busy
            .insert(resumed.grouping_key().to_string());
        let _ = self.jobs.send(Job::Deploy(resumed.deployment_id.clone()));
        Ok(self.accepted_answer(&resumed))
    }

    /// Whether a deployment takes an upgrade or a going back (D4): `active`, or `failed` by one,
    /// with no run under way in its grouping. One whose birth failed resumes with its own order,
    /// and one whose removal failed is removed again.
    fn may_run_in_place(&self, record: &DeploymentRecord) -> Result<(), Value> {
        if lock(&self.inner).busy.contains(record.grouping_key()) {
            return Err(error_answer(BUSY, "the grouping has a run under way"));
        }
        match (record.state, record.failure.as_ref()) {
            (DeploymentState::Active, _) => Ok(()),
            (DeploymentState::Failed, Some(failure)) if failure.in_place() => Ok(()),
            (DeploymentState::Failed, Some(failure)) if failure.operation == "remove" => {
                Err(error_answer(
                    INVALID_REQUEST,
                    "the deployment's removal failed: ask for its removal again",
                ))
            }
            (DeploymentState::Failed, _) => Err(error_answer(
                INVALID_REQUEST,
                "the deployment's birth failed: it resumes with its own order, sent again",
            )),
            (state, _) => Err(error_answer(
                INVALID_REQUEST,
                format!(
                    "the deployment is {}: an upgrade or a going back takes one that is active, or that one of them failed",
                    state.as_str()
                ),
            )),
        }
    }

    /// A version of a deployment's package the catalog offers it (§3.5): to its tenant, and to its
    /// ED for a part of one ED.
    fn offered_to(&self, record: &DeploymentRecord, version: &str) -> Result<ParsedPackage, Value> {
        let (parsed, offer) =
            self.offered_package(&record.tenant_id, &record.source.id, Some(version))?;
        if record.grouping.kind == GROUPING_ED
            && !record.founding
            && !offer.eds.admits(&record.grouping.short_id)
        {
            return Err(error_answer(
                SOURCE_NOT_FOUND,
                "SY.deploy offers that ED no such version",
            ));
        }
        Ok(parsed)
    }

    /// The email a deployment's ED was born with: its own for its founding deployment, else its
    /// founding deployment's.
    fn ed_email(&self, record: &DeploymentRecord) -> Option<String> {
        if record.founding {
            return record.email.clone();
        }
        lock(&self.inner)
            .records
            .values()
            .find(|other| {
                other.founding
                    && other.grouping_key() == record.grouping_key()
                    && other.state != DeploymentState::Removed
            })
            .and_then(|other| other.email.clone())
    }

    /// An upgrade or a going back, checked as a new order is (§3.2, D4), then taken: its blanks,
    /// its person and its connection's address kept, a change, its credentials, its nodes and the
    /// room for the new ones, its runtimes, its keys and its address. Its target is recorded with
    /// what it gives, the deployment goes `upgrading`, its connection's check is cleared so its run
    /// checks it again (FINDINGS A-429), and its run is queued; nothing moves when a check refuses
    /// it.
    ///
    /// An order that changes nothing is refused, but a connection's, which is the order to try
    /// again (FINDINGS A-538): the version it runs with the blanks it holds. What its IO was last
    /// given is forgotten, so its run gives the IO its config again, once: a new instance of its
    /// channel, which logs in once more, and its connection checked again. It is how a login its
    /// server refused, or a channel identity refused, is tried again once what stopped it is
    /// fixed outside; the same credential saved again starts nothing.
    async fn start_in_place(
        &self,
        record: DeploymentRecord,
        part: Part,
        order: InPlaceOrder,
    ) -> Answer {
        let package = &part.parsed.package;
        same_part(&record, package)?;
        check_blanks(package, &part.blanks)
            .map_err(|err| error_answer(BLANK_INVALID, err.to_string()))?;
        person_kept(&record, package, &part.blanks)?;
        personality_kept(&record, package, &part.blanks)?;
        address_kept(&record, package, &part.blanks)?;
        let changes_nothing = record.state == DeploymentState::Active
            && part.parsed.hash == record.source.hash
            && part.blanks == record.blanks;
        // The role of the connection's IO, when the order is the one to try again: an upgrade's
        // alone (a going back never takes the content the deployment runs, `version_back`).
        let try_again = package
            .connection_node()
            .filter(|_| changes_nothing && order.how == HOW_UPGRADE)
            .map(|node| node.role.clone());
        if changes_nothing && try_again.is_none() {
            return Err(error_answer(
                INVALID_REQUEST,
                "the order changes nothing: the deployment runs that version with those blanks",
            ));
        }
        self.check_credentials(&record.tenant_id, &part, Some(&record.deployment_id))?;
        let (nodes, added) = self.place_nodes(&record, package)?;
        if added > 0 {
            self.room_on(&record.hive, added)?;
        }
        self.check_runtimes(package)?;
        self.check_keys(&record.tenant_id, &part).await?;
        // An ED's email stays its own; a connection's address is checked as a new one's.
        let ed_email = self.ed_email(&record);
        self.check_address(
            &part,
            Some(&record.grouping.id),
            ed_email.as_deref(),
            Some(&record.deployment_id),
        )?;
        let now = self.world.now_ms();
        let mut next = record.clone();
        next.nodes = nodes;
        if let Some(role) = &try_again {
            // Forgotten here, written again by the run's CONFIG_SET as it ends: a retry of that
            // run, or its resume after a restart, does not give it once more.
            if let Some(io) = next.nodes.iter_mut().find(|node| node.role == *role) {
                io.config = None;
            }
        }
        next.target = Some(RunTarget {
            package: SourceRef {
                id: package.id.clone(),
                version: package.version.clone(),
                hash: part.parsed.hash.clone(),
            },
            blanks: part.blanks.clone(),
            how: order.how.to_string(),
            back_to: order.back_to,
            update_id: None,
            by: order.by.clone(),
            at_ms: now,
            request_key: order.request_key.clone(),
            request_hash: order.request_hash.clone(),
            assets: BTreeMap::new(),
            vault: Vec::new(),
        });
        let desired =
            desired_state(&part.parsed, &next).map_err(|err| error_answer(BLANK_INVALID, err))?;
        let (assets, vault) = record_parts(&desired);
        personality_built_alike(&record, package, &assets)?;
        if let Some(target) = next.target.as_mut() {
            target.assets = assets;
            target.vault = vault;
        }
        next.state = DeploymentState::Upgrading;
        next.failure = None;
        next.connection_check = None;
        next.note(
            now,
            &format!("{}_accepted", order.how),
            &order.by,
            Some(match &try_again {
                Some(_) => format!(
                    "{} version {}, nothing changed: its connection is tried again",
                    package.id, package.version
                ),
                None => format!("{} version {}", package.id, package.version),
            }),
        );
        {
            let mut inner = lock(&self.inner);
            // Nothing else moved it meanwhile: no run in its grouping, and its record as read.
            let unchanged = inner
                .records
                .get(&record.deployment_id)
                .is_some_and(|now| now.updated_at_ms == record.updated_at_ms);
            if inner.busy.contains(record.grouping_key()) || !unchanged {
                return Err(error_answer(
                    BUSY,
                    "the deployment or its grouping changed while the order was checked: ask again",
                ));
            }
            self.pin_copy(&mut inner, &part.parsed)?;
            self.store
                .save_deployment(&next)
                .map_err(|err| error_answer(BUSY, err))?;
            inner.busy.insert(next.grouping_key().to_string());
            inner
                .records
                .insert(next.deployment_id.clone(), next.clone());
        }
        self.journal(
            &next.deployment_id,
            json!({
                "event": "accepted",
                "operation": order.how,
                "by": order.by,
                "target": {"package": next.target.as_ref().map(|target| &target.package), "back_to": order.back_to},
                "nodes": next.nodes,
            }),
        );
        tracing::info!(deployment_id = %next.deployment_id, operation = order.how, package = %package.id, version = %package.version, "an order in place is taken");
        let _ = self.jobs.send(Job::Deploy(next.deployment_id.clone()));
        Ok(self.accepted_answer(&next))
    }

    /// The nodes of a deployment that goes to another version in place (§3.2): each role the
    /// version names keeps its node, its name and its ILK; one an earlier version dropped comes
    /// back on its retired ILK, restored at its step (FINDINGS A-373); a role the version adds gets
    /// its node as a new order's would, a name a deployment of the grouping that holds nothing left
    /// taking back its ILK. A version keeps each role's node: a role whose node would change (its
    /// name or its runtime), or a new role on a name another role of the deployment runs or ran, is
    /// refused. The roles it drops stay, for its run to retire. The nodes, and how many it
    /// launches.
    fn place_nodes(
        &self,
        record: &DeploymentRecord,
        package: &Package,
    ) -> Result<(Vec<RecordNode>, usize), Value> {
        let ilks = self.world.identity().map_err(|err| {
            error_answer(BUSY, format!("the identity SHM cannot be read now: {err}"))
        })?;
        let mut nodes = record.nodes.clone();
        let mut added = 0;
        // The address a version keeps (`address_kept`), which names its node.
        let address = record_address(record);
        for node in &package.nodes {
            let node_name = node_name_of(
                package,
                node,
                &record.grouping.short_id,
                address,
                &record.hive,
            );
            let runtime = match ids::workflow_name(&node_name) {
                Some(workflow) if node.is_wf() => format!("wf.{workflow}"),
                _ => node.runtime.clone(),
            };
            if let Some(made) = nodes.iter_mut().find(|made| made.role == node.role) {
                if made.node_name != node_name || made.runtime != runtime {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        format!(
                            "the role '{}' runs the node {} ({}), and the version would run {node_name} ({runtime}) in its place: a version keeps each role's node",
                            node.role, made.node_name, made.runtime
                        ),
                    ));
                }
                if made.retired {
                    // Back on its retired ILK, restored at its step; a WF's never known is the
                    // orchestrator's again.
                    made.retired = false;
                    made.revived_from =
                        (!made.ilk_id.is_empty()).then(|| record.deployment_id.clone());
                    added += 1;
                }
                continue;
            }
            if let Some(other) = nodes.iter().find(|made| made.node_name == node_name) {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!(
                        "the role '{}' would run the node {node_name}, which the role '{}' runs or ran: a version keeps each role's node",
                        node.role, other.role
                    ),
                ));
            }
            let (ilk_id, revived_from) =
                self.new_node_ilk(record, &node_name, node.is_wf(), &ilks)?;
            nodes.push(RecordNode {
                role: node.role.clone(),
                node_name,
                ilk_id,
                runtime,
                work_role: node.work_role.clone(),
                revived_from,
                config: None,
                retired: false,
            });
            added += 1;
        }
        Ok((nodes, added))
    }

    /// The ILK of a node a version adds, as `mint_ids` gives a new order's in a grouping that is
    /// there: a name a deployment that holds its names holds, or an ILK identity holds active, is
    /// taken (`INVALID_REQUEST`); a name only removed deployments of the grouping left takes back
    /// the newest one's ILK (FINDINGS A-373); a WF's is the orchestrator's; any other is minted.
    /// The ILK, and the deployment it is taken back from.
    fn new_node_ilk(
        &self,
        record: &DeploymentRecord,
        node_name: &str,
        wf: bool,
        ilks: &[crate::world::IlkView],
    ) -> Result<(String, Option<String>), Value> {
        let taken = |by: String| {
            error_answer(
                INVALID_REQUEST,
                format!("the node name {node_name} is taken in the grouping: {by}"),
            )
        };
        let revivable = {
            let inner = lock(&self.inner);
            if let Some(holder) = inner.records.values().find(|other| {
                other.deployment_id != record.deployment_id
                    && other.holds()
                    && other.live_nodes().any(|made| made.node_name == node_name)
            }) {
                return Err(taken(format!("by the deployment {}", holder.deployment_id)));
            }
            inner
                .records
                .values()
                .filter(|other| !other.holds() && other.grouping_key() == record.grouping_key())
                .filter_map(|other| {
                    other
                        .nodes
                        .iter()
                        .find(|made| made.node_name == node_name && !made.ilk_id.is_empty())
                        .map(|made| {
                            (
                                other.created_at_ms,
                                made.ilk_id.clone(),
                                other.deployment_id.clone(),
                            )
                        })
                })
                .max_by_key(|(at, _, _)| *at)
        };
        if ilks
            .iter()
            .any(|ilk| ilk.handler_node.as_deref() == Some(node_name))
        {
            return Err(taken("by an ILK identity holds active".to_string()));
        }
        match revivable {
            Some((_, ilk, from)) => {
                if ilks
                    .iter()
                    .any(|held| held.ilk_id.eq_ignore_ascii_case(&ilk))
                {
                    return Err(taken(format!(
                        "its retired ILK {ilk} is active in identity"
                    )));
                }
                Ok((ilk, Some(from)))
            }
            None if wf => Ok((String::new(), None)),
            None => self
                .mint_free_ilk()
                .map(|ilk| (ilk, None))
                .map_err(|(_, detail)| error_answer(BUSY, detail)),
        }
    }

    // --- cd_remove (§9) ------------------------------------------------------------------------

    fn cd_remove(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(
            &fields,
            &["deployment_id", "grouping_id", "tenant_id"],
            "cd_remove",
        )?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?;
        let deployment_id = text_field(&fields, "deployment_id")?;
        let grouping_id = text_field(&fields, "grouping_id")?;
        if deployment_id
            .as_deref()
            .is_some_and(|id| !ids::is_deployment_id(id))
        {
            return Err(error_answer(INVALID_REQUEST, DEPLOYMENT_ID_FORM));
        }
        if grouping_id.as_deref().is_some_and(|id| !is_grouping_id(id)) {
            return Err(error_answer(
                INVALID_REQUEST,
                "grouping_id is a grouping's id (its ED's ILK, ilk:<uuid>, or its tenant's, tnt:<uuid>) or its short id",
            ));
        }
        let in_scope = |record: &DeploymentRecord| {
            tenant
                .as_ref()
                .is_none_or(|tenant| record.tenant_id == *tenant)
        };
        let mut inner = lock(&self.inner);
        let (named, grouping_key) = match (&deployment_id, &grouping_id) {
            (Some(id), None) => {
                let record = inner
                    .records
                    .get(id)
                    .filter(|record| in_scope(record))
                    .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
                (Some(record.clone()), record.grouping_key().to_string())
            }
            (None, Some(id)) => {
                // A tenant's id names every grouping the tenant had: the one not removed first.
                let record = inner
                    .records
                    .values()
                    .filter(|record| in_scope(record))
                    .filter(|record| record.grouping.id == *id || record.grouping.short_id == *id)
                    .max_by_key(|record| {
                        (
                            record.state != DeploymentState::Removed,
                            record.created_at_ms,
                        )
                    })
                    .ok_or_else(|| error_answer(NOT_FOUND, "no such grouping"))?;
                (None, record.grouping_key().to_string())
            }
            _ => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    "cd_remove takes exactly one of deployment_id and grouping_id",
                ))
            }
        };
        let mut live: Vec<DeploymentRecord> = inner
            .records
            .values()
            .filter(|record| {
                record.grouping_key() == grouping_key && record.state != DeploymentState::Removed
            })
            .cloned()
            .collect();
        live.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms));
        if inner.busy.contains(&grouping_key) || live.iter().any(|record| record.state.runs()) {
            return Err(error_answer(BUSY, "the grouping has a run under way"));
        }
        let (targets, whole) = match &named {
            Some(record) if record.state == DeploymentState::Removed => {
                return Ok(json!({
                    "status": "ok",
                    "accepted": false,
                    "deployment_id": record.deployment_id,
                    "grouping": record.grouping,
                    "state": "removed",
                }))
            }
            Some(record) if record.founding => {
                if live
                    .iter()
                    .any(|other| other.deployment_id != record.deployment_id)
                {
                    return Err(error_answer(
                        DEPLOYMENT_NOT_REMOVABLE,
                        "the grouping's founding deployment goes only with the whole grouping, while it has others",
                    ));
                }
                (vec![record.clone()], true)
            }
            Some(record) => (vec![record.clone()], false),
            None => (live.clone(), true),
        };
        let Some(first) = targets.first().cloned() else {
            let record = inner
                .records
                .values()
                .find(|record| record.grouping_key() == grouping_key)
                .cloned();
            return Ok(json!({
                "status": "ok",
                "accepted": false,
                "grouping": record.map(|record| record.grouping),
                "state": "removed",
            }));
        };
        let now = self.world.now_ms();
        let removal = Removal {
            whole_grouping: whole,
            by: caller.by.clone(),
            at_ms: now,
        };
        for target in &targets {
            if let Some(record) = inner.records.get_mut(&target.deployment_id) {
                record.state = DeploymentState::Removing;
                record.failure = None;
                record.removal = Some(removal.clone());
                record.note(now, "removing", &caller.by, None);
                if let Err(err) = self.store.save_deployment(record) {
                    return Err(error_answer(BUSY, err));
                }
            }
        }
        inner.busy.insert(grouping_key.clone());
        drop(inner);
        let ids: Vec<String> = targets
            .iter()
            .map(|record| record.deployment_id.clone())
            .collect();
        for id in &ids {
            self.journal(
                id,
                json!({"event": "removing", "by": caller.by, "whole_grouping": whole}),
            );
        }
        let person = (whole && targets.iter().any(|record| record.founding))
            .then(|| first.grouping.id.clone());
        let _ = self.jobs.send(Job::Remove {
            grouping_key,
            deployment_ids: ids.clone(),
            person,
            tenant_id: first.tenant_id.clone(),
        });
        Ok(json!({
            "status": "ok",
            "accepted": true,
            "deployment_id": named.as_ref().map(|record| record.deployment_id.clone()).unwrap_or_else(|| first.deployment_id.clone()),
            "deployment_ids": ids,
            "grouping": first.grouping,
            "state": "removing",
        }))
    }

    // --- the reads ------------------------------------------------------------------------------

    /// Each node's status, read through `get_node_status` within the reads' budget: what does not
    /// come in time is named so.
    pub async fn node_statuses(&self, nodes: Vec<(String, String)>) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        let deadline = tokio::time::Instant::now() + self.timings.status_budget;
        let mut reads: FuturesUnordered<_> = nodes
            .iter()
            .map(|(hive, node_name)| {
                let call = AdminCall {
                    action: "get_node_status".to_string(),
                    target: hive.clone(),
                    params: json!({"node_name": node_name}),
                    timeout: self.timings.status_call,
                };
                let node_name = node_name.clone();
                async move { (node_name, self.admin.call(&call).await) }
            })
            .collect();
        loop {
            match tokio::time::timeout_at(deadline, reads.next()).await {
                Ok(Some((node_name, outcome))) => {
                    out.insert(node_name, status_view(&outcome));
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        for (_, node_name) in nodes {
            out.entry(node_name).or_insert_with(
                || json!({"lifecycle_state": null, "error": "not read within the answer's time"}),
            );
        }
        out
    }

    /// The shared door of each channel one of `statuses`' nodes says it sits behind (its status's
    /// `extensions.door`, docs/io/io-skeleton-v1.md row 11), as SY.admin's `get_channel_door` reads
    /// it on the installation's public edge (docs/edge-ingress-spec-v6.md §18.12): whether it is
    /// open, and its address, the one the channel's provider is given. One read for a channel,
    /// all within one status read's wait, after the statuses: what does not come in time is named
    /// so, and a refusal shows its code. Nothing keeps the address: no record, no journal and no
    /// log line. It is the answer's alone.
    async fn channel_doors(
        &self,
        hive: &str,
        statuses: &BTreeMap<String, Value>,
    ) -> BTreeMap<String, Value> {
        let channels: BTreeSet<String> = statuses
            .iter()
            .filter(|(_, status)| says_a_door(status))
            .filter_map(|(node_name, _)| shared_door::channel_of_node(node_name))
            .map(str::to_string)
            .collect();
        let mut out = BTreeMap::new();
        let deadline = tokio::time::Instant::now() + self.timings.status_call;
        let mut reads: FuturesUnordered<_> = channels
            .iter()
            .map(|channel| {
                let call = AdminCall {
                    action: "get_channel_door".to_string(),
                    target: hive.to_string(),
                    params: json!({"channel": channel}),
                    timeout: self.timings.status_call,
                };
                let channel = channel.clone();
                async move { (channel, self.admin.call(&call).await) }
            })
            .collect();
        loop {
            match tokio::time::timeout_at(deadline, reads.next()).await {
                Ok(Some((channel, outcome))) => {
                    let view = door_view(&channel, &outcome);
                    out.insert(channel, view);
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        for channel in channels {
            out.entry(channel.clone()).or_insert_with(|| {
                json!({
                    "channel": channel,
                    "open": null,
                    "error": "not read within the answer's time",
                })
            });
        }
        out
    }

    /// Its channel's door in a deployment's view, beside the status of each node that says it
    /// sits behind one.
    fn with_doors(view: &mut Value, doors: &BTreeMap<String, Value>) {
        if doors.is_empty() {
            return;
        }
        if let Some(nodes) = view["nodes"].as_array_mut() {
            for node in nodes {
                if !says_a_door(&node["status"]) {
                    continue;
                }
                let door = node["node_name"]
                    .as_str()
                    .and_then(shared_door::channel_of_node)
                    .and_then(|channel| doors.get(channel))
                    .cloned();
                if let Some(door) = door {
                    node["door"] = door;
                }
            }
        }
    }

    /// Each node's status in a deployment's view, for the nodes whose status it shows
    /// (`shown_nodes`).
    fn with_statuses(
        view: &mut Value,
        statuses: &BTreeMap<String, Value>,
        shown: &BTreeSet<String>,
    ) {
        if let Some(nodes) = view["nodes"].as_array_mut() {
            for node in nodes {
                if let Some(status) = node["node_name"]
                    .as_str()
                    .filter(|name| shown.contains(*name))
                    .and_then(|name| statuses.get(name))
                {
                    node["status"] = status.clone();
                }
            }
        }
    }

    /// A deployment's steps as its journal's last run shows them: when each started, how long it
    /// took, and how it ended.
    pub fn progress(&self, deployment_id: &str) -> Value {
        let journal = self.store.read_journal(deployment_id);
        // A run that continues another (a read again after a WF's compile) is part of its try.
        let start = journal
            .iter()
            .rposition(|entry| entry["event"] == "run" && entry["continues"] != json!(true))
            .unwrap_or(0);
        let steps: Vec<Value> = journal[start..]
            .iter()
            .filter(|entry| entry["event"] == "step" && entry["phase"] != "start")
            .map(|entry| {
                json!({
                    "step": entry["step"],
                    "outcome": entry["phase"],
                    "at_ms": entry["at_ms"],
                    "duration_ms": entry["duration_ms"],
                })
            })
            .collect();
        json!(steps)
    }

    async fn cd_get(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["deployment_id", "tenant_id"], "cd_get")?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?;
        let deployment_id = text_field(&fields, "deployment_id")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "deployment_id is required"))?;
        if !ids::is_deployment_id(&deployment_id) {
            return Err(error_answer(INVALID_REQUEST, DEPLOYMENT_ID_FORM));
        }
        let record = self
            .record(&deployment_id)
            .filter(|record| {
                tenant
                    .as_ref()
                    .is_none_or(|tenant| record.tenant_id == *tenant)
            })
            .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
        let mut view = record_view(&record);
        let shown = shown_nodes(&record);
        if !shown.is_empty() {
            let statuses = self
                .node_statuses(
                    shown
                        .iter()
                        .map(|name| (record.hive.clone(), name.clone()))
                        .collect(),
                )
                .await;
            Self::with_statuses(&mut view, &statuses, &shown);
            // A connection whose channel is called in: its channel's door, with the address
            // Fluxbee Cloud gives the channel's provider.
            let doors = self.channel_doors(&record.hive, &statuses).await;
            Self::with_doors(&mut view, &doors);
        }
        view["progress"] = self.progress(&record.deployment_id);
        // The versions a going back takes (D5): its last three, but its current one and those
        // with its content.
        view["rollback_to"] = json!(record
            .earlier_versions()
            .map(|version| version.n)
            .collect::<Vec<_>>());
        Ok(json!({"status": "ok", "deployment": view}))
    }

    async fn cd_list(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(
            &fields,
            &[
                "tenant_id",
                "grouping_kind",
                "grouping_id",
                "limit",
                "cursor",
                "node_status",
            ],
            "cd_list",
        )?;
        let tenant = match scoped_tenant(&caller, text_field(&fields, "tenant_id")?) {
            Ok(tenant) => tenant,
            // Another tenant than the one claimed lists nothing.
            Err(_) => return Ok(json!({"status": "ok", "deployments": [], "count": 0})),
        };
        let node_status = wants_node_status(&fields)?;
        let kind = text_field(&fields, "grouping_kind")?;
        let grouping = text_field(&fields, "grouping_id")?;
        let limit = match fields.get("limit") {
            None | Some(Value::Null) => LIST_DEFAULT_LIMIT,
            Some(Value::Number(n)) => n.as_u64().map(|n| n as usize).unwrap_or(LIST_DEFAULT_LIMIT),
            Some(Value::String(text)) => text
                .trim()
                .parse::<usize>()
                .map_err(|_| error_answer(INVALID_REQUEST, "limit is a whole number"))?,
            Some(_) => return Err(error_answer(INVALID_REQUEST, "limit is a whole number")),
        }
        .clamp(1, LIST_MAX_LIMIT);
        let cursor = text_field(&fields, "cursor")?;
        let mut records: Vec<DeploymentRecord> = lock(&self.inner)
            .records
            .values()
            .filter(|record| {
                tenant
                    .as_ref()
                    .is_none_or(|tenant| record.tenant_id == *tenant)
            })
            .filter(|record| {
                kind.as_ref()
                    .is_none_or(|kind| record.grouping.kind == *kind)
            })
            .filter(|record| {
                grouping
                    .as_ref()
                    .is_none_or(|id| record.grouping.id == *id || record.grouping.short_id == *id)
            })
            .cloned()
            .collect();
        records.sort_by(|a, b| {
            b.created_at_ms
                .cmp(&a.created_at_ms)
                .then_with(|| a.deployment_id.cmp(&b.deployment_id))
        });
        if let Some(cursor) = &cursor {
            let at = records
                .iter()
                .position(|record| record.deployment_id == *cursor)
                .ok_or_else(|| {
                    error_answer(
                        INVALID_REQUEST,
                        "the cursor is not a next_cursor of cd_list",
                    )
                })?;
            records.drain(..=at);
        }
        let more = records.len() > limit;
        records.truncate(limit);
        let mut deployments: Vec<Value> = records.iter().map(summary_view).collect();
        if node_status {
            let shown: Vec<BTreeSet<String>> = records.iter().map(shown_nodes).collect();
            let nodes: BTreeSet<(String, String)> = records
                .iter()
                .zip(&shown)
                .flat_map(|(record, names)| {
                    names.iter().map(|name| (record.hive.clone(), name.clone()))
                })
                .collect();
            let statuses = self.node_statuses(nodes.into_iter().collect()).await;
            for (view, names) in deployments.iter_mut().zip(&shown) {
                Self::with_statuses(view, &statuses, names);
            }
        }
        let mut answer =
            json!({"status": "ok", "count": deployments.len(), "deployments": deployments});
        if more {
            if let Some(last) = records.last() {
                answer["next_cursor"] = json!(last.deployment_id);
            }
        }
        Ok(answer)
    }

    /// The packages the catalog offers the caller's tenant (stage 3 §4): system and catalog ones to
    /// every tenant, a custom one to its tenant; by kind; with a grouping (an ED), only the
    /// capabilities its `eds` offers that ED.
    fn cd_catalog(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["tenant_id", "kind", "grouping_id"], "cd_catalog")?;
        let tenant = match scoped_tenant(&caller, text_field(&fields, "tenant_id")?) {
            Ok(tenant) => tenant,
            // Another tenant than the one claimed is offered nothing.
            Err(_) => return Ok(json!({"status": "ok", "sources": []})),
        };
        let kind = text_field(&fields, "kind")?
            .map(|kind| {
                PackageKind::parse(&kind).ok_or_else(|| {
                    error_answer(
                        INVALID_REQUEST,
                        "kind is one of executive, capability, infrastructure and connection",
                    )
                })
            })
            .transpose()?;
        let grouping_id = text_field(&fields, "grouping_id")?;
        let catalog = self.catalog();
        let inner = lock(&self.inner);
        let ed = match grouping_id {
            Some(id) => Some(
                inner
                    .records
                    .values()
                    .find(|record| {
                        record.founding
                            && record.state != DeploymentState::Removed
                            && record.grouping.kind == GROUPING_ED
                            && tenant
                                .as_ref()
                                .is_none_or(|tenant| record.tenant_id == *tenant)
                            && (record.grouping.id == id || record.grouping.short_id == id)
                    })
                    .map(|record| record.grouping.short_id.clone())
                    .ok_or_else(|| error_answer(NOT_FOUND, "no such ED in the tenant"))?,
            ),
            None => None,
        };
        let mut by_id: BTreeMap<String, Vec<&ParsedPackage>> = BTreeMap::new();
        for parsed in &catalog {
            let package = &parsed.package;
            let offer = &package.offer;
            let offered = tenant
                .as_ref()
                .is_none_or(|tenant| offer.tenants.admits(tenant))
                && kind.is_none_or(|kind| package.kind == kind)
                && ed.as_ref().is_none_or(|ed| {
                    package.kind != PackageKind::Capability
                        || package.deploys_into() != GROUPING_ED
                        || offer.eds.admits(ed)
                });
            if offered {
                by_id.entry(package.id.clone()).or_default().push(parsed);
            }
        }
        let sources: Vec<Value> = by_id
            .into_iter()
            .map(|(id, mut versions)| {
                versions.sort_by(|a, b| compare_versions(&b.package.version, &a.package.version));
                let newest = &versions[0].package;
                let offer = &newest.offer;
                let in_use = |version: &str| {
                    inner
                        .records
                        .values()
                        .filter(|record| {
                            record.holds()
                                && record.source.id == id
                                && record.source.version == version
                        })
                        .count()
                };
                let mut source = json!({
                    "id": id,
                    "kind": newest.kind.as_str(),
                    "origin": offer.origin.as_str(),
                    "offered_to": offer.offered_to_value(newest.kind),
                    "deploys_into": newest.deploys_into(),
                    "title": newest.title,
                    "description": newest.description,
                    "founds": newest.founds.is_some(),
                    "newest": newest.version,
                    "blanks": catalog_blanks(newest),
                    "versions": versions.iter().map(|parsed| {
                        let mut version = json!({
                            "version": parsed.package.version,
                            "hash": parsed.hash,
                            "blanks": catalog_blanks(&parsed.package),
                            "parts": catalog_parts(&parsed.package),
                            "deployments": in_use(&parsed.package.version),
                        });
                        with_connection_sheet(&mut version, &parsed.package);
                        version
                    }).collect::<Vec<_>>(),
                });
                // A connection's sheet beside its blanks (stage 4 §5): Cloud draws its form.
                with_connection_sheet(&mut source, newest);
                source
            })
            .collect();
        Ok(json!({"status": "ok", "sources": sources}))
    }

    /// Forgets a removed deployment, Archi's or the operator's word: its record and its journal
    /// leave SY.deploy, which then holds nothing of it, its request key among them, and each
    /// package copy it held goes when no other record holds it (D7). Only once its whole grouping holds
    /// nothing (no deployment of it that holds what its blanks gave it): a removed deployment's
    /// record names its nodes' retired ILKs, which its grouping takes back when it deploys those
    /// nodes again (FINDINGS A-373).
    fn cd_forget(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["deployment_id"], "cd_forget")?;
        if caller.tenant_id.is_some() {
            return Err(error_answer(
                INVALID_REQUEST,
                "a deployment is forgotten by Archi or the operator, never for a claimed tenant",
            ));
        }
        let deployment_id = text_field(&fields, "deployment_id")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "deployment_id is required"))?;
        if !ids::is_deployment_id(&deployment_id) {
            return Err(error_answer(INVALID_REQUEST, DEPLOYMENT_ID_FORM));
        }
        let mut inner = lock(&self.inner);
        let record = inner
            .records
            .get(&deployment_id)
            .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
        if record.state != DeploymentState::Removed {
            return Err(error_answer(
                DEPLOYMENT_NOT_FORGETTABLE,
                format!(
                    "only a removed deployment is forgotten: this one is {} (cd_remove ends it)",
                    record.state.as_str()
                ),
            ));
        }
        let grouping = record.grouping_key().to_string();
        let copies = record.held_copies();
        if inner.busy.contains(&grouping) {
            return Err(error_answer(
                BUSY,
                format!("the grouping {grouping} has a run under way"),
            ));
        }
        if let Some(holder) = inner
            .records
            .values()
            .find(|other| other.grouping_key() == grouping && other.holds())
        {
            return Err(error_answer(
                DEPLOYMENT_NOT_FORGETTABLE,
                format!(
                    "its grouping {grouping} holds the deployment {}: a removed deployment is forgotten once its grouping holds nothing, since the grouping takes back its nodes' retired ILKs from its record",
                    holder.deployment_id
                ),
            ));
        }
        self.store
            .forget_deployment(&deployment_id)
            .map_err(|err| error_answer(BUSY, err))?;
        inner.records.remove(&deployment_id);
        // A copy goes with the last record that holds it (D7).
        let still: BTreeSet<(String, String)> = inner
            .records
            .values()
            .flat_map(DeploymentRecord::held_copies)
            .collect();
        for source in copies.difference(&still) {
            inner.sources.remove(source);
            match self.store.remove_source_copy(&source.0, &source.1) {
                Ok(()) => {
                    tracing::info!(package = %source.0, version = %source.1, "a package copy went with the last record that holds it")
                }
                Err(err) => {
                    tracing::error!(package = %source.0, version = %source.1, error = %err, "a package copy no record holds stays until SY.deploy starts again")
                }
            }
        }
        drop(inner);
        tracing::info!(deployment_id = %deployment_id, grouping = %grouping, by = %caller.by, "a removed deployment was forgotten");
        Ok(json!({
            "status": "ok",
            "deployment_id": deployment_id,
            "forgotten": true,
        }))
    }

    async fn cd_tree(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["tenant_id", "node_status"], "cd_tree")?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "tenant_id is required"))?;
        let node_status = wants_node_status(&fields)?;
        let ilks = self.world.identity().map_err(|err| {
            error_answer(BUSY, format!("the identity SHM cannot be read now: {err}"))
        })?;
        let records: Vec<DeploymentRecord> = lock(&self.inner).records.values().cloned().collect();
        let mut tree = assemble_tree(&tenant, &ilks, &records, |ilk_id, hash16| {
            self.world.person_document(ilk_id, hash16)
        });
        tree["status"] = json!("ok");
        if !node_status {
            return Ok(tree);
        }
        let nodes: Vec<(String, String)> = tree["eds"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|ed| ed["parts"].as_array().cloned().unwrap_or_default())
            .filter_map(|part| {
                let name = part["node_name"].as_str()?.to_string();
                let hive = name.rsplit_once('@')?.1.to_string();
                Some((hive, name))
            })
            .collect();
        let statuses = self.node_statuses(nodes).await;
        if let Some(eds) = tree["eds"].as_array_mut() {
            for ed in eds {
                if let Some(parts) = ed["parts"].as_array_mut() {
                    for part in parts {
                        if let Some(status) = part["node_name"]
                            .as_str()
                            .and_then(|name| statuses.get(name))
                        {
                            part["status"] = status.clone();
                        }
                    }
                }
            }
        }
        Ok(tree)
    }
}

/// A connection's `family`, `address`, `credential` and `reports_connection`, put beside its
/// blanks in a catalog entry; nothing for any other kind.
fn with_connection_sheet(entry: &mut Value, package: &json_router::solution_package::Package) {
    if let Some(Value::Object(sheet)) = catalog_connection(package) {
        for (field, value) in sheet {
            entry[field] = value;
        }
    }
}

/// The nodes whose status a deployment's view shows: none of a removed one, and none a version
/// dropped.
fn shown_nodes(record: &DeploymentRecord) -> BTreeSet<String> {
    if record.state == DeploymentState::Removed {
        return BTreeSet::new();
    }
    record
        .live_nodes()
        .map(|node| node.node_name.clone())
        .collect()
}

fn key_read_refusal(outcome: &AdminOutcome) -> Value {
    let why = match outcome {
        AdminOutcome::Refused { code, detail, .. } => format!("{code}: {detail}"),
        AdminOutcome::Unanswered(why) => why.clone(),
        AdminOutcome::Ok(_) => String::new(),
    };
    error_answer(
        BUSY,
        format!("the tenant's keys could not be read through SY.admin's vault_list: {why}"),
    )
}

/// A deployment's part of the answer to a write that is taken: its version, and the target of
/// an upgrade's or a going back's run.
pub fn accepted_view(record: &DeploymentRecord) -> Value {
    let mut view = json!({
        "status": "ok",
        "accepted": true,
        "deployment_id": record.deployment_id,
        "grouping": record.grouping,
        "source": record.source,
        "state": record.state.as_str(),
    });
    if let Some(current) = record.current {
        view["current"] = json!(current);
    }
    if let Some(target) = &record.target {
        view["target"] = target_line(target);
    }
    view
}
