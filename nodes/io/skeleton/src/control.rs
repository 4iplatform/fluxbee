//! The control plane: the config's life (boot, `CONFIG_GET`, `CONFIG_SET`), the channel's instance,
//! and the node's status (docs/io/io-skeleton-v1.md §4, rows 3 and 4).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fluxbee_sdk::control_rules::{MSG_PING, MSG_STATUS};
use fluxbee_sdk::managed_control_plane::{
    bootstrap_managed_control_plane_with_root, build_node_status_response_payload,
    persist_effective_config_private_with_root, ContractError, ControlPlaneErrorInfo,
    ManagedControlPlaneState, ManagedNodeConfigContract, ManagedNodeLifecycleState,
};
use fluxbee_sdk::managed_node::managed_node_instance_dir_with_root;
use fluxbee_sdk::node_config::{
    parse_node_config_request, NodeConfigControlRequest, NODE_CONFIG_APPLY_MODE_REPLACE,
};
use fluxbee_sdk::protocol::{Message, MSG_CONFIG_GET, MSG_CONFIG_SET, MSG_NODE_STATUS_GET};
use fluxbee_sdk::{vault_gave_no_verdict, VaultClient, VaultError};
use serde_json::{json, Map, Value};
use tokio::task::JoinHandle;

use crate::channel::Channel;
use crate::config::{Config, Secret};
use crate::contract::{Arrives, Contract, Reach};
use crate::door::Door;
use crate::inbound::{silence_seconds, ArrivalSink, Origin};
use crate::listen::{listen_pair, Connection, Handoff, Login, Request};
use crate::message::NotTaken;
use crate::outbound::{may_make_it_send, who_asks, Asker, Refusal};
use crate::settings::Settings;
use crate::tally::{Tally, ARRIVALS, IN_A_ROW, SENDS};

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
                    // A key reserved for this node: its value comes by a put, and SY.vault's
                    // notice of it.
                    None => Err(problem(
                        "missing_secret",
                        format!("the secret '{key}' has no value yet"),
                    )),
                    Some(_) => Err(problem(
                        "missing_secret",
                        format!("the secret '{key}' holds no object"),
                    )),
                }
            }
            Err(VaultError::Service { code, message }) if code == "KEY_NOT_FOUND" => Err(problem(
                "missing_secret",
                format!("SY.vault has no secret '{key}': {message}"),
            )),
            // It did not answer, or it could not say: after a restart of the motherbee, SY.vault
            // knows this node only once SY.identity does (FINDINGS A-465).
            Err(error) if vault_gave_no_verdict(&error) => {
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
    /// The server refused the channel's login: `listen` is not started again until a new instance
    /// (row 5, FINDINGS A-441).
    pub refused_login: bool,
    /// Identity refused the node's channel, with its code: `listen` was stopped, and
    /// is not started again until a new instance (row 10, FINDINGS A-512).
    pub address_refused: Option<String>,
}

/// The status's word for a refused login, after the channel's detail: what tries it again. A new
/// instance does, and one comes with a new credential or with the node's config given again; the
/// same credential saved again starts none (the operator, 2026-12-22, FINDINGS A-538).
pub(crate) const REFUSED_LOGIN_WAITS: &str =
    "not tried again until a new credential comes or its config is given again";

/// The status's word while the channel's server took the login and identity does not hold the
/// node's channel yet (row 10, FINDINGS A-537).
pub(crate) const LOGGED_IN_NOT_WRITTEN: &str =
    "its server took the login; identity has not taken the node's channel yet";

/// The state of a channel whose address identity refused (FINDINGS A-512).
pub(crate) const ADDRESS_REFUSED: &str = "address_refused";

/// A started channel: its instance, the tasks that run its `listen`, and the skeleton's ends.
pub(crate) struct Running<C> {
    pub instance: Arc<C>,
    pub requests: tokio::sync::mpsc::Sender<Request>,
    pub connection: tokio::sync::watch::Receiver<Connection>,
    /// The node's own address in its channel, once the channel knows it.
    pub address: tokio::sync::watch::Receiver<Option<String>>,
    pub health: Arc<Mutex<ListenHealth>>,
    /// Whether the instance writes the node's channel in identity (its task there was started):
    /// its connection then reads `connected` once identity holds that channel (row 10, FINDINGS
    /// A-537).
    pub registers: bool,
    tasks: Vec<tokio::task::AbortHandle>,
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
        // The shape SY.admin reads a door from (`fluxbee_sdk::shared_door::declared_in`).
        Reach::CalledIn { family, door } => {
            json!({"kind": "called_in", "family": family, "door": door})
        }
    };
    let mut skeleton_keys = json!({
        "io.dst_node": "node name (<name>@<hive>)",
        "io.person_ilk": "ilk",
        "identity.timeout_ms": "number"
    });
    if contract.arrives() == Arrives::InPieces {
        skeleton_keys["io.silence_seconds"] = json!("number (5 to 30, 10 by default)");
    }
    let mut payload = json!({
        "node_family": "IO",
        "channel": contract.channel(),
        "config_key": contract.key(),
        "fields": fields,
        "credentials": credentials,
        "reach": reach,
        "arrives": contract.arrives().as_str(),
        "skeleton_keys": skeleton_keys
    });
    // The type of identifier the channel finds its people by, when it declares one.
    if let Some(id_type) = contract.finds_by() {
        payload["finds_by"] = json!(id_type);
    }
    payload
}

/// The node's control plane.
pub(crate) struct Control<C> {
    pub settings: Settings,
    pub contract: Contract,
    credentials: Arc<dyn CredentialReader>,
    plane: Mutex<ManagedControlPlaneState>,
    pub slot: Mutex<Slot<C>>,
    /// The credentials the running instance was started with.
    secrets: Mutex<BTreeMap<String, Secret>>,
    /// Where the running instance's arrivals go.
    sink: Arc<dyn ArrivalSink>,
    /// One change at a time: a `CONFIG_SET`, or a credentials' refresh.
    apply: tokio::sync::Mutex<()>,
    /// How the channel's sends go (FINDINGS A-440).
    sends: Mutex<Tally>,
    /// How the channel's arrivals go (FINDINGS A-442), counted by its `Listen`.
    arrivals: Arc<Mutex<Tally>>,
    /// The channel's shared door as the node knows it, for a channel that is called in (row 11):
    /// whether its ask opened it, and the calls it brought. The node's, not an instance's: the
    /// door is asked for once in a run, whatever the config and the login say.
    door: Option<Arc<Door>>,
}

impl<C: Channel> Control<C> {
    /// The control plane at boot: the config on disk, checked by the contract. Without its own ILK
    /// or tenant the node runs `FAILED_CONFIG`.
    pub fn boot(
        settings: Settings,
        contract: Contract,
        credentials: Arc<dyn CredentialReader>,
        sink: Arc<dyn ArrivalSink>,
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
        let door =
            matches!(contract.reach(), Reach::CalledIn { .. }).then(|| Arc::new(Door::default()));
        Self {
            settings,
            contract,
            credentials,
            plane: Mutex::new(plane),
            slot: Mutex::new(Slot::new()),
            secrets: Mutex::new(BTreeMap::new()),
            sink,
            apply: tokio::sync::Mutex::new(()),
            sends: Mutex::new(Tally::new(&SENDS)),
            arrivals: Arc::new(Mutex::new(Tally::new(&ARRIVALS))),
            door,
        }
    }

    pub fn state(&self) -> ManagedControlPlaneState {
        lock(&self.plane).clone()
    }

