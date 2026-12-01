//! The control plane: the config's life (boot, `CONFIG_GET`, `CONFIG_SET`), the channel's instance,
//! and the node's status (docs/io/io-skeleton-v1.md §4, rows 3 and 4).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use fluxbee_sdk::control_rules::{MSG_PING, MSG_STATUS};
use fluxbee_sdk::managed_control_plane::{
    bootstrap_managed_control_plane_with_root, build_node_status_response_payload,
    persist_effective_config_private_with_root, ContractError, ControlPlaneErrorInfo,
    ManagedControlPlaneState, ManagedNodeConfigContract, ManagedNodeLifecycleState,
};
use fluxbee_sdk::node_config::{
    parse_node_config_request, NodeConfigControlRequest, NODE_CONFIG_APPLY_MODE_REPLACE,
};
use fluxbee_sdk::protocol::{Message, MSG_CONFIG_GET, MSG_CONFIG_SET, MSG_NODE_STATUS_GET};
use fluxbee_sdk::{vault_failure_is_transport, VaultClient, VaultError};
use serde_json::{json, Map, Value};
use tokio::task::JoinHandle;

use crate::channel::Channel;
use crate::config::{Config, Secret};
use crate::contract::{Contract, Reach};
use crate::listen::{listen_pair, Connection, Handoff, Request};
use crate::message::NotTaken;
use crate::settings::Settings;

/// The control verbs an IO node runs.
pub(crate) const CONTROL_VERBS: [&str; 5] = [
    MSG_CONFIG_GET,
    MSG_CONFIG_SET,
    MSG_NODE_STATUS_GET,
    MSG_PING,
    MSG_STATUS,
];
/// How long a credential's read waits for SY.vault.
const VAULT_TIMEOUT: Duration = Duration::from_secs(5);
/// The first wait before `listen`, or a channel's start, is tried again; also the least time between
/// two starts.
pub(crate) const BACKOFF_MIN: Duration = Duration::from_secs(5);
/// The longest wait between two tries.
pub(crate) const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// How many arrivals and calls wait between a channel and the skeleton.
const LISTEN_QUEUE: usize = 64;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An error a `CONFIG_SET`'s answer or the status names.
pub(crate) fn problem(code: &str, message: impl Into<String>) -> ControlPlaneErrorInfo {
    ControlPlaneErrorInfo {
        code: code.to_string(),
        message: message.into(),
    }
}

/// Reads a credential from SY.vault.
#[async_trait]
pub(crate) trait CredentialReader: Send + Sync {
    async fn read(&self, key: &str, resource_type: &str) -> Result<Secret, ControlPlaneErrorInfo>;
}

/// The credential reader of a node with its own ILK: SY.vault, asked as the node.
pub(crate) struct VaultReader {
    pub client: VaultClient,
}

#[async_trait]
impl CredentialReader for VaultReader {
    async fn read(&self, key: &str, resource_type: &str) -> Result<Secret, ControlPlaneErrorInfo> {
        match self.client.get(key, VAULT_TIMEOUT).await {
            Ok(answer) => {
                if let Some(found) = answer
                    .metadata
                    .as_ref()
                    .and_then(|metadata| metadata.resource_type.as_deref())
                {
                    if found != resource_type {
                        return Err(problem(
                            "missing_secret",
                            format!(
                                "the secret '{key}' is of type '{found}', not '{resource_type}'"
                            ),
                        ));
                    }
                }
                match answer.value {
                    Some(Value::Object(value)) => Ok(Secret::new(value)),
                    _ => Err(problem(
                        "missing_secret",
                        format!("the secret '{key}' holds no object"),
                    )),
                }
            }
            Err(VaultError::Service { code, message }) if code == "KEY_NOT_FOUND" => Err(problem(
                "missing_secret",
                format!("SY.vault has no secret '{key}': {message}"),
            )),
            Err(error) if vault_failure_is_transport(&error) => {
                Err(problem("vault_unavailable", error.to_string()))
            }
            Err(error) => Err(problem("missing_secret", error.to_string())),
        }
    }
}

