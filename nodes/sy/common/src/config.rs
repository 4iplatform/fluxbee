//! An SY service's own configuration (docs/io-to-sy-v1.md §2, decision 4), as the SY nodes that
//! have one keep theirs (SY.architect's `architect_node_dir`, `src/bin/sy_architect.rs`):
//!
//! - **taken only by CONFIG_GET and CONFIG_SET from `SY.admin@motherbee`** (`CONFIG_AUTHORITY`), by
//!   the router-stamped caller: nothing without the admin, and Archi reaches it through it;
//! - **kept in the node's own directory**, `<NODES_ROOT>/SY/<node>/config.json` (`node_dir`): its
//!   versions and the config its contract materialized;
//! - **without that file, the contract's defaults.**
//!
//! Each node brings its contract (`ConfigContract`: `cloud_config`, `blob_config`, `web_config`);
//! this module holds the store (`ConfigStore`) and the two answers (`ConfigStore::get_answer`,
//! `ConfigStore::set_answer`).
//!
//! The lifecycle, the SDK's `ManagedNodeLifecycleState`, says whether the node can do its work on
//! the config in use, and NODE_STATUS_GET's health follows it (`ConfigState::status_payload`):
//! - **CONFIGURED**, HEALTHY: the config in use covers its work;
//! - **UNCONFIGURED**, DEGRADED: a config is in use, and the node still misses something to do its
//!   work, with the reason (`ConfigContract::missing`: SY.cloud trusts no edge);
//! - **FAILED_CONFIG**, DEGRADED: the file holds a config the contract refuses, or none it can
//!   read, with the reason; no config is in use until a CONFIG_SET the contract takes.

use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use fluxbee_sdk::managed_control_plane::{
    build_node_status_response_payload, ControlPlaneErrorInfo, ManagedNodeLifecycleState,
};
use fluxbee_sdk::node_config::{
    parse_node_config_request, NodeConfigControlError, NodeConfigControlRequest,
    NodeConfigSetPayload, NODE_CONFIG_APPLY_MODE_REPLACE,
};
use fluxbee_sdk::protocol::{Message, MSG_CONFIG_GET, MSG_CONFIG_SET, SYSTEM_KIND};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The root of the nodes' directories: an SY node keeps its own in `<root>/SY/<node>` (`node_dir`).
pub const NODES_ROOT: &str = "/var/lib/fluxbee/nodes";

/// The one sender of CONFIG_GET and CONFIG_SET, as the router stamps it: SY.admin on the
/// motherbee.
pub const CONFIG_AUTHORITY: &str = "SY.admin@motherbee";

/// The code of a config a contract refuses.
pub const INVALID_CONFIG: &str = "invalid_config";

/// The schema of a config with no CONFIG_SET behind it: the contract's defaults.
const DEFAULT_SCHEMA_VERSION: u32 = 1;

/// An SY node's own directory: `<nodes_root>/SY/<node>`, where its `config.json` lies.
pub fn node_dir(nodes_root: &Path, node_name: &str) -> PathBuf {
    nodes_root.join("SY").join(node_name)
}

/// A node's configuration contract: what its config may hold, and what it still misses on one.
pub trait ConfigContract: Send + Sync {
    /// The node's kind, `SY.<x>`.
    fn node_kind(&self) -> &'static str;

    /// The fields an operator may set, for CONFIG_GET's contract.
    fn optional_fields(&self) -> &'static [&'static str];

    /// What CONFIG_GET says of the contract.
    fn notes(&self) -> &'static [&'static str];

    /// The config a candidate gives, its defaults applied, or why the contract refuses it.
    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, InvalidConfig>;

    /// What the node still misses to do its work on `effective`, a config the contract took: it
    /// stays UNCONFIGURED with this reason. `None` when the config covers its work.
    fn missing(&self, _effective: &Value) -> Option<ControlPlaneErrorInfo> {
        None
    }
}

