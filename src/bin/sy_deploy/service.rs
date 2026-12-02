//! SY.deploy's orders (docs/digital-executive-v1-stage-2.md §2, §3, §5.1, §9; stage 3 §3, §4): the
//! eight `cd_*` actions SY.admin forwards, each checked and answered at once. A write that is taken
//! is recorded and journaled first, answered *accepted*, and run in the background by the runner
//! (`runner.rs`), one deployment at a time, with a lock per grouping. Its catalog is what Archi
//! published (`cd_publish`, `cd_unpublish`): each package's copy, and whether it is offered.
//!
//! An ED's birth (stage 4 §2.3) is an executive's order with its `connections`, exactly one of
//! the family email: one grouping, a deployment for the executive (founding, created first) and
//! one for each connection, recorded together and run as one; a connection added later goes into
//! an ED's grouping as a capability of one ED does (§2.4). Each connection's address is checked
//! before anything: in identity's shared memory and in SY.deploy's own deployments.
//!
//! A deployment into a grouping that is there already whose node names only deployments of the
//! grouping that hold nothing left (a capability or a connection removed and added again,
//! FINDINGS A-373; a connection that did not connect sent again, A-393) takes back their nodes'
//! retired ILKs, which its steps restore before the nodes are launched.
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

use json_router::agent_assets::sha256_hex;

use json_router::solution_package::{
    agent_providers, blank_value, catalog_blanks, catalog_connection, catalog_parts, check_blanks,
    compare_versions, connection_address, key_requirements, parse_package, parse_package_value,
    versions_kept, whatsapp_numbers, without_nulls, Offer, PackageKind, ParsedPackage, Reading,
    FAMILY_EMAIL, GROUPING_ED, GROUPING_TENANT, PACKAGE_MAX_BYTES, WORK_ROLE_CONSCIOUS,
};

use crate::desired::{desired_state, record_parts, DesiredState};
use crate::ids;
use crate::steps::MOTHERBEE;
use crate::store::{
    DeploymentRecord, DeploymentState, Failure, GroupingRef, RecordConnection, RecordNode, Removal,
    SourceRef, Store,
};
use crate::tree::assemble_tree;
use crate::world::{
    AdminApi, AdminCall, AdminOutcome, World, MAX_NODES_PER_HIVE, MAX_REMOTE_NODES,
};

/// The error codes SY.deploy answers with (docs: the 2D contracts §1); SY.admin maps each to HTTP.
pub const NOT_FOUND: &str = "NOT_FOUND";
pub const REQUEST_KEY_REUSED: &str = "REQUEST_KEY_REUSED";
pub const SOURCE_NOT_FOUND: &str = "SOURCE_NOT_FOUND";
pub const INVALID_REQUEST: &str = "INVALID_REQUEST";
pub const BLANK_INVALID: &str = "BLANK_INVALID";
pub const AI_KEY_MISSING: &str = "AI_KEY_MISSING";
pub const CREDENTIAL_MISSING: &str = "CREDENTIAL_MISSING";
/// A credential key the blanks give a node that another deployment of the tenant holds, or that
/// two blanks of the order name (FINDINGS A-395): a key is one node's.
pub const CREDENTIAL_IN_USE: &str = "CREDENTIAL_IN_USE";
pub const NUMBER_TAKEN: &str = "NUMBER_TAKEN";
pub const HIVE_UNAVAILABLE: &str = "HIVE_UNAVAILABLE";
pub const BUSY: &str = "BUSY";
pub const DEPLOYMENT_NOT_REMOVABLE: &str = "DEPLOYMENT_NOT_REMOVABLE";
/// No package is published yet (stage 3 §3): retryable, as Archi publishes its packages at its
/// start.
pub const CATALOG_NOT_READY: &str = "CATALOG_NOT_READY";
/// A publish's codes (stage 3 §3).
pub const PACKAGE_INVALID: &str = "PACKAGE_INVALID";
pub const PACKAGE_CHANGED: &str = "PACKAGE_CHANGED";
pub const PACKAGE_TOO_LARGE: &str = "PACKAGE_TOO_LARGE";
/// A version older than every version SY.deploy keeps of its package, and in use by none: it would
/// not be kept (FINDINGS A-375).
pub const VERSION_TOO_OLD: &str = "VERSION_TOO_OLD";
/// A connection's codes (docs/digital-executive-v1-stage-4.md §2.3, §2.4): an address another
/// holds, in identity or in SY.deploy's deployments; a birth with no email connection; a second
/// email connection of one ED; an email connection of an ED that carries another email than the
/// ED's. `CONNECTION_FAILED` is a deployment's failure (its IO did not connect), and the answer to
/// its order sent again.
pub const ADDRESS_TAKEN: &str = "ADDRESS_TAKEN";
pub const EMAIL_CONNECTION_REQUIRED: &str = "EMAIL_CONNECTION_REQUIRED";
pub const ONE_EMAIL_PER_ED: &str = "ONE_EMAIL_PER_ED";
pub const ADDRESS_NOT_THE_EDS: &str = "ADDRESS_NOT_THE_EDS";
pub use crate::store::CONNECTION_FAILED;

/// The most connections an ED's birth carries.
const MAX_BIRTH_CONNECTIONS: usize = 4;

/// The actions, by kind: SY.admin sends a write as a `command`, a read as a `query`.
pub const COMMANDS: &[&str] = &["cd_deploy", "cd_remove", "cd_publish", "cd_unpublish"];
pub const QUERIES: &[&str] = &["cd_get", "cd_list", "cd_catalog", "cd_tree"];

/// The versions of each package kept (§3.3): the last three, and every one a deployment runs.
pub const SOURCE_VERSIONS_KEPT: usize = 3;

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
    if matches!(code, BUSY | HIVE_UNAVAILABLE | CATALOG_NOT_READY) {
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
    /// One status read's wait.
    pub status_call: Duration,
    /// One key read's wait in an order's checks.
    pub check_call: Duration,
    /// How long a connection's check waits for its IO's status to say its connection's state
    /// (stage 4 §2.3: 90 s); past it, the connection is `unreachable`.
    pub connection_wait: Duration,
    /// How often the check reads the IO's status.
    pub connection_poll: Duration,
    /// How long a person's check waits for an IO's status to say identity confirms the person it
    /// carries (FINDINGS A-382: 30 s; the IO checks every 10 s); past it, the step is tried again.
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

/// A version's publication (stage 3 §3): whether it is offered, and its offer, as the last publish
/// or withdraw left it.
#[derive(Debug, Clone, PartialEq)]
pub struct Publication {
    pub published: bool,
    pub offer: Offer,
    pub by: String,
    pub at_ms: u64,
}

impl Publication {
    fn to_value(&self, kind: PackageKind) -> Value {
        json!({
            "published": self.published,
            "origin": self.offer.origin.as_str(),
            "offered_to": self.offer.offered_to_value(kind),
            "by": self.by,
            "updated_at_ms": self.at_ms,
        })
    }

    fn from_value(kind: PackageKind, value: &Value) -> Result<Publication, String> {
        Ok(Publication {
            published: value["published"].as_bool().unwrap_or(false),
            offer: Offer::parse(kind, &value["origin"], &value["offered_to"])?,
            by: value["by"].as_str().unwrap_or_default().to_string(),
            at_ms: value["updated_at_ms"].as_u64().unwrap_or_default(),
        })
    }
}

/// A version SY.deploy keeps: its package, and its publication; a copy never published (one kept
/// before stage 3) has none, and serves only the deployments that run it.
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub parsed: ParsedPackage,
    pub publication: Option<Publication>,
}

impl CatalogEntry {
    /// Its offer, while it is published.
    pub fn offered(&self) -> Option<&Offer> {
        self.publication
            .as_ref()
            .filter(|publication| publication.published)
            .map(|publication| &publication.offer)
    }
}