/// The credential reader of a node without its own ILK: SY.vault would not know it.
pub(crate) struct NoIdentity;

#[async_trait]
impl CredentialReader for NoIdentity {
    async fn read(
        &self,
        _key: &str,
        _resource_type: &str,
    ) -> Result<Secret, ControlPlaneErrorInfo> {
        Err(problem(
            "managed_identity_missing",
            "the node has no ILK of its own to ask SY.vault with",
        ))
    }
}

/// What a channel's `listen` is doing, as the status reads it.
#[derive(Debug, Default)]
pub(crate) struct ListenHealth {
    pub running: bool,
    pub last_error: Option<String>,
}

/// A started channel: its instance, the tasks that run its `listen`, and the skeleton's ends.
pub(crate) struct Running<C> {
    // The send worker reads it (stage 1, part 5).
    #[allow(dead_code)]
    pub instance: Arc<C>,
    pub requests: tokio::sync::mpsc::Sender<Request>,
    pub connection: tokio::sync::watch::Receiver<Connection>,
    pub health: Arc<Mutex<ListenHealth>>,
    tasks: Vec<JoinHandle<()>>,
}

impl<C> Drop for Running<C> {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// The channel, started or not, with the task that tries again to start it at boot.
pub(crate) struct Slot<C> {
    pub running: Option<Running<C>>,
    /// Why it is not running, while it is not.
    pub stopped: ControlPlaneErrorInfo,
    pub retry: Option<JoinHandle<()>>,
}

impl<C> Slot<C> {
    fn new() -> Self {
        Self {
            running: None,
            stopped: problem("unconfigured", "the node has no config yet"),
            retry: None,
        }
    }

    fn cancel_retry(&mut self) {
        if let Some(retry) = self.retry.take() {
            retry.abort();
        }
    }
}

/// The contract the SDK's boot checks a config on disk with: the channel's contract and `check`.
struct BootContract<C> {
    contract: Contract,
    kind: &'static str,
    _channel: std::marker::PhantomData<fn() -> C>,
}

impl<C: Channel> ManagedNodeConfigContract for BootContract<C> {
    fn node_family(&self) -> &'static str {
        "IO"
    }

    fn node_kind(&self) -> &'static str {
        self.kind
    }

    fn required_fields(&self) -> &'static [&'static str] {
        &[]
    }

    fn validate_and_materialize(&self, candidate: &Value) -> Result<Value, ContractError> {
        check_candidate::<C>(&self.contract, candidate)
            .map_err(|error| ContractError::InvalidConfig(error.message))?;
        Ok(candidate.clone())
    }
}

/// A config's checks before its credentials are read: the contract's, then the channel's own.
fn check_candidate<C: Channel>(
    contract: &Contract,
    candidate: &Value,
) -> Result<(), ControlPlaneErrorInfo> {
    contract
        .check_config(candidate)
        .map_err(|error| problem(error.code, error.message))?;
    C::check(&Config::new(
        channel_part(contract, candidate),
        BTreeMap::new(),
    ))
    .map_err(|error| problem("invalid_config", format!("{error:#}")))
}