/// A config a contract refuses, and why.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("invalid_config: {0}")]
pub struct InvalidConfig(pub String);

impl InvalidConfig {
    pub fn code(&self) -> &'static str {
        INVALID_CONFIG
    }
}

/// The config a node runs on.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigState {
    pub lifecycle: ManagedNodeLifecycleState,
    pub schema_version: u32,
    pub config_version: u64,
    /// The config in use, as the contract materialized it; none while FAILED_CONFIG.
    pub effective: Option<Value>,
    /// Why the node is not CONFIGURED.
    pub last_error: Option<ControlPlaneErrorInfo>,
}

impl ConfigState {
    /// The state a config leaves, from what the contract made of it: FAILED_CONFIG when it refused
    /// it; UNCONFIGURED when the node still misses something on it (`ConfigContract::missing`);
    /// CONFIGURED otherwise.
    fn of(
        contract: &dyn ConfigContract,
        schema_version: u32,
        config_version: u64,
        materialized: Result<Value, InvalidConfig>,
    ) -> Self {
        match materialized {
            Ok(effective) => {
                let missing = contract.missing(&effective);
                Self {
                    lifecycle: if missing.is_some() {
                        ManagedNodeLifecycleState::Unconfigured
                    } else {
                        ManagedNodeLifecycleState::Configured
                    },
                    schema_version,
                    config_version,
                    effective: Some(effective),
                    last_error: missing,
                }
            }
            Err(refused) => Self::failed(
                schema_version,
                config_version,
                refused.code(),
                refused.to_string(),
            ),
        }
    }