/// A grouping a deployment goes into that is there already, and its hive; an ED's with the email
/// that identifies it, when it was born with one.
struct Existing {
    grouping: GroupingRef,
    hive: String,
    email: Option<String>,
}

/// A connection an executive's birth carries (stage 4 §2.3): its source and its blanks.
#[derive(Debug, Clone)]
struct ConnectionAsk {
    source_id: String,
    source_version: Option<String>,
    blanks: Value,
}

impl ConnectionAsk {
    /// What the order's hash covers of it.
    fn content(&self) -> Value {
        json!({
            "source": {"id": self.source_id, "version": self.source_version},
            "blanks": self.blanks,
        })
    }
}

/// One package of an order, with its blanks: the order's own, or one of a birth's connections,
/// named so in a refusal (`connections[0] (email-imap)`); its blanks' place in the order
/// (`blanks`, `connections[0].blanks`), which a refusal's `blank` starts with.
struct Part {
    parsed: ParsedPackage,
    blanks: Value,
    name: Option<String>,
    blanks_path: String,
}

impl Part {
    /// A refusal's message, with the part it is about.
    fn about(&self, message: impl std::fmt::Display) -> String {
        match &self.name {
            Some(name) => format!("{name}: {message}"),
            None => message.to_string(),
        }
    }

    /// The credential keys its deployment gives its nodes (FINDINGS A-395): each vault entry's,
    /// a `$blank` by the package's check (FINDINGS A-401), with that blank's path
    /// (`credential_key`, `whatsapp.credential_key`) and the key, as its record keeps it; a blank
    /// once.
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

/// The connections of an order (stage 4 §2.3): absent, or a list of `{source: {id, version?},
/// blanks}`, nothing else, a null read as absent at every depth.
fn parse_connections(fields: &Map<String, Value>) -> Result<Option<Vec<ConnectionAsk>>, Value> {
    let form = "connections is a list of {source: {id, version?}, blanks}";
    let items = match fields.get("connections") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(error_answer(INVALID_REQUEST, form)),
    };
    if items.len() > MAX_BIRTH_CONNECTIONS {
        return Err(error_answer(
            INVALID_REQUEST,
            format!("an ED's birth carries at most {MAX_BIRTH_CONNECTIONS} connections"),
        ));
    }
    let mut asks = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let what = format!("connections[{index}]");
        let item = item
            .as_object()
            .ok_or_else(|| error_answer(INVALID_REQUEST, form))?;
        only_fields(item, &["source", "blanks"], &what)?;
        let source = item
            .get("source")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                error_answer(
                    INVALID_REQUEST,
                    format!("{what}.source is required: {{\"id\", \"version\"}}"),
                )
            })?;
        only_fields(source, &["id", "version"], &format!("{what}.source"))?;
        let source_id = text_field(source, "id")?.ok_or_else(|| {
            error_answer(INVALID_REQUEST, format!("{what}.source.id is required"))
        })?;
        let blanks = match item.get("blanks") {
            Some(Value::Object(blanks)) => without_nulls(&Value::Object(blanks.clone())),
            _ => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!("{what}.blanks is required, an object"),
                ))
            }
        };
        asks.push(ConnectionAsk {
            source_id,
            source_version: text_field(source, "version")?,
            blanks,
        });
    }
    Ok(Some(asks))
}

#[derive(Debug, Default)]
pub struct Inner {
    pub records: BTreeMap<String, DeploymentRecord>,
    /// The groupings with a run queued or under way: their lock.
    pub busy: BTreeSet<String>,
    /// The versions SY.deploy keeps, by id and version.
    pub catalog: BTreeMap<(String, String), CatalogEntry>,
}