/// The channel's part of a config: the object under its key.
fn channel_part(contract: &Contract, config: &Value) -> Map<String, Value> {
    config
        .get(contract.key())
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// A config as `CONFIG_GET` shows it: each credential's vault key hidden.
fn redacted(contract: &Contract, config: &Value) -> Value {
    let mut shown = config.clone();
    if let Some(part) = shown.get_mut(contract.key()).and_then(Value::as_object_mut) {
        for credential in contract.credentials() {
            if let Some(reference) = part
                .get_mut(&credential.name)
                .and_then(Value::as_object_mut)
            {
                if reference.contains_key("key") {
                    reference.insert("key".to_string(), json!("***"));
                }
            }
        }
    }
    shown
}

/// The contract as `CONFIG_GET` shows it, for Archi and Cloud.
pub(crate) fn contract_payload(contract: &Contract) -> Value {
    let fields: Vec<Value> = contract
        .fields()
        .iter()
        .map(|field| json!({"name": field.name, "type": field.kind.as_str(), "required": field.required}))
        .collect();
    let credentials: Vec<Value> = contract
        .credentials()
        .iter()
        .map(|credential| json!({"name": credential.name, "resource_type": credential.resource_type}))
        .collect();
    let reach = match contract.reach() {
        Reach::DialsOut => json!({"kind": "dials_out"}),
        Reach::CalledIn { family } => json!({"kind": "called_in", "family": family}),
    };
    json!({
        "node_family": "IO",
        "channel": contract.channel(),
        "config_key": contract.key(),
        "fields": fields,
        "credentials": credentials,
        "reach": reach,
        "skeleton_keys": {
            "io.dst_node": "text",
            "io.person_ilk": "ilk",
            "io.frontdesk.enabled": "flag",
            "identity.timeout_ms": "number"
        }
    })
}

/// The node's control plane.
pub(crate) struct Control<C> {
    pub settings: Settings,
    pub contract: Contract,
    credentials: Arc<dyn CredentialReader>,
    plane: Mutex<ManagedControlPlaneState>,
    pub slot: Mutex<Slot<C>>,
    /// One `CONFIG_SET` at a time.
    apply: tokio::sync::Mutex<()>,
}

impl<C: Channel> Control<C> {
    /// The control plane at boot: the config on disk, checked by the contract. Without its own ILK
    /// or tenant the node runs `FAILED_CONFIG`.
    pub fn boot(
        settings: Settings,
        contract: Contract,
        credentials: Arc<dyn CredentialReader>,
    ) -> Self {
        let plane = if settings.ilk.is_none() || settings.tenant.is_none() {
            failed(problem(
                "managed_identity_missing",
                "the orchestrator set no ILK or tenant for the node",
            ))
        } else {
            let boot = BootContract::<C> {
                contract: contract.clone(),
                kind: Box::leak(format!("IO.{}", contract.channel()).into_boxed_str()),
                _channel: std::marker::PhantomData,
            };
            bootstrap_managed_control_plane_with_root(
                &settings.node_name,
                &boot,
                &settings.nodes_root,
            )
            .unwrap_or_else(|error| failed(problem("config_bootstrap_failed", error.to_string())))
        };
        Self {
            settings,
            contract,
            credentials,
            plane: Mutex::new(plane),
            slot: Mutex::new(Slot::new()),
            apply: tokio::sync::Mutex::new(()),
        }
    }

    pub fn state(&self) -> ManagedControlPlaneState {
        lock(&self.plane).clone()
    }

    /// Reads the credentials a config names.
    async fn read_credentials(
        &self,
        config: &Value,
    ) -> Result<BTreeMap<String, Secret>, ControlPlaneErrorInfo> {
        let part = channel_part(&self.contract, config);
        let mut secrets = BTreeMap::new();
        for credential in self.contract.credentials() {
            let key = part
                .get(&credential.name)
                .and_then(|reference| reference.get("key"))
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    problem(
                        "invalid_config",
                        format!(
                            "'{}.{}' names no vault key",
                            self.contract.key(),
                            credential.name
                        ),
                    )
                })?;
            let secret = self
                .credentials
                .read(key, &credential.resource_type)
                .await?;
            secrets.insert(credential.name.clone(), secret);
        }
        Ok(secrets)
    }

    /// A new instance of the channel for `config`: its credentials read, then `start`.
    async fn start_instance(&self, config: &Value) -> Result<C, ControlPlaneErrorInfo> {
        let secrets = self.read_credentials(config).await?;
        let config = Config::new(channel_part(&self.contract, config), secrets);
        C::start(&config)
            .await
            .map_err(|error| problem("channel_start_failed", format!("{error:#}")))
    }

    /// Runs `instance`: its `listen`, started again after it returns, with a backoff.
    fn run_instance(&self, instance: C) -> Running<C> {
        let instance = Arc::new(instance);
        let (listen, mut ends) = listen_pair(LISTEN_QUEUE);
        let health = Arc::new(Mutex::new(ListenHealth::default()));
        let node = self.settings.node_name.clone();
        let supervisor = {
            let instance = Arc::clone(&instance);
            let health = Arc::clone(&health);
            tokio::spawn(async move {
                let mut backoff = BACKOFF_MIN;
                loop {
                    let started = tokio::time::Instant::now();
                    lock(&health).running = true;
                    let outcome = instance.listen(listen.clone()).await;
                    let error = match outcome {
                        Ok(()) => "listen returned".to_string(),
                        Err(error) => format!("{error:#}"),
                    };
                    {
                        let mut health = lock(&health);
                        health.running = false;
                        health.last_error = Some(error.clone());
                    }
                    if started.elapsed() > BACKOFF_MAX {
                        backoff = BACKOFF_MIN;
                    }
                    tracing::warn!(node_name = %node, error = %error, wait_s = backoff.as_secs(), "listen ended; it starts again");
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(BACKOFF_MAX);
                }
            })
        };
        // Arrivals are taken by the next part of stage 1; until then each is not taken.
        let arrivals = tokio::spawn(async move {
            while let Some(Handoff { answer, .. }) = ends.arrivals.recv().await {
                let _ = answer.send(Err(NotTaken::new("not_built")));
            }
        });
        Running {
            instance,
            requests: ends.requests,
            connection: ends.connection,
            health,
            tasks: vec![supervisor, arrivals],
        }
    }

    /// The channel's start at boot, for a config on disk the contract took: tried again with a
    /// backoff while it fails for a reason that can pass (SY.vault unreachable, `start` failing). A
    /// credential SY.vault does not hold waits for a new config.
    pub fn start_at_boot(self: &Arc<Self>) {
        let state = self.state();
        let Some(config) = state
            .effective_config
            .filter(|_| state.current_state == ManagedNodeLifecycleState::Configured)
        else {
            let mut slot = lock(&self.slot);
            slot.stopped = state
                .last_error
                .unwrap_or_else(|| problem("unconfigured", "the node has no config yet"));
            return;
        };
        let control = Arc::clone(self);
        let retry = tokio::spawn(async move {
            let mut backoff = BACKOFF_MIN;
            loop {
                match control.start_instance(&config).await {
                    Ok(instance) => {
                        let running = control.run_instance(instance);
                        let mut slot = lock(&control.slot);
                        slot.running = Some(running);
                        slot.retry = None;
                        return;
                    }
                    Err(error) => {
                        let gives_up = error.code == "missing_secret";
                        tracing::warn!(node_name = %control.settings.node_name, code = %error.code,
                            error = %error.message, "the channel did not start");
                        lock(&control.slot).stopped = error;
                        if gives_up {
                            return;
                        }
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(BACKOFF_MAX);
            }
        });
        lock(&self.slot).retry = Some(retry);
    }

    /// Stops the channel: its `listen` and its tries.
    pub fn stop(&self) {
        let mut slot = lock(&self.slot);
        slot.cancel_retry();
        slot.running = None;
    }

    /// Whether the channel runs, and why not when it does not.
    pub fn channel_problem(&self) -> Option<ControlPlaneErrorInfo> {
        let state = self.state();
        if state.current_state != ManagedNodeLifecycleState::Configured {
            return Some(
                state
                    .last_error
                    .unwrap_or_else(|| problem("not_configured", "the node has no config yet")),
            );
        }
        let slot = lock(&self.slot);
        let Some(running) = slot.running.as_ref() else {
            return Some(slot.stopped.clone());
        };
        let health = lock(&running.health);
        if !health.running {
            return Some(problem(
                "listen_failed",
                health.last_error.clone().unwrap_or_default(),
            ));
        }
        if self.contract.reports_connection() {
            let connection = running.connection.borrow().clone();
            if !connection.is_connected() {
                let detail = connection.to_status()["detail"]
                    .as_str()
                    .unwrap_or("the channel is not connected")
                    .to_string();
                return Some(problem(connection.state(), detail));
            }
        }
        None
    }

    /// `NODE_STATUS_GET`'s answer: the SDK's payload for the config's state, `DEGRADED` with the reason
    /// while the channel does not run, and the connection of a channel that dials out.
    pub fn status_payload(&self) -> Value {
        let state = self.state();
        let mut payload =
            build_node_status_response_payload(state.current_state, state.last_error.as_ref());
        if state.current_state == ManagedNodeLifecycleState::Configured {
            if let Some(problem) = self.channel_problem() {
                payload["health_state"] = json!("DEGRADED");
                payload["last_error"] = json!(problem);
            }
        }
        if self.contract.reports_connection() {
            let slot = lock(&self.slot);
            if let Some(running) = slot.running.as_ref() {
                payload["extensions"]["connection"] = running.connection.borrow().to_status();
            }
        }
        payload
    }

    /// `PING`'s answer.
    pub fn ping_payload(&self) -> Value {
        json!({
            "ok": true,
            "node_name": self.settings.node_name,
            "state": self.state().current_state.as_str(),
        })
    }

    /// `STATUS`'s answer: the config's state and versions, and the status.
    pub fn status_response_payload(&self) -> Value {
        let state = self.state();
        json!({
            "ok": true,
            "node_name": self.settings.node_name,
            "state": state.current_state.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "last_error": state.last_error,
            "status": self.status_payload(),
        })
    }

    /// `CONFIG_GET`'s answer.
    pub fn config_get_payload(&self) -> Value {
        let state = self.state();
        json!({
            "ok": true,
            "node_name": self.settings.node_name,
            "state": state.current_state.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "error": state.last_error,
            "effective_config": state.effective_config.as_ref().map(|config| redacted(&self.contract, config)),
            "contract": contract_payload(&self.contract),
        })
    }

    fn refusal(&self, error: ControlPlaneErrorInfo) -> Value {
        let state = self.state();
        json!({
            "ok": false,
            "node_name": self.settings.node_name,
            "state": state.current_state.as_str(),
            "schema_version": state.schema_version,
            "config_version": state.config_version,
            "error": error,
            "effective_config": state.effective_config.as_ref().map(|config| redacted(&self.contract, config)),
            "contract": contract_payload(&self.contract),
        })
    }

    /// `CONFIG_SET`, in order: the request's shape and version; the contract's checks and the
    /// channel's; its credentials; a new instance; the file; then the swap. The first step that fails
    /// refuses the config, and the running one stays.
    pub async fn config_set(&self, msg: &Message) -> Value {
        let _one_at_a_time = self.apply.lock().await;
        match self.try_config_set(msg).await {
            Ok(payload) => payload,
            Err(error) => {
                tracing::warn!(node_name = %self.settings.node_name, code = %error.code,
                    error = %error.message, "CONFIG_SET refused; the running config stays");
                self.refusal(error)
            }
        }
    }

    async fn try_config_set(&self, msg: &Message) -> Result<Value, ControlPlaneErrorInfo> {
        let set = match parse_node_config_request(msg) {
            Ok(NodeConfigControlRequest::Set(set)) => set,
            Ok(_) => return Err(problem("invalid_config", "the message is not a CONFIG_SET")),
            Err(error) => return Err(problem("invalid_config", error.to_string())),
        };
        let own = &self.settings.node_name;
        let local = own.split('@').next().unwrap_or(own);
        if set.node_name != *own && set.node_name != local {
            return Err(problem(
                "invalid_config",
                format!("the CONFIG_SET is for '{}', not '{own}'", set.node_name),
            ));
        }
        if set.apply_mode != NODE_CONFIG_APPLY_MODE_REPLACE {
            return Err(problem(
                "invalid_config",
                format!("apply_mode must be '{NODE_CONFIG_APPLY_MODE_REPLACE}'"),
            ));
        }
        if set.schema_version < 1 {
            return Err(problem(
                "invalid_config",
                "schema_version must be 1 or more",
            ));
        }
        let current = self.state();
        if set.config_version <= current.config_version {
            return Err(problem(
                "stale_config_version",
                format!(
                    "config_version {} does not advance on {}",
                    set.config_version, current.config_version
                ),
            ));
        }
        if self.settings.ilk.is_none() || self.settings.tenant.is_none() {
            return Err(problem(
                "managed_identity_missing",
                "the orchestrator set no ILK or tenant for the node",
            ));
        }
        let mut candidate = set.config.clone();
        let Some(object) = candidate.as_object_mut() else {
            return Err(problem("invalid_config", "the config must be an object"));
        };
        if let Some(tenant) = self.settings.tenant.as_ref() {
            object.entry("tenant_id").or_insert_with(|| json!(tenant));
        }
        check_candidate::<C>(&self.contract, &candidate)?;
        let instance = self.start_instance(&candidate).await?;
        persist_effective_config_private_with_root(
            own,
            set.config_version,
            &candidate,
            &self.settings.nodes_root,
        )
        .map_err(|error| problem("config_persist_error", error.to_string()))?;
        let running = self.run_instance(instance);
        {
            let mut slot = lock(&self.slot);
            slot.cancel_retry();
            slot.running = Some(running);
        }
        *lock(&self.plane) = ManagedControlPlaneState {
            current_state: ManagedNodeLifecycleState::Configured,
            schema_version: set.schema_version,
            config_version: set.config_version,
            effective_config: Some(candidate),
            last_error: None,
        };
        tracing::info!(node_name = %own, config_version = set.config_version, "CONFIG_SET applied");
        Ok(self.config_get_payload())
    }
}

fn failed(error: ControlPlaneErrorInfo) -> ManagedControlPlaneState {
    ManagedControlPlaneState {
        current_state: ManagedNodeLifecycleState::FailedConfig,
        schema_version: 1,
        config_version: 0,
        effective_config: None,
        last_error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::Kind;
    use crate::listen::Listen;
    use crate::message::{Outbound, Sent};
    use fluxbee_sdk::protocol::{Destination, Meta, Routing, SYSTEM_KIND};

    /// A channel whose `start` fails for a room named "broken".
    struct Fake {
        room: String,
    }

    #[async_trait]
    impl Channel for Fake {
        fn contract() -> Contract {
            Contract::new("fake", "fake")
                .field("room", Kind::Text)
                .secret("auth", "fake")
        }
        async fn start(config: &Config) -> anyhow::Result<Self> {
            let room = config.text("room")?.to_string();
            config.secret("auth")?.text("token")?;
            anyhow::ensure!(room != "broken", "the room is broken");
            Ok(Fake { room })
        }
        fn address(&self) -> String {
            self.room.clone()
        }
        async fn listen(&self, io: Listen) -> anyhow::Result<()> {
            io.connection(Connection::Connected);
            std::future::pending::<()>().await;
            Ok(())
        }
        async fn send(&self, _out: Outbound) -> Sent {
            Sent::Done(None)
        }
    }

    struct Vault(BTreeMap<String, Value>);

    #[async_trait]
    impl CredentialReader for Vault {
        async fn read(
            &self,
            key: &str,
            _resource_type: &str,
        ) -> Result<Secret, ControlPlaneErrorInfo> {
            match self.0.get(key) {
                Some(Value::Object(value)) => Ok(Secret::new(value.clone())),
                _ => Err(problem("missing_secret", format!("no secret '{key}'"))),
            }
        }
    }

    fn control(label: &str) -> Control<Fake> {
        let root = std::env::temp_dir().join(format!("io-skeleton-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let settings = Settings {
            node_name: "IO.fake.main@motherbee".to_string(),
            ilk: Some("ilk:00000000-0000-0000-0000-000000000001".to_string()),
            tenant: Some("tnt:1".to_string()),
            router_socket: root.join("routers"),
            uuid_dir: root.join("uuid"),
            config_dir: root.join("etc"),
            nodes_root: root,
            version: "0.0.0".to_string(),
        };
        let mut secrets = BTreeMap::new();
        secrets.insert("fake-token".to_string(), json!({"token": "t-1"}));
        Control::boot(settings, Fake::contract(), Arc::new(Vault(secrets)))
    }

    fn config_set(version: u64, room: &str, key: &str) -> Message {
        Message {
            routing: Routing {
                src: "uuid-admin".to_string(),
                src_l2_name: Some("SY.admin@motherbee".to_string()),
                dst: Destination::Unicast("IO.fake.main@motherbee".to_string()),
                ttl: 16,
                trace_id: format!("trace-{version}"),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_CONFIG_SET.to_string()),
                ..Meta::default()
            },
            payload: json!({
                "node_name": "IO.fake.main@motherbee",
                "schema_version": 1,
                "config_version": version,
                "apply_mode": "replace",
                "config": {"fake": {"room": room, "auth": {"type": "vault_ref", "resource_type": "fake", "key": key}}}
            }),
        }
    }

    #[tokio::test]
    async fn a_node_without_config_is_unconfigured_and_degraded() {
        let control = control("unconfigured");
        assert_eq!(
            control.state().current_state,
            ManagedNodeLifecycleState::Unconfigured
        );
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert!(control.channel_problem().is_some());
    }

    #[tokio::test]
    async fn a_refused_config_leaves_the_running_one() {
        let control = control("refused");
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(applied["effective_config"]["fake"]["auth"]["key"], "***");
        assert_eq!(applied["effective_config"]["tenant_id"], "tnt:1");
        tokio::task::yield_now().await;
        assert_eq!(control.status_payload()["health_state"], "HEALTHY");

        for (message, code) in [
            (config_set(2, "other", "fake-token"), "stale_config_version"),
            (config_set(3, " ", "fake-token"), "invalid_config"),
            (config_set(4, "other", "missing-token"), "missing_secret"),
            (
                config_set(5, "broken", "fake-token"),
                "channel_start_failed",
            ),
        ] {
            let refused = control.config_set(&message).await;
            assert_eq!(refused["ok"], false, "{refused}");
            assert_eq!(refused["error"]["code"], code, "{refused}");
            let state = control.state();
            assert_eq!(state.config_version, 2);
            assert_eq!(
                state.effective_config.as_ref().unwrap()["fake"]["room"],
                "general"
            );
            let slot = lock(&control.slot);
            assert_eq!(slot.running.as_ref().unwrap().instance.room, "general");
        }

        let changed = control
            .config_set(&config_set(6, "sales", "fake-token"))
            .await;
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(
            lock(&control.slot).running.as_ref().unwrap().instance.room,
            "sales"
        );
    }

    #[test]
    fn the_contract_payload_says_what_archi_and_cloud_read() {
        let payload = contract_payload(&Fake::contract());
        assert_eq!(payload["node_family"], "IO");
        assert_eq!(payload["channel"], "fake");
        assert_eq!(
            payload["fields"][0],
            json!({"name": "room", "type": "text", "required": true})
        );
        assert_eq!(payload["credentials"][0]["resource_type"], "fake");
        assert_eq!(payload["reach"]["kind"], "dials_out");
    }
}
