//! What SY.deploy reads and calls, behind traits so the orders and the runner are tested without a
//! router: SY.admin's actions (`AdminApi`), and what it reads on the motherbee's own disk and
//! memory (`World`): the identity SHM, the hives' room, the runtimes' current versions, the agent
//! assets and the people folder.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

/// One SY.admin action: its name, the hive it is for, its arguments and how long SY.deploy waits.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminCall {
    pub action: String,
    pub target: String,
    pub params: Value,
    pub timeout: Duration,
}

/// An SY.admin answer, as SY.deploy reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum AdminOutcome {
    /// Done: the action's payload.
    Ok(Value),
    /// Refused or failed, with its code; `retryable` when the answer says it changed nothing and
    /// may pass when asked again.
    Refused {
        code: String,
        detail: String,
        retryable: bool,
        payload: Value,
    },
    /// No answer: a timeout, the router down, or an answer that could not be read. Whether the
    /// action ran is unknown, so the next try reads the state first (§5.2).
    Unanswered(String),
}

#[async_trait]
pub trait AdminApi: Send + Sync {
    async fn call(&self, call: &AdminCall) -> AdminOutcome;
}

/// An active ILK as the identity SHM holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IlkView {
    pub ilk_id: String,
    pub ilk_type: String,
    pub tenant_id: String,
    pub display_name: Option<String>,
    pub handler_node: Option<String>,
    pub is_virtual: bool,
    pub works_for: Option<String>,
    pub work_role: Option<String>,
    /// The 16-hex prefix of its document's hash; `None` for none.
    pub document_hash: Option<String>,
    pub role_hash: Option<String>,
    pub skill_hashes: Vec<String>,
    pub handbook_hashes: Vec<String>,
    pub personality_hash: Option<String>,
}

/// A worker's room, as the motherbee's router sees it (design §5.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiveRoom {
    pub hive_id: String,
    /// Connected, its join done, and its router's link state fresh.
    pub alive: bool,
    /// The nodes its router holds.
    pub node_count: u32,
}

/// The workers, and the remote nodes the installation holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capacity {
    pub workers: Vec<HiveRoom>,
    pub total_remote_nodes: u32,
}

/// A person's document, read from the people folder.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentRead {
    Found(Value),
    /// The SHM names a file that has not arrived, or no longer is (A-338): "not yet".
    NotYet,
    Unreadable(String),
}

pub trait World: Send + Sync {
    /// The identity SHM's active ILKs.
    fn identity(&self) -> Result<Vec<IlkView>, String>;
    /// A tenant's status in the identity SHM (`active`, `pending`, `suspended`); `None` when it is
    /// not there.
    fn tenant_status(&self, tenant_id: &str) -> Result<Option<String>, String>;
    fn capacity(&self) -> Result<Capacity, String>;
    /// Whether the runtimes manifest holds `runtime` at `version`: a `current` one for `current`,
    /// else that version, available or current, as the orchestrator resolves it (FINDINGS A-417).
    fn runtime_has_version(&self, runtime: &str, version: &str) -> Result<bool, String>;
    /// Whether `<blob>/agent-assets/<hash>.json` is there with its bytes.
    fn asset_present(&self, hash: &str) -> bool;
    /// Writes an asset into `<blob>/agent-assets/` as Archi does.
    fn write_asset(&self, asset: &Value) -> Result<String, String>;
    /// A person's document: `<blob>/people/person-<uuid>_<hash16>.json`.
    fn person_document(&self, ilk_id: &str, hash16: &str) -> DocumentRead;
    fn now_ms(&self) -> u64;
}

/// The router's most nodes (`MAX_NODES`) and the installation's most remote nodes
/// (`MAX_REMOTE_NODES`), `src/shm/mod.rs`.
pub const MAX_NODES_PER_HIVE: u32 = json_router::shm::MAX_NODES;
pub const MAX_REMOTE_NODES: u32 = json_router::shm::MAX_REMOTE_NODES;

#[cfg(test)]
pub mod fake {
    //! A world and an SY.admin in memory: the admin's writes change the world as SY.admin's,
    //! identity's and the orchestrator's would, so a deployment can be run end to end.

    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    use json_router::agent_assets::prepare_agent_asset;
    use json_router::solution_package::RUNTIME_VERSION_CURRENT;
    use serde_json::json;

    #[derive(Debug, Clone, Default)]
    pub struct FakeNode {
        pub hive: String,
        pub lifecycle: String,
        pub ilk_id: String,
        pub tenant_id: String,
        pub runtime: String,
        pub config: Value,
        /// The config's version, which a CONFIG_SET must pass.
        pub config_version: u64,
        /// The config it read at its last start: a CONFIG_SET's is read at the next.
        pub started_with: Value,
    }