pub struct Deployer {
    pub admin: Arc<dyn AdminApi>,
    pub world: Arc<dyn World>,
    pub store: Store,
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

fn record_view(record: &DeploymentRecord) -> Value {
    let mut view = serde_json::to_value(record).unwrap_or(Value::Null);
    if let Some(fields) = view.as_object_mut() {
        fields.remove("request_hash");
    }
    view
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
        "created_at_ms": record.created_at_ms,
        "updated_at_ms": record.updated_at_ms,
    });
    if let Some(failure) = &record.failure {
        view["failure"] = json!(failure);
    }
    // A connection's channel and the birth it came with; a birth's founding deployment's
    // connections.
    if let Some(connection) = &record.connection {
        view["connection"] = json!(connection);
    }
    if let Some(birth) = &record.birth {
        view["birth"] = json!(birth);
    }
    if !record.connections.is_empty() {
        view["connections"] = json!(record.connections);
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

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A secret as `vault_list` shows it: its key and the metadata SY.deploy reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretView {
    pub key: String,
    pub resource_type: String,
    pub owner: Option<String>,
    pub assigned_ilks: Vec<String>,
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
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A `vault_list` of one tenant's keys of one type, the ones that start with `prefix`.
pub fn vault_list_call(
    tenant_id: &str,
    resource_type: &str,
    prefix: Option<&str>,
    timeout: Duration,
) -> AdminCall {
    let mut filter = json!({"tenant_id": tenant_id, "resource_type": resource_type, "limit": 200});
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
    /// Opens SY.deploy's state: its records, its catalog (the copies and their publications, the
    /// versions beyond what is kept removed), and the runs to resume: every deployment left
    /// `deploying` or `removing`.
    pub fn open(
        admin: Arc<dyn AdminApi>,
        world: Arc<dyn World>,
        store: Store,
        timings: Timings,
        jobs: mpsc::UnboundedSender<Job>,
    ) -> Result<Arc<Deployer>, String> {
        store
            .ensure_dirs()
            .map_err(|err| format!("SY.deploy's state directory: {err}"))?;
        let (records, unreadable) = store.load_deployments();
        for what in unreadable {
            tracing::error!(record = %what, "a deployment's record does not read; it is left alone");
        }
        let deployer = Arc::new(Deployer {
            admin,
            world,
            store,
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
        deployer.refresh_catalog()?;
        deployer.resume();
        Ok(deployer)
    }

    /// The catalog: the copies and their publications, the versions kept of each (§3.3), the
    /// copies beyond them removed with their publications.
    pub fn refresh_catalog(&self) -> Result<(), String> {
        let mut known: BTreeMap<(String, String), ParsedPackage> = BTreeMap::new();
        let copies = self.store.source_copies();
        let on_disk: BTreeSet<(String, String)> = copies
            .iter()
            .map(|(id, version, _)| (id.clone(), version.clone()))
            .collect();
        for (id, version, bytes) in copies {
            match std::str::from_utf8(&bytes)
                .map_err(|err| err.to_string())
                .and_then(|raw| parse_package(raw, Reading::KeptCopy))
            {
                Ok(parsed) if parsed.package.id == id && parsed.package.version == version => {
                    known.insert((id, version), parsed);
                }
                Ok(_) => {
                    tracing::error!(package = %id, version = %version, "a package copy names another package; it is left out")
                }
                Err(err) => {
                    tracing::error!(package = %id, version = %version, error = %err, "a package copy does not read; it is left out")
                }
            }
        }
        let mut publications: BTreeMap<(String, String), Value> = self
            .store
            .publications()
            .into_iter()
            .map(|(id, version, state)| ((id, version), state))
            .collect();
        let mut inner = lock(&self.inner);
        // A deployment that failed at its connection runs nothing and keeps no version (A-403).
        let in_use: BTreeSet<(String, String)> = inner
            .records
            .values()
            .filter(|record| record.holds())
            .map(|record| (record.source.id.clone(), record.source.version.clone()))
            .collect();
        let ids: BTreeSet<String> = known.keys().map(|(id, _)| id.clone()).collect();
        let mut catalog = BTreeMap::new();
        for id in ids {
            let versions: Vec<String> = known
                .keys()
                .filter(|(of, _)| *of == id)
                .map(|(_, version)| version.clone())
                .collect();
            let used: BTreeSet<String> = in_use
                .iter()
                .filter(|(of, _)| *of == id)
                .map(|(_, version)| version.clone())
                .collect();
            let kept = versions_kept(&versions, &used, SOURCE_VERSIONS_KEPT);
            for version in versions {
                let key = (id.clone(), version.clone());
                let Some(parsed) = known.remove(&key) else {
                    continue;
                };
                let state = publications.remove(&key);
                if kept.contains(&version) {
                    let publication = match state
                        .map(|state| Publication::from_value(parsed.package.kind, &state))
                        .transpose()
                    {
                        Ok(publication) => publication,
                        Err(err) => {
                            tracing::error!(package = %id, version = %version, error = %err, "a version's publication does not read: it is not offered");
                            None
                        }
                    };
                    catalog.insert(
                        key,
                        CatalogEntry {
                            parsed,
                            publication,
                        },
                    );
                } else if self.store.remove_source_copy(&id, &version).is_ok() {
                    self.store.remove_publication(&id, &version);
                    tracing::info!(package = %id, version = %version, "a package version beyond the ones kept was removed");
                }
            }
        }
        // A publication whose copy is gone goes too; one whose copy does not read stays with it.
        for (id, version) in publications.into_keys() {
            if !on_disk.contains(&(id.clone(), version.clone())) {
                self.store.remove_publication(&id, &version);
            }
        }
        inner.catalog = catalog;
        Ok(())
    }

    /// Whether SY.deploy takes deployments: it holds a published package (stage 3 §3).
    pub fn catalog_ready(&self) -> bool {
        lock(&self.inner)
            .catalog
            .values()
            .any(|entry| entry.offered().is_some())
    }

    fn resume(&self) {
        let mut jobs = Vec::new();
        {
            let mut inner = lock(&self.inner);
            let mut removals: BTreeMap<String, Vec<DeploymentRecord>> = BTreeMap::new();
            // An ED's birth is one run, its founding deployment's.
            let mut runs = BTreeSet::new();
            for record in inner.records.values() {
                match record.state {
                    DeploymentState::Deploying => {
                        let lead = record.run_lead().to_string();
                        if runs.insert(lead.clone()) {
                            jobs.push((record.grouping_key().to_string(), Job::Deploy(lead)));
                        }
                    }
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

    /// The package a deployment runs, published or not: its copy, pinned by its hash.
    pub fn source_of(&self, record: &DeploymentRecord) -> Result<ParsedPackage, String> {
        let inner = lock(&self.inner);
        let parsed = inner
            .catalog
            .get(&(record.source.id.clone(), record.source.version.clone()))
            .map(|entry| entry.parsed.clone())
            .ok_or_else(|| {
                format!(
                    "SY.deploy holds no copy of the source {} version {}",
                    record.source.id, record.source.version
                )
            })?;
        if parsed.hash != record.source.hash {
            return Err(format!(
                "the copy of the source {} version {} is not the one the deployment pinned",
                record.source.id, record.source.version
            ));
        }
        Ok(parsed)
    }

    pub fn desired_for(&self, record: &DeploymentRecord) -> Result<DesiredState, String> {
        desired_state(&self.source_of(record)?, record)
    }

    /// Serves one order: a write as a `command`, a read as a `query` (the 2D contracts §1, §2).
    pub async fn handle(&self, kind: &str, action: &str, payload: Value) -> Value {
        let answer = match (kind, action) {
            ("command", "cd_deploy") => self.cd_deploy(payload).await,
            ("command", "cd_remove") => self.cd_remove(payload),
            ("command", "cd_publish") => self.cd_publish(payload),
            ("command", "cd_unpublish") => self.cd_unpublish(payload),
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
                "connections",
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
        let request_key = text_field(&fields, "request_key")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "request_key is required"))?;
        if !ids::is_request_key(&request_key) {
            return Err(error_answer(
                INVALID_REQUEST,
                "request_key is 1 to 64 of [A-Za-z0-9._:-]",
            ));
        }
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
        let connections = parse_connections(&fields)?;
        // The order's content as read, so a field sent as null and one left out are the same; a
        // birth's connections with it (an order without them hashes as before stage 4).
        let mut content = json!({
            "tenant_id": tenant_id,
            "source": {"id": source_id, "version": source_version},
            "grouping": {"kind": grouping_kind, "id": grouping_id},
            "blanks": blanks,
            "hive": hive_ask,
        });
        if let Some(asks) = &connections {
            content["connections"] =
                json!(asks.iter().map(ConnectionAsk::content).collect::<Vec<_>>());
        }
        let request_hash = sha256_hex(&json_router::solution_package::canonical_bytes(&content));

        // The request key: new in this tenant, or the same content as before. A birth's
        // connections carry its key too; its founding deployment answers for it.
        let existing = lock(&self.inner)
            .records
            .values()
            .find(|record| {
                record.tenant_id == tenant_id
                    && record.request_key == request_key
                    && record.birth.is_none()
            })
            .cloned();
        if let Some(existing) = existing {
            if existing.request_hash != request_hash {
                return Err(error_answer(
                    REQUEST_KEY_REUSED,
                    "the request_key names another order of this tenant",
                ));
            }
            return self.replay(existing, &caller);
        }

        // The catalog: what Archi published, or the copies kept before a restart.
        if !self.catalog_ready() {
            return Err(error_answer(
                CATALOG_NOT_READY,
                "SY.deploy holds no published package yet: Archi publishes its packages at its start",
            ));
        }
        // The package: a published version, offered to the tenant.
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
        if package.kind != PackageKind::Executive && connections.is_some() {
            return Err(error_answer(
                INVALID_REQUEST,
                "connections go with an executive's order alone, an ED's birth",
            ));
        }
        let mut parts = vec![Part {
            parsed: parsed.clone(),
            blanks,
            name: None,
            blanks_path: "blanks".to_string(),
        }];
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
            parts.extend(self.birth_connections(&tenant_id, connections.unwrap_or_default())?);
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
                    // removed, nor one that failed at its connection (FINDINGS A-393), whose order
                    // goes again under a new request key.
                    let held = |record: &&DeploymentRecord| {
                        record.grouping_key() == existing.grouping.short_id && record.holds()
                    };
                    // An ED holds one email connection in this stage (stage 4 §2.4).
                    if package
                        .connection
                        .as_ref()
                        .is_some_and(|connection| connection.family == FAMILY_EMAIL)
                        && inner.records.values().filter(held).any(|record| {
                            record
                                .connection
                                .as_ref()
                                .is_some_and(|connection| connection.family == FAMILY_EMAIL)
                        })
                    {
                        return Err(error_answer(
                            ONE_EMAIL_PER_ED,
                            "the ED holds an email connection: one in this stage",
                        ));
                    }
                    if let Some(running) = inner
                        .records
                        .values()
                        .filter(held)
                        .find(|record| record.source.id == package.id)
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

        // The blanks: exactly each package's, each by its type.
        for part in &parts {
            check_blanks(&part.parsed.package, &part.blanks)
                .map_err(|err| error_answer(BLANK_INVALID, part.about(err)))?;
        }
        let mut numbers = BTreeSet::new();
        for part in &parts {
            for number in whatsapp_numbers(&part.parsed.package, &part.blanks) {
                let held = {
                    let inner = lock(&self.inner);
                    inner
                        .records
                        .values()
                        .filter(|record| record.holds())
                        .any(|record| record_numbers(record, &inner.catalog).contains(&number))
                };
                if held || !numbers.insert(number) {
                    return Err(error_answer(
                        NUMBER_TAKEN,
                        part.about("another deployment holds that WhatsApp number"),
                    ));
                }
            }
        }
        // The credential keys: each one the blanks give a node, that node's alone (FINDINGS
        // A-395).
        self.check_credentials(&tenant_id, &parts)?;

        // The hive: a live worker with room under the router's 1024.
        let node_count: usize = parts
            .iter()
            .map(|part| part.parsed.package.nodes.len())
            .sum();
        let hive = match hive_of_grouping {
            Some(hive) => {
                self.room_on(&hive, node_count)?;
                hive
            }
            None => self.pick_hive(hive_ask.as_deref(), node_count)?,
        };
        // The runtimes: each pinned to its current version (§3.2); a WF's is SY.wf-rules'.
        let mut runtime_versions: Vec<BTreeMap<String, String>> = Vec::with_capacity(parts.len());
        for part in &parts {
            let mut versions = BTreeMap::new();
            for node in part
                .parsed
                .package
                .nodes
                .iter()
                .filter(|node| !node.is_wf())
            {
                match self.world.runtime_current(&node.runtime) {
                    Ok(Some(version)) => {
                        versions.insert(node.role.clone(), version);
                    }
                    Ok(None) => {
                        return Err(error_answer(
                            HIVE_UNAVAILABLE,
                            format!("the runtime {} has no current version", node.runtime),
                        ))
                    }
                    Err(err) => {
                        return Err(error_answer(
                            HIVE_UNAVAILABLE,
                            format!("the runtimes manifest cannot be read: {err}"),
                        ))
                    }
                }
            }
            runtime_versions.push(versions);
        }

        // The keys: each agent's provider key, and each credential the blanks name.
        self.check_keys(&tenant_id, &parts).await?;

        // The addresses: each connection's, free in identity and in SY.deploy's deployments; an
        // email connection of an ED born with its email carries that email.
        let ed = grouping.as_ref().map(|grouping| grouping.id.clone());
        let mut addresses = Vec::with_capacity(parts.len());
        for part in &parts {
            let address = self.check_address(part, ed.as_deref(), ed_email.as_deref())?;
            addresses.push(address);
        }

        // The ids: minted, and held by no SHM entry and no record.
        let (deployment_ids, grouping, nodes) =
            self.mint_ids(&parts, &runtime_versions, &hive, grouping, &tenant_id)?;
        let now = self.world.now_ms();
        let founding = package.founds.is_some();
        let conscious = founding
            .then(|| {
                nodes[0]
                    .iter()
                    .find(|node| node.work_role == WORK_ROLE_CONSCIOUS)
                    .map(|node| node.node_name.clone())
            })
            .flatten();
        let mut records = Vec::with_capacity(parts.len());
        for (index, (part, nodes)) in parts.iter().zip(nodes).enumerate() {
            let part_package = &part.parsed.package;
            let connection = addresses[index].clone().and_then(|address| {
                part_package
                    .connection
                    .as_ref()
                    .map(|spec| RecordConnection {
                        family: spec.family.clone(),
                        address,
                    })
            });
            let birth = (index > 0).then(|| deployment_ids[0].clone());
            let mut record_grouping = grouping.clone();
            if birth.is_some() {
                record_grouping.conscious = conscious.clone();
            }
            // The founding deployment first, each connection of its birth a millisecond after,
            // so the newest go first in a removal.
            let created_at_ms = now + index as u64;
            records.push(DeploymentRecord {
                deployment_id: deployment_ids[index].clone(),
                grouping: record_grouping,
                tenant_id: tenant_id.clone(),
                request_key: request_key.clone(),
                request_hash: request_hash.clone(),
                source: SourceRef {
                    id: part_package.id.clone(),
                    version: part_package.version.clone(),
                    hash: part.parsed.hash.clone(),
                },
                founding: founding && index == 0,
                email: None,
                connections: Vec::new(),
                birth,
                connection,
                connection_checked_at_ms: None,
                blanks: part.blanks.clone(),
                hive: hive.clone(),
                nodes,
                assets: BTreeMap::new(),
                vault: Vec::new(),
                state: DeploymentState::Deploying,
                failure: None,
                removal: None,
                requested_by: caller.by.clone(),
                created_at_ms,
                updated_at_ms: created_at_ms,
                history: Vec::new(),
            });
        }
        if founding {
            let email = records.iter().skip(1).find_map(|record| {
                record
                    .connection
                    .as_ref()
                    .filter(|connection| connection.family == FAMILY_EMAIL)
                    .map(|connection| connection.address.to_ascii_lowercase())
            });
            records[0].email = email;
            records[0].connections = deployment_ids[1..].to_vec();
        }
        for (part, record) in parts.iter().zip(records.iter_mut()) {
            let desired = desired_state(&part.parsed, record)
                .map_err(|err| error_answer(BLANK_INVALID, part.about(err)))?;
            let (assets, vault) = record_parts(&desired);
            record.assets = assets;
            record.vault = vault;
            let at = record.created_at_ms;
            record.note(at, "accepted", &caller.by, None);
        }
        for record in &records {
            self.store
                .save_deployment(record)
                .map_err(|err| error_answer(BUSY, err))?;
        }
        for record in &records {
            let mut accepted = json!({
                "event": "accepted",
                "by": caller.by,
                "source": record.source,
                "grouping": record.grouping,
                "hive": record.hive,
                "nodes": record.nodes,
            });
            if let Some(birth) = &record.birth {
                accepted["birth"] = json!(birth);
            }
            if !record.connections.is_empty() {
                accepted["connections"] = json!(record.connections);
            }
            self.journal(&record.deployment_id, accepted);
            for node in &record.nodes {
                if let Some(from) = &node.revived_from {
                    tracing::info!(deployment_id = %record.deployment_id, node_name = %node.node_name, ilk_id = %node.ilk_id, revived_from = %from, "a deployment takes back the retired ILK a node of one that holds nothing left");
                }
            }
        }
        let lead = records[0].clone();
        {
            let mut inner = lock(&self.inner);
            inner.busy.insert(lead.grouping_key().to_string());
            for record in records {
                inner.records.insert(record.deployment_id.clone(), record);
            }
        }
        let answer = self.accepted_answer(&lead);
        let _ = self.jobs.send(Job::Deploy(lead.deployment_id));
        Ok(answer)
    }

    /// The published version of a package the tenant is offered: the one named, or the newest.
    fn offered_package(
        &self,
        tenant_id: &str,
        source_id: &str,
        version: Option<&str>,
    ) -> Result<(ParsedPackage, Offer), Value> {
        let inner = lock(&self.inner);
        let mut versions: Vec<&CatalogEntry> = inner
            .catalog
            .iter()
            .filter(|((id, _), entry)| {
                *id == source_id
                    && entry
                        .offered()
                        .is_some_and(|offer| offer.tenants.admits(tenant_id))
            })
            .map(|(_, entry)| entry)
            .collect();
        versions
            .sort_by(|a, b| compare_versions(&b.parsed.package.version, &a.parsed.package.version));
        match version {
            Some(version) => versions
                .into_iter()
                .find(|entry| entry.parsed.package.version == version),
            None => versions.into_iter().next(),
        }
        .and_then(|entry| {
            entry
                .offered()
                .cloned()
                .map(|offer| (entry.parsed.clone(), offer))
        })
        .ok_or_else(|| {
            error_answer(
                SOURCE_NOT_FOUND,
                "SY.deploy offers the tenant no such package, or no such version of it",
            )
        })
    }

    /// An ED's birth's connections (stage 4 §2.3): each a published connection package offered
    /// to the tenant, none twice, and exactly one of the family email, whose address becomes the
    /// ED's email.
    fn birth_connections(
        &self,
        tenant_id: &str,
        asks: Vec<ConnectionAsk>,
    ) -> Result<Vec<Part>, Value> {
        let mut parts: Vec<Part> = Vec::with_capacity(asks.len());
        for (index, ask) in asks.into_iter().enumerate() {
            let name = format!("connections[{index}] ({})", ask.source_id);
            let (parsed, _) =
                self.offered_package(tenant_id, &ask.source_id, ask.source_version.as_deref())
                    .map_err(|_| {
                        error_answer(
                            SOURCE_NOT_FOUND,
                            format!("{name}: SY.deploy offers the tenant no such package, or no such version of it"),
                        )
                    })?;
            if parsed.package.kind != PackageKind::Connection {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!(
                        "{name} is a package of kind {}: a birth's connections are connections",
                        parsed.package.kind.as_str()
                    ),
                ));
            }
            if parts
                .iter()
                .any(|part| part.parsed.package.id == parsed.package.id)
            {
                return Err(error_answer(
                    INVALID_REQUEST,
                    format!("{name}: a birth carries each connection package once"),
                ));
            }
            parts.push(Part {
                parsed,
                blanks: ask.blanks,
                name: Some(name),
                blanks_path: format!("connections[{index}].blanks"),
            });
        }
        let emails = parts
            .iter()
            .filter(|part| {
                part.parsed
                    .package
                    .connection
                    .as_ref()
                    .is_some_and(|connection| connection.family == FAMILY_EMAIL)
            })
            .count();
        match emails {
            0 => Err(error_answer(
                EMAIL_CONNECTION_REQUIRED,
                "an ED is born with its email: its order carries exactly one connection of the family email",
            )),
            1 => Ok(parts),
            _ => Err(error_answer(
                ONE_EMAIL_PER_ED,
                "an ED holds one email connection in this stage: its birth carries one",
            )),
        }
    }

    /// A connection's address (stage 4 §2.3, §2.4), before anything: an email connection of an
    /// ED born with its email carries that email (`ADDRESS_NOT_THE_EDS`); no other deployment
    /// that holds one has the address in its family, nor another ED as its email; and an email
    /// is held by no other ILK in identity's SHM, as any channel's of type email in any scope (an
    /// ED's address, a person's) or as a Fluxbee Cloud login (`ADDRESS_TAKEN`). `ed` is the ED the
    /// connection is for, whose own holding is no other's. The address, for the record; `None`
    /// for a package that is no connection.
    fn check_address(
        &self,
        part: &Part,
        ed: Option<&str>,
        ed_email: Option<&str>,
    ) -> Result<Option<String>, Value> {
        let package = &part.parsed.package;
        let Some(connection) = &package.connection else {
            return Ok(None);
        };
        let address = connection_address(package, &part.blanks).ok_or_else(|| {
            error_answer(
                BLANK_INVALID,
                part.about("the blank that holds the connection's address is not filled"),
            )
        })?;
        let email = connection.family == FAMILY_EMAIL;
        if email {
            if let Some(ed_email) = ed_email {
                if !address.eq_ignore_ascii_case(ed_email) {
                    return Err(error_answer(
                        ADDRESS_NOT_THE_EDS,
                        part.about(
                            "an email connection of an ED carries the email that identifies it",
                        ),
                    ));
                }
            }
        }
        let held_by_a_deployment = {
            let inner = lock(&self.inner);
            inner
                .records
                .values()
                .filter(|record| record.holds())
                .any(|record| {
                    let as_connection = record.connection.as_ref().is_some_and(|held| {
                        held.family == connection.family
                            && held.address.eq_ignore_ascii_case(&address)
                    });
                    let as_an_eds_email = email
                        && Some(record.grouping.id.as_str()) != ed
                        && record
                            .email
                            .as_deref()
                            .is_some_and(|held| held.eq_ignore_ascii_case(&address));
                    (as_connection && Some(record.grouping.id.as_str()) != ed) || as_an_eds_email
                })
        };
        if held_by_a_deployment {
            return Err(error_answer(
                ADDRESS_TAKEN,
                part.about("another deployment holds that address"),
            ));
        }
        if email {
            let holders = self.world.address_holders(&address).map_err(|err| {
                error_answer(BUSY, format!("the identity SHM cannot be read now: {err}"))
            })?;
            let root = fluxbee_sdk::identity::DEFAULT_ROOT_TENANT_ID;
            let held = holders.iter().find(|holder| {
                Some(holder.ilk_id.as_str()) != ed
                    && (holder.channel_type == FAMILY_EMAIL
                        || (holder.channel_type == "cloud" && holder.scope == root))
            });
            if let Some(holder) = held {
                let form = if holder.channel_type == "cloud" {
                    "a Fluxbee Cloud login"
                } else if holder.scope == root {
                    "an ED's address"
                } else {
                    "a person's email in a tenant"
                };
                return Err(error_answer(
                    ADDRESS_TAKEN,
                    part.about(format!(
                        "another ILK holds that address in identity: {form}"
                    )),
                ));
            }
        }
        Ok(Some(address))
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

    /// The same order again (§2.1, §2.2): the same deployment, an ED's birth with its
    /// connections; a failed one resumes where it stopped, all of a birth's deployments together.
    /// One that failed at its connection resumes never: its IO was retired and nothing else was
    /// made, so the answer is its failure (`CONNECTION_FAILED`, with what the IO said), and the
    /// order goes again under a new request key.
    fn replay(&self, existing: DeploymentRecord, caller: &Caller) -> Answer {
        match existing.state {
            DeploymentState::Deploying => Ok(self.accepted_answer(&existing)),
            DeploymentState::Failed => {
                let failure = existing.failure.clone();
                if failure
                    .as_ref()
                    .is_some_and(|failure| failure.operation == "remove")
                {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        "the deployment's removal failed: ask for its removal again",
                    ));
                }
                if let Some(failure) = failure.filter(Failure::at_connection) {
                    let mut answer = error_answer(
                        CONNECTION_FAILED,
                        format!(
                            "the deployment {} failed at its connection, for good: {}; send the order again under a new request_key",
                            existing.deployment_id, failure.error_detail
                        ),
                    );
                    answer["deployment_id"] = json!(existing.deployment_id);
                    answer["grouping"] = json!(existing.grouping);
                    answer["failure"] = json!(failure);
                    return Err(answer);
                }
                if lock(&self.inner).busy.contains(existing.grouping_key()) {
                    return Err(error_answer(BUSY, "the grouping has a run under way"));
                }
                let now = self.world.now_ms();
                let by = caller.by.clone();
                let ids: Vec<String> = std::iter::once(existing.deployment_id.clone())
                    .chain(existing.connections.iter().cloned())
                    .collect();
                for id in &ids {
                    let resumed = self.update_record(id, |record| {
                        if record.state == DeploymentState::Failed {
                            record.state = DeploymentState::Deploying;
                            let step = record.failure.take().map(|failure| failure.step);
                            record.note(now, "resumed", &by, step);
                        }
                    });
                    if resumed.is_some() {
                        self.journal(id, json!({"event": "resumed", "by": caller.by}));
                    }
                }
                let resumed = self
                    .record(&existing.deployment_id)
                    .ok_or_else(|| error_answer(NOT_FOUND, "no such deployment"))?;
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
    /// birth's names its connections' deployments too.
    pub fn accepted_answer(&self, record: &DeploymentRecord) -> Value {
        let mut answer = accepted_view(record);
        if !record.connections.is_empty() {
            let connections: Vec<Value> = record
                .connections
                .iter()
                .filter_map(|id| self.record(id))
                .map(|connection| {
                    json!({
                        "deployment_id": connection.deployment_id,
                        "source": connection.source,
                        "state": connection.state.as_str(),
                        "connection": connection.connection,
                    })
                })
                .collect();
            answer["connections"] = json!(connections);
        }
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
    /// (not removed, and not failed at its connection: a connection removed and added again, and
    /// one that did not connect sent again, take their key back), and no two blanks of the order
    /// name one. The refusal (`CREDENTIAL_IN_USE`) names the blank, by its place in the order
    /// (`blank`), and the deployment that holds the key (`held_by`) or the other blank
    /// (`same_key_as`); never the key. The replay of an order is no new one. Every vault entry
    /// names a blank, and none an AI provider's key, so the tenant's general AI key is no blank's
    /// (the package's check, FINDINGS A-400..A-402).
    fn check_credentials(&self, tenant_id: &str, parts: &[Part]) -> Result<(), Value> {
        let inner = lock(&self.inner);
        let mut named: BTreeMap<String, String> = BTreeMap::new();
        for part in parts {
            for (blank, key) in part.credential_blanks() {
                let path = format!("{}.{blank}", part.blanks_path);
                if let Some(holder) = inner.records.values().find(|record| {
                    record.tenant_id == tenant_id
                        && record.holds()
                        && record.vault.iter().any(|entry| entry.key == key)
                }) {
                    let mut answer = error_answer(
                        CREDENTIAL_IN_USE,
                        part.about(format!(
                            "the blank '{blank}' names a key the deployment {} holds: a key goes to one node, so this credential needs a key of its own",
                            holder.deployment_id
                        )),
                    );
                    answer["blank"] = json!(path);
                    answer["held_by"] = json!(holder.deployment_id);
                    return Err(answer);
                }
                if let Some(first) = named.get(&key) {
                    let mut answer = error_answer(
                        CREDENTIAL_IN_USE,
                        part.about(format!(
                            "the blank '{blank}' names the key {first} names too: a key goes to one node, so each credential needs a key of its own"
                        )),
                    );
                    answer["blank"] = json!(path);
                    answer["same_key_as"] = json!(first);
                    return Err(answer);
                }
                named.insert(key, path);
            }
        }
        Ok(())
    }

    /// §5.1's key checks, through SY.admin's `vault_list` (metadata only), for every package of
    /// the order: for each agent, a general key of its provider in the tenant (`AI_KEY_MISSING`);
    /// each credential the blanks name, of its resource type, in the tenant
    /// (`CREDENTIAL_MISSING`).
    async fn check_keys(&self, tenant_id: &str, parts: &[Part]) -> Result<(), Value> {
        let mut providers: Vec<String> = parts
            .iter()
            .flat_map(|part| agent_providers(&part.parsed.package))
            .collect();
        providers.sort();
        providers.dedup();
        let mut credentials: Vec<_> = parts
            .iter()
            .flat_map(|part| key_requirements(&part.parsed.package, &part.blanks))
            .collect();
        credentials.sort();
        credentials.dedup();
        let mut reads = Vec::new();
        for provider in &providers {
            reads.push(vault_list_call(
                tenant_id,
                provider,
                None,
                self.timings.check_call,
            ));
        }
        for credential in &credentials {
            reads.push(vault_list_call(
                tenant_id,
                &credential.resource_type,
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
            if !secrets
                .iter()
                .any(|secret| secret.resource_type == *provider && secret.is_general())
            {
                return Err(error_answer(
                    AI_KEY_MISSING,
                    format!("the tenant holds no general key of resource_type {provider} for its agents"),
                ));
            }
        }
        for credential in &credentials {
            let secrets = match answers.next() {
                Some(AdminOutcome::Ok(payload)) => secrets_of(&payload),
                Some(other) => return Err(key_read_refusal(&other)),
                None => Vec::new(),
            };
            if !secrets.iter().any(|secret| {
                secret.key == credential.key && secret.resource_type == credential.resource_type
            }) {
                return Err(error_answer(
                    CREDENTIAL_MISSING,
                    format!(
                        "the tenant holds no key of resource_type {} by the name the blanks give",
                        credential.resource_type
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The ids of a new order's deployments: one id each (an ED's birth has its connections'),
    /// their grouping's (for a new ED's: its short id and its person's ILK; for a new tenant's: its
    /// short id), and each node's name and ILK (a WF's is the orchestrator's), none held by an SHM
    /// entry or a record, and no name twice in the order. In a grouping that is there already the
    /// names are fixed: one that is taken refuses the deployment (`INVALID_REQUEST`): by an ILK the
    /// identity SHM holds active, or by a node of a deployment that holds its names (not removed,
    /// and not failed at its connection). A name only deployments of the grouping that hold
    /// nothing left (removed ones, FINDINGS A-373; ones that failed at their connection, whose IO
    /// was retired, A-393) takes back the ILK of the newest one's node: retired, it is restored at
    /// its step; purged, a new one is minted then.
    fn mint_ids(
        &self,
        parts: &[Part],
        runtime_versions: &[BTreeMap<String, String>],
        hive: &str,
        grouping: Option<GroupingRef>,
        tenant_id: &str,
    ) -> Result<(Vec<String>, GroupingRef, Vec<Vec<RecordNode>>), Value> {
        // No two nodes of the order may have one name: their kind and middle part name them.
        let mut names = BTreeSet::new();
        for part in parts {
            for node in &part.parsed.package.nodes {
                if !names.insert((node.kind.clone(), node.middle.clone())) {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        part.about(format!(
                            "the node '{}' would have the name of another node of the order",
                            node.role
                        )),
                    ));
                }
            }
        }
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
        // The names the deployments that hold their names hold: not removed, and not failed at
        // their connection.
        let live_names: BTreeSet<String> = inner
            .records
            .values()
            .filter(|record| record.holds())
            .flat_map(|record| record.nodes.iter().map(|node| node.node_name.clone()))
            .collect();
        // In a grouping that is there already, each name its deployments that hold nothing left
        // (removed ones, FINDINGS A-373; ones that failed at their connection, their IO retired,
        // A-393), with the ILK and the deployment of the newest that had it.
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
        let kind = parts[0].parsed.package.deploys_into();
        let fixed = grouping.is_some();
        let mut rng = rand::thread_rng();
        let mut deployment_ids: Vec<String> = Vec::with_capacity(parts.len());
        for _ in 0..parts.len() {
            let id = (0..MINT_TRIES)
                .map(|_| ids::mint_deployment_id(&mut rng))
                .find(|id| !recorded_ids.contains(id) && !deployment_ids.contains(id))
                .ok_or_else(|| error_answer(BUSY, "no free deployment id was minted"))?;
            deployment_ids.push(id);
        }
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
            let nodes: Vec<Vec<RecordNode>> = parts
                .iter()
                .zip(runtime_versions)
                .map(|(part, versions)| {
                    part.parsed
                        .package
                        .nodes
                        .iter()
                        .map(|node| {
                            let node_name = ids::node_name(
                                &node.kind,
                                node.middle.as_deref(),
                                &grouping.short_id,
                                hive,
                            );
                            // A name only deployments of the grouping that hold nothing left takes
                            // back the ILK of the newest one's node (FINDINGS A-373, A-393); a
                            // WF's whose ILK was never known has none to take back.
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
                                    runtime_version: String::new(),
                                    work_role: node.work_role.clone(),
                                    revived_from,
                                },
                                _ => RecordNode {
                                    role: node.role.clone(),
                                    node_name,
                                    ilk_id,
                                    runtime: node.runtime.clone(),
                                    runtime_version: versions
                                        .get(&node.role)
                                        .cloned()
                                        .unwrap_or_default(),
                                    work_role: node.work_role.clone(),
                                    revived_from,
                                },
                            }
                        })
                        .collect()
                })
                .collect();
            // Taken: a name an active ILK of the SHM holds (a revived ILK included, whatever name
            // it holds: a failed connection's IO whose retire did not end among them), and in a
            // grouping there already one a deployment that holds its names holds; in a new
            // grouping, any recorded name.
            let taken = nodes.iter().flatten().find(|node| {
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
            if let Some(taken) = taken {
                if fixed {
                    return Err(error_answer(
                        INVALID_REQUEST,
                        format!(
                            "the node name {} is taken in the grouping: by a node of a deployment that holds its names (not removed, and not failed at its connection), or by an ILK identity holds active",
                            taken.node_name
                        ),
                    ));
                }
                continue;
            }
            let minted: Vec<&String> = nodes
                .iter()
                .flatten()
                .filter(|node| node.revived_from.is_none())
                .map(|node| &node.ilk_id)
                .filter(|ilk| !ilk.is_empty())
                .collect();
            let every: Vec<&String> = nodes
                .iter()
                .flatten()
                .map(|node| &node.ilk_id)
                .filter(|ilk| !ilk.is_empty())
                .collect();
            let distinct: BTreeSet<&String> = every.iter().copied().collect();
            if distinct.len() == every.len()
                && minted.iter().all(|ilk| ilk_free(ilk))
                && every.iter().all(|ilk| **ilk != grouping.id)
            {
                return Ok((deployment_ids, grouping, nodes));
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
        if inner.busy.contains(&grouping_key)
            || live
                .iter()
                .any(|record| record.state == DeploymentState::Deploying)
        {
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

    /// The nodes of `record` a later deployment of its grouping holds now, each with that
    /// deployment, out of `leaving` (FINDINGS A-393): a connection's that did not connect, whose
    /// IO's name and ILK the order sent again took back. A removal of the first leaves them to
    /// the second, and a read shows their status under the second alone.
    pub fn nodes_taken_over(
        &self,
        record: &DeploymentRecord,
        leaving: &[String],
    ) -> BTreeMap<String, String> {
        taken_over(&lock(&self.inner).records, record, leaving)
    }

    /// A deployment's steps as its journal's last run shows them: when each started, how long it
    /// took, and how it ended.
    pub fn progress(&self, deployment_id: &str) -> Value {
        json!(self.last_run_steps(deployment_id))
    }

    fn last_run_steps(&self, deployment_id: &str) -> Vec<Value> {
        let journal = self.store.read_journal(deployment_id);
        // A run that continues another (a read again after a WF's compile) is part of its try.
        let start = journal
            .iter()
            .rposition(|entry| entry["event"] == "run" && entry["continues"] != json!(true))
            .unwrap_or(0);
        journal[start..]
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
            .collect()
    }

    /// A deployment's progress, and an ED's birth's whole for its founding deployment: its
    /// connections' steps among its own, in the order they ended, each naming its deployment.
    pub fn progress_of(&self, record: &DeploymentRecord) -> Value {
        if record.connections.is_empty() {
            return self.progress(&record.deployment_id);
        }
        let mut steps: Vec<Value> = std::iter::once(&record.deployment_id)
            .chain(record.connections.iter())
            .flat_map(|id| {
                self.last_run_steps(id).into_iter().map(move |mut step| {
                    step["deployment_id"] = json!(id);
                    step
                })
            })
            .collect();
        steps.sort_by_key(|step| step["at_ms"].as_u64().unwrap_or(0));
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
        let shown = shown_nodes(&lock(&self.inner).records, &record);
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
        }
        view["progress"] = self.progress_of(&record);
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
            ],
            "cd_list",
        )?;
        let tenant = match scoped_tenant(&caller, text_field(&fields, "tenant_id")?) {
            Ok(tenant) => tenant,
            // Another tenant than the one claimed lists nothing.
            Err(_) => return Ok(json!({"status": "ok", "deployments": [], "count": 0})),
        };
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
        let shown: Vec<BTreeSet<String>> = {
            let inner = lock(&self.inner);
            records
                .iter()
                .map(|record| shown_nodes(&inner.records, record))
                .collect()
        };
        let nodes: BTreeSet<(String, String)> = records
            .iter()
            .zip(&shown)
            .flat_map(|(record, names)| {
                names.iter().map(|name| (record.hive.clone(), name.clone()))
            })
            .collect();
        let statuses = self.node_statuses(nodes.into_iter().collect()).await;
        let deployments: Vec<Value> = records
            .iter()
            .zip(&shown)
            .map(|(record, names)| {
                let mut view = summary_view(record);
                Self::with_statuses(&mut view, &statuses, names);
                view
            })
            .collect();
        let mut answer =
            json!({"status": "ok", "count": deployments.len(), "deployments": deployments});
        if more {
            if let Some(last) = records.last() {
                answer["next_cursor"] = json!(last.deployment_id);
            }
        }
        Ok(answer)
    }

    /// The published packages the caller's tenant is offered (stage 3 §4): system and catalog ones
    /// to every tenant, a custom one to its tenant; by kind; with a grouping (an ED), only the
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
                PackageKind::parse(&kind, true).ok_or_else(|| {
                    error_answer(
                        INVALID_REQUEST,
                        "kind is one of executive, capability, infrastructure and connection",
                    )
                })
            })
            .transpose()?;
        let inner = lock(&self.inner);
        let ed = match text_field(&fields, "grouping_id")? {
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
        let mut by_id: BTreeMap<String, Vec<&CatalogEntry>> = BTreeMap::new();
        for ((id, _), entry) in &inner.catalog {
            let Some(offer) = entry.offered() else {
                continue;
            };
            let package = &entry.parsed.package;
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
                by_id.entry(id.clone()).or_default().push(entry);
            }
        }
        let sources: Vec<Value> = by_id
            .into_iter()
            .map(|(id, mut versions)| {
                versions.sort_by(|a, b| {
                    compare_versions(&b.parsed.package.version, &a.parsed.package.version)
                });
                let newest = &versions[0].parsed.package;
                let offer = versions[0].offered();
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
                    "origin": offer.map(|offer| offer.origin.as_str()),
                    "offered_to": offer.map(|offer| offer.offered_to_value(newest.kind)),
                    "deploys_into": newest.deploys_into(),
                    "title": newest.title,
                    "description": newest.description,
                    "founds": newest.founds.is_some(),
                    "newest": newest.version,
                    "blanks": catalog_blanks(newest),
                    "versions": versions.iter().map(|entry| {
                        let mut version = json!({
                            "version": entry.parsed.package.version,
                            "hash": entry.parsed.hash,
                            "blanks": catalog_blanks(&entry.parsed.package),
                            "parts": catalog_parts(&entry.parsed.package),
                            "deployments": in_use(&entry.parsed.package.version),
                        });
                        with_connection_sheet(&mut version, &entry.parsed.package);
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

    // --- cd_publish, cd_unpublish (stage 3 §3) -------------------------------------------------

    /// A publish's caller: Archi or the operator, through SY.admin; never a tenant's claim.
    fn publisher(caller: &Caller) -> Result<(), Value> {
        match caller.tenant_id {
            Some(_) => Err(error_answer(
                INVALID_REQUEST,
                "a package is published by Archi or the operator, never for a claimed tenant",
            )),
            None => Ok(()),
        }
    }

    /// Takes a released package: checks it, keeps its copy (written once), and offers it. The same
    /// version again is `already`; the same version with another content, `PACKAGE_CHANGED`. A
    /// copy kept before stage 3 (kind `ed`, no offer) takes the offer of the publish of its
    /// content, its bytes and the hash its deployments pin unchanged.
    /// Whether a new `version` of the package `id` would be among the versions SY.deploy keeps: the
    /// `SOURCE_VERSIONS_KEPT` newest, and those a deployment that holds something runs.
    fn would_keep(&self, id: &str, version: &str) -> bool {
        let inner = lock(&self.inner);
        let mut versions: Vec<String> = inner
            .catalog
            .keys()
            .filter(|(of, _)| of == id)
            .map(|(_, kept)| kept.clone())
            .collect();
        versions.push(version.to_string());
        let used: BTreeSet<String> = inner
            .records
            .values()
            .filter(|record| record.holds() && record.source.id == id)
            .map(|record| record.source.version.clone())
            .collect();
        versions_kept(&versions, &used, SOURCE_VERSIONS_KEPT).contains(version)
    }

    fn cd_publish(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["package"], "cd_publish")?;
        Self::publisher(&caller)?;
        let package = match fields.get("package") {
            Some(package @ Value::Object(_)) => package,
            _ => {
                return Err(error_answer(
                    INVALID_REQUEST,
                    "package is required, the package's JSON object",
                ))
            }
        };
        let size = serde_json::to_vec(package)
            .map(|bytes| bytes.len())
            .unwrap_or(usize::MAX);
        if size > PACKAGE_MAX_BYTES {
            return Err(error_answer(
                PACKAGE_TOO_LARGE,
                format!("the package is {size} bytes: a package is at most {PACKAGE_MAX_BYTES}"),
            ));
        }
        let parsed = parse_package_value(package, Reading::Publish)
            .map_err(|why| error_answer(PACKAGE_INVALID, why))?;
        let id = parsed.package.id.clone();
        let version = parsed.package.version.clone();
        let changed = || {
            error_answer(
                PACKAGE_CHANGED,
                format!(
                    "SY.deploy keeps {id} version {version} with another content: a change is a new version"
                ),
            )
        };
        let existing = lock(&self.inner)
            .catalog
            .get(&(id.clone(), version.clone()))
            .map(|entry| entry.parsed.clone());
        if existing.is_none() && !self.would_keep(&id, &version) {
            return Err(error_answer(
                VERSION_TOO_OLD,
                format!(
                    "SY.deploy keeps the {SOURCE_VERSIONS_KEPT} newest versions of {id} and those deployed: {version} is older than all of them and would not be kept; publish a newer version"
                ),
            ));
        }
        let (kept, hash) = match existing {
            Some(copy) if copy.hash == parsed.hash => ("already", copy.hash),
            Some(copy)
                if copy.package.offer.is_none() && copy.content_hash == parsed.content_hash =>
            {
                ("already", copy.hash)
            }
            Some(_) => return Err(changed()),
            None => match self
                .store
                .keep_source_copy(&id, &version, &parsed.canonical)
            {
                Ok(true) => ("new", parsed.hash.clone()),
                Ok(false) => ("already", parsed.hash.clone()),
                Err(_) => return Err(changed()),
            },
        };
        let offer = parsed
            .package
            .offer
            .clone()
            .ok_or_else(|| error_answer(PACKAGE_INVALID, "a package names its offer"))?;
        let publication = Publication {
            published: true,
            offer,
            by: caller.by.clone(),
            at_ms: self.world.now_ms(),
        };
        self.store
            .save_publication(&id, &version, &publication.to_value(parsed.package.kind))
            .map_err(|err| error_answer(BUSY, err))?;
        self.refresh_catalog()
            .map_err(|err| error_answer(BUSY, err))?;
        tracing::info!(package = %id, version = %version, kept, by = %caller.by, "a package was published");
        Ok(json!({
            "status": "ok",
            "kept": kept,
            "id": id,
            "version": version,
            "hash": hash,
        }))
    }

    /// Withdraws a version: it is no longer offered; the deployments that run it keep it.
    fn cd_unpublish(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["id", "version"], "cd_unpublish")?;
        Self::publisher(&caller)?;
        let id = text_field(&fields, "id")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "id is required"))?;
        let version = text_field(&fields, "version")?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "version is required"))?;
        let (entry, deployments) = {
            let inner = lock(&self.inner);
            let entry = inner
                .catalog
                .get(&(id.clone(), version.clone()))
                .cloned()
                .ok_or_else(|| {
                    error_answer(SOURCE_NOT_FOUND, "SY.deploy keeps no such package version")
                })?;
            let deployments = inner
                .records
                .values()
                .filter(|record| {
                    record.holds() && record.source.id == id && record.source.version == version
                })
                .count();
            (entry, deployments)
        };
        if let Some(mut publication) = entry.publication {
            if publication.published {
                publication.published = false;
                publication.by = caller.by.clone();
                publication.at_ms = self.world.now_ms();
                self.store
                    .save_publication(
                        &id,
                        &version,
                        &publication.to_value(entry.parsed.package.kind),
                    )
                    .map_err(|err| error_answer(BUSY, err))?;
                self.refresh_catalog()
                    .map_err(|err| error_answer(BUSY, err))?;
                tracing::info!(package = %id, version = %version, by = %caller.by, deployments, "a package was withdrawn");
            }
        }
        Ok(json!({
            "status": "ok",
            "id": id,
            "version": version,
            "published": false,
            "deployments": deployments,
        }))
    }

    async fn cd_tree(&self, payload: Value) -> Answer {
        let (caller, fields) = split_order(payload)?;
        only_fields(&fields, &["tenant_id"], "cd_tree")?;
        let tenant = scoped_tenant(&caller, text_field(&fields, "tenant_id")?)?
            .ok_or_else(|| error_answer(INVALID_REQUEST, "tenant_id is required"))?;
        let ilks = self.world.identity().map_err(|err| {
            error_answer(BUSY, format!("the identity SHM cannot be read now: {err}"))
        })?;
        let records: Vec<DeploymentRecord> = lock(&self.inner).records.values().cloned().collect();
        let mut tree = assemble_tree(&tenant, &ilks, &records, |ilk_id, hash16| {
            self.world.person_document(ilk_id, hash16)
        });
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
        tree["status"] = json!("ok");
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

/// The nodes of `record` a later deployment of its grouping holds (`holds`), out of `leaving`,
/// each with that deployment: a node of a deployment that holds nothing whose name and ILK the
/// later one took back (a connection that did not connect, sent again, FINDINGS A-393; a removed
/// one, A-373). Two deployments that hold their names share none; the later is the one that took
/// them back, so the earlier's removal under way (`removing`, which holds) leaves the later's
/// alone.
fn taken_over(
    records: &BTreeMap<String, DeploymentRecord>,
    record: &DeploymentRecord,
    leaving: &[String],
) -> BTreeMap<String, String> {
    let names: BTreeSet<&str> = record
        .nodes
        .iter()
        .map(|node| node.node_name.as_str())
        .collect();
    let mut taken = BTreeMap::new();
    for other in records.values().filter(|other| {
        other.deployment_id != record.deployment_id
            && other.grouping_key() == record.grouping_key()
            && other.created_at_ms > record.created_at_ms
            && other.holds()
            && !leaving.contains(&other.deployment_id)
    }) {
        for node in &other.nodes {
            if names.contains(node.node_name.as_str()) {
                taken.insert(node.node_name.clone(), other.deployment_id.clone());
            }
        }
    }
    taken
}

/// The nodes whose status a deployment's view shows: none of a removed one, and none another
/// deployment took back from it (`taken_over`), whose status that deployment's view shows.
fn shown_nodes(
    records: &BTreeMap<String, DeploymentRecord>,
    record: &DeploymentRecord,
) -> BTreeSet<String> {
    if record.state == DeploymentState::Removed {
        return BTreeSet::new();
    }
    let taken = taken_over(records, record, &[]);
    record
        .nodes
        .iter()
        .map(|node| node.node_name.clone())
        .filter(|name| !taken.contains_key(name))
        .collect()
}

/// The WhatsApp numbers a deployment holds: its blanks' of its package's number type, or, for a
/// package the catalog no longer holds, any `phone_number_id` among its blanks.
fn record_numbers(
    record: &DeploymentRecord,
    catalog: &BTreeMap<(String, String), CatalogEntry>,
) -> Vec<String> {
    match catalog.get(&(record.source.id.clone(), record.source.version.clone())) {
        Some(entry) => whatsapp_numbers(&entry.parsed.package, &record.blanks),
        None => record
            .blanks
            .as_object()
            .into_iter()
            .flat_map(|blanks| blanks.values())
            .filter_map(|blank| blank.get("phone_number_id"))
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
    }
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

/// A deployment's part of the answer to a write that is taken.
pub fn accepted_view(record: &DeploymentRecord) -> Value {
    json!({
        "status": "ok",
        "accepted": true,
        "deployment_id": record.deployment_id,
        "grouping": record.grouping,
        "source": record.source,
        "state": record.state.as_str(),
    })
}