    fn failed(schema_version: u32, config_version: u64, code: &str, message: String) -> Self {
        Self {
            lifecycle: ManagedNodeLifecycleState::FailedConfig,
            schema_version,
            config_version,
            effective: None,
            last_error: Some(error(code, message)),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.lifecycle == ManagedNodeLifecycleState::Configured
    }

    /// NODE_STATUS_GET's payload (the SDK's): HEALTHY while CONFIGURED; otherwise DEGRADED, never
    /// ERROR, with the reason as `last_error`.
    pub fn status_payload(&self) -> Value {
        build_node_status_response_payload(self.lifecycle, self.last_error.as_ref())
    }
}

/// The node's `config.json`, as the store writes it.
#[derive(Debug, Serialize, Deserialize)]
struct ConfigFile {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    config_version: u64,
    #[serde(default = "empty_config")]
    config: Value,
}

fn default_schema_version() -> u32 {
    DEFAULT_SCHEMA_VERSION
}

fn empty_config() -> Value {
    json!({})
}

/// What a CONFIG_GET or CONFIG_SET the store took asks of the node (`ConfigStore::take`).
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigCommand {
    /// A CONFIG_GET: the node answers it with `ConfigStore::get_answer`.
    Get,
    /// A CONFIG_SET, persisted and now in use: the config before and after it, for the node to
    /// apply what changed and answer with `ConfigStore::set_answer`.
    Set {
        before: ConfigState,
        after: ConfigState,
    },
    /// Not taken: the answer, `ok: false` with why; nothing changed.
    Refused(Value),
}

/// A request the store takes.
enum ConfigRequest {
    Get,
    Set(NodeConfigSetPayload),
}

/// An SY node's config: its file, its contract and the state in use.
pub struct ConfigStore {
    node_name: String,
    path: PathBuf,
    contract: Box<dyn ConfigContract>,
    state: RwLock<ConfigState>,
}

impl ConfigStore {
    /// The config of `node_name` at start, from its `config.json` under `nodes_root`: the file's,
    /// through `contract`; with no file, the contract's defaults. A file that cannot be read, or
    /// is no config file, is FAILED_CONFIG with why.
    pub fn open(
        node_name: &str,
        nodes_root: &Path,
        contract: impl ConfigContract + 'static,
    ) -> Self {
        let path = node_dir(nodes_root, node_name).join("config.json");
        let state = load(&path, &contract);
        Self {
            node_name: node_name.to_string(),
            path,
            contract: Box::new(contract),
            state: RwLock::new(state),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The config in use now.
    pub fn state(&self) -> ConfigState {
        self.state
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// A CONFIG_GET or CONFIG_SET (`is_config_request`) taken: only from `CONFIG_AUTHORITY`,
    /// addressed to this node, well formed. A CONFIG_SET is taken only above the `config_version`
    /// in use and with a config the contract takes; then it is persisted and put in use at once.
    pub fn take(&self, message: &Message) -> ConfigCommand {
        let trace_id = message.routing.trace_id.as_str();
        let request = match self.request(message) {
            Ok(request) => request,
            Err(refusal) => {
                tracing::warn!(
                    trace_id,
                    node_name = %self.node_name,
                    caller = ?message.routing.src_l2_name,
                    command = ?message.meta.msg,
                    error_code = %refusal.code,
                    error_detail = %refusal.message,
                    "CONFIG_GET/CONFIG_SET refused"
                );
                return ConfigCommand::Refused(self.refusal(&self.state(), &refusal));
            }
        };
        match request {
            ConfigRequest::Get => {
                let state = self.state();
                tracing::info!(
                    trace_id,
                    node_name = %self.node_name,
                    lifecycle_state = state.lifecycle.as_str(),
                    schema_version = state.schema_version,
                    config_version = state.config_version,
                    "CONFIG_GET served"
                );
                ConfigCommand::Get
            }
            ConfigRequest::Set(set) => {
                let mut state = self.state.write().unwrap_or_else(PoisonError::into_inner);
                match self.apply(&state, &set) {
                    Ok(after) => {
                        let before = std::mem::replace(&mut *state, after.clone());
                        ConfigCommand::Set { before, after }
                    }
                    Err(refusal) => ConfigCommand::Refused(self.refusal(&state, &refusal)),
                }
            }
        }
    }

    /// CONFIG_GET's answer: `ok` only while the node can do its work on its config (CONFIGURED),
    /// otherwise the reason its status gives as `error`. SY.admin turns a CONFIG_GET that is not
    /// `ok` into its error (`error_code`, `error_detail`).
    pub fn get_answer(&self, state: &ConfigState) -> Value {
        json!({
            "ok": state.is_configured(),
            "node_name": self.node_name,
            "state": state.lifecycle.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "effective_config": state.effective,
            "contract": {
                "node_family": "SY",
                "node_kind": self.contract.node_kind(),
                "supports": [MSG_CONFIG_GET, MSG_CONFIG_SET],
                "required_fields": [],
                "optional_fields": self.contract.optional_fields(),
                "notes": self.contract.notes(),
            },
            "error": state.last_error,
        })
    }

    /// CONFIG_SET's answer, once applied: `ok`, since the config is persisted and in use, with
    /// what the node applied of it at once (`hot_applied`); and, when that config leaves the node
    /// unable to work, the reason as `error`, the one its status gives. SY.admin's
    /// `node_control_config_set` answers an `ok` with its 200, and gives this `error` as
    /// `node_error`.
    pub fn set_answer(&self, state: &ConfigState, hot_applied: &[String]) -> Value {
        tracing::info!(
            node_name = %self.node_name,
            lifecycle_state = state.lifecycle.as_str(),
            schema_version = state.schema_version,
            config_version = state.config_version,
            hot_applied = %render_list(hot_applied),
            "CONFIG_SET applied"
        );
        json!({
            "ok": true,
            "node_name": self.node_name,
            "state": state.lifecycle.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "effective_config": state.effective,
            "apply": {
                "mode": "hot_reload",
                "hot_applied": hot_applied,
                "reinit_performed": [],
                "restart_required": [],
            },
            "error": state.last_error,
        })
    }

    /// The answer to a request not taken: `ok: false`, the state in use, and why.
    fn refusal(&self, state: &ConfigState, refusal: &ControlPlaneErrorInfo) -> Value {
        json!({
            "ok": false,
            "node_name": self.node_name,
            "state": state.lifecycle.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "effective_config": Value::Null,
            "error": refusal,
        })
    }

    fn request(&self, message: &Message) -> Result<ConfigRequest, ControlPlaneErrorInfo> {
        if message.routing.src_l2_name.as_deref().map(str::trim) != Some(CONFIG_AUTHORITY) {
            return Err(error(
                "unauthorized",
                format!("CONFIG_GET and CONFIG_SET are taken only from {CONFIG_AUTHORITY}"),
            ));
        }
        let parsed = parse_node_config_request(message).map_err(|err| {
            let detail = match err {
                NodeConfigControlError::InvalidRequest(detail)
                | NodeConfigControlError::InvalidMessage(detail) => detail,
                NodeConfigControlError::Json(err) => err.to_string(),
            };
            error("invalid_envelope", format!("invalid envelope: {detail}"))
        })?;
        match parsed {
            NodeConfigControlRequest::Get(get) => {
                self.check_target(&get.node_name)?;
                Ok(ConfigRequest::Get)
            }
            NodeConfigControlRequest::Set(set) => {
                self.check_target(&set.node_name)?;
                if set.schema_version == 0 {
                    return Err(error(
                        INVALID_CONFIG,
                        "invalid schema_version: must be >= 1",
                    ));
                }
                if set.apply_mode != NODE_CONFIG_APPLY_MODE_REPLACE {
                    return Err(error(
                        "unsupported_apply_mode",
                        format!(
                            "unsupported apply_mode '{}' (only '{NODE_CONFIG_APPLY_MODE_REPLACE}' \
                             is supported)",
                            set.apply_mode
                        ),
                    ));
                }
                if !set.config.is_object() {
                    return Err(error(
                        INVALID_CONFIG,
                        "invalid payload.config: expected object",
                    ));
                }
                Ok(ConfigRequest::Set(set))
            }
        }
    }

    /// The request's `node_name` names this node: its full name, or its name without the hive.
    fn check_target(&self, requested: &str) -> Result<(), ControlPlaneErrorInfo> {
        let requested = requested.trim();
        if requested.is_empty() {
            return Err(error(INVALID_CONFIG, "missing node_name"));
        }
        let local = |name: &str| name.split('@').next().unwrap_or(name).to_string();
        if requested == self.node_name || local(requested) == local(&self.node_name) {
            return Ok(());
        }
        Err(error(
            INVALID_CONFIG,
            format!(
                "node_name mismatch (expected '{}', got '{requested}')",
                self.node_name
            ),
        ))
    }

    /// The state a CONFIG_SET leaves, once persisted.
    fn apply(
        &self,
        current: &ConfigState,
        set: &NodeConfigSetPayload,
    ) -> Result<ConfigState, ControlPlaneErrorInfo> {
        if set.config_version <= current.config_version {
            tracing::warn!(
                node_name = %self.node_name,
                incoming_config_version = set.config_version,
                current_config_version = current.config_version,
                "CONFIG_SET rejected: stale config_version"
            );
            return Err(error(
                "stale_config_version",
                format!(
                    "config_version {} must be greater than current {}",
                    set.config_version, current.config_version
                ),
            ));
        }
        let effective = self
            .contract
            .validate_and_materialize(&set.config)
            .map_err(|refused| error(refused.code(), refused.to_string()))?;
        let file = ConfigFile {
            schema_version: set.schema_version,
            config_version: set.config_version,
            config: effective.clone(),
        };
        if let Err(err) = persist(&self.path, &file) {
            tracing::error!(
                node_name = %self.node_name,
                schema_version = set.schema_version,
                config_version = set.config_version,
                path = %self.path.display(),
                error_detail = %err,
                "CONFIG_SET failed: the config cannot be persisted"
            );
            return Err(error("config_persist_error", err));
        }
        Ok(ConfigState::of(
            self.contract.as_ref(),
            set.schema_version,
            set.config_version,
            Ok(effective),
        ))
    }
}

/// Whether `message` is a CONFIG_GET or CONFIG_SET, in any letter case: one the store refuses is
/// answered, never taken for another message.
pub fn is_config_request(message: &Message) -> bool {
    message.meta.msg_type.eq_ignore_ascii_case(SYSTEM_KIND)
        && message.meta.msg.as_deref().is_some_and(|command| {
            command.eq_ignore_ascii_case(MSG_CONFIG_GET)
                || command.eq_ignore_ascii_case(MSG_CONFIG_SET)
        })
}

/// The config in `path` at start (`ConfigStore::open`).
fn load(path: &Path, contract: &dyn ConfigContract) -> ConfigState {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return ConfigState::of(
                contract,
                DEFAULT_SCHEMA_VERSION,
                0,
                contract.validate_and_materialize(&empty_config()),
            );
        }
        Err(err) => {
            return ConfigState::failed(
                DEFAULT_SCHEMA_VERSION,
                0,
                "config_bootstrap_failed",
                format!("cannot read {}: {err}", path.display()),
            );
        }
    };
    let file: ConfigFile = match serde_json::from_slice(&raw) {
        Ok(file) => file,
        Err(err) => {
            return ConfigState::failed(
                DEFAULT_SCHEMA_VERSION,
                0,
                INVALID_CONFIG,
                format!("{} is not a config file: {err}", path.display()),
            );
        }
    };
    if !file.config.is_object() {
        return ConfigState::failed(
            file.schema_version,
            file.config_version,
            INVALID_CONFIG,
            format!("the config in {} is not an object", path.display()),
        );
    }
    ConfigState::of(
        contract,
        file.schema_version,
        file.config_version,
        contract.validate_and_materialize(&file.config),
    )
}

/// Writes `file` to `path`, whole or not at all: a write cut short never leaves a config the next
/// start cannot read.
fn persist(path: &Path, file: &ConfigFile) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
    let body = serde_json::to_vec_pretty(file).map_err(|err| err.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body).map_err(|err| format!("cannot write {}: {err}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}: {err}", path.display())
    })
}