    /// An identifier identity holds of a person: its ILK, the medium's type, the identifier and
    /// its scope (`installation`, or a tenant's id).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct FakeIdentifier {
        pub ilk_id: String,
        pub id_type: String,
        pub identifier: String,
        pub scope: String,
    }

    #[derive(Debug, Default)]
    pub struct FakeState {
        /// The active ILKs, as the SHM holds them.
        pub ilks: BTreeMap<String, IlkView>,
        /// The ILKs identity holds marked (a retire's, a delete's): out of the SHM, keeping their
        /// names and relations until a restore takes them back; a purge removes them.
        pub marked: BTreeMap<String, IlkView>,
        /// The identifiers identity holds, a marked ILK's too: it keeps them until a purge, or,
        /// an ED's person's, until its removal's mark (`ed_removed`).
        pub identifiers: Vec<FakeIdentifier>,
        pub tenants: BTreeMap<String, String>,
        pub workers: Vec<HiveRoom>,
        pub runtimes: BTreeMap<String, String>,
        pub assets: BTreeMap<String, Value>,
        pub documents: BTreeMap<String, Value>,
        pub nodes: BTreeMap<String, FakeNode>,
        /// The nodes a retire removed whose names their router's link state still lists: a router
        /// rewrites its own hive's link state at its hello, every 10 s, and until then the
        /// orchestrator answers their status `ok`, `UNKNOWN`, with neither config nor state
        /// (`Fake::router_hello` ends it).
        pub listed_gone: BTreeSet<String>,
        /// What a node of each runtime says of its connection (`extensions.connection`), read
        /// after read: each read takes the first while more than one is left. A runtime with none
        /// reports no connection.
        pub connection_script: BTreeMap<String, Vec<Value>>,
        /// The runtimes whose channel is called in: a running node of one says its channel's
        /// shared door in its status (`extensions.door`), as the IO skeleton does
        /// (docs/io/io-skeleton-v1.md row 11).
        pub called_in: BTreeSet<String>,
        /// The shared doors the installation's public edge holds, by channel: each one's path on
        /// the edge, as SY.admin's `get_channel_door` reads it.
        pub doors: BTreeMap<String, String>,
        /// By runtime: how many more status reads of an IO whose person identity confirms still
        /// say it is not confirmed (its next check has not come yet, FINDINGS A-382).
        pub person_lag: BTreeMap<String, usize>,
        /// key -> (tenant, resource_type, owner ILK, assigned ILKs)
        pub secrets: BTreeMap<String, (String, String, Option<String>, Vec<String>)>,
        /// The keys reserved for their nodes that hold no value yet (SY.vault's `has_value`
        /// false): a `vault_assign` with a `resource_type` makes one.
        pub reserved: BTreeSet<String>,
        /// SY.wf-rules' workflows, by hive and name: their definition.
        pub workflows: BTreeMap<(String, String), Value>,
        /// The domain of the EDs' system mailboxes SY.admin's configuration names; none, an
        /// installation with no mail server (`ed_mailbox_status` answers not configured).
        pub mail_domain: Option<String>,
        /// The mailboxes the EDs' mail server holds: address -> the tenant whose ED's it is.
        pub mailboxes: BTreeMap<String, String>,
        /// Every call, in order.
        pub calls: Vec<AdminCall>,
        /// Actions that answer no answer, as many times as named.
        pub unanswered: BTreeMap<String, usize>,
        /// Actions refused, with their code, every time.
        pub refused: BTreeMap<String, String>,
        /// Whether a retire marks the node's ILK (`ilk_retired`).
        pub retire_marks: bool,
        /// A config field no runtime knows: a CONFIG_SET whose config, or its `behavior`, holds it
        /// is refused (`invalid_config`), as ai.generic refuses one.
        pub unknown_config_field: Option<String>,
        pub now_ms: u64,
        /// An action whose calls wait until the test lets them go (`notify_waiters`), to set a
        /// request in the middle of another's; and how many calls have waited so.
        pub held: Option<(String, std::sync::Arc<tokio::sync::Notify>)>,
        pub held_calls: usize,
    }

    impl FakeState {
        /// The ILK identity registers a node on (the orchestrator's ILK_REGISTER, by the node's
        /// name): the active ILK that holds the name; else `requested`, unless a marked ILK holds
        /// the name (`None`: identity answers ILK_DELETED).
        fn register_node(&self, node_name: &str, requested: &str) -> Option<String> {
            if let Some(ilk) = self
                .ilks
                .values()
                .find(|ilk| ilk.handler_node.as_deref() == Some(node_name))
            {
                return Some(ilk.ilk_id.clone());
            }
            if self
                .marked
                .values()
                .any(|ilk| ilk.handler_node.as_deref() == Some(node_name))
            {
                return None;
            }
            Some(requested.to_string())
        }

        /// Marks an active ILK, as a retire or a delete does.
        fn mark(&mut self, ilk_id: &str) -> bool {
            match self.ilks.remove(ilk_id) {
                Some(ilk) => {
                    self.marked.insert(ilk_id.to_string(), ilk);
                    true
                }
                None => false,
            }
        }

        /// What an IO's status says of the person its config assigns (`extensions.person_ilk`),
        /// as io-common's check does: confirmed while its ILK works for that person as its
        /// channel, once its next check comes (`person_lag`).
        fn person_status(&mut self, node: &FakeNode) -> Option<Value> {
            let person = node.config["io"]["person_ilk"].as_str()?.to_string();
            let confirms = self.ilks.contains_key(&person)
                && self.ilks.get(&node.ilk_id).is_some_and(|ilk| {
                    ilk.works_for
                        .as_deref()
                        .is_some_and(|works_for| works_for.eq_ignore_ascii_case(&person))
                        && ilk.work_role.as_deref() == Some("channel")
                });
            let lagging = confirms
                && match self.person_lag.get_mut(&node.runtime) {
                    Some(left) if *left > 0 => {
                        *left -= 1;
                        true
                    }
                    _ => false,
                };
            Some(if confirms && !lagging {
                json!({"ilk": person, "confirmed": true})
            } else if lagging {
                json!({"ilk": person, "confirmed": false, "reason": "not checked against identity again yet"})
            } else {
                json!({"ilk": person, "confirmed": false, "reason": "identity does not confirm it"})
            })
        }
    }

    /// What an IO on the skeleton says of its connection while its server took its login and
    /// identity does not hold its channel yet (`LOGGED_IN_NOT_WRITTEN` in the skeleton's control).
    pub const LOGGED_IN_NOT_WRITTEN: &str =
        "its server took the login; identity has not taken the node's channel yet";

    pub const TENANT: &str = "tnt:43d576a3-d712-4d91-9245-5d5463dd693e";
    pub const OTHER_TENANT: &str = "tnt:11111111-1111-4111-8111-111111111111";

    #[derive(Default)]
    pub struct Fake {
        pub state: Mutex<FakeState>,
    }

    impl Fake {
        /// The motherbee with one live worker, `worker1`, the tenant `pruebas` with an anthropic
        /// key, a mailbox's password and a CRM's key, and the runtimes current (the billing
        /// capability's connectors, `io.crm` and `io.erp`, a test's own); an io.email.imap that
        /// connects at once; the EDs' mail server, `lab.test`'s.
        pub fn installation() -> Fake {
            let fake = Fake::default();
            {
                let mut state = fake.state.lock().expect("fake");
                state
                    .tenants
                    .insert(TENANT.to_string(), "active".to_string());
                state
                    .tenants
                    .insert(OTHER_TENANT.to_string(), "active".to_string());
                state.workers = vec![HiveRoom {
                    hive_id: "worker1".to_string(),
                    alive: true,
                    node_count: 20,
                }];
                state
                    .runtimes
                    .insert("ai.generic".to_string(), "0.1.159".to_string());
                state
                    .runtimes
                    .insert("io.crm".to_string(), "0.1.159".to_string());
                state
                    .runtimes
                    .insert("io.erp".to_string(), "0.1.159".to_string());
                state
                    .runtimes
                    .insert("io.email.imap".to_string(), "0.1.189".to_string());
                state.connection_script.insert(
                    "io.email.imap".to_string(),
                    vec![json!({"state": "connected"})],
                );
                state.secrets.insert(
                    "acme-laura-imap".to_string(),
                    (TENANT.to_string(), "imap".to_string(), None, Vec::new()),
                );
                state.secrets.insert(
                    "pruebas-anthropic".to_string(),
                    (
                        TENANT.to_string(),
                        "anthropic".to_string(),
                        None,
                        Vec::new(),
                    ),
                );
                state.secrets.insert(
                    "acme-crm".to_string(),
                    (TENANT.to_string(), "api_key".to_string(), None, Vec::new()),
                );
                state.mail_domain = Some(crate::fixtures::MAIL_DOMAIN.to_string());
                state.retire_marks = true;
                state.now_ms = 1_700_000_000_000;
            }
            fake
        }

        pub fn calls(&self) -> Vec<AdminCall> {
            self.state.lock().expect("fake").calls.clone()
        }

        /// The calls that change something, by action and the role they are for.
        pub fn writes(&self) -> Vec<String> {
            self.calls()
                .into_iter()
                .filter(|call| {
                    !matches!(
                        call.action.as_str(),
                        "get_node_status" | "vault_list" | "ed_mailbox_status" | "get_channel_door"
                    )
                })
                .map(|call| {
                    let what = call
                        .params
                        .get("node_name")
                        .or_else(|| call.params.get("workflow_name"))
                        .or_else(|| call.params.get("ilk_id"))
                        .or_else(|| call.params.get("key"))
                        .or_else(|| call.params.get("address"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    format!("{} {what}", call.action)
                })
                .collect()
        }

        pub fn clear_calls(&self) {
            self.state.lock().expect("fake").calls.clear();
        }

        /// The operator's purge of a marked ILK: identity holds it no more, nor its identifiers.
        pub fn purge(&self, ilk_id: &str) {
            let mut state = self.state.lock().expect("fake");
            state.marked.remove(ilk_id);
            state.identifiers.retain(|held| held.ilk_id != ilk_id);
        }

        /// The routers' next hello: each rewrites its own hive's link state, which lists the nodes
        /// a retire removed no more, so their status reads NODE_NOT_FOUND.
        pub fn router_hello(&self) {
            self.state.lock().expect("fake").listed_gone.clear();
        }

        fn answer(&self, call: &AdminCall) -> AdminOutcome {
            let mut state = self.state.lock().expect("fake");
            state.calls.push(call.clone());
            if let Some(left) = state.unanswered.get_mut(&call.action) {
                if *left > 0 {
                    *left -= 1;
                    return AdminOutcome::Unanswered(format!("{} timed out", call.action));
                }
            }
            if let Some(code) = state.refused.get(&call.action) {
                return AdminOutcome::Refused {
                    code: code.clone(),
                    detail: format!("{} refused", call.action),
                    retryable: false,
                    payload: Value::Null,
                };
            }
            let params = &call.params;
            let text = |field: &str| {
                params
                    .get(field)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let refused = |code: &str| AdminOutcome::Refused {
                code: code.to_string(),
                detail: code.to_string(),
                retryable: false,
                payload: Value::Null,
            };
            match call.action.as_str() {
                // As SY.identity: an email that another ILK holds as its identifier, in any
                // scope, is ADDRESS_TAKEN, and ILK_DELETED while a marked ILK keeps it; the
                // person's own is kept as its `email` identifier in the installation's scope
                // (docs/ich-and-identifiers-v1.md §4).
                "create_virtual_person" => {
                    let ilk_id = text("ilk_id");
                    let email = params["email"].as_str().map(str::to_ascii_lowercase);
                    if let Some(email) = &email {
                        let holders: Vec<String> = state
                            .identifiers
                            .iter()
                            .filter(|held| {
                                held.ilk_id != ilk_id
                                    && held.id_type == "email"
                                    && held.identifier.eq_ignore_ascii_case(email)
                            })
                            .map(|held| held.ilk_id.clone())
                            .collect();
                        if holders.iter().any(|ilk| state.marked.contains_key(ilk)) {
                            return refused("ILK_DELETED");
                        }
                        if !holders.is_empty() {
                            return refused("ADDRESS_TAKEN");
                        }
                    }
                    if !state.ilks.contains_key(&ilk_id) {
                        state.ilks.insert(
                            ilk_id.clone(),
                            IlkView {
                                ilk_id: ilk_id.clone(),
                                ilk_type: "human".to_string(),
                                tenant_id: text("tenant_id"),
                                display_name: Some(text("display_name")),
                                is_virtual: true,
                                ..IlkView::default()
                            },
                        );
                        if let Some(email) = &email {
                            state.identifiers.push(FakeIdentifier {
                                ilk_id: ilk_id.clone(),
                                id_type: "email".to_string(),
                                identifier: email.clone(),
                                scope: fluxbee_sdk::identity::INSTALLATION_SCOPE.to_string(),
                            });
                        }
                    }
                    let mut answer = json!({"status": "ok", "ilk_id": ilk_id, "virtual": true});
                    if let Some(email) = email {
                        answer["email"] = json!(email);
                    }
                    AdminOutcome::Ok(answer)
                }
                "set_person_document" => {
                    let ilk_id = text("ilk_id");
                    let document = params["document"].clone();
                    let hash = json_router::agent_assets::sha256_hex(
                        &json_router::solution_package::canonical_bytes(&document),
                    );
                    let Some(ilk) = state.ilks.get_mut(&ilk_id) else {
                        return refused("PERSON_NOT_FOUND");
                    };
                    ilk.document_hash = Some(hash[..16].to_string());
                    state
                        .documents
                        .insert(format!("{ilk_id}/{}", &hash[..16]), document);
                    AdminOutcome::Ok(
                        json!({"status": "ok", "ilk_id": ilk_id, "document_hash": hash}),
                    )
                }
                // As SY.identity's capability mode (docs/digital-executive-v1-layer-3.md §14, step
                // 4): the document of an active agent ILK whose role is capability, a door's.
                "set_capability_document" => {
                    let ilk_id = text("ilk_id");
                    let document = params["document"].clone();
                    let hash = json_router::agent_assets::sha256_hex(
                        &json_router::solution_package::canonical_bytes(&document),
                    );
                    let Some(ilk) = state.ilks.get_mut(&ilk_id) else {
                        return refused("ILK_NOT_FOUND");
                    };
                    if ilk.ilk_type != "agent" || ilk.work_role.as_deref() != Some("capability") {
                        return refused("INVALID_ILK_TYPE");
                    }
                    ilk.document_hash = Some(hash[..16].to_string());
                    state
                        .documents
                        .insert(format!("{ilk_id}/{}", &hash[..16]), document);
                    AdminOutcome::Ok(
                        json!({"status": "ok", "ilk_id": ilk_id, "document_hash": hash}),
                    )
                }
                // As the orchestrator's ILK_REGISTER to identity: the active ILK that holds the
                // node's name is its ILK, whatever the request names, and keeps its relation and
                // definition; a name only a marked ILK holds is refused (ILK_DELETED); else the
                // request's ILK, new.
                "run_node" => {
                    let node_name = text("node_name");
                    if state.nodes.contains_key(&node_name) {
                        return refused("NODE_ALREADY_EXISTS");
                    }
                    let Some(ilk_id) = state.register_node(&node_name, &text("ilk_id")) else {
                        return AdminOutcome::Refused {
                            code: "IDENTITY_REGISTER_FAILED".to_string(),
                            detail: "identity register failed code=ILK_DELETED".to_string(),
                            retryable: false,
                            payload: Value::Null,
                        };
                    };
                    state.nodes.insert(
                        node_name.clone(),
                        FakeNode {
                            hive: call.target.clone(),
                            lifecycle: "RUNNING".to_string(),
                            ilk_id: ilk_id.clone(),
                            tenant_id: text("tenant_id"),
                            runtime: text("runtime"),
                            config: params["config"].clone(),
                            config_version: 0,
                            started_with: params["config"].clone(),
                        },
                    );
                    state.listed_gone.remove(&node_name);
                    let tenant_id = text("tenant_id");
                    state
                        .ilks
                        .entry(ilk_id.clone())
                        .or_insert_with(|| IlkView {
                            ilk_id,
                            ilk_type: "agent".to_string(),
                            tenant_id,
                            ..IlkView::default()
                        })
                        .handler_node = Some(node_name.clone());
                    AdminOutcome::Ok(json!({"status": "ok", "node_name": node_name}))
                }
                // As SY.identity's ILK_RESTORE: a marked ILK back, with its name and relations;
                // an active one ILK_NOT_DELETED; one identity holds no more ILK_NOT_FOUND.
                "restore_ilk" => {
                    let ilk_id = text("ilk_id");
                    if state.ilks.contains_key(&ilk_id) {
                        return refused("ILK_NOT_DELETED");
                    }
                    match state.marked.remove(&ilk_id) {
                        Some(ilk) => {
                            state.ilks.insert(ilk_id.clone(), ilk);
                            AdminOutcome::Ok(
                                json!({"status": "ok", "ilk_id": ilk_id, "state": "active"}),
                            )
                        }
                        None => refused("ILK_NOT_FOUND"),
                    }
                }
                // A start, or a restart, reads the config on disk.
                "start_node" | "restart_node" => {
                    let node_name = text("node_name");
                    match state.nodes.get_mut(&node_name) {
                        Some(node) => {
                            node.lifecycle = "RUNNING".to_string();
                            node.started_with = node.config.clone();
                            AdminOutcome::Ok(json!({"status": "ok"}))
                        }
                        None => refused("NODE_NOT_FOUND"),
                    }
                }
                // As a node's CONFIG_SET through SY.admin (`node_control_config_set`): a running
                // node takes a config whose version passes its own, whole, onto its disk; a refusal
                // is the node's code, 422. One that does not run answers nothing.
                "node_control_config_set" => {
                    let node_name = text("node_name");
                    let unknown = state.unknown_config_field.clone();
                    let Some(node) = state.nodes.get_mut(&node_name) else {
                        return refused("NODE_NOT_FOUND");
                    };
                    if node.lifecycle != "RUNNING" {
                        return AdminOutcome::Unanswered(format!("{node_name} does not answer"));
                    }
                    let config = params["config"].clone();
                    let version = params["config_version"].as_u64().unwrap_or_default();
                    if version <= node.config_version {
                        return refused("stale_config_version");
                    }
                    if let Some(field) = unknown.filter(|field| {
                        config.get(field).is_some() || config["behavior"].get(field).is_some()
                    }) {
                        return AdminOutcome::Refused {
                            code: "invalid_config".to_string(),
                            detail: format!("Invalid payload.config: unknown field '{field}'"),
                            retryable: false,
                            payload: Value::Null,
                        };
                    }
                    node.config = config;
                    node.config_version = version;
                    AdminOutcome::Ok(json!({
                        "status": "ok",
                        "payload": {"node_name": node_name, "node_ok": true, "response": {"ok": true, "config_version": version}}
                    }))
                }
                // As the orchestrator's NODE_STATUS_GET (`get_node_status_flow`): a node with its
                // lifecycle, its config on disk and its identity from it, and a running node's
                // own extensions (only a running node is asked). A node a retire removed reads
                // `ok`, `UNKNOWN`, with neither config nor state, while its router's link state
                // still lists it; a name of which nothing is left is NODE_NOT_FOUND.
                "get_node_status" => {
                    let node_name = text("node_name");
                    let Some(node) = state.nodes.get(&node_name).cloned() else {
                        if !state.listed_gone.contains(&node_name) {
                            return refused("NODE_NOT_FOUND");
                        }
                        return AdminOutcome::Ok(json!({
                            "status": "ok",
                            "node_name": node_name,
                            "node_status": {
                                "lifecycle_state": "UNKNOWN",
                                "health_state": "UNKNOWN",
                                "health_source": "UNKNOWN",
                                "config": {"exists": false, "valid": false},
                                "state": {"exists": false},
                                "identity": {"ilk_id": null, "tenant_id": null}
                            }
                        }));
                    };
                    let running = node.lifecycle == "RUNNING";
                    let mut status = json!({
                        "lifecycle_state": node.lifecycle,
                        "health_state": if running { "HEALTHY" } else { "UNKNOWN" },
                        "config": {"exists": true, "valid": true},
                        "state": {"exists": false},
                        "identity": {"ilk_id": node.ilk_id, "tenant_id": node.tenant_id}
                    });
                    if !running {
                        return AdminOutcome::Ok(json!({
                            "status": "ok",
                            "node_name": node_name,
                            "node_status": status
                        }));
                    }
                    let mut extensions = serde_json::Map::new();
                    let person = state.person_status(&node);
                    if let Some(script) = state.connection_script.get_mut(&node.runtime) {
                        let mut connection = if script.len() > 1 {
                            script.remove(0)
                        } else {
                            script.first().cloned().unwrap_or(Value::Null)
                        };
                        // As the IO skeleton (docs/io/io-skeleton-v1.md row 10, FINDINGS A-537):
                        // an IO that works for a person writes its channel on it once its server
                        // took its login and identity confirms the person, and says `connected`
                        // only then; until then it connects still.
                        let unwritten = connection["state"] == "connected"
                            && person
                                .as_ref()
                                .is_some_and(|person| person["confirmed"] != json!(true));
                        if unwritten {
                            connection =
                                json!({"state": "connecting", "detail": LOGGED_IN_NOT_WRITTEN});
                        }
                        if !connection.is_null() {
                            extensions.insert("connection".to_string(), connection);
                        }
                    }
                    // As the IO skeleton: its channel does not run while it waits for its
                    // credential, and it says nothing of its person until it runs.
                    let waiting = extensions
                        .get("connection")
                        .is_some_and(|connection| connection["state"] == "waiting_credential");
                    if let Some(person) = person.filter(|_| !waiting) {
                        extensions.insert("person_ilk".to_string(), person);
                    }
                    // As the IO skeleton of a channel that is called in: the node's own word on
                    // its channel's door, with no address.
                    if state.called_in.contains(&node.runtime) {
                        extensions.insert(
                            "door".to_string(),
                            json!({
                                "open": true,
                                "last_refusal": null,
                                "calls": {"reached": 0, "passed": 0, "last_passed_ms_ago": null},
                            }),
                        );
                    }
                    if !extensions.is_empty() {
                        status["extensions"] = Value::Object(extensions);
                    }
                    AdminOutcome::Ok(json!({
                        "status": "ok",
                        "node_name": node_name,
                        "node_status": status
                    }))
                }
                // As SY.admin's read of the installation's public edge
                // (docs/edge-ingress-spec-v6.md §18.12): whether the channel's shared door is
                // open, its path on the edge and its public address.
                "get_channel_door" => {
                    let channel = text("channel");
                    let path = state.doors.get(&channel).cloned();
                    AdminOutcome::Ok(json!({
                        "channel": channel,
                        "edge_node": "SY.edge@ingress1",
                        "open": path.is_some(),
                        "url": path,
                        "public_url": path
                            .as_ref()
                            .map(|path| format!("https://hive.lab.test{path}")),
                    }))
                }
                "set_ilk_works_for" => {
                    let ilk_id = text("ilk_id");
                    let works_for = params["works_for"].as_str().map(str::to_string);
                    let work_role = params["work_role"].as_str().map(str::to_string);
                    match state.ilks.get_mut(&ilk_id) {
                        Some(ilk) => {
                            ilk.works_for = works_for;
                            ilk.work_role = work_role;
                            AdminOutcome::Ok(json!({"status": "ok"}))
                        }
                        None => refused("ILK_NOT_FOUND"),
                    }
                }
                "set_ilk_definition" => {
                    let ilk_id = text("ilk_id");
                    let definition = params["definition"].clone();
                    let strings = |field: &str| -> Vec<String> {
                        definition[field]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default()
                    };
                    let skill_hashes = strings("skill_hashes");
                    let handbook_hashes = strings("handbook_hashes");
                    match state.ilks.get_mut(&ilk_id) {
                        Some(ilk) => {
                            ilk.role_hash = definition["role_hash"].as_str().map(str::to_string);
                            ilk.personality_hash =
                                definition["personality_hash"].as_str().map(str::to_string);
                            ilk.skill_hashes = skill_hashes;
                            ilk.handbook_hashes = handbook_hashes;
                            AdminOutcome::Ok(json!({"status": "ok"}))
                        }
                        None => refused("ILK_NOT_FOUND"),
                    }
                }
                "vault_list" => {
                    let filter = &params["filter"];
                    let tenant = filter["tenant_id"].as_str().unwrap_or_default();
                    let resource = filter["resource_type"].as_str();
                    let prefix = filter["prefix"].as_str().unwrap_or_default();
                    let secrets: Vec<Value> = state
                        .secrets
                        .iter()
                        .filter(|(key, (t, r, _, _))| {
                            t == tenant
                                && resource.is_none_or(|resource| resource == r)
                                && key.starts_with(prefix)
                        })
                        .map(|(key, (t, r, owner, assigned))| {
                            let mut metadata = json!({"tenant_id": t, "resource_type": r});
                            if let Some(owner) = owner {
                                metadata["ilk"] = json!(owner);
                            }
                            if !assigned.is_empty() {
                                metadata["assigned_ilks"] = json!(assigned);
                            }
                            let has_value = !state.reserved.contains(key);
                            json!({"key": key, "metadata": metadata, "version": u8::from(has_value),
                                "has_value": has_value, "access_count": 0})
                        })
                        .collect();
                    AdminOutcome::Ok(json!({"status": "ok", "secrets": secrets}))
                }
                "vault_assign" => {
                    let key = text("key");
                    let assigned: Vec<String> = params["assigned_ilks"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    // As SY.vault's reservation (FINDINGS A-424): with a resource_type, a key that
                    // is not there is made for the nodes named, with no value; one there must be
                    // of that type.
                    let resource_type = params["resource_type"].as_str().map(str::to_string);
                    let has_value = !state.reserved.contains(&key);
                    match state.secrets.get_mut(&key) {
                        Some(secret)
                            if resource_type
                                .as_ref()
                                .is_some_and(|resource_type| *resource_type != secret.1) =>
                        {
                            refused("RESOURCE_TYPE_MISMATCH")
                        }
                        Some(secret) => {
                            secret.3 = assigned.clone();
                            AdminOutcome::Ok(json!({"status": "ok", "key": key,
                                "assigned_ilks": assigned, "has_value": has_value}))
                        }
                        None => match resource_type {
                            Some(resource_type) => {
                                let tenant = text("tenant_id");
                                state.secrets.insert(
                                    key.clone(),
                                    (tenant, resource_type, None, assigned.clone()),
                                );
                                state.reserved.insert(key.clone());
                                AdminOutcome::Ok(json!({"status": "ok", "key": key,
                                    "assigned_ilks": assigned, "has_value": false}))
                            }
                            None => refused("KEY_NOT_FOUND"),
                        },
                    }
                }
                // As the orchestrator's KILL_NODE: a stop keeps the node's files (it reads STOPPED;
                // a node that is not there is answered `not_found`, which SY.admin passes as a
                // success); a retire removes its instance and marks its ILK, and its name stays in
                // its router's link state until the router's next hello.
                "kill_node" => {
                    let node_name = text("node_name");
                    if params["retire_instance"] != json!(true) {
                        return match state.nodes.get_mut(&node_name) {
                            Some(node) => {
                                node.lifecycle = "STOPPED".to_string();
                                AdminOutcome::Ok(
                                    json!({"status": "ok", "state": "stopped", "node_name": node_name}),
                                )
                            }
                            None => AdminOutcome::Ok(
                                json!({"status": "not_found", "state": "not_found", "node_name": node_name}),
                            ),
                        };
                    }
                    let Some(node) = state.nodes.remove(&node_name) else {
                        return refused("NODE_NOT_FOUND");
                    };
                    state.listed_gone.insert(node_name.clone());
                    let marks = state.retire_marks;
                    if marks {
                        state.mark(&node.ilk_id);
                    }
                    AdminOutcome::Ok(json!({
                        "status": "ok",
                        "node_name": node_name,
                        "ilk_retired": marks,
                        "vault_secrets_kept": true
                    }))
                }
                // SY.wf-rules makes the WF node from its definition, and the orchestrator its ILK:
                // it names none, so identity registers the node on the active ILK that holds its
                // name, or a new one; a name only a marked ILK holds leaves the node not running
                // the definition (WF_NODE_NOT_DEPLOYED).
                "wf_rules_compile_apply" => {
                    let workflow = text("workflow_name");
                    let node_name = format!("WF.{workflow}@{}", call.target);
                    state.workflows.insert(
                        (call.target.clone(), workflow.clone()),
                        params["definition"].clone(),
                    );
                    if !state.nodes.contains_key(&node_name) {
                        let minted = format!("ilk:{}", uuid::Uuid::new_v4());
                        let Some(ilk_id) = state.register_node(&node_name, &minted) else {
                            return refused("WF_NODE_NOT_DEPLOYED");
                        };
                        state.nodes.insert(
                            node_name.clone(),
                            FakeNode {
                                hive: call.target.clone(),
                                lifecycle: "RUNNING".to_string(),
                                ilk_id: ilk_id.clone(),
                                tenant_id: text("tenant_id"),
                                runtime: format!("wf.{workflow}"),
                                config: json!({}),
                                ..FakeNode::default()
                            },
                        );
                        state.listed_gone.remove(&node_name);
                        let tenant_id = text("tenant_id");
                        state
                            .ilks
                            .entry(ilk_id.clone())
                            .or_insert_with(|| IlkView {
                                ilk_id,
                                ilk_type: "agent".to_string(),
                                tenant_id,
                                ..IlkView::default()
                            })
                            .handler_node = Some(node_name.clone());
                    }
                    AdminOutcome::Ok(json!({
                        "ok": true,
                        "node_name": format!("SY.wf-rules@{}", call.target),
                        "wf_node": {"node_name": node_name, "action": "restarted", "status": "ok"}
                    }))
                }
                // The workflow's delete, in its retire mode, removes its node and marks its ILK
                // (no longer active in the SHM), as a kill_node's retire does when it marks; its
                // name stays in its router's link state until the router's next hello.
                "wf_rules_delete" => {
                    let workflow = text("workflow_name");
                    if state
                        .workflows
                        .remove(&(call.target.clone(), workflow.clone()))
                        .is_none()
                    {
                        return refused("WORKFLOW_NOT_FOUND");
                    }
                    let node_name = format!("WF.{workflow}@{}", call.target);
                    let marks = state.retire_marks && params["retire"] == json!(true);
                    if let Some(node) = state.nodes.remove(&node_name) {
                        state.listed_gone.insert(node_name.clone());
                        if marks {
                            state.mark(&node.ilk_id);
                        }
                    }
                    AdminOutcome::Ok(json!({
                        "status": "ok",
                        "deleted": true,
                        "wf_node": {"node_name": node_name, "action": "deleted", "status": "ok"},
                        "packages_left": []
                    }))
                }
                // As SY.admin's ed_mailbox actions (docs/ed-system-mailbox-v1.md §3): the mail
                // server's data from its configuration; a mailbox made on the server, its password
                // put in the ED's key with a value, assigned to its IO alone; a name the server
                // holds is MAILBOX_TAKEN, and nothing is made.
                "ed_mailbox_status" => match state.mail_domain.clone() {
                    Some(domain) => AdminOutcome::Ok(json!({
                        "status": "ok",
                        "configured": true,
                        "domain": domain,
                        "server": crate::fixtures::mail_server(),
                    })),
                    None => AdminOutcome::Ok(json!({"status": "ok", "configured": false})),
                },
                "ed_mailbox_make" => {
                    let address = text("address");
                    let Some(domain) = state.mail_domain.clone() else {
                        return refused("MAILBOX_NOT_CONFIGURED");
                    };
                    if !address.ends_with(&format!("@{domain}")) {
                        return refused("MAILBOX_DOMAIN_CHANGED");
                    }
                    if state.mailboxes.contains_key(&address) {
                        return refused("MAILBOX_TAKEN");
                    }
                    let tenant = text("tenant_id");
                    let key = text("credential_key");
                    state.mailboxes.insert(address.clone(), tenant.clone());
                    state.secrets.insert(
                        key.clone(),
                        (tenant, "imap".to_string(), None, vec![text("assigned_ilk")]),
                    );
                    state.reserved.remove(&key);
                    AdminOutcome::Ok(
                        json!({"status": "ok", "address": address, "credential_key": key}),
                    )
                }
                // As SY.admin's delete (FINDINGS A-540): the mailbox off the server, then its
                // password's key out of the tenant's vault; one the server holds no more, or a key
                // the vault holds no more, is done, and the answer says what it found of each. The
                // key is an ED's mailbox key, and no other.
                "ed_mailbox_delete" => {
                    let address = text("address");
                    let key = text("credential_key");
                    if !key.starts_with(fluxbee_sdk::vault::ED_MAILBOX_KEY_PREFIX) {
                        return refused("INVALID_REQUEST");
                    }
                    let mailbox_found = state.mailboxes.remove(&address).is_some();
                    let key_found = state.secrets.remove(&key).is_some();
                    state.reserved.remove(&key);
                    AdminOutcome::Ok(json!({
                        "status": "ok",
                        "address": address,
                        "deleted": true,
                        "mailbox_found": mailbox_found,
                        "credential_key": key,
                        "key_found": key_found,
                    }))
                }
                // As SY.identity's ILK_DELETE: a mark, and one marked already is done. With the
                // reason `ed_removed`, an ED's removal (FINDINGS A-535), which is an ED's person's
                // alone: the mark frees every address the person holds, one marked before too.
                "delete_ilk" => {
                    let ilk_id = text("ilk_id");
                    let ed_removed = match params.get("reason").map(Value::as_str) {
                        None => false,
                        Some(Some("ed_removed")) => true,
                        Some(_) => return refused("INVALID_REQUEST"),
                    };
                    let held = state
                        .ilks
                        .get(&ilk_id)
                        .or_else(|| state.marked.get(&ilk_id));
                    let Some(is_virtual) = held.map(|ilk| ilk.is_virtual) else {
                        return refused("ILK_NOT_FOUND");
                    };
                    if ed_removed && !is_virtual {
                        return refused("INVALID_REQUEST");
                    }
                    let already_deleted = !state.mark(&ilk_id);
                    let mut answer = json!({"status": "ok", "already_deleted": already_deleted});
                    if ed_removed {
                        let before = state.identifiers.len();
                        state.identifiers.retain(|held| held.ilk_id != ilk_id);
                        answer["freed_identifiers"] = json!(before - state.identifiers.len());
                    }
                    AdminOutcome::Ok(answer)
                }
                other => refused(&format!("UNEXPECTED_{other}")),
            }
        }
    }

    #[async_trait]
    impl AdminApi for Fake {
        async fn call(&self, call: &AdminCall) -> AdminOutcome {
            let held = {
                let mut state = self.state.lock().expect("fake");
                let release = state
                    .held
                    .as_ref()
                    .filter(|(action, _)| *action == call.action)
                    .map(|(_, release)| std::sync::Arc::clone(release));
                if release.is_some() {
                    state.held_calls += 1;
                }
                release
            };
            if let Some(release) = held {
                release.notified().await;
            }
            self.answer(call)
        }
    }

    impl World for Fake {
        fn identity(&self) -> Result<Vec<IlkView>, String> {
            Ok(self
                .state
                .lock()
                .expect("fake")
                .ilks
                .values()
                .cloned()
                .collect())
        }
        fn tenant_status(&self, tenant_id: &str) -> Result<Option<String>, String> {
            Ok(self
                .state
                .lock()
                .expect("fake")
                .tenants
                .get(tenant_id)
                .cloned())
        }
        fn capacity(&self) -> Result<Capacity, String> {
            let state = self.state.lock().expect("fake");
            Ok(Capacity {
                workers: state.workers.clone(),
                total_remote_nodes: state.workers.iter().map(|w| w.node_count).sum(),
            })
        }
        /// A fake runtime holds one version, its current one.
        fn runtime_has_version(&self, runtime: &str, version: &str) -> Result<bool, String> {
            let state = self.state.lock().expect("fake");
            Ok(state
                .runtimes
                .get(runtime)
                .is_some_and(|current| version == RUNTIME_VERSION_CURRENT || current == version))
        }
        fn asset_present(&self, hash: &str) -> bool {
            self.state.lock().expect("fake").assets.contains_key(hash)
        }
        fn write_asset(&self, asset: &Value) -> Result<String, String> {
            let prepared = prepare_agent_asset(asset).map_err(|err| err.to_string())?;
            self.state
                .lock()
                .expect("fake")
                .assets
                .insert(prepared.hash.clone(), asset.clone());
            Ok(prepared.hash)
        }
        fn person_document(&self, ilk_id: &str, hash16: &str) -> DocumentRead {
            match self
                .state
                .lock()
                .expect("fake")
                .documents
                .get(&format!("{ilk_id}/{hash16}"))
            {
                Some(document) => DocumentRead::Found(document.clone()),
                None => DocumentRead::NotYet,
            }
        }
        fn now_ms(&self) -> u64 {
            let mut state = self.state.lock().expect("fake");
            state.now_ms += 1;
            state.now_ms
        }
    }
}