    /// The channel's shared door, for a channel that is called in: the skeleton asks for it and
    /// counts its calls here.
    pub fn door(&self) -> Option<Arc<Door>> {
        self.door.clone()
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
    async fn start_instance(
        &self,
        config: &Value,
    ) -> Result<(C, BTreeMap<String, Secret>), ControlPlaneErrorInfo> {
        let secrets = self.read_credentials(config).await?;
        let instance = self.start_with(config, secrets.clone()).await?;
        Ok((instance, secrets))
    }

    /// `start` for `config` with `secrets` already read.
    async fn start_with(
        &self,
        config: &Value,
        secrets: BTreeMap<String, Secret>,
    ) -> Result<C, ControlPlaneErrorInfo> {
        let config = Config::new(channel_part(&self.contract, config), secrets);
        let dir = managed_node_instance_dir_with_root(
            &self.settings.node_name,
            &self.settings.nodes_root,
        )
        .map_err(|error| problem("channel_start_failed", error.to_string()))?;
        C::start(&config, &dir)
            .await
            .map_err(|error| problem("channel_start_failed", format!("{error:#}")))
    }

    /// Runs `instance`, started with `config` and `secrets`, in place of the running one.
    fn install(&self, instance: C, config: &Value, secrets: BTreeMap<String, Secret>) {
        let running = self.run_instance(instance, config);
        let mut slot = lock(&self.slot);
        slot.cancel_retry();
        slot.running = Some(running);
        *lock(&self.secrets) = secrets;
    }

    /// Stops the running instance, for `reason`.
    fn cut(&self, reason: ControlPlaneErrorInfo) {
        let mut slot = lock(&self.slot);
        slot.cancel_retry();
        slot.running = None;
        slot.stopped = reason;
        lock(&self.secrets).clear();
    }

    /// Runs `instance`, started with `config`: its `listen`, started again after it returns, with a
    /// backoff, unless the server refused its login; and its arrivals handed to the inbound.
    fn run_instance(&self, instance: C, config: &Value) -> Running<C> {
        // A new instance is how a fix comes (a new credential or config): the marks clear.
        lock(&self.sends).new_instance();
        lock(&self.arrivals).new_instance();
        // The words of its windows are the node's: this instance reads those of the one before.
        let went = (self.contract.arrives() == Arrives::InPieces).then(|| self.sink.went());
        let (listen, mut ends) = listen_pair(LISTEN_QUEUE, Arc::clone(&self.arrivals), went);
        // An address from the config is known now; another one, once the channel tells it.
        if let Some(address) = instance.address() {
            listen.address(&address);
        }
        let origin = Origin::of(String::new(), config, self.contract.arrives());
        let instance = Arc::new(instance);
        let health = Arc::new(Mutex::new(ListenHealth::default()));
        let node = self.settings.node_name.clone();
        let supervisor = {
            let instance = Arc::clone(&instance);
            let health = Arc::clone(&health);
            let connection = ends.connection.clone();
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
                    let refused_login = matches!(*connection.borrow(), Connection::AuthFailed(_));
                    {
                        let mut health = lock(&health);
                        health.running = false;
                        health.last_error = Some(error.clone());
                        health.refused_login = refused_login;
                    }
                    if refused_login {
                        // A server locks out a login tried again and again (A-441): a new instance
                        // (a new credential, or the node's config given again) tries it.
                        tracing::warn!(node_name = %node, error = %error,
                            "the server refused the channel's login: listen is not started again until a new credential comes or its config is given again");
                        return;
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
        // Its address is written in identity once its channel's server took its login, which
        // proves it (row 10, FINDINGS A-539). A channel that is called in logs in too: its own
        // check of its credential (row 11).
        let login = Login::of(ends.connection.clone());
        let in_identity = self
            .sink
            .start_channel(&origin, ends.address.clone(), login);
        let registers = in_identity.is_some();
        let in_identity_task = in_identity.as_ref().map(JoinHandle::abort_handle);
        let refusal = in_identity.map(|task| self.stop_when_refused(task, &supervisor, &health));
        let sink = Arc::clone(&self.sink);
        let address = ends.address.clone();
        let arrivals = tokio::spawn(async move {
            let mut origin = origin;
            while let Some(Handoff { arrival, answer }) = ends.arrivals.recv().await {
                origin.address = address.borrow().clone().unwrap_or_default();
                let taken = if origin.address.is_empty() {
                    Err(NotTaken::new("no_address"))
                } else {
                    sink.take(arrival, &origin).await
                };
                let _ = answer.send(taken);
            }
        });
        Running {
            instance,
            requests: ends.requests,
            connection: ends.connection,
            address: ends.address,
            health,
            registers,
            tasks: [
                Some(supervisor.abort_handle()),
                Some(arrivals.abort_handle()),
                in_identity_task,
                refusal.map(|refusal| refusal.abort_handle()),
            ]
            .into_iter()
            .flatten()
            .collect(),
        }
    }

    /// Stops `listen` once the instance's task in identity (`in_identity`) ends, which it does
    /// only when identity refuses the node's channel (FINDINGS A-512): a channel given by mistake
    /// to two EDs (one Slack account's token), or to two IOs, is left to the ILK that holds it. As a
    /// refused login (A-441), it is not started again until a new instance: a new credential, or
    /// the node's config given again.
    fn stop_when_refused(
        &self,
        in_identity: JoinHandle<()>,
        listen: &JoinHandle<()>,
        health: &Arc<Mutex<ListenHealth>>,
    ) -> JoinHandle<()> {
        let sink = Arc::clone(&self.sink);
        let listen = listen.abort_handle();
        let health = Arc::clone(health);
        let node = self.settings.node_name.clone();
        tokio::spawn(async move {
            if in_identity.await.is_err() {
                return;
            }
            listen.abort();
            let code = sink
                .address_refused()
                .unwrap_or_else(|| "no code".to_string());
            tracing::warn!(node_name = %node, code = %code,
                "identity refused the node's channel: listen stops until a new credential comes or its config is given again");
            let mut health = lock(&health);
            health.running = false;
            health.address_refused = Some(code);
        })
    }

    /// The channel's start at boot, for a config on disk the contract took.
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
        lock(&self.slot).stopped = problem("channel_starting", "the channel is starting");
        self.start_with_retries(config);
    }

    /// Starts the channel for `config`, tried again with a backoff from 5 to 60 s while it fails for
    /// a reason that can pass: SY.vault does not answer, or `start` fails. A credential SY.vault does
    /// not hold waits for SY.vault's notice of it (`refresh_credentials`).
    fn start_with_retries(self: &Arc<Self>, config: Value) {
        let control = Arc::clone(self);
        let retry = tokio::spawn(async move {
            let mut backoff = BACKOFF_MIN;
            loop {
                match control.start_instance(&config).await {
                    Ok((instance, secrets)) => {
                        let running = control.run_instance(instance, &config);
                        let mut slot = lock(&control.slot);
                        slot.running = Some(running);
                        slot.retry = None;
                        *lock(&control.secrets) = secrets;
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

    /// Whether SY.vault's `VAULT_SECRET_CHANGED` (`payload`) is about a credential of the node: its
    /// key is one the node's config names. SY.vault is one, at the motherbee, and keeps each secret
    /// under its key; its notice carries that key as stored (the operator, 2026-12-01).
    ///
    /// A notice that comes while a config is applied (or the credentials are read) counts too: it
    /// may be for a credential of a config not in force yet, which would otherwise wait for the
    /// 15-minute check (stage 2 §6).
    pub fn concerns(&self, payload: &Value) -> bool {
        let Some(key) = payload.get("key").and_then(Value::as_str) else {
            return false;
        };
        if self.apply.try_lock().is_err() {
            return true;
        }
        let Some(config) = self.state().effective_config else {
            return false;
        };
        let part = channel_part(&self.contract, &config);
        self.contract.credentials().iter().any(|credential| {
            part.get(&credential.name)
                .and_then(|reference| reference.get("key"))
                .and_then(Value::as_str)
                == Some(key)
        })
    }

    /// Reads the credentials again (on SY.vault's notice, after a router reconnect, and every 15
    /// minutes). Answers whether SY.vault said what they are:
    /// - it did not (`vault_unavailable`): the running instance keeps what it has, and the caller
    ///   reads them again soon;
    /// - a credential is gone (or not of its type): the channel is cut, `missing_secret`;
    /// - the same values: nothing, unless the channel does not run, which then starts. A login or
    ///   an address that was refused is not tried again with them, whoever saved them again: "try
    ///   again" is the node's config given again, which is a new instance (the operator,
    ///   2026-12-22, FINDINGS A-538; before, a notice of the same value tried it, and so did every
    ///   start of SY.vault, A-541);
    /// - new values: a new instance with them, in place of the running one. When it does not start,
    ///   the channel is cut and its start tried again (the operator, 2026-12-01).
    pub async fn refresh_credentials(self: &Arc<Self>) -> bool {
        let _one_at_a_time = self.apply.lock().await;
        let state = self.state();
        if state.current_state != ManagedNodeLifecycleState::Configured {
            return true;
        }
        let Some(config) = state.effective_config else {
            return true;
        };
        let node = &self.settings.node_name;
        let secrets = match self.read_credentials(&config).await {
            Ok(secrets) => secrets,
            Err(error) if error.code == "vault_unavailable" => {
                tracing::info!(node_name = %node, error = %error.message,
                    "SY.vault could not say the credentials: the channel keeps what it has, and they are read again");
                return false;
            }
            Err(error) => {
                tracing::warn!(node_name = %node, code = %error.code, error = %error.message,
                    "a credential is gone: the channel is cut");
                self.cut(error);
                return true;
            }
        };
        let running = lock(&self.slot).running.is_some();
        if running && *lock(&self.secrets) == secrets {
            return true;
        }
        match self.start_with(&config, secrets.clone()).await {
            Ok(instance) => {
                tracing::info!(node_name = %node, "the credentials changed: the channel starts again with them");
                self.install(instance, &config, secrets);
            }
            Err(error) => {
                tracing::warn!(node_name = %node, error = %error.message,
                    "the channel did not start with the new credentials: it is cut, and tried again");
                self.cut(error);
                self.start_with_retries(config);
            }
        }
        true
    }

    /// Why `msg`'s sender may not make the channel send, by the config in force (stage 2 §5): `None`
    /// when it may, and while no config is in force, which is answered as `not_configured`. The
    /// rule of a `CONVERSATION_OPEN`, which only the `io.dst_node` asks; a message for the channel
    /// is `who_asks`'s.
    pub fn sender_refusal(&self, msg: &Message) -> Option<Refusal> {
        let config = self.state().effective_config?;
        let dst_node = config.pointer("/io/dst_node").and_then(Value::as_str);
        may_make_it_send(msg, &self.settings.node_name, dst_node).err()
    }

    /// Who asks the channel to send `msg`, a message for it, by the config in force: its
    /// `io.dst_node`, or the frontdesk (`who_asks`,
    /// docs/registration-by-capability-v1.md §5.3). While no config is in force nobody is refused
    /// here, as in `sender_refusal`: the message is answered `not_configured`.
    pub fn who_asks(&self, msg: &Message) -> Result<Asker, Refusal> {
        let Some(config) = self.state().effective_config else {
            return Ok(Asker::DstNode);
        };
        let dst_node = config.pointer("/io/dst_node").and_then(Value::as_str);
        who_asks(msg, &self.settings.node_name, dst_node)
    }

    /// The running instance and its address, when the channel runs, has told its address, and
    /// identity did not refuse it (row 10, FINDINGS A-512).
    pub fn current_instance(&self) -> Option<(Arc<C>, String)> {
        if self.sink.address_refused().is_some() {
            return None;
        }
        let slot = lock(&self.slot);
        let running = slot.running.as_ref()?;
        let address = running.address.borrow().clone()?;
        Some((Arc::clone(&running.instance), address))
    }

    /// Whether the running instance waits after the server refused its login (A-441).
    #[cfg(test)]
    fn login_refused(&self) -> bool {
        lock(&self.slot)
            .running
            .as_ref()
            .is_some_and(|running| lock(&running.health).refused_login)
    }

    /// Whether the running instance's `listen` was stopped for identity's refusal of its channel
    /// (`stop_when_refused`): a moment after the node says `address_refused`.
    #[cfg(test)]
    fn listen_stopped_for_the_refusal(&self) -> bool {
        lock(&self.slot)
            .running
            .as_ref()
            .is_some_and(|running| lock(&running.health).address_refused.is_some())
    }

    /// Whether `running`'s server took its login and identity does not hold the node's channel yet
    /// (row 10, FINDINGS A-537). The node says `connecting` until it does: nothing is taken or sent
    /// before, and identity may still refuse the channel.
    fn awaits_identity(&self, running: &Running<C>) -> bool {
        running.registers && running.connection.borrow().is_connected() && self.sink.ich().is_none()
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
        // Identity refused the node's channel: another ILK holds it, as another ED with the same
        // keys (FINDINGS A-512). Said from the moment identity answered, which is a moment before
        // its `listen` is stopped for it.
        let refused = health
            .address_refused
            .clone()
            .or_else(|| self.sink.address_refused());
        if let Some(code) = refused {
            return Some(address_refused(&code));
        }
        if health.refused_login {
            // It stays so while `listen` waits, never covered by `listen_failed` (A-441).
            let connection = running.connection.borrow().to_status();
            let detail = connection["detail"]
                .as_str()
                .unwrap_or("the server refused the login");
            return Some(problem(
                "auth_failed",
                format!("{detail}: {REFUSED_LOGIN_WAITS}"),
            ));
        }
        if !health.running {
            // While `listen` waits to start again, the server it could not reach or trust is still
            // why: Fluxbee Cloud reads the state here (FINDINGS A-450). Any other end is its own.
            let connection = running.connection.borrow();
            let code = match *connection {
                Connection::Unreachable(_) | Connection::UntrustedCertificate { .. } => {
                    connection.state()
                }
                _ => "listen_failed",
            };
            return Some(problem(code, health.last_error.clone().unwrap_or_default()));
        }
        let connection = running.connection.borrow().clone();
        if !connection.is_connected() {
            let detail = connection.to_status()["detail"]
                .as_str()
                .unwrap_or("the channel is not connected")
                .to_string();
            return Some(problem(connection.state(), detail));
        }
        if running.address.borrow().is_none() {
            return Some(problem(
                "no_address",
                "the channel has not told its address yet: nothing is taken from it and nothing is sent",
            ));
        }
        if self.awaits_identity(running) {
            return Some(problem("connecting", LOGGED_IN_NOT_WRITTEN));
        }
        // A channel that is called in is connected once its door is open too (row 11): until
        // then it says why, with the last refusal's code and words.
        if let Some(waiting) = self.door.as_ref().and_then(|door| door.waiting()) {
            return Some(problem("connecting", waiting));
        }
        None
    }

    /// A send went out (an answer, or a writer's notice).
    pub fn send_went(&self) {
        if lock(&self.sends).ok(Instant::now()) {
            tracing::info!(node_name = %self.settings.node_name, in_a_row = IN_A_ROW,
                "sends go out again: the node is no longer degraded by its sends");
        }
    }

    /// A send failed: the channel's `Failed`, its tries spent, past its time, or its `Later` (it
    /// waits for a fix). `trace_id` is its message's.
    pub fn send_failed(&self, reason: &str, trace_id: &str) {
        if lock(&self.sends).not_ok(Instant::now(), reason, Some(trace_id)) {
            tracing::warn!(node_name = %self.settings.node_name, in_a_row = IN_A_ROW,
                "sends in a row failed: the node reads DEGRADED (sends_failing) until as many go out \
                 in a row or a new instance starts");
        }
    }

    /// `NODE_STATUS_GET`'s answer: the SDK's payload for the config's state; `DEGRADED` with the
    /// reason while the channel does not run or, running, while its sends fail (FINDINGS A-440), its
    /// arrivals are refused (A-442) or something of its own does not work (`Channel::status`); the
    /// channel's connection; the shared door of one that is called in; how its sends and its
    /// arrivals go; and what the
    /// channel says of itself.
    pub fn status_payload(&self) -> Value {
        let state = self.state();
        let mut payload =
            build_node_status_response_payload(state.current_state, state.last_error.as_ref());
        let now = Instant::now();
        let instance = lock(&self.slot)
            .running
            .as_ref()
            .map(|running| Arc::clone(&running.instance));
        let own = instance
            .map(|instance| instance.status())
            .unwrap_or_default();
        if state.current_state == ManagedNodeLifecycleState::Configured {
            let problem = self
                .channel_problem()
                .or_else(|| lock(&self.sends).problem(now))
                .or_else(|| lock(&self.arrivals).problem(now))
                .or_else(|| own.problem.map(|own| problem(&own.code, own.detail)));
            if let Some(problem) = problem {
                payload["health_state"] = json!("DEGRADED");
                payload["last_error"] = json!(problem);
            }
        }
        payload["extensions"]["sends"] = lock(&self.sends).status(now);
        payload["extensions"]["arrivals"] = lock(&self.arrivals).status(now);
        if !own.data.is_empty() {
            payload["extensions"]["channel"] = Value::Object(own.data);
        }
        let connection = {
            let slot = lock(&self.slot);
            if let Some(running) = slot.running.as_ref() {
                let refused = lock(&running.health)
                    .address_refused
                    .clone()
                    .or_else(|| self.sink.address_refused());
                Some(match refused {
                    // Its `listen` is stopped, or about to be: the last state it said goes
                    // with it.
                    Some(code) => json!({
                        "state": ADDRESS_REFUSED,
                        "detail": address_refused(&code).message,
                    }),
                    // `connected` is said once identity holds the node's channel (A-537).
                    None if self.awaits_identity(running) => json!({
                        "state": "connecting",
                        "detail": LOGGED_IN_NOT_WRITTEN,
                    }),
                    None => {
                        let connection = running.connection.borrow().clone();
                        // And, for a channel that is called in, once its door is open (row 11).
                        match self.door.as_ref().and_then(|door| door.waiting()) {
                            Some(waiting) if connection.is_connected() => {
                                json!({"state": "connecting", "detail": waiting})
                            }
                            _ => connection.to_status(),
                        }
                    }
                })
            } else if state.current_state == ManagedNodeLifecycleState::Configured
                && slot.stopped.code == "missing_secret"
            {
                // Waiting for a credential SY.vault does not hold: at boot, after a CONFIG_SET,
                // or after it was deleted (stage 2 §6).
                Some(json!({"state": "waiting_credential", "detail": slot.stopped.message}))
            } else {
                None
            }
        };
        if let Some(mut connection) = connection {
            let waits = matches!(
                connection["state"].as_str(),
                Some("waiting_credential" | "auth_failed" | ADDRESS_REFUSED)
            );
            if waits {
                if let Some(setup) = state
                    .effective_config
                    .as_ref()
                    .and_then(|config| self.setup(config))
                {
                    connection["setup"] = Value::Object(setup);
                }
            }
            payload["extensions"]["connection"] = connection;
        }
        if let Some(door) = self.door.as_ref() {
            payload["extensions"]["door"] = door.status(now);
        }
        if self.contract.arrives() == Arrives::InPieces {
            if let Some(config) = state.effective_config.as_ref() {
                payload["extensions"]["silence_seconds"] = json!(silence_seconds(config));
            }
        }
        if let Some(person) = self.sink.person_status() {
            payload["extensions"]["person_ilk"] = person;
        }
        if let Some(ich) = self.sink.ich() {
            payload["extensions"]["ich"] = json!(ich);
        }
        payload
    }

    /// What a person has to do for the channel to connect (row 5): the channel's `setup` for
    /// `config`'s fields, with the name of the person the IO works for when identity confirms it.
    fn setup(&self, config: &Value) -> Option<Map<String, Value>> {
        let person = config
            .pointer("/io/person_ilk")
            .and_then(Value::as_str)
            .and_then(|person| self.sink.person_name_of(person));
        let fields = Config::new(channel_part(&self.contract, config), BTreeMap::new());
        C::setup(&fields, person.as_deref())
    }

    /// The name of the person the IO works for, once confirmed, for every `Outbound` (FINDINGS
    /// A-444).
    pub fn person_name(&self) -> Option<String> {
        self.sink.person_name()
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

    /// `CONFIG_GET`'s answer. `runtime_version` is the version the node runs, so SY.admin says
    /// which version a channel's door was built from (row 11).
    pub fn config_get_payload(&self) -> Value {
        let state = self.state();
        json!({
            "ok": true,
            "node_name": self.settings.node_name,
            "runtime_version": self.settings.version,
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
        // A credential SY.vault does not hold yet does not refuse the config: it is taken, and the
        // channel waits for SY.vault's notice of the credential, as at boot (stage 2 §6).
        let started = match self.start_instance(&candidate).await {
            Ok(started) => Ok(started),
            Err(error) if error.code == "missing_secret" => Err(error),
            Err(error) => return Err(error),
        };
        persist_effective_config_private_with_root(
            own,
            set.config_version,
            &candidate,
            &self.settings.nodes_root,
        )
        .map_err(|error| problem("config_persist_error", error.to_string()))?;
        match started {
            Ok((instance, secrets)) => self.install(instance, &candidate, secrets),
            Err(waiting) => {
                tracing::info!(node_name = %own, error = %waiting.message,
                    "the config is taken; the channel waits for its credential");
                self.cut(waiting);
            }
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

/// Why the channel does not run once identity refused the node's channel, with identity's `code`:
/// who holds it, for the two codes that say somebody does.
fn address_refused(code: &str) -> ControlPlaneErrorInfo {
    let held = match code {
        "ICH_ID_CONFLICT" => ": another ILK or another node holds the channel",
        "ADDRESS_TAKEN" => ": another ILK holds the channel's address",
        _ => "",
    };
    problem(
        ADDRESS_REFUSED,
        format!(
            "identity refused the node's channel ({code}){held}. The channel takes and sends \
             nothing until a new credential comes or its config is given again"
        ),
    )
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
    use crate::contract::{DoorDeclaration, DoorGreeting, GreetingIn, Kind};
    use crate::conversations::Conversations;
    use crate::listen::{Listen, WentQueue};
    use crate::message::{
        Arrival, ChannelProblem, ChannelStatus, Conversation, NotTaken, Opening, Outbound, Reply,
        Sent, Writer, ADDRESS_MAX_BYTES,
    };
    use crate::open::{find_through, found_is, open_through, person_to, OpenTo, FIND_BY_MAX};
    use crate::outbound::own_route;
    use crate::runtime::{not_running, request_of};
    use fluxbee_sdk::identity::PersonIdentifier;
    use std::path::{Path, PathBuf};

    struct NoInbound;

    #[async_trait]
    impl ArrivalSink for NoInbound {
        async fn take(&self, _arrival: Arrival, _origin: &Origin) -> Result<(), NotTaken> {
            Err(NotTaken::new("no_inbound_in_this_test"))
        }
        fn went(&self) -> Arc<WentQueue> {
            Arc::new(WentQueue::default())
        }
        fn start_channel(
            &self,
            _origin: &Origin,
            _address: tokio::sync::watch::Receiver<Option<String>>,
            _login: Login,
        ) -> Option<tokio::task::JoinHandle<()>> {
            None
        }
        fn person_status(&self) -> Option<Value> {
            None
        }
        fn ich(&self) -> Option<String> {
            None
        }
        fn person_name(&self) -> Option<String> {
            None
        }
        fn address_refused(&self) -> Option<String> {
            None
        }
        fn person_name_of(&self, _person: &str) -> Option<String> {
            None
        }
    }

    /// A sink whose identity refuses the node's channel at its first instance, as when another ED
    /// holds it (FINDINGS A-512): its task in identity ends at once. Later instances are not
    /// refused, and their channel is written.
    #[derive(Default)]
    struct AddressTaken {
        starts: std::sync::atomic::AtomicUsize,
        refused: Mutex<Option<String>>,
    }

    #[async_trait]
    impl ArrivalSink for AddressTaken {
        async fn take(&self, _arrival: Arrival, _origin: &Origin) -> Result<(), NotTaken> {
            Err(NotTaken::new("no_inbound_in_this_test"))
        }
        fn went(&self) -> Arc<WentQueue> {
            Arc::new(WentQueue::default())
        }
        fn start_channel(
            &self,
            _origin: &Origin,
            _address: tokio::sync::watch::Receiver<Option<String>>,
            _login: Login,
        ) -> Option<tokio::task::JoinHandle<()>> {
            let first = self
                .starts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                == 0;
            *lock(&self.refused) = first.then(|| "ADDRESS_TAKEN".to_string());
            Some(tokio::spawn(async move {
                if !first {
                    std::future::pending::<()>().await;
                }
            }))
        }
        fn person_status(&self) -> Option<Value> {
            Some(json!({"ilk": "ilk:ana", "confirmed": true}))
        }
        fn ich(&self) -> Option<String> {
            lock(&self.refused)
                .is_none()
                .then(|| "ich:taken-room".to_string())
        }
        fn person_name(&self) -> Option<String> {
            None
        }
        fn address_refused(&self) -> Option<String> {
            lock(&self.refused).clone()
        }
        fn person_name_of(&self, _person: &str) -> Option<String> {
            None
        }
    }
    use fluxbee_sdk::protocol::{Destination, Meta, Routing, SYSTEM_KIND};

    /// A sink whose identity holds the node's channel only once the test says so: its task in
    /// identity runs, and there is no ICH until then.
    #[derive(Default)]
    struct Written(Mutex<Option<String>>);

    #[async_trait]
    impl ArrivalSink for Written {
        async fn take(&self, _arrival: Arrival, _origin: &Origin) -> Result<(), NotTaken> {
            Err(NotTaken::new("no_inbound_in_this_test"))
        }
        fn went(&self) -> Arc<WentQueue> {
            Arc::new(WentQueue::default())
        }
        fn start_channel(
            &self,
            _origin: &Origin,
            _address: tokio::sync::watch::Receiver<Option<String>>,
            _login: Login,
        ) -> Option<tokio::task::JoinHandle<()>> {
            *lock(&self.0) = None;
            Some(tokio::spawn(std::future::pending::<()>()))
        }
        fn person_status(&self) -> Option<Value> {
            None
        }
        fn ich(&self) -> Option<String> {
            lock(&self.0).clone()
        }
        fn person_name(&self) -> Option<String> {
            None
        }
        fn address_refused(&self) -> Option<String> {
            None
        }
        fn person_name_of(&self, _person: &str) -> Option<String> {
            None
        }
    }

    /// A channel whose `start` fails for a room named "broken" or a token "bad", whose server
    /// refuses the login for a token "refused", and whose notebook cannot be written in a room
    /// named "unwritten". Its address is its room's, known from the config, but for a room named
    /// "late": that one learns it once connected, and tells it when `LATE_TELL` says so, after it
    /// handed one arrival (its answer in `LATE_TAKEN`).
    struct Fake {
        room: String,
        token: String,
        dir: PathBuf,
    }

    /// How many times `listen` started, by room.
    static LISTENS: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

    /// When the room "late" tells its address.
    static LATE_TELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// What the room "late" was answered for its arrival before it told its address.
    static LATE_TAKEN: Mutex<Option<String>> = Mutex::new(None);

    fn listens(room: &str) -> usize {
        lock(&LISTENS).get(room).copied().unwrap_or(0)
    }

    /// Waits up to 2 s for `check`.
    async fn until(what: &str, check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened: {what}");
    }

    #[async_trait]
    impl Channel for Fake {
        fn contract() -> Contract {
            Contract::new("fake", "fake")
                .field("room", Kind::Text)
                .secret("auth", "fake")
        }
        async fn start(config: &Config, dir: &Path) -> anyhow::Result<Self> {
            let room = config.text("room")?.to_string();
            let token = config.secret("auth")?.text("token")?.to_string();
            anyhow::ensure!(room != "broken", "the room is broken");
            anyhow::ensure!(token != "bad", "the token is malformed");
            Ok(Fake {
                room,
                token,
                dir: dir.to_path_buf(),
            })
        }
        fn address(&self) -> Option<String> {
            (self.room != "late").then(|| self.room.clone())
        }
        fn setup(config: &Config, person: Option<&str>) -> Option<Map<String, Value>> {
            let room = config.text("room").ok()?;
            let mut setup = Map::new();
            setup.insert("room".to_string(), json!(room));
            setup.insert("app_name".to_string(), json!(person.unwrap_or("ED")));
            Some(setup)
        }
        async fn listen(&self, io: Listen) -> anyhow::Result<()> {
            *lock(&LISTENS).entry(self.room.clone()).or_default() += 1;
            if self.token == "refused" {
                io.connection(Connection::AuthFailed(
                    "[AUTHENTICATIONFAILED] Authentication failed".to_string(),
                ));
                anyhow::bail!("the server refused the login");
            }
            if self.token == "unreachable" {
                io.connection(Connection::Unreachable("connection refused".to_string()));
                anyhow::bail!("the server is not reached: connection refused");
            }
            io.connection(Connection::Connected);
            anyhow::ensure!(self.token != "dropped", "the server closed the connection");
            if self.room == "late" {
                let arrival = Arrival::new(
                    Writer::person("ana@acme.example"),
                    Conversation::Pair,
                    "late-1",
                    "Hola",
                );
                let taken = io.arrived(arrival).await.err().map(|not| not.reason);
                *lock(&LATE_TAKEN) = Some(taken.unwrap_or_else(|| "taken".to_string()));
                while !LATE_TELL.load(std::sync::atomic::Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                io.address("late-told-address");
            }
            std::future::pending::<()>().await;
            Ok(())
        }
        async fn send(&self, _out: Outbound) -> Sent {
            Sent::Done(None)
        }
        fn status(&self) -> ChannelStatus {
            let mut status = ChannelStatus::default();
            status.data.insert("notebook".to_string(), json!(self.dir));
            if self.room == "unwritten" {
                status.problem = Some(ChannelProblem {
                    code: "notebook_unavailable".to_string(),
                    detail: "the disk is full".to_string(),
                });
            }
            status
        }
        async fn open(&self, address: &str) -> Result<Opening, String> {
            Ok(Opening {
                conversation: Conversation::Pair,
                reply: Reply {
                    kind: "fake_post".to_string(),
                    address: address.to_string(),
                    params: json!({}),
                },
            })
        }
        /// Who the fake channel says a person is, by the first identifier it is given: a member it
        /// finds by their mail, one it finds by a mail nobody gave it, a program, someone with no
        /// address, nobody, and a look that fails or never ends.
        async fn find(&self, known: &[String]) -> Result<Option<Writer>, String> {
            let first = known.first().map(String::as_str).unwrap_or_default();
            match first {
                "caro@acme.example" => Ok(Some(
                    Writer::person(" fake-caro ")
                        .named("Caro Diaz")
                        .proven("email", "Caro@Acme.example"),
                )),
                "second@acme.example" => Ok(Some(
                    Writer::person("fake-caro").proven("email", "caro@acme.example"),
                )),
                "liar@acme.example" => Ok(Some(
                    Writer::person("fake-liar").proven("email", "other@acme.example"),
                )),
                "silent@acme.example" => Ok(Some(Writer::person("fake-silent"))),
                "phone@acme.example" => Ok(Some(
                    Writer::person("fake-phone").proven("phone", "phone@acme.example"),
                )),
                "bot@acme.example" => Ok(Some(
                    Writer::agent("fake-bot").proven("email", "bot@acme.example"),
                )),
                "blank@acme.example" => Ok(Some(
                    Writer::person("  ").proven("email", "blank@acme.example"),
                )),
                "spaced@acme.example" => Ok(Some(
                    Writer::person("fake spaced").proven("email", "spaced@acme.example"),
                )),
                "down@acme.example" => Err("the directory did not answer".to_string()),
                "slow@acme.example" => std::future::pending().await,
                _ => Ok(None),
            }
        }
    }

    struct Vault(Mutex<BTreeMap<String, Value>>);

    impl Vault {
        fn set(&self, key: &str, value: Option<Value>) {
            let mut secrets = lock(&self.0);
            match value {
                Some(value) => secrets.insert(key.to_string(), value),
                None => secrets.remove(key),
            };
        }
    }

    #[async_trait]
    impl CredentialReader for Vault {
        async fn read(
            &self,
            key: &str,
            _resource_type: &str,
        ) -> Result<Secret, ControlPlaneErrorInfo> {
            match lock(&self.0).get(key) {
                Some(Value::Object(value)) => Ok(Secret::new(value.clone())),
                // Why it cannot say what the secret is.
                Some(Value::String(why)) => Err(problem("vault_unavailable", why)),
                _ => Err(problem("missing_secret", format!("no secret '{key}'"))),
            }
        }
    }

    fn control(label: &str) -> Control<Fake> {
        control_and_vault(label).0
    }

    fn control_and_vault(label: &str) -> (Control<Fake>, Arc<Vault>) {
        control_with(label, Fake::contract())
    }

    fn control_with(label: &str, contract: Contract) -> (Control<Fake>, Arc<Vault>) {
        control_with_sink(label, contract, Arc::new(NoInbound))
    }

    fn control_with_sink(
        label: &str,
        contract: Contract,
        sink: Arc<dyn ArrivalSink>,
    ) -> (Control<Fake>, Arc<Vault>) {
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
        let vault = Arc::new(Vault(Mutex::new(secrets)));
        let control = Control::boot(settings, contract, vault.clone(), sink);
        (control, vault)
    }

    fn token_running(control: &Control<Fake>) -> Option<String> {
        lock(&control.slot)
            .running
            .as_ref()
            .map(|running| running.instance.token.clone())
    }

    #[tokio::test]
    async fn a_config_whose_credential_is_not_there_yet_is_taken_and_waits() {
        let (control, vault) = control_and_vault("waiting");
        let control = Arc::new(control);
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(token_running(&control).as_deref(), Some("t-1"));

        let applied = control
            .config_set(&config_set(3, "general", "later-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(applied["config_version"], 3);
        assert!(
            token_running(&control).is_none(),
            "the old config's channel stops"
        );
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(
            status["extensions"]["connection"]["state"],
            "waiting_credential"
        );

        // SY.vault's notice of the key starts it.
        vault.set("later-token", Some(json!({"token": "t-2"})));
        assert!(control.concerns(&json!({"key": "later-token"})));
        control.refresh_credentials().await;
        assert_eq!(token_running(&control).as_deref(), Some("t-2"));
        let state = control.status_payload()["extensions"]["connection"]["state"].clone();
        assert!(state == "connecting" || state == "connected", "{state}");
        control.stop();
    }

    #[tokio::test]
    async fn between_two_tries_the_status_says_the_connections_state() {
        let (control, vault) = control_and_vault("between-tries");
        let control = Arc::new(control);
        for (token, code, message) in [
            (
                "unreachable",
                "unreachable",
                "the server is not reached: connection refused",
            ),
            (
                "dropped",
                "listen_failed",
                "the server closed the connection",
            ),
        ] {
            vault.set(token, Some(json!({"token": token})));
            let version = if token == "dropped" { 3 } else { 2 };
            let applied = control
                .config_set(&config_set(version, "between-room", token))
                .await;
            assert_eq!(applied["ok"], true, "{applied}");
            until("listen ended and waits", || {
                control
                    .channel_problem()
                    .is_some_and(|problem| problem.message == message)
            })
            .await;
            let status = control.status_payload();
            assert_eq!(status["health_state"], "DEGRADED");
            assert_eq!(status["last_error"]["code"], code);
        }
        control.stop();
    }

    #[tokio::test]
    async fn a_credential_that_changes_or_goes_moves_the_channel() {
        let (control, vault) = control_and_vault("refresh");
        let control = Arc::new(control);
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(token_running(&control).as_deref(), Some("t-1"));

        // The same value: nothing moves.
        control.refresh_credentials().await;
        assert_eq!(token_running(&control).as_deref(), Some("t-1"));

        // A new value: a new instance with it.
        vault.set("fake-token", Some(json!({"token": "t-2"})));
        control.refresh_credentials().await;
        assert_eq!(token_running(&control).as_deref(), Some("t-2"));

        // SY.vault cannot say, as just after a restart of the motherbee: nothing moves, and it is to
        // be asked again (A-465).
        vault.set("fake-token", Some(json!("IDENTITY_UNAVAILABLE")));
        assert!(!control.refresh_credentials().await);
        assert_eq!(token_running(&control).as_deref(), Some("t-2"));

        // Deleted: the channel is cut, missing_secret, and waits for it.
        vault.set("fake-token", None);
        assert!(control.refresh_credentials().await);
        assert!(token_running(&control).is_none());
        assert_eq!(control.channel_problem().unwrap().code, "missing_secret");
        let why = not_running(&control).expect("it does not run");
        assert_eq!((why.reason, why.retryable), ("channel_not_running", true));
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(
            status["extensions"]["connection"]["state"],
            "waiting_credential"
        );

        // Back: the channel starts again.
        vault.set("fake-token", Some(json!({"token": "t-3"})));
        control.refresh_credentials().await;
        assert_eq!(token_running(&control).as_deref(), Some("t-3"));

        // A new value the channel does not start with: cut, and tried again (B).
        vault.set("fake-token", Some(json!({"token": "bad"})));
        control.refresh_credentials().await;
        assert!(token_running(&control).is_none());
        assert_eq!(
            control.channel_problem().unwrap().code,
            "channel_start_failed"
        );
        assert!(lock(&control.slot).retry.is_some());
        control.stop();
    }

    #[tokio::test]
    async fn what_a_person_has_to_do_shows_while_the_credential_waits_or_is_refused() {
        let (control, vault) = control_and_vault("setup");
        let control = Arc::new(control);
        let applied = control
            .config_set(&config_set(2, "setup-room", "later-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        let connection = control.status_payload()["extensions"]["connection"].clone();
        assert_eq!(connection["state"], "waiting_credential", "{connection}");
        assert_eq!(connection["setup"]["room"], "setup-room", "{connection}");
        assert_eq!(
            connection["setup"]["app_name"], "ED",
            "no person: {connection}"
        );

        vault.set("refused", Some(json!({"token": "refused"})));
        let applied = control
            .config_set(&config_set(3, "setup-room", "refused"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until(
            "the login is refused, and the status says what to do",
            || {
                let connection = control.status_payload()["extensions"]["connection"].clone();
                connection["state"] == "auth_failed" && connection["setup"]["room"] == "setup-room"
            },
        )
        .await;

        let applied = control
            .config_set(&config_set(4, "setup-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("connected, with nothing to do", || {
            let connection = control.status_payload()["extensions"]["connection"].clone();
            connection["state"] == "connected" && connection.get("setup").is_none()
        })
        .await;
        control.stop();
    }

    #[tokio::test]
    async fn a_channel_that_has_not_told_its_address_takes_and_sends_nothing() {
        let control = Arc::new(control("late-address"));
        let applied = control
            .config_set(&config_set(2, "late", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("its arrival was answered", || lock(&LATE_TAKEN).is_some()).await;
        assert_eq!(lock(&LATE_TAKEN).as_deref(), Some("no_address"));
        let problem = control.channel_problem().expect("it does not run yet");
        assert_eq!(problem.code, "no_address");
        assert!(control.current_instance().is_none(), "nothing is sent");
        let why = not_running(&control).expect("it does not run yet");
        assert_eq!((why.reason, why.retryable), ("channel_not_running", true));
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["last_error"]["code"], "no_address");
        assert_eq!(status["extensions"]["connection"]["state"], "connected");

        LATE_TELL.store(true, std::sync::atomic::Ordering::SeqCst);
        until("the channel told its address", || {
            control.current_instance().is_some()
        })
        .await;
        assert_eq!(control.current_instance().unwrap().1, "late-told-address");
        assert!(control.channel_problem().is_none());
        assert!(
            !control
                .status_payload()
                .to_string()
                .contains("late-told-address"),
            "the address stays in the node"
        );
        control.stop();
    }

    /// `connected` is "logged in, and its channel written" (FINDINGS A-537): between its server's
    /// yes and identity's, the node says `connecting`, as SY.deploy's check reads it.
    #[tokio::test]
    async fn connected_is_said_once_identity_holds_the_nodes_channel() {
        let sink = Arc::new(Written::default());
        let (control, _vault) = control_with_sink(
            "not-written",
            Fake::contract(),
            Arc::clone(&sink) as Arc<dyn ArrivalSink>,
        );
        let control = Arc::new(control);
        let applied = control
            .config_set(&config_set(2, "written-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("its server took the login", || {
            control
                .channel_problem()
                .is_some_and(|problem| problem.message == LOGGED_IN_NOT_WRITTEN)
        })
        .await;
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["last_error"]["code"], "connecting", "{status}");
        assert_eq!(
            status["extensions"]["connection"],
            json!({"state": "connecting", "detail": LOGGED_IN_NOT_WRITTEN})
        );

        *lock(&sink.0) = Some("ich:written-room".to_string());
        assert!(control.channel_problem().is_none());
        let status = control.status_payload();
        assert_eq!(status["health_state"], "HEALTHY", "{status}");
        assert_eq!(
            status["extensions"]["connection"],
            json!({"state": "connected"})
        );
        control.stop();
    }

    #[tokio::test]
    async fn an_address_identity_refuses_stops_listen_until_its_config_is_given_again() {
        let (control, _vault) = control_with_sink(
            "address-taken",
            Fake::contract(),
            Arc::new(AddressTaken::default()),
        );
        let control = Arc::new(control);
        let applied = control
            .config_set(&config_set(2, "taken-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        // The node says so from identity's answer, a moment before its `listen` is stopped.
        until("the node says its address is refused", || {
            control.status_payload()["extensions"]["connection"]["state"] == "address_refused"
        })
        .await;
        until("listen stopped for the refused address", || {
            control.listen_stopped_for_the_refusal()
        })
        .await;
        let problem = control.channel_problem().expect("it does not run");
        assert_eq!(problem.code, "address_refused");
        assert!(
            problem.message.contains("ADDRESS_TAKEN"),
            "{}",
            problem.message
        );
        assert!(control.current_instance().is_none(), "nothing is sent");
        let why = not_running(&control).expect("it does not run");
        assert_eq!((why.reason, why.retryable), ("channel_not_running", true));
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["last_error"]["code"], "address_refused");
        assert!(
            status["extensions"].get("ich").is_none(),
            "a refused channel has no ICH: {status}"
        );
        assert_eq!(
            status["extensions"]["connection"]["setup"]["room"], "taken-room",
            "what a person has to do: {status}"
        );
        let listened = listens("taken-room");

        // The 15-minute check, a reconnect, SY.vault's notice of the same credential saved again:
        // the same value starts nothing (FINDINGS A-538).
        assert!(control.refresh_credentials().await);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(listens("taken-room"), listened);
        assert_eq!(control.channel_problem().unwrap().code, "address_refused");

        // Its config given again, nothing in it changed: a new instance tries it, and this time
        // its address is not refused.
        let applied = control
            .config_set(&config_set(3, "taken-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("a new instance listens, with its address", || {
            listens("taken-room") > listened && control.current_instance().is_some()
        })
        .await;
        until("connected", || control.channel_problem().is_none()).await;
        assert_eq!(
            control.status_payload()["extensions"]["ich"],
            "ich:taken-room",
            "the status names the node's channel by its ICH"
        );
        control.stop();
    }

    #[tokio::test]
    async fn a_vault_notice_concerns_the_node_by_its_credentials_key() {
        let control = control("notice");
        let notice = |key: &str| {
            json!({"op": "put", "resource_type": "fake", "tenant_id": "tnt:1",
                                        "version": 2, "key": key, "hive_id": "motherbee", "at_ms": 1})
        };
        assert!(!control.concerns(&notice("fake-token")), "no config yet");
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert!(control.concerns(&notice("fake-token")));
        assert!(!control.concerns(&notice("other-token")));
        assert!(!control.concerns(&json!({"op": "put"})));
        control.stop();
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
        let why = not_running(&control).expect("it does not run");
        assert_eq!((why.reason, why.retryable), ("not_configured", false));
    }

    /// A message for the channel, as the router stamps it from `sender`.
    fn for_the_channel(sender: &str) -> Message {
        Message {
            routing: Routing {
                src: "uuid-sender".to_string(),
                src_l2_name: Some(sender.to_string()),
                dst: Destination::Unicast("IO.fake.main@motherbee".to_string()),
                ttl: 16,
                trace_id: "trace-send".to_string(),
            },
            meta: Meta {
                msg_type: "user".to_string(),
                ..Meta::default()
            },
            payload: json!({"type": "text", "content": "Hola"}),
        }
    }

    /// A `CONVERSATION_OPEN` from `sender` for `person`.
    fn open_from(sender: &str, person: &str) -> Message {
        open_naming(sender, json!({"person_ilk": person}))
    }

    /// A `CONVERSATION_OPEN` from `sender` whose payload is `payload`.
    fn open_naming(sender: &str, payload: Value) -> Message {
        let mut msg = for_the_channel(sender);
        msg.meta.msg_type = SYSTEM_KIND.to_string();
        msg.meta.msg = Some("CONVERSATION_OPEN".to_string());
        msg.payload = payload;
        msg
    }

    const ANA: &str = "ilk:550e8400-e29b-41d4-a716-4466554400a1";
    const BOB: &str = "ilk:550e8400-e29b-41d4-a716-4466554400b0";

    /// A person's identifiers as identity holds them: Ana's address in the fake channel, which an
    /// IO wrote in the node's tenant, and one of another medium. Anyone else has none.
    fn ana_in_fake(person: &str) -> Result<Vec<PersonIdentifier>, String> {
        if person != ANA {
            return Ok(Vec::new());
        }
        let held = |id_type: &str, identifier: &str| PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: "tnt:1".to_string(),
            source: "io".to_string(),
            written_at_ms: 1,
        };
        Ok(vec![
            held("other", "ana-elsewhere"),
            held("fake", "ana@acme.example"),
        ])
    }

    #[tokio::test]
    async fn a_conversation_opened_for_its_dst_node_is_answered_through() {
        let control = control("open");
        let mut set = config_set(2, "general", "fake-token");
        set.payload["config"]["io"] = json!({"dst_node": "AI.sales@motherbee"});
        let applied = control.config_set(&set).await;
        assert_eq!(applied["ok"], true, "{applied}");

        let request = control
            .open_request(&open_from("AI.sales@motherbee", ANA), ana_in_fake)
            .expect("an open");
        let OpenTo::Person { person, address } = &request.to else {
            panic!("a person with an address: {:?}", request.to);
        };
        assert_eq!(
            (person.as_str(), address.as_str()),
            (ANA, "ana@acme.example")
        );
        let (instance, own) = control.current_instance().expect("the channel runs");
        let conversations = Conversations::open(None);
        let payload = open_through(
            &*instance,
            &own,
            "fake",
            address,
            ANA,
            &conversations,
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(payload["ok"], true, "{payload}");
        assert_eq!(payload["person_ilk"], ANA, "{payload}");
        assert_eq!(payload["channel"], "fake", "{payload}");
        let own_ich = fluxbee_sdk::identity::stable_ich_id("fake", &own).expect("an ICH");
        assert_eq!(payload["ich"], own_ich.as_str(), "{payload}");
        // The answer carries no way to write: that stays in the node's index.
        assert_eq!(payload.get("context"), None, "{payload}");

        // A message that names the thread and the node's ICH goes out through the conversation
        // opened (row 8).
        let mut first = for_the_channel("AI.sales@motherbee");
        first.meta.thread_id = payload["thread_id"].as_str().map(str::to_string);
        first.meta.ich = Some(own_ich.clone());
        let (reply, answers) = own_route(&first, &own_ich, &conversations).expect("its way");
        assert_eq!(
            (reply.address.as_str(), answers),
            ("ana@acme.example", None)
        );

        let other = control
            .open_request(&open_from("AI.other@motherbee", ANA), ana_in_fake)
            .unwrap_err();
        assert_eq!(other.code, "not_allowed");
        let nobody = control
            .open_request(&open_from("AI.sales@motherbee", BOB), ana_in_fake)
            .unwrap_err();
        assert_eq!(nobody.code, "no_address");
        let unread = control
            .open_request(&open_from("AI.sales@motherbee", ANA), |_| {
                Err("no region".to_string())
            })
            .unwrap_err();
        assert_eq!(unread.code, "identity_unavailable");

        // An address passes the door as text: the send worker finds who holds it, and registers
        // one nobody holds only when the request says so (docs/ich-and-identifiers-v1.md §7.1).
        let unheld = control
            .open_request(
                &open_naming(
                    "AI.sales@motherbee",
                    json!({"address": " ventas@papelera.example "}),
                ),
                |_| Err("never read".to_string()),
            )
            .expect("an open to an address");
        assert_eq!(
            unheld.to,
            OpenTo::Address {
                address: "ventas@papelera.example".to_string(),
                register: false,
            },
            "nothing asked to register it"
        );
        for (register, registers) in [
            (json!(true), true),
            (json!(false), false),
            (json!("yes"), false),
        ] {
            let written = control
                .open_request(
                    &open_naming(
                        "AI.sales@motherbee",
                        json!({"address": "ventas@papelera.example", "register": register}),
                    ),
                    |_| Err("never read".to_string()),
                )
                .expect("an open to an address");
            assert_eq!(
                written.to,
                OpenTo::Address {
                    address: "ventas@papelera.example".to_string(),
                    register: registers,
                },
                "{register}"
            );
        }
        // The node's own address, as identity compares two of its type.
        assert!(crate::open::is_own_address(
            "email",
            "Laura@Lab.test",
            " laura@lab.test "
        ));
        assert!(!crate::open::is_own_address(
            "email",
            "laura@lab.test",
            "ana@lab.test"
        ));
        assert!(crate::open::is_own_address("fake", "Room-1", "room-1"));
        for payload in [
            json!({}),
            json!({"person_ilk": ANA, "address": "ana@acme.example"}),
            json!({"person_ilk": "ana"}),
            json!({"person_ilk": "ilk:ana"}),
            json!({"address": "ana @acme.example"}),
            json!({"address": "a".repeat(ADDRESS_MAX_BYTES + 1)}),
        ] {
            let refusal = control
                .open_request(
                    &open_naming("AI.sales@motherbee", payload.clone()),
                    ana_in_fake,
                )
                .unwrap_err();
            assert_eq!(refusal.code, "invalid_request", "{payload}");
        }
        control.stop();
    }

    /// One of a person's identifiers as identity holds it.
    fn held(
        id_type: &str,
        identifier: &str,
        scope: &str,
        source: &str,
        at: u64,
    ) -> PersonIdentifier {
        PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: scope.to_string(),
            source: source.to_string(),
            written_at_ms: at,
        }
    }

    #[test]
    fn a_person_with_no_address_is_sought_only_by_a_channel_that_finds_its_people() {
        let caro = "ilk:550e8400-e29b-41d4-a716-4466554400c0";
        let mails = vec![
            held("email", "caro@acme.example", "tnt:1", "io", 5),
            held(
                "email",
                "Caro@Cloud.example",
                "installation",
                "registration",
                9,
            ),
            held("email", "CARO@acme.example", "tnt:1", "edit", 7),
            held("email", "caro@elsewhere.example", "tnt:2", "io", 1),
            held("phone", "+5491100000000", "tnt:1", "io", 1),
        ];
        // A channel that declares nothing answers as before: no address.
        let none = person_to(caro, &mails, "fake", None, "tnt:1").unwrap_err();
        assert_eq!(none.code, "no_address");
        assert!(
            none.message.contains(caro) && !none.message.contains('@'),
            "{none:?}"
        );
        // One that finds its people by mail is asked by the mails this IO's tenant sees, the
        // installation's first, each once, letter case aside; another tenant's never.
        let sought = person_to(caro, &mails, "fake", Some("email"), "tnt:1").expect("sought");
        assert_eq!(
            sought,
            OpenTo::Sought {
                person: caro.to_string(),
                known: vec![
                    "Caro@Cloud.example".to_string(),
                    "CARO@acme.example".to_string(),
                ],
            }
        );
        // An address of the channel's own type goes first: nobody is asked.
        let mut with_address = mails.clone();
        with_address.push(held("fake", "fake-caro", "tnt:1", "io", 3));
        assert_eq!(
            person_to(caro, &with_address, "fake", Some("email"), "tnt:1").expect("an address"),
            OpenTo::Person {
                person: caro.to_string(),
                address: "fake-caro".to_string(),
            }
        );
        // Nothing of the declared type that the tenant sees: no address.
        for (finds_by, tenant) in [("slack", "tnt:1"), ("email", "tnt:3")] {
            let refusal = person_to(caro, &mails[2..], "fake", Some(finds_by), tenant).unwrap_err();
            assert_eq!(refusal.code, "no_address", "{finds_by} {tenant}");
        }
        // The channel is asked by a few, never by every one a person may hold.
        let many: Vec<PersonIdentifier> = (0..FIND_BY_MAX as u64 + 3)
            .map(|at| {
                held(
                    "email",
                    &format!("caro{at}@acme.example"),
                    "tnt:1",
                    "io",
                    at,
                )
            })
            .collect();
        let OpenTo::Sought { known, .. } =
            person_to(caro, &many, "fake", Some("email"), "tnt:1").expect("sought")
        else {
            panic!("sought");
        };
        assert_eq!(known.len(), FIND_BY_MAX);
        assert_eq!(known[0], "caro0@acme.example", "the oldest first");
    }

    #[tokio::test]
    async fn the_door_seeks_a_person_its_channel_may_find() {
        let (control, _vault) = control_with("seek", Fake::contract().finds_people_by("email"));
        let mut set = config_set(2, "general", "fake-token");
        set.payload["config"]["io"] = json!({"dst_node": "AI.sales@motherbee"});
        let applied = control.config_set(&set).await;
        assert_eq!(applied["ok"], true, "{applied}");
        let caro = "ilk:550e8400-e29b-41d4-a716-4466554400c0";
        let by_mail = |person: &str| {
            Ok(if person == caro {
                vec![held("email", "caro@acme.example", "tnt:1", "io", 1)]
            } else {
                Vec::new()
            })
        };
        let request = control
            .open_request(&open_from("AI.sales@motherbee", caro), by_mail)
            .expect("an open");
        assert_eq!(
            request.to,
            OpenTo::Sought {
                person: caro.to_string(),
                known: vec!["caro@acme.example".to_string()],
            }
        );
        // Someone with an address is not sought, and someone identity holds nothing of has none.
        let ana = control
            .open_request(&open_from("AI.sales@motherbee", ANA), ana_in_fake)
            .expect("an open");
        assert!(matches!(ana.to, OpenTo::Person { .. }), "{:?}", ana.to);
        let nobody = control
            .open_request(&open_from("AI.sales@motherbee", BOB), by_mail)
            .unwrap_err();
        assert_eq!(nobody.code, "no_address");
        control.stop();
    }

    #[tokio::test]
    async fn a_channel_says_who_a_person_is_only_by_what_it_was_given() {
        let control = control("find");
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        let (instance, _own) = control.current_instance().expect("the channel runs");
        let caro = "ilk:550e8400-e29b-41d4-a716-4466554400c0";
        let find = |known: &[&str], millis: u64| {
            let instance = instance.clone();
            let known: Vec<String> = known.iter().map(|one| one.to_string()).collect();
            async move {
                find_through(
                    &*instance,
                    "email",
                    caro,
                    &known,
                    Duration::from_millis(millis),
                )
                .await
            }
        };

        // Found by one of the mails given, letter case aside: the writer as the channel says them,
        // with what it proved, for the writer's door; their address as identity keeps one.
        let found = find(&["caro@acme.example"], 5_000).await.expect("found");
        assert_eq!(found.address, "fake-caro");
        assert_eq!(found.name.as_deref(), Some("Caro Diaz"));
        let proven = found.proven.expect("what the channel proved");
        assert_eq!(
            (proven.kind.as_str(), proven.identifier.as_str()),
            ("email", "Caro@Acme.example")
        );
        // By any of the ones given, not only the first.
        find(&["second@acme.example", "caro@acme.example"], 5_000)
            .await
            .expect("found by the second");

        // Nobody, or a program: this channel cannot write to the person.
        for known in ["nobody@acme.example", "bot@acme.example"] {
            let refusal = find(&[known], 5_000).await.unwrap_err();
            assert_eq!(refusal.code, "no_address", "{known}: {refusal:?}");
        }
        // The channel could not look, took too long, or answered what it was not asked: nothing
        // opens, and nothing reaches identity.
        for known in [
            "down@acme.example",
            "liar@acme.example",
            "silent@acme.example",
            "phone@acme.example",
            "blank@acme.example",
            "spaced@acme.example",
        ] {
            let refusal = find(&[known], 5_000).await.unwrap_err();
            assert_eq!(refusal.code, "not_opened", "{known}: {refusal:?}");
            assert!(
                !refusal.message.contains('@'),
                "no address in it: {refusal:?}"
            );
        }
        let slow = find(&["slow@acme.example"], 50).await.unwrap_err();
        assert_eq!(slow.code, "not_opened", "{slow:?}");
        control.stop();
    }

    #[test]
    fn whom_the_channel_found_must_be_the_person_asked() {
        let caro = "ilk:550e8400-e29b-41d4-a716-4466554400c0";
        let old = "ilk:550e8400-e29b-41d4-a716-4466554400c1";
        // The same ILK, however it is written; identity's merges are not even read.
        found_is(
            caro,
            &caro.to_uppercase().replace("ILK:", "ilk:"),
            |_, _| panic!("not read"),
        )
        .expect("the same ILK");
        // An ILK merged into the person's, as identity's shared memory says.
        found_is(caro, old, |one, other| Some(one == caro && other == old)).expect("one person");
        // Anyone else, or merges that cannot be read: nobody writes in the person's name.
        for same in [Some(false), None] {
            let refusal = found_is(caro, old, |_, _| same).unwrap_err();
            assert_eq!(refusal.code, "no_address", "{same:?}");
        }
    }

    #[tokio::test]
    async fn only_its_dst_node_makes_the_io_send() {
        let control = control("sender");
        let ed = for_the_channel("AI.sales@motherbee");
        assert!(control.sender_refusal(&ed).is_none(), "not configured yet");

        let mut set = config_set(2, "general", "fake-token");
        set.payload["config"]["io"] = json!({"dst_node": "AI.sales@motherbee"});
        let applied = control.config_set(&set).await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert!(control.sender_refusal(&ed).is_none());
        let other = control
            .sender_refusal(&for_the_channel("AI.other@motherbee"))
            .expect("another node");
        assert_eq!(other.reason, "not_allowed");
        assert!(!other.detail.contains("AI.sales"), "{}", other.detail);

        let applied = control
            .config_set(&config_set(3, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        let none = control.sender_refusal(&ed).expect("no io.dst_node");
        assert_eq!(none.reason, "not_allowed");
    }

    /// The frontdesk asks the IO to send a message, and opens no conversation: that stays its
    /// `io.dst_node`'s (docs/registration-by-capability-v1.md §5.3).
    #[tokio::test]
    async fn the_frontdesk_asks_the_io_to_send_and_opens_nothing() {
        let control = control("frontdesk");
        let frontdesk = for_the_channel(crate::outbound::FRONTDESK);
        assert_eq!(
            control.who_asks(&frontdesk),
            Ok(Asker::DstNode),
            "not configured yet: nobody is refused here"
        );

        let mut set = config_set(2, "general", "fake-token");
        set.payload["config"]["io"] = json!({"dst_node": "AI.sales@motherbee"});
        let applied = control.config_set(&set).await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(
            control.who_asks(&for_the_channel("AI.sales@motherbee")),
            Ok(Asker::DstNode)
        );
        assert_eq!(control.who_asks(&frontdesk), Ok(Asker::Frontdesk));
        let other = control
            .who_asks(&for_the_channel("AI.other@motherbee"))
            .expect_err("another node");
        assert_eq!(other.reason, "not_allowed");

        // Opening a conversation is the dst_node's alone.
        let strict = control.sender_refusal(&frontdesk).expect("the frontdesk");
        assert_eq!(strict.reason, "not_allowed");
        let refused = control
            .open_request(&open_from(crate::outbound::FRONTDESK, ANA), ana_in_fake)
            .expect_err("the frontdesk opens nothing");
        assert_eq!(refused.code, "not_allowed");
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
        assert_eq!(payload["arrives"], "in_pieces");
        assert_eq!(
            payload["skeleton_keys"]["io.silence_seconds"],
            "number (5 to 30, 10 by default)"
        );
        assert!(payload["skeleton_keys"]
            .get("io.consolidate_seconds")
            .is_none());

        let whole = contract_payload(&Fake::contract().whole_messages());
        assert_eq!(whole["arrives"], "whole");
        assert!(whole["skeleton_keys"].get("io.silence_seconds").is_none());

        // What a channel finds its people by shows only when it declares one.
        assert!(payload.get("finds_by").is_none(), "{payload}");
        let finds = contract_payload(&Fake::contract().finds_people_by("email"));
        assert_eq!(finds["finds_by"], "email");

        // A channel that is called in says the family of its calls and its door, in the shape
        // SY.admin builds the channel's door from (row 11).
        let called = contract_payload(&Fake::contract().called_in(fake_door()));
        assert_eq!(called["reach"]["kind"], "called_in");
        let (family, door) =
            fluxbee_sdk::shared_door::declared_in(&called).expect("the door SY.admin reads");
        assert_eq!(family, "io.fake.inbound.v1");
        assert_eq!(door, fake_door());
        assert!(
            fluxbee_sdk::shared_door::declared_in(&payload).is_err(),
            "a channel that dials out declares none"
        );
    }

    /// The door a channel of these tests declares when it is called in: its provider greets with
    /// a POST whose answer is in its body, and a call's signature comes in one header.
    fn fake_door() -> DoorDeclaration {
        DoorDeclaration {
            greeting: DoorGreeting {
                method: "POST".to_string(),
                place: GreetingIn::Body,
                when: BTreeMap::from([("type".to_string(), "url_verification".to_string())]),
                give_back: "challenge".to_string(),
                token: None,
            },
            headers: vec!["x-fake-signature".to_string()],
        }
    }

    /// `CONFIG_GET` says the version the node runs beside its contract: SY.admin builds the
    /// channel's door from the two when the node asks for it (row 11).
    #[tokio::test]
    async fn config_get_says_the_version_the_node_runs_and_the_door_its_contract_declares() {
        let (called, _vault) =
            control_with("config-get-door", Fake::contract().called_in(fake_door()));
        let answer = called.config_get_payload();
        assert_eq!(answer["runtime_version"], "0.0.0", "{answer}");
        let (family, door) = fluxbee_sdk::shared_door::declared_in(&answer["contract"])
            .expect("the door SY.admin reads");
        assert_eq!(family, "io.fake.inbound.v1");
        assert_eq!(door, fake_door());
        assert!(called.door().is_some());

        // A channel that dials out has no door: none declared, none asked for, none in its status.
        let dials = control("config-get-dials");
        let answer = dials.config_get_payload();
        assert_eq!(answer["runtime_version"], "0.0.0", "{answer}");
        assert!(fluxbee_sdk::shared_door::declared_in(&answer["contract"]).is_err());
        assert!(dials.door().is_none());
        let status = dials.status_payload();
        assert!(status["extensions"].get("door").is_none(), "{status}");
    }

    /// A channel that is called in is `connected` once its login passed, identity holds its
    /// channel and its channel's door is open (row 11). Until the door is open the node says
    /// `connecting` with why, as SY.deploy's check reads it; a closed door stops no send.
    #[tokio::test]
    async fn a_channel_that_is_called_in_is_connected_once_its_door_is_open() {
        let sink = Arc::new(Written::default());
        let (control, _vault) = control_with_sink(
            "door-not-open",
            Fake::contract().called_in(fake_door()),
            Arc::clone(&sink) as Arc<dyn ArrivalSink>,
        );
        let control = Arc::new(control);
        let door = control
            .door()
            .expect("a channel that is called in has a door");
        let applied = control
            .config_set(&config_set(2, "door-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("its server took the login", || {
            control
                .channel_problem()
                .is_some_and(|problem| problem.message == LOGGED_IN_NOT_WRITTEN)
        })
        .await;
        // Its channel is not in identity yet: that is said first, whatever its door says.
        assert_eq!(
            control.status_payload()["extensions"]["connection"],
            json!({"state": "connecting", "detail": LOGGED_IN_NOT_WRITTEN})
        );
        *lock(&sink.0) = Some("ich:door-room".to_string());

        // Logged in and written, its door asked for and not answered yet.
        let asked = door.waiting().expect("its door is not open");
        assert!(asked.contains("waits for SY.admin's answer"), "{asked}");
        let problem = control.channel_problem().expect("its door is not open");
        assert_eq!(
            (problem.code.as_str(), problem.message.as_str()),
            ("connecting", asked.as_str())
        );
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED", "{status}");
        assert_eq!(status["last_error"]["code"], "connecting", "{status}");
        assert_eq!(
            status["extensions"]["connection"],
            json!({"state": "connecting", "detail": asked})
        );
        assert_eq!(status["extensions"]["door"]["open"], false, "{status}");
        assert!(
            not_running(&control).is_none(),
            "a closed door stops no send"
        );
        assert!(control.current_instance().is_some());

        // SY.admin refused the ask: the connection says the refusal's code and words.
        door.refused("EDGE_NOT_CONFIGURED", "the installation has no public edge");
        let status = control.status_payload();
        assert_eq!(status["extensions"]["connection"]["state"], "connecting");
        let detail = status["extensions"]["connection"]["detail"]
            .as_str()
            .expect("why");
        assert!(
            detail.contains("EDGE_NOT_CONFIGURED: the installation has no public edge"),
            "{detail}"
        );
        assert_eq!(
            status["extensions"]["door"]["last_refusal"]["code"],
            "EDGE_NOT_CONFIGURED"
        );

        // The yes: connected, and the refusal is gone.
        door.opened();
        assert!(control.channel_problem().is_none());
        let status = control.status_payload();
        assert_eq!(status["health_state"], "HEALTHY", "{status}");
        assert_eq!(
            status["extensions"]["connection"],
            json!({"state": "connected"})
        );
        assert_eq!(
            status["extensions"]["door"],
            json!({
                "open": true,
                "last_refusal": null,
                "calls": {"reached": 0, "passed": 0, "last_passed_ms_ago": null},
            })
        );
        control.stop();
    }

    /// A door's call as SY.edge hands it (docs/edge-ingress-spec-v6.md §18.5) reaches the channel
    /// with the exact bytes that came and its headers as text by name; a message of the family
    /// with no door's shape is no call.
    #[test]
    fn a_doors_call_is_read_with_its_exact_bytes_and_its_headers_by_name() {
        let mut call = for_the_channel("SY.edge@ingress1");
        call.meta.msg_type = "io.fake.inbound.v1".to_string();
        call.meta.context = Some(json!({
            "method": "POST",
            "path": "/events",
            "query": "a=1&b=2",
            "headers": {
                "X-Fake-Signature": "v0=abc",
                "x-fake-request-timestamp": "1700000000",
                "x-not-text": 7,
            },
        }));
        // The body a provider sent, its spaces as they came: what its signature is over.
        let sent = br#"{ "type": "event_callback",  "n": 1 }"#;
        call.payload =
            json!({"raw_body_base64": "eyAidHlwZSI6ICJldmVudF9jYWxsYmFjayIsICAibiI6IDEgfQ=="});
        let request = request_of(&call).expect("a door's call");
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/events");
        assert_eq!(request.query.as_deref(), Some("a=1&b=2"));
        assert_eq!(request.body, sent.to_vec());
        assert_eq!(
            request.headers,
            BTreeMap::from([
                (
                    "x-fake-request-timestamp".to_string(),
                    "1700000000".to_string()
                ),
                ("x-fake-signature".to_string(), "v0=abc".to_string()),
            ])
        );

        // SY.edge always says the method and the path; without them a call reads as a POST to
        // the door itself.
        call.meta.context = None;
        let bare = request_of(&call).expect("a door's call");
        assert_eq!(
            (
                bare.method.as_str(),
                bare.path.as_str(),
                bare.query.as_deref()
            ),
            ("POST", "/", None)
        );
        assert!(bare.headers.is_empty());
        // A call may have no body.
        call.payload = json!({"raw_body_base64": ""});
        assert!(request_of(&call).expect("a door's call").body.is_empty());

        // No door's shape: no call.
        for payload in [
            json!({"type": "text", "content": "Hola"}),
            json!({"raw_body_base64": "not base64!"}),
            json!({"raw_body_base64": 7}),
            Value::Null,
        ] {
            call.payload = payload;
            assert!(request_of(&call).is_err());
        }
    }

    #[tokio::test]
    async fn only_a_channel_in_pieces_shows_its_window_in_the_status() {
        let pieces = control("window-pieces");
        let applied = pieces
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(pieces.status_payload()["extensions"]["silence_seconds"], 10);

        let (whole, _vault) = control_with("window-whole", Fake::contract().whole_messages());
        let applied = whole
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        let status = whole.status_payload();
        assert!(
            status["extensions"].get("silence_seconds").is_none(),
            "{status}"
        );
    }

    fn supervisor_ended(control: &Control<Fake>) -> bool {
        lock(&control.slot)
            .running
            .as_ref()
            .is_some_and(|running| running.tasks[0].is_finished())
    }

    #[tokio::test]
    async fn a_refused_login_waits_for_a_new_credential_or_its_config_given_again() {
        let (control, vault) = control_and_vault("refused-login");
        let control = Arc::new(control);
        vault.set("fake-token", Some(json!({"token": "refused"})));
        let applied = control
            .config_set(&config_set(2, "refused-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("listen waits after the refused login", || {
            control.login_refused() && supervisor_ended(&control)
        })
        .await;
        assert_eq!(listens("refused-room"), 1);
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["last_error"]["code"], "auth_failed", "{status}");
        assert_eq!(
            status["last_error"]["message"],
            format!("[AUTHENTICATIONFAILED] Authentication failed: {REFUSED_LOGIN_WAITS}")
        );
        assert_eq!(status["extensions"]["connection"]["state"], "auth_failed");

        // The 15-minute check, a router reconnect, or SY.vault's notice of the same value saved
        // again: it keeps waiting (FINDINGS A-538, A-541).
        control.refresh_credentials().await;
        assert_eq!(listens("refused-room"), 1);
        assert!(control.login_refused() && supervisor_ended(&control));

        // Its config given again, nothing in it changed: a new instance tries it once more.
        let applied = control
            .config_set(&config_set(3, "refused-room", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("tried once more, and waiting again", || {
            listens("refused-room") == 2 && control.login_refused() && supervisor_ended(&control)
        })
        .await;

        // A new value: a new instance, which logs in.
        vault.set("fake-token", Some(json!({"token": "t-2"})));
        control.refresh_credentials().await;
        assert_eq!(token_running(&control).as_deref(), Some("t-2"));
        until("healthy with the new value", || {
            control.status_payload()["health_state"] == "HEALTHY"
        })
        .await;
        assert_eq!(listens("refused-room"), 3);
        assert!(!control.login_refused());
        control.stop();
    }

    #[tokio::test]
    async fn arrivals_refused_for_good_in_a_row_degrade_the_node_until_a_new_instance() {
        let control = Arc::new(control("arrivals"));
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("healthy", || {
            control.status_payload()["health_state"] == "HEALTHY"
        })
        .await;
        let now = Instant::now();
        for n in 1..=IN_A_ROW {
            let id = format!("<a{n}@x>");
            lock(&control.arrivals).not_ok(now, "identity_refused: ILK_DELETED", Some(&id));
        }
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED");
        assert_eq!(status["last_error"]["code"], "arrivals_refused", "{status}");
        assert_eq!(
            status["last_error"]["message"],
            "3 arrivals in a row were refused; the last 0 s ago: identity_refused: ILK_DELETED"
        );
        assert_eq!(status["extensions"]["arrivals"]["state"], "refusing");
        assert_eq!(
            status["extensions"]["arrivals"]["last_refusal"]["id"],
            "<a3@x>"
        );

        // A new instance (a new config) clears the mark; the counts stay.
        let applied = control
            .config_set(&config_set(3, "sales", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        until("healthy again", || {
            control.status_payload()["health_state"] == "HEALTHY"
        })
        .await;
        let arrivals = control.status_payload()["extensions"]["arrivals"].clone();
        assert_eq!(arrivals["state"], "ok");
        assert_eq!(arrivals["refused"], 3);
        control.stop();
    }

    #[tokio::test]
    async fn sends_that_fail_in_a_row_degrade_the_node_until_sends_go_or_a_new_instance() {
        let control = control("sends");
        let applied = control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        tokio::task::yield_now().await;
        assert_eq!(control.status_payload()["health_state"], "HEALTHY");

        for _ in 0..IN_A_ROW {
            control.send_failed("smtp 535 authentication failed", "trace-9");
        }
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED", "{status}");
        assert_eq!(status["last_error"]["code"], "sends_failing", "{status}");
        assert_eq!(status["extensions"]["sends"]["state"], "failing");
        assert_eq!(
            status["extensions"]["sends"]["last_failure"]["trace_id"],
            "trace-9"
        );

        for _ in 0..IN_A_ROW {
            control.send_went();
        }
        let status = control.status_payload();
        assert_eq!(status["health_state"], "HEALTHY", "{status}");
        assert_eq!(status["extensions"]["sends"]["state"], "ok");

        for _ in 0..IN_A_ROW {
            control.send_failed("smtp 535 authentication failed", "trace-10");
        }
        assert_eq!(control.status_payload()["health_state"], "DEGRADED");
        let changed = control
            .config_set(&config_set(3, "sales", "fake-token"))
            .await;
        assert_eq!(changed["ok"], true, "{changed}");
        tokio::task::yield_now().await;
        let status = control.status_payload();
        assert_eq!(status["health_state"], "HEALTHY", "{status}");
        assert_eq!(status["extensions"]["sends"]["state"], "ok");
        assert_eq!(status["extensions"]["sends"]["sent"], 3);
        assert_eq!(status["extensions"]["sends"]["failed"], 6);
    }

    #[tokio::test]
    async fn a_channel_has_the_nodes_directory_and_the_status_says_what_it_says_of_itself() {
        let control = control("own-status");
        assert!(control.status_payload()["extensions"]["channel"].is_null());
        control
            .config_set(&config_set(2, "general", "fake-token"))
            .await;
        tokio::task::yield_now().await;
        let status = control.status_payload();
        assert_eq!(status["health_state"], "HEALTHY", "{status}");
        let notebook = status["extensions"]["channel"]["notebook"]
            .as_str()
            .unwrap();
        assert!(
            notebook.ends_with("IO/IO.fake.main@motherbee"),
            "{notebook}"
        );

        // Something of its own that does not work degrades the node, which goes on.
        control
            .config_set(&config_set(3, "unwritten", "fake-token"))
            .await;
        tokio::task::yield_now().await;
        let status = control.status_payload();
        assert_eq!(status["health_state"], "DEGRADED", "{status}");
        assert_eq!(status["last_error"]["code"], "notebook_unavailable");
        assert_eq!(status["last_error"]["message"], "the disk is full");
        assert!(lock(&control.slot).running.is_some());
    }
}