fn error(code: &str, message: impl Into<String>) -> ControlPlaneErrorInfo {
    ControlPlaneErrorInfo {
        code: code.to_string(),
        message: message.into(),
    }
}

fn render_list(entries: &[String]) -> String {
    if entries.is_empty() {
        return "-".to_string();
    }
    entries.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::node_config::{
        build_node_config_get_message, build_node_config_set_message, NodeConfigEnvelopeOptions,
        NodeConfigGetPayload,
    };
    use fluxbee_sdk::protocol::PRIMARY_HIVE_ID;

    const NODE: &str = "SY.fake@motherbee";

    /// A contract with two optional fields, `io.limit`, a positive integer, and `io.peer`, which
    /// the node misses to do its work.
    struct FakeContract;

    impl ConfigContract for FakeContract {
        fn node_kind(&self) -> &'static str {
            "SY.fake"
        }

        fn optional_fields(&self) -> &'static [&'static str] {
            &["config.io.limit", "config.io.peer"]
        }

        fn notes(&self) -> &'static [&'static str] {
            &["a contract for the tests"]
        }

        fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, InvalidConfig> {
            let io = candidate.get("io").cloned().unwrap_or_else(|| json!({}));
            if let Some(limit) = io.get("limit") {
                if limit.as_u64().is_none_or(|limit| limit == 0) {
                    return Err(InvalidConfig("io.limit must be > 0".to_string()));
                }
            }
            Ok(json!({ "io": io }))
        }

        fn missing(&self, effective: &Value) -> Option<ControlPlaneErrorInfo> {
            effective
                .pointer("/io/peer")
                .is_none()
                .then(|| error("missing_peer", "the fake node names no peer"))
        }
    }

    /// A fresh nodes root of the test's own under the system's temp dir.
    fn nodes_root(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sy-common-config-{label}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).expect("a nodes root");
        dir
    }

    fn write_file(root: &Path, raw: &str) {
        let dir = node_dir(root, NODE);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), raw).unwrap();
    }

    fn open(root: &Path) -> ConfigStore {
        ConfigStore::open(NODE, root, FakeContract)
    }

    fn get_from(caller: Option<&str>, node_name: &str) -> Message {
        let mut message = build_node_config_get_message(
            "uuid-of-the-caller",
            NODE,
            &NodeConfigGetPayload {
                node_name: node_name.to_string(),
                ..Default::default()
            },
            &NodeConfigEnvelopeOptions::default(),
            "trace-get",
        )
        .expect("a CONFIG_GET");
        message.routing.src_l2_name = caller.map(ToString::to_string);
        message
    }

    fn set_from(caller: Option<&str>, set: NodeConfigSetPayload) -> Message {
        let mut message = build_node_config_set_message(
            "uuid-of-the-caller",
            NODE,
            &set,
            &NodeConfigEnvelopeOptions::default(),
            "trace-set",
        )
        .expect("a CONFIG_SET");
        message.routing.src_l2_name = caller.map(ToString::to_string);
        message
    }

    fn set(config_version: u64, config: Value) -> NodeConfigSetPayload {
        NodeConfigSetPayload {
            node_name: NODE.to_string(),
            config_version,
            config,
            ..NodeConfigSetPayload::default()
        }
    }

    fn refusal_code(command: &ConfigCommand) -> String {
        match command {
            ConfigCommand::Refused(answer) => {
                assert_eq!(answer["ok"], false);
                assert_eq!(answer["effective_config"], Value::Null);
                answer["error"]["code"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            }
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn the_authority_is_sy_admin_on_the_motherbee() {
        assert_eq!(CONFIG_AUTHORITY, format!("SY.admin@{PRIMARY_HIVE_ID}"));
        assert_eq!(
            node_dir(Path::new(NODES_ROOT), NODE),
            Path::new("/var/lib/fluxbee/nodes/SY/SY.fake@motherbee")
        );
    }

    /// With no file, the contract's defaults, at config_version 0; what the node misses on them
    /// leaves it UNCONFIGURED with the reason, DEGRADED.
    #[test]
    fn no_file_is_the_contracts_defaults() {
        let root = nodes_root("defaults");
        let state = open(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::Unconfigured);
        assert_eq!(state.effective, Some(json!({"io": {}})));
        assert_eq!((state.schema_version, state.config_version), (1, 0));
        assert_eq!(
            state.last_error.as_ref().map(|error| error.code.as_str()),
            Some("missing_peer")
        );
        let status = state.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["lifecycle_state"], "UNCONFIGURED");
        assert_eq!(status["last_error"]["code"], "missing_peer");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The file is read through the contract: a config it takes, CONFIGURED; one it refuses, or a
    /// file that is no config file, FAILED_CONFIG with no config in use, keeping the version read.
    #[test]
    fn the_file_is_read_through_the_contract() {
        let root = nodes_root("file");
        write_file(
            &root,
            r#"{"schema_version": 1, "config_version": 4, "config": {"io": {"peer": "x", "limit": 9}}}"#,
        );
        let state = open(&root).state();
        assert!(state.is_configured());
        assert_eq!(state.config_version, 4);
        assert_eq!(
            state.effective,
            Some(json!({"io": {"peer": "x", "limit": 9}}))
        );
        assert_eq!(state.last_error, None);
        assert_eq!(state.status_payload()["health_state"], "HEALTHY");

        write_file(
            &root,
            r#"{"schema_version": 1, "config_version": 5, "config": {"io": {"limit": 0}}}"#,
        );
        let state = open(&root).state();
        assert_eq!(state.lifecycle, ManagedNodeLifecycleState::FailedConfig);
        assert_eq!(
            state.config_version, 5,
            "kept, so CONFIG_SET stays monotonic"
        );
        assert_eq!(state.effective, None);
        let refused = state.last_error.expect("why");
        assert_eq!(refused.code, INVALID_CONFIG);
        assert!(refused.message.contains("io.limit"), "{}", refused.message);

        for broken in [
            "not json",
            r#"{"config": "x"}"#,
            r#"{"config_version": "x"}"#,
        ] {
            write_file(&root, broken);
            let state = open(&root).state();
            assert_eq!(
                state.lifecycle,
                ManagedNodeLifecycleState::FailedConfig,
                "{broken}"
            );
            assert_eq!(state.effective, None, "{broken}");
            assert_eq!(
                state.last_error.map(|error| error.code),
                Some(INVALID_CONFIG.to_string()),
                "{broken}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Only SY.admin@motherbee's CONFIG_GET and CONFIG_SET are taken, addressed to the node by its
    /// name, with or without the hive; anyone else's is refused, changing nothing.
    #[test]
    fn only_sy_admin_at_the_motherbee_configures() {
        let root = nodes_root("authority");
        let store = open(&root);
        assert_eq!(
            store.take(&get_from(Some(CONFIG_AUTHORITY), NODE)),
            ConfigCommand::Get
        );
        assert_eq!(
            store.take(&get_from(Some(" SY.admin@motherbee "), "SY.fake")),
            ConfigCommand::Get
        );
        for caller in [
            Some("SY.admin@worker1"),
            Some("SY.orchestrator@motherbee"),
            Some("SY.architect@motherbee"),
            Some("SY.cloud@motherbee"),
            Some(""),
            None,
        ] {
            assert_eq!(
                refusal_code(&store.take(&get_from(caller, NODE))),
                "unauthorized",
                "{caller:?}"
            );
            let peer = set(1, json!({"io": {"peer": "x"}}));
            assert_eq!(
                refusal_code(&store.take(&set_from(caller, peer))),
                "unauthorized",
                "{caller:?}"
            );
        }
        assert_eq!(store.state().config_version, 0, "nothing changed");
        assert!(!store.path().exists(), "nothing written");

        assert_eq!(
            refusal_code(&store.take(&get_from(Some(CONFIG_AUTHORITY), "SY.other@motherbee"))),
            INVALID_CONFIG
        );
        assert_eq!(
            refusal_code(&store.take(&get_from(Some(CONFIG_AUTHORITY), " "))),
            INVALID_CONFIG
        );
        let _ = std::fs::remove_dir_all(root);
    }

    /// A CONFIG_SET is taken only above the version in use, with a config the contract takes, in
    /// the shape SY.admin sends; then it is persisted and in use at once. A refused one changes
    /// nothing and says why.
    #[test]
    fn a_config_set_is_checked_persisted_and_put_in_use() {
        let root = nodes_root("set");
        let store = open(&root);
        let admin = Some(CONFIG_AUTHORITY);

        let refused =
            |payload: NodeConfigSetPayload| refusal_code(&store.take(&set_from(admin, payload)));
        assert_eq!(
            refused(set(0, json!({"io": {"peer": "x"}}))),
            "stale_config_version"
        );
        assert_eq!(refused(set(1, json!({"io": {"limit": 0}}))), INVALID_CONFIG);
        assert_eq!(refused(set(1, json!("x"))), INVALID_CONFIG);
        assert_eq!(
            refused(NodeConfigSetPayload {
                schema_version: 0,
                ..set(1, json!({}))
            }),
            INVALID_CONFIG
        );
        assert_eq!(
            refused(NodeConfigSetPayload {
                apply_mode: "merge_patch".to_string(),
                ..set(1, json!({}))
            }),
            "unsupported_apply_mode"
        );
        assert_eq!(store.state().config_version, 0);
        assert!(!store.path().exists());

        // Taken without the peer: in use, persisted, and still missing it.
        let ConfigCommand::Set { before, after } = store.take(&set_from(
            admin,
            set(3, json!({"io": {"limit": 7}, "x": 1})),
        )) else {
            panic!("taken");
        };
        assert_eq!(before.config_version, 0);
        assert_eq!(after.lifecycle, ManagedNodeLifecycleState::Unconfigured);
        assert_eq!(after.effective, Some(json!({"io": {"limit": 7}})));
        assert_eq!(store.state(), after);
        let answer = store.set_answer(&after, &[]);
        assert_eq!(answer["ok"], true, "persisted and in use");
        assert_eq!(answer["state"], "UNCONFIGURED");
        assert_eq!(answer["config_version"], 3);
        assert_eq!(answer["error"]["code"], "missing_peer");
        assert_eq!(answer["apply"]["mode"], "hot_reload");

        let persisted: Value =
            serde_json::from_slice(&std::fs::read(store.path()).unwrap()).unwrap();
        assert_eq!(
            persisted,
            json!({"schema_version": 1, "config_version": 3, "config": {"io": {"limit": 7}}})
        );

        // With the peer: CONFIGURED, and the next start reads what it left.
        let ConfigCommand::Set { after, .. } = store.take(&set_from(
            admin,
            set(4, json!({"io": {"limit": 7, "peer": "x"}})),
        )) else {
            panic!("taken");
        };
        assert!(after.is_configured());
        let answer = store.set_answer(&after, &["io.peer".to_string()]);
        assert_eq!(answer["error"], Value::Null);
        assert_eq!(answer["apply"]["hot_applied"], json!(["io.peer"]));
        assert_eq!(open(&root).state(), after);
        assert_eq!(refused(set(4, json!({}))), "stale_config_version");
        let _ = std::fs::remove_dir_all(root);
    }

    /// CONFIG_GET is `ok` only while CONFIGURED; otherwise its `error` is the reason the status
    /// gives. Its contract is the SY family's.
    #[test]
    fn the_config_answer_says_what_the_status_says() {
        let root = nodes_root("get");
        let store = open(&root);
        let state = store.state();
        let answer = store.get_answer(&state);
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["node_name"], NODE);
        assert_eq!(answer["state"], "UNCONFIGURED");
        assert_eq!(answer["effective_config"], json!({"io": {}}));
        assert_eq!(answer["error"], state.status_payload()["last_error"]);
        assert_eq!(
            answer["contract"],
            json!({
                "node_family": "SY", "node_kind": "SY.fake",
                "supports": ["CONFIG_GET", "CONFIG_SET"], "required_fields": [],
                "optional_fields": ["config.io.limit", "config.io.peer"],
                "notes": ["a contract for the tests"],
            })
        );

        let ConfigCommand::Set { after, .. } = store.take(&set_from(
            Some(CONFIG_AUTHORITY),
            set(1, json!({"io": {"peer": "x"}})),
        )) else {
            panic!("taken");
        };
        let answer = store.get_answer(&after);
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["state"], "CONFIGURED");
        assert_eq!(answer["error"], Value::Null);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn config_requests_are_spotted_in_any_case() {
        let mut message = get_from(Some(CONFIG_AUTHORITY), NODE);
        assert!(is_config_request(&message));
        message.meta.msg = Some("config_set".to_string());
        assert!(is_config_request(&message));
        message.meta.msg = Some("NODE_STATUS_GET".to_string());
        assert!(!is_config_request(&message));
        message.meta.msg = Some(MSG_CONFIG_GET.to_string());
        message.meta.msg_type = "user".to_string();
        assert!(!is_config_request(&message));
    }
}
