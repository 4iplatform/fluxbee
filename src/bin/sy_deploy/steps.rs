//! The step builder (docs/digital-executive-v1-stage-2.md §3, §5.2): from the desired state and
//! what runs, the SY.admin actions still missing, in order, with their exact arguments. One builder
//! for every source: a new kind of part is one more section here.
//!
//! The plain ED's seven steps, from nothing: the ED and its document first; then its conscious, its
//! assets, its launch (which makes its ILK), its relation and its definition; then the record. A
//! part's nodes go in the package's order, each with its relation, then the keys. What runs already
//! is not sent again: a retry converges, it does not replay (§5.2).
//!
//! A WF node (stage 3 §4) is deployed by `wf_rules_compile_apply`, its definition with the blanks
//! in place, which SY.wf-rules makes its node from; its ILK is the orchestrator's, so the plan stops
//! there and SY.deploy reads the node again (`read_node`) before its relation. A capability's door
//! has its document written right after its relation (`set_capability_document`,
//! docs/digital-executive-v1-layer-3.md §14, step 4): its package's particular responsibilities,
//! unless the identity SHM holds that document's hash already, so an upgrade or a going back
//! writes it only when it changed.
//!
//! An ED is born with its system mailbox (docs/ed-system-mailbox-v1.md): its first step makes it
//! (`ed_mailbox_make`: SY.admin makes its password, asks the mail server's service, and puts the
//! password in the tenant's vault given to the mailbox's IO), unless its key holds a value already,
//! so a retry never makes it twice; a refusal or no answer stops the birth there, nothing made. The
//! ED's person carries the mailbox's address (`create_virtual_person`), its conscious comes next and
//! then the mailbox's IO, which carries the ED. A customer's mailbox, and every other channel, is a
//! later deployment into its grouping. A connection (stage 4 §2.4) brings its IO first: its launch, its key (its
//! credential's, reserved for it when the tenant holds none yet: docs/io/io-email-imap-v1.md §4),
//! then its relation, and only then, when its status reports one, its connection checked
//! (`check_connection`): an IO says `connected` once its server took its login and identity holds
//! its channel, which it writes for the ED it works for (docs/io/io-skeleton-v1.md row 10,
//! FINDINGS A-537), so a check before the relation would never read it. Each run checks once: the
//! check stands until its record holds what it read, so a retry never checks again, and an
//! upgrade's or a going back's start clears it.
//!
//! A node whose name a removed deployment of its grouping left (FINDINGS A-373) takes back that
//! node's retired ILK:
//! `restore_ilk` right before its launch (`run_node` on that ILK) or, for a WF,
//! before its compile (the orchestrator registers the WF's node on the active ILK that holds its
//! name), unless the identity SHM holds the ILK active already.
//!
//! Before the record goes active, each IO that carries a person (a channel of its ED) has its
//! status read until it says identity confirms that person (`check_person`, FINDINGS A-382), so
//! its first messages already name the ED; one whose status said so already is not read again.
//!
//! An upgrade's or a going back's run is in place (docs/deployment-versions-v1.md §3.2): the same
//! ILKs, and the person and its document never written again. A node that runs and was last given
//! another config takes the new one live (`node_control_config_set`), and restarts after its
//! relation and its definition only where its runtime reads what changed at its start
//! (`restart_needed`, D8); a WF given another definition is compiled again. A node the version adds
//! is launched as any; one it drops is retired (`retire_node`), its ILK marked, never purged. A
//! connection's order that changes nothing is the order to try again (FINDINGS A-538): its start
//! forgets what its IO was last given, so the run gives it its config again, once, which is a new
//! instance of its channel and one login, and checks its connection again.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{json, Value};

use json_router::agent_assets::sha256_hex;
use json_router::solution_package::{canonical_bytes, NODE_IO, RUNTIME_AI_GENERIC};

use crate::desired::{DesiredConnection, DesiredNode, DesiredState};
use crate::world::{AdminCall, IlkView};

/// How long SY.deploy waits for one SY.admin action: longer than SY.admin's own wait on the
/// orchestrator and on SY.identity (30 s), so it never gives up while SY.admin's call still runs.
pub const ACTION_WAIT: Duration = Duration::from_secs(40);

/// A `kill_node`'s wait: SY.admin's is 180 s, for a teardown or a retire on a spoke.
pub const KILL_WAIT: Duration = Duration::from_secs(190);

/// A `wf_rules_compile_apply`'s and a `wf_rules_delete`'s wait: SY.admin's on SY.wf-rules is 75 s.
pub const WF_WAIT: Duration = Duration::from_secs(90);

/// SY.admin's own hive, where every identity and vault action goes.
pub const MOTHERBEE: &str = "motherbee";

/// An `ed_mailbox_make`'s and an `ed_mailbox_delete`'s wait: SY.admin's on the mail server's
/// service and on SY.vault, each under 30 s.
pub const MAILBOX_WAIT: Duration = Duration::from_secs(70);

/// A node as SY.admin's `get_node_status` sees it (`runner::node_absent`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum NodePresence {
    /// Its hive holds no instance of it: `NODE_NOT_FOUND`, or a status with neither its config nor
    /// its state on disk and its unit not running (a node retired a moment ago, FINDINGS A-373).
    #[default]
    Absent,
    /// The node is there, in this lifecycle state (`RUNNING`, `STOPPED`, ...).
    Present(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeObserved {
    pub presence: NodePresence,
    /// Its ILK in the identity SHM, once registered.
    pub ilk: Option<IlkView>,
    /// The ILK its status names (`node_status.identity.ilk_id`): a WF's, which the orchestrator
    /// mints.
    pub status_ilk: Option<String>,
    /// Whether its status says identity confirms the person it carries
    /// (`node_status.extensions.person_ilk`: `confirmed`, for the person its relation names).
    pub person_confirmed: bool,
}

/// What runs, as SY.deploy reads it before it builds the steps (§5.2): the ILKs, the document's
/// hash, the relations and the definitions' hashes in the SHM; the assets on disk; the nodes
/// through `get_node_status`; the assignments through `vault_list`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    pub person: Option<IlkView>,
    pub nodes: BTreeMap<String, NodeObserved>,
    pub assets_present: BTreeSet<String>,
    /// Each key's assigned ILKs.
    pub vault_assigned: BTreeMap<String, Vec<String>>,
    /// The keys that hold a value: the system mailbox is made once its key holds one.
    pub vault_valued: BTreeSet<String>,
    /// What each node was last given, by its role, as its record keeps it (D8): an AI's or an IO's
    /// config, a WF's definition. A run in place compares it with what its target gives.
    pub given: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepKind {
    /// The ED's system mailbox made (`ed_mailbox_make`, docs/ed-system-mailbox-v1.md), its
    /// password in the tenant's vault given to its IO: the birth's first step.
    MakeMailbox,
    CreatePerson,
    SetDocument,
    /// Writes the node's assets that are not on disk.
    WriteAssets {
        role: String,
        hashes: Vec<String>,
    },
    RunNode {
        role: String,
    },
    /// A retired ILK a node of a removed deployment left, taken back (`restore_ilk`, FINDINGS
    /// A-373) before its node is launched on it. One identity no longer holds
    /// (purged) is replaced by a new one, and the plan is made again.
    RestoreIlk {
        role: String,
    },
    /// A WF's definition compiled and applied, its node made by SY.wf-rules.
    CompileWorkflow {
        role: String,
    },
    /// The nodes read again before the plan goes on: a WF's ILK is known once its node runs.
    Reobserve {
        role: String,
    },
    /// A WF that runs and whose status names no ILK yet: tried again.
    AwaitIlk {
        role: String,
    },
    StartNode {
        role: String,
    },
    /// A connection's IO's status read until it says a state of its connection that is not
    /// `connecting` (docs/io/io-email-imap-v1.md §4): recorded, and the run goes on.
    CheckConnection {
        role: String,
    },
    SetWorksFor {
        role: String,
    },
    /// An IO's status read until it says identity confirms the person it carries (FINDINGS
    /// A-382): within `Timings::person_wait`, else `PERSON_NOT_CONFIRMED`, tried again.
    CheckPerson {
        role: String,
    },
    SetDefinition {
        role: String,
    },
    /// A capability's door's document written to its ILK (`set_capability_document`,
    /// docs/digital-executive-v1-layer-3.md §14, step 4), right after its relation.
    SetCapabilityDocument {
        role: String,
    },
    VaultAssign {
        key: String,
    },
    /// A node that runs, given a new config live (`node_control_config_set`, D8); `restart` when its
    /// runtime reads what changed at its start, and a `RestartNode` follows.
    SetConfig {
        role: String,
        restart: bool,
    },
    /// A node restarted to read its new config (`restart_node`), after its relation and its
    /// definition.
    RestartNode {
        role: String,
    },
    /// A node the run's version drops, retired as a removal retires it: its ILK marked, never
    /// purged (docs/deployment-versions-v1.md §3.2).
    RetireNode {
        role: String,
    },
    /// The record goes `active`.
    RecordActive,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    /// Its name in the journal and in a failure.
    pub label: String,
    /// The SY.admin action it sends; `None` for a step SY.deploy does itself.
    pub call: Option<AdminCall>,
}

fn admin(action: &str, target: &str, params: Value, timeout: Duration) -> Option<AdminCall> {
    Some(AdminCall {
        action: action.to_string(),
        target: target.to_string(),
        params,
        timeout,
    })
}

fn step(kind: StepKind, label: String, call: Option<AdminCall>) -> Step {
    Step { kind, label, call }
}

fn start_step(node: &DesiredNode, hive: &str) -> Step {
    step(
        StepKind::StartNode {
            role: node.role.clone(),
        },
        format!("start_node:{}", node.role),
        admin(
            "start_node",
            hive,
            json!({"node_name": node.node_name}),
            ACTION_WAIT,
        ),
    )
}

/// Whether a node must restart to take a new config after its CONFIG_SET (D8), until the runtimes'
/// config types say it (Release 3): ai.generic swaps its `behavior` live and reads every other key
/// (its `speaks_as`, its `runtime`) at its start; a node on the IO skeleton applies a whole config
/// live, with a new instance of its channel. Any other runtime restarts, and so does a node whose
/// last config is not known.
pub fn restart_needed(kind: &str, runtime: &str, before: Option<&Value>, after: &Value) -> bool {
    if kind == NODE_IO {
        return false;
    }
    if runtime != RUNTIME_AI_GENERIC {
        return true;
    }
    let (Some(before), Some(after)) = (before.and_then(Value::as_object), after.as_object()) else {
        return true;
    };
    before
        .keys()
        .chain(after.keys())
        .filter(|key| key.as_str() != "behavior")
        .any(|key| before.get(key) != after.get(key))
}

/// The CONFIG_SET of a node's new config (D8): the whole config, in place of the one it runs. Its
/// `config_version` is stamped when it is sent (`runner::stamped`), past the one the node holds.
fn config_set_call(node: &DesiredNode) -> Option<AdminCall> {
    let mut params = json!({
        "node_name": node.node_name,
        "schema_version": 1,
        "config_version": 0,
        "apply_mode": "replace",
        "config": node.config,
        "requested_by": "SY.deploy",
    });
    // ai.generic routes a CONFIG_SET by its subsystem; the IO skeleton takes none.
    if node.runtime == RUNTIME_AI_GENERIC {
        params["subsystem"] = json!("ai_node");
    }
    admin("node_control_config_set", node.hive(), params, ACTION_WAIT)
}

/// A node that runs and was last given another config, in a run in place: its new config live,
/// and whether it restarts after.
fn push_config(
    steps: &mut Vec<Step>,
    desired: &DesiredState,
    node: &DesiredNode,
    seen: Option<&NodeObserved>,
    observed: &Observed,
) -> bool {
    let running = matches!(
        seen.map(|seen| &seen.presence),
        Some(NodePresence::Present(_))
    );
    let given = observed.given.get(&node.role);
    if !desired.in_place || !running || given == Some(&node.config) {
        return false;
    }
    let restart = restart_needed(&node.kind, &node.runtime, given, &node.config);
    steps.push(step(
        StepKind::SetConfig {
            role: node.role.clone(),
            restart,
        },
        format!("node_control_config_set:{}", node.role),
        config_set_call(node),
    ));
    restart
}

fn restart_step(node: &DesiredNode) -> Step {
    step(
        StepKind::RestartNode {
            role: node.role.clone(),
        },
        format!("restart_node:{}", node.role),
        admin(
            "restart_node",
            node.hive(),
            json!({"node_name": node.node_name}),
            ACTION_WAIT,
        ),
    )
}

/// Each node the run's version drops, retired (docs/deployment-versions-v1.md §3.2).
fn push_retires(steps: &mut Vec<Step>, desired: &DesiredState) {
    for node in &desired.dropped {
        steps.push(step(
            StepKind::RetireNode {
                role: node.role.clone(),
            },
            format!("retire_node:{}", node.role),
            None,
        ));
    }
}

/// Whether identity holds the node's relation already: whom it works for, and as what.
fn related(node: &DesiredNode, ilk: Option<&IlkView>) -> bool {
    node.relation.as_ref().is_none_or(|relation| {
        ilk.is_some_and(|ilk| {
            ilk.works_for == relation.works_for
                && ilk.work_role.as_deref() == Some(relation.work_role.as_str())
        })
    })
}

/// The node's relation, unless identity holds it already: whom it works for (the ED, or nobody
/// for the door of a capability of every ED) and as what.
fn push_relation(steps: &mut Vec<Step>, node: &DesiredNode, ilk: Option<&IlkView>) {
    let Some(relation) = &node.relation else {
        return;
    };
    if !related(node, ilk) {
        steps.push(step(
            StepKind::SetWorksFor {
                role: node.role.clone(),
            },
            format!("set_ilk_works_for:{}", node.role),
            admin(
                "set_ilk_works_for",
                MOTHERBEE,
                json!({
                    "ilk_id": node.ilk_id,
                    "works_for": relation.works_for,
                    "work_role": relation.work_role,
                }),
                ACTION_WAIT,
            ),
        ));
    }
}

/// A capability's door's document (docs/digital-executive-v1-layer-3.md §14, step 4), unless the
/// identity SHM holds its hash already: the 16-hex prefix of the SHA-256 of its canonical bytes, as
/// SY.identity takes it. The door's relation comes first: identity keeps a capability's document
/// only on an agent ILK whose work_role is capability.
fn push_capability_document(steps: &mut Vec<Step>, node: &DesiredNode, ilk: Option<&IlkView>) {
    let Some(document) = &node.capability_document else {
        return;
    };
    let hash = sha256_hex(&canonical_bytes(document));
    if ilk.and_then(|ilk| ilk.document_hash.as_deref()) == hash.get(..16) {
        return;
    }
    steps.push(step(
        StepKind::SetCapabilityDocument {
            role: node.role.clone(),
        },
        format!("set_capability_document:{}", node.role),
        admin(
            "set_capability_document",
            MOTHERBEE,
            json!({"ilk_id": node.ilk_id, "document": document}),
            ACTION_WAIT,
        ),
    ));
}

/// A revived node's ILK restored (FINDINGS A-373), unless the identity SHM holds it active: what
/// comes right before the node is launched on it. Identity refuses to register a node on a name a
/// marked ILK holds (`ILK_DELETED`), and registers it on the active ILK that holds the name.
fn push_restore(
    steps: &mut Vec<Step>,
    desired: &DesiredState,
    node: &DesiredNode,
    seen: Option<&NodeObserved>,
) {
    if !node.revived || node.ilk_id.is_empty() || seen.is_some_and(|seen| seen.ilk.is_some()) {
        return;
    }
    steps.push(step(
        StepKind::RestoreIlk {
            role: node.role.clone(),
        },
        format!("restore_ilk:{}", node.role),
        admin(
            "restore_ilk",
            MOTHERBEE,
            json!({"ilk_id": node.ilk_id, "tenant_id": desired.tenant_id}),
            ACTION_WAIT,
        ),
    ));
}

/// The node's launch, unless it runs: `run_node` (a revived node's ILK restored first), or
/// `start_node` for one that is stopped.
fn push_launch(
    steps: &mut Vec<Step>,
    desired: &DesiredState,
    node: &DesiredNode,
    seen: Option<&NodeObserved>,
) {
    let hive = node.hive();
    match seen.map(|seen| &seen.presence) {
        None | Some(NodePresence::Absent) => {
            push_restore(steps, desired, node, seen);
            steps.push(step(
                StepKind::RunNode {
                    role: node.role.clone(),
                },
                format!("run_node:{}", node.role),
                admin(
                    "run_node",
                    hive,
                    json!({
                        "node_name": node.node_name,
                        "runtime": node.runtime,
                        "runtime_version": node.runtime_version,
                        "tenant_id": desired.tenant_id,
                        "ilk_id": node.ilk_id,
                        "config": node.config,
                    }),
                    ACTION_WAIT,
                ),
            ))
        }
        Some(NodePresence::Present(lifecycle)) if lifecycle == "STOPPED" => {
            steps.push(start_step(node, hive))
        }
        Some(NodePresence::Present(_)) => {}
    }
}

/// The founded person and its document: the person with its names and its email, unless the SHM
/// holds it; its document at its birth only, while the person has none. After the birth the
/// document is the ED's truth, which an edit changes (`set_person_document`'s settings), so a run
/// of the founding deployment never writes it again (docs/digital-executive-v1-cloud-asks.md §1.3).
fn push_person(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    // An upgrade or a going back never writes the person or its document again (§3.2): identity
    // holds them since the birth, and an edit changes them there.
    let Some(person) = desired.person.as_ref().filter(|_| !desired.in_place) else {
        return;
    };
    let document = step(
        StepKind::SetDocument,
        "set_person_document".to_string(),
        admin(
            "set_person_document",
            MOTHERBEE,
            json!({"ilk_id": person.ilk_id, "document": person.document}),
            ACTION_WAIT,
        ),
    );
    match &observed.person {
        None => {
            let mut params = json!({
                "tenant_id": desired.tenant_id,
                "display_name": person.display_name,
                "ilk_id": person.ilk_id,
                "email": person.email,
            });
            if let Some(company) = &person.company_name {
                params["company_name"] = json!(company);
            }
            steps.push(step(
                StepKind::CreatePerson,
                "create_virtual_person".to_string(),
                admin("create_virtual_person", MOTHERBEE, params, ACTION_WAIT),
            ));
            steps.push(document);
        }
        Some(ilk) => {
            if ilk.document_hash.is_none() {
                steps.push(document);
            }
        }
    }
}

/// The ED's system mailbox (docs/ed-system-mailbox-v1.md), the birth's first step, unless its key
/// holds a value: SY.admin made it then, the password put with it. Never in a run in place: the
/// mailbox is made once, at the birth.
fn push_mailbox(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    let Some(mailbox) = desired.mailbox.as_ref().filter(|_| !desired.in_place) else {
        return;
    };
    if observed.vault_valued.contains(&mailbox.credential_key) {
        return;
    }
    steps.push(step(
        StepKind::MakeMailbox,
        "ed_mailbox_make".to_string(),
        admin(
            "ed_mailbox_make",
            MOTHERBEE,
            json!({
                "tenant_id": desired.tenant_id,
                "address": mailbox.address,
                "credential_key": mailbox.credential_key,
                "assigned_ilk": mailbox.assigned_ilk,
            }),
            MAILBOX_WAIT,
        ),
    ));
}

/// Whether the plan stops at a node: a WF compiled, to be read again, or one whose ILK is not
/// known yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Go,
    Stop,
}

/// A WF's definition compiled and applied, its node made or restarted by SY.wf-rules.
fn compile_step(desired: &DesiredState, node: &DesiredNode) -> Step {
    step(
        StepKind::CompileWorkflow {
            role: node.role.clone(),
        },
        format!("wf_rules_compile_apply:{}", node.role),
        admin(
            "wf_rules_compile_apply",
            node.hive(),
            json!({
                "workflow_name": crate::ids::workflow_name(&node.node_name),
                "definition": node.workflow,
                "auto_spawn": true,
                "tenant_id": desired.tenant_id,
            }),
            WF_WAIT,
        ),
    )
}

/// Each node in the package's order: its assets, its launch (or, in place, its new config), its
/// relation and its definition, then its restart when its new config needs one; a WF by its
/// compile, read again before its relation, and a capability's door's document after it.
fn push_nodes(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) -> Flow {
    for node in &desired.nodes {
        let seen = observed.nodes.get(&node.role);
        let ilk = seen.and_then(|seen| seen.ilk.as_ref());
        if let Some(definition) = &node.definition {
            let missing: Vec<String> = definition
                .assets()
                .into_iter()
                .map(|asset| asset.hash.clone())
                .filter(|hash| !observed.assets_present.contains(hash))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if !missing.is_empty() {
                steps.push(step(
                    StepKind::WriteAssets {
                        role: node.role.clone(),
                        hashes: missing,
                    },
                    format!("write_assets:{}", node.role),
                    None,
                ));
            }
        }
        let hive = node.hive();
        if node.is_wf() {
            match seen.map(|seen| &seen.presence) {
                None | Some(NodePresence::Absent) => {
                    // A revived door's ILK first: SY.wf-rules launches its node with no ILK, and
                    // the orchestrator registers it on the active ILK that holds its name.
                    push_restore(steps, desired, node, seen);
                    steps.push(compile_step(desired, node));
                    steps.push(step(
                        StepKind::Reobserve {
                            role: node.role.clone(),
                        },
                        format!("read_node:{}", node.role),
                        None,
                    ));
                    return Flow::Stop;
                }
                Some(NodePresence::Present(lifecycle)) if lifecycle == "STOPPED" => {
                    steps.push(start_step(node, hive))
                }
                Some(NodePresence::Present(_)) => {}
            }
            // A WF given another definition in a run in place is compiled again: SY.wf-rules
            // restarts its node, on the ILK it holds.
            if desired.in_place && observed.given.get(&node.role) != node.workflow.as_ref() {
                steps.push(compile_step(desired, node));
            }
            if node.ilk_id.is_empty() {
                steps.push(step(
                    StepKind::AwaitIlk {
                        role: node.role.clone(),
                    },
                    format!("await_ilk:{}", node.role),
                    None,
                ));
                return Flow::Stop;
            }
            push_relation(steps, node, ilk);
            push_capability_document(steps, node, ilk);
            continue;
        }
        push_launch(steps, desired, node, seen);
        let restart = push_config(steps, desired, node, seen, observed);
        push_relation(steps, node, ilk);
        if let Some(definition) = &node.definition {
            let hashes = |assets: &[crate::desired::DesiredAsset]| -> Vec<String> {
                assets.iter().map(|asset| asset.hash.clone()).collect()
            };
            let defined = ilk.is_some_and(|ilk| {
                ilk.role_hash.as_deref()
                    == definition.role.as_ref().map(|asset| asset.hash.as_str())
                    && ilk.skill_hashes == hashes(&definition.skills)
                    && ilk.handbook_hashes == hashes(&definition.handbooks)
                    && ilk.personality_hash.as_deref()
                        == definition
                            .personality
                            .as_ref()
                            .map(|asset| asset.hash.as_str())
            });
            if !defined {
                steps.push(step(
                    StepKind::SetDefinition {
                        role: node.role.clone(),
                    },
                    format!("set_ilk_definition:{}", node.role),
                    admin(
                        "set_ilk_definition",
                        MOTHERBEE,
                        json!({"ilk_id": node.ilk_id, "definition": definition.definition_value()}),
                        ACTION_WAIT,
                    ),
                ));
            }
        }
        if restart {
            steps.push(restart_step(node));
        }
    }
    Flow::Go
}

/// Each key given to its node, unless it is assigned already.
fn push_vault(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for entry in &desired.vault {
        let assigned = observed
            .vault_assigned
            .get(&entry.key)
            .is_some_and(|ilks| ilks.iter().any(|ilk| ilk == &entry.ilk_id));
        if !assigned {
            let mut params = json!({
                "key": entry.key,
                "tenant_id": desired.tenant_id,
                "assigned_ilks": [entry.ilk_id],
            });
            // A connection's own credential, which the order does not require: SY.vault reserves
            // its key for the IO when the tenant holds none yet, and checks its type when it does.
            if entry.reserve {
                params["resource_type"] = json!(entry.resource_type);
            }
            steps.push(step(
                StepKind::VaultAssign {
                    key: entry.key.clone(),
                },
                format!("vault_assign:{}", entry.node_role),
                admin("vault_assign", MOTHERBEE, params, ACTION_WAIT),
            ));
        }
    }
}

fn record_active() -> Step {
    step(StepKind::RecordActive, "record_active".to_string(), None)
}

/// Each IO that carries a person (a channel of its ED) read until its status says identity
/// confirms that person (FINDINGS A-382), unless the status said so when the try began: the
/// record goes active only then, so the IO's first messages name the ED as `dst_ilk`.
fn push_person_checks(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for node in desired.nodes.iter().filter(|node| node.carries_person()) {
        let confirmed = observed
            .nodes
            .get(&node.role)
            .is_some_and(|seen| seen.person_confirmed);
        if !confirmed {
            steps.push(step(
                StepKind::CheckPerson {
                    role: node.role.clone(),
                },
                format!("check_person:{}", node.role),
                None,
            ));
        }
    }
}

/// A connection's IO first (stage 4 §2.4): its launch, or its config when a run in place gives it
/// another or gives it again, and its key.
fn push_connection_io(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for node in &desired.nodes {
        let seen = observed.nodes.get(&node.role);
        push_launch(steps, desired, node, seen);
        if push_config(steps, desired, node, seen, observed) {
            steps.push(restart_step(node));
        }
    }
    push_vault(steps, desired, observed);
}

/// A connection checked, once a run, when its IO's status reports one: after its relation, since
/// its IO says `connected` only once identity holds its channel, which it writes for the ED it
/// works for (docs/io/io-skeleton-v1.md row 10, FINDINGS A-537).
fn push_connection_check(steps: &mut Vec<Step>, connection: &DesiredConnection) {
    if connection.reports_connection && !connection.checked {
        steps.push(step(
            StepKind::CheckConnection {
                role: connection.role.clone(),
            },
            format!("check_connection:{}", connection.role),
            None,
        ));
    }
}

/// A connection's relations: its IO works for the ED, as its channel.
fn push_connection_relations(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for node in &desired.nodes {
        let ilk = observed
            .nodes
            .get(&node.role)
            .and_then(|seen| seen.ilk.as_ref());
        push_relation(steps, node, ilk);
    }
}

/// The steps still missing, in order, the record's last; or, while a WF's ILK is not known yet,
/// up to the read of its node. A connection's: its IO, its key, its relation, then its connection
/// checked once a run (until its record holds what the check read). The nodes a run in place
/// drops are retired after the keys. Each IO that carries a person is read until identity
/// confirms it, right before the record.
pub fn build_steps(desired: &DesiredState, observed: &Observed) -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(connection) = &desired.connection {
        push_connection_io(&mut steps, desired, observed);
        push_connection_relations(&mut steps, desired, observed);
        push_connection_check(&mut steps, connection);
        push_retires(&mut steps, desired);
        push_person_checks(&mut steps, desired, observed);
        steps.push(record_active());
        return steps;
    }
    push_mailbox(&mut steps, desired, observed);
    push_person(&mut steps, desired, observed);
    if push_nodes(&mut steps, desired, observed) == Flow::Stop {
        return steps;
    }
    push_vault(&mut steps, desired, observed);
    push_retires(&mut steps, desired);
    push_person_checks(&mut steps, desired, observed);
    steps.push(record_active());
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desired::desired_state;
    use crate::desired::tests::{
        billing_record, founding_record, mailbox_record, AGENT, CONNECTOR, CONSCIOUS, ED_MAILBOX,
        ED_MAILBOX_KEY, MAILBOX, PERSON,
    };
    use crate::fixtures::{billing, billing_responsible, email_imap, plain_ed};

    fn desired() -> DesiredState {
        desired_state(&plain_ed(), &founding_record()).expect("desired")
    }

    fn labels(steps: &[Step]) -> Vec<String> {
        steps.iter().map(|step| step.label.clone()).collect()
    }

    /// Everything the plain ED's deployment makes, as the SHM, the disk, the nodes and the vault
    /// show it once it is done.
    fn all_done(desired: &DesiredState) -> Observed {
        let definition = desired.nodes[0].definition.as_ref().expect("definition");
        let node_ilk = |node: &DesiredNode, defined: bool| IlkView {
            ilk_id: node.ilk_id.clone(),
            ilk_type: "agent".to_string(),
            works_for: Some(PERSON.to_string()),
            work_role: Some(node.work_role.clone()),
            role_hash: defined.then(|| definition.role.as_ref().expect("role").hash.clone()),
            handbook_hashes: if defined {
                definition
                    .handbooks
                    .iter()
                    .map(|asset| asset.hash.clone())
                    .collect()
            } else {
                Vec::new()
            },
            personality_hash: defined.then(|| {
                definition
                    .personality
                    .as_ref()
                    .expect("personality")
                    .hash
                    .clone()
            }),
            ..IlkView::default()
        };
        Observed {
            person: Some(IlkView {
                ilk_id: PERSON.to_string(),
                ilk_type: "human".to_string(),
                is_virtual: true,
                // It has its document: the hash an edit gave it, whatever it is.
                document_hash: Some("0123456789abcdef".to_string()),
                ..IlkView::default()
            }),
            nodes: BTreeMap::from([
                (
                    "conscious".to_string(),
                    NodeObserved {
                        presence: NodePresence::Present("RUNNING".to_string()),
                        ilk: Some(node_ilk(&desired.nodes[0], true)),
                        status_ilk: None,
                        person_confirmed: false,
                    },
                ),
                (
                    "mailbox".to_string(),
                    NodeObserved {
                        presence: NodePresence::Present("RUNNING".to_string()),
                        ilk: Some(IlkView {
                            ilk_id: ED_MAILBOX.to_string(),
                            ilk_type: "agent".to_string(),
                            works_for: Some(PERSON.to_string()),
                            work_role: Some("channel".to_string()),
                            ..IlkView::default()
                        }),
                        status_ilk: None,
                        person_confirmed: true,
                    },
                ),
            ]),
            assets_present: definition
                .assets()
                .iter()
                .map(|asset| asset.hash.clone())
                .collect(),
            vault_assigned: BTreeMap::from([(
                ED_MAILBOX_KEY.to_string(),
                vec![ED_MAILBOX.to_string()],
            )]),
            vault_valued: BTreeSet::from([ED_MAILBOX_KEY.to_string()]),
            given: BTreeMap::new(),
        }
    }

    #[test]
    fn from_nothing_the_plain_ed_takes_its_steps_in_order() {
        let desired = desired();
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "ed_mailbox_make",
                "create_virtual_person",
                "set_person_document",
                "write_assets:conscious",
                "run_node:conscious",
                "set_ilk_works_for:conscious",
                "set_ilk_definition:conscious",
                "run_node:mailbox",
                "set_ilk_works_for:mailbox",
                "vault_assign:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        let call = |n: usize| steps[n].call.clone().expect("an admin call");
        // Its system mailbox first, its password given to its IO at once
        // (docs/ed-system-mailbox-v1.md).
        let make = call(0);
        assert_eq!(make.target, "motherbee");
        assert_eq!(make.timeout, MAILBOX_WAIT);
        assert_eq!(
            make.params,
            json!({
                "tenant_id": desired.tenant_id,
                "address": "laura@lab.test",
                "credential_key": ED_MAILBOX_KEY,
                "assigned_ilk": ED_MAILBOX,
            })
        );
        // The ED is born with its mailbox's address.
        let create = call(1);
        assert_eq!(create.target, "motherbee");
        assert_eq!(
            create.params,
            json!({
                "tenant_id": desired.tenant_id,
                "display_name": "Laura Gómez",
                "company_name": "Acme",
                "ilk_id": PERSON,
                "email": "laura@lab.test",
            })
        );
        let document = call(2);
        assert_eq!(document.params["ilk_id"], json!(PERSON));
        assert_eq!(document.params["document"]["short_id"], json!("ed4qm7k2xa"));
        assert!(document.params["document"].get("channels").is_none());
        let StepKind::WriteAssets { hashes, .. } = &steps[3].kind else {
            panic!("assets")
        };
        // Its role, its two handbooks and its personality.
        assert_eq!(hashes.len(), 4);
        let run = call(4);
        assert_eq!(run.target, "worker1");
        assert_eq!(run.timeout, ACTION_WAIT);
        assert_eq!(
            run.params,
            json!({
                "node_name": "AI.ed4qm7k2xa@worker1",
                "runtime": "ai.generic",
                // Its package's version, `current`: SY.deploy pins none (FINDINGS A-417).
                "runtime_version": "current",
                "tenant_id": desired.tenant_id,
                "ilk_id": CONSCIOUS,
                "config": {
                    "behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"},
                    "speaks_as": PERSON,
                    "system_mailbox": "IO.imap.ed4qm7k2xa.laura_lab.test@worker1"
                },
            })
        );
        assert_eq!(
            call(5).params,
            json!({"ilk_id": CONSCIOUS, "works_for": PERSON, "work_role": "conscious"})
        );
        assert_eq!(call(6).params["definition"]["skill_hashes"], json!([]));
        let io = call(7);
        assert_eq!(
            io.params["node_name"],
            json!("IO.imap.ed4qm7k2xa.laura_lab.test@worker1")
        );
        assert_eq!(io.params["runtime"], json!("io.email.imap"));
        assert_eq!(
            call(8).params,
            json!({"ilk_id": ED_MAILBOX, "works_for": PERSON, "work_role": "channel"})
        );
        // Given already by the making, assigned again alike: no resource type, nothing reserved.
        assert_eq!(
            call(9).params,
            json!({"key": ED_MAILBOX_KEY, "tenant_id": desired.tenant_id, "assigned_ilks": [ED_MAILBOX]})
        );
        assert!(steps[10].call.is_none() && steps[11].call.is_none());
        // The conscious carries no person: only a channel IO does, its mailbox's.
        assert!(!desired.nodes[0].carries_person());
        assert!(desired.nodes[1].carries_person());
        // Its mailbox made, its key holds a value: never made again, even with its IO not there.
        let mut made = Observed::default();
        made.vault_valued.insert(ED_MAILBOX_KEY.to_string());
        assert_eq!(
            labels(&build_steps(&desired, &made))[0],
            "create_virtual_person"
        );
    }

    #[test]
    fn what_runs_already_is_not_sent_again() {
        let desired = desired();
        let done = all_done(&desired);
        assert_eq!(labels(&build_steps(&desired, &done)), ["record_active"]);

        // The person and its document there, the conscious launched but not related.
        let mut partial = done.clone();
        let ilk = partial
            .nodes
            .get_mut("conscious")
            .expect("conscious")
            .ilk
            .as_mut()
            .expect("ilk");
        ilk.works_for = None;
        ilk.role_hash = None;
        assert_eq!(
            labels(&build_steps(&desired, &partial)),
            [
                "set_ilk_works_for:conscious",
                "set_ilk_definition:conscious",
                "record_active",
            ]
        );

        // A document of another version is the ED's own, edited after its birth: never written
        // again (docs/digital-executive-v1-cloud-asks.md §1.3). A stopped node is started, not
        // launched; a missing asset is written alone.
        let mut drift = done.clone();
        drift.person.as_mut().expect("person").document_hash = Some("0000000000000000".to_string());
        drift
            .nodes
            .get_mut("conscious")
            .expect("conscious")
            .presence = NodePresence::Present("STOPPED".to_string());
        let personality = desired.nodes[0]
            .definition
            .as_ref()
            .and_then(|definition| definition.personality.as_ref())
            .expect("personality")
            .hash
            .clone();
        drift.assets_present.remove(&personality);
        let steps = build_steps(&desired, &drift);
        assert_eq!(
            labels(&steps),
            [
                "write_assets:conscious",
                "start_node:conscious",
                "record_active"
            ]
        );
        assert_eq!(
            steps[0].kind,
            StepKind::WriteAssets {
                role: "conscious".to_string(),
                hashes: vec![personality]
            }
        );
        // A person with no document, a birth cut before it, is given it.
        let mut cut = done.clone();
        cut.person.as_mut().expect("person").document_hash = None;
        assert_eq!(
            labels(&build_steps(&desired, &cut)),
            ["set_person_document", "record_active"]
        );

        // A relation in another role is set again.
        let mut other = done;
        other
            .nodes
            .get_mut("conscious")
            .expect("conscious")
            .ilk
            .as_mut()
            .expect("ilk")
            .work_role = Some("agent".to_string());
        assert_eq!(
            labels(&build_steps(&desired, &other)),
            ["set_ilk_works_for:conscious", "record_active"]
        );
    }

    const DOOR: &str = "ilk:550e8400-e29b-41d4-a716-446655440006";

    fn running(ilk: IlkView) -> NodeObserved {
        NodeObserved {
            presence: NodePresence::Present("RUNNING".to_string()),
            ilk: Some(ilk),
            ..NodeObserved::default()
        }
    }

    fn working_for(ilk_id: &str, role: &str) -> IlkView {
        IlkView {
            ilk_id: ilk_id.to_string(),
            ilk_type: "agent".to_string(),
            works_for: Some(PERSON.to_string()),
            work_role: Some(role.to_string()),
            ..IlkView::default()
        }
    }

    /// A document's hash as the identity SHM holds it: the 16-hex prefix of its canonical bytes'
    /// SHA-256.
    fn hash16(document: &Value) -> String {
        sha256_hex(&canonical_bytes(document))[..16].to_string()
    }

    /// billing's deployment done but for its door, as the SHM, the disk, the nodes and the vault
    /// show it: its agent and its connector running, related and defined, its key given, its door
    /// running on the ILK `door` says.
    fn billing_done(desired: &DesiredState, door: IlkView) -> Observed {
        let definition = desired.nodes[0].definition.as_ref().expect("definition");
        let agent = IlkView {
            role_hash: definition.role.as_ref().map(|asset| asset.hash.clone()),
            ..working_for(AGENT, "agent")
        };
        Observed {
            nodes: BTreeMap::from([
                ("billing".to_string(), running(agent)),
                (
                    "crm".to_string(),
                    running(working_for(CONNECTOR, "connector")),
                ),
                ("door".to_string(), running(door)),
            ]),
            assets_present: definition
                .assets()
                .iter()
                .map(|asset| asset.hash.clone())
                .collect(),
            vault_assigned: BTreeMap::from([("acme-crm".to_string(), vec![CONNECTOR.to_string()])]),
            ..Observed::default()
        }
    }

    #[test]
    fn ai_generic_restarts_for_a_key_it_reads_at_its_start_and_an_io_never() {
        let before = json!({"behavior": {"kind": "ai_chat", "model": "a"}, "speaks_as": PERSON});
        let model = json!({"behavior": {"kind": "ai_chat", "model": "b"}, "speaks_as": PERSON});
        assert!(!restart_needed("AI", "ai.generic", Some(&before), &model));
        let speaks = json!({"behavior": {"kind": "ai_chat", "model": "a"}, "speaks_as": AGENT});
        assert!(restart_needed("AI", "ai.generic", Some(&before), &speaks));
        let added = json!({"behavior": {"kind": "ai_chat", "model": "a"}, "speaks_as": PERSON, "runtime": {}});
        assert!(restart_needed("AI", "ai.generic", Some(&before), &added));
        // A config not known: restarted.
        assert!(restart_needed("AI", "ai.generic", None, &model));
        // The IO skeleton applies a whole config live; any other runtime restarts.
        assert!(!restart_needed(
            "IO",
            "io.email.imap",
            Some(&before),
            &speaks
        ));
        assert!(!restart_needed("IO", "io.crm", None, &speaks));
        assert!(restart_needed("AI", "ai.other", Some(&before), &model));
    }

    /// A run in place (docs/deployment-versions-v1.md §3.2): the person and its document never
    /// written, whatever is read of them; a node that runs and was last given another config takes
    /// the new one live, and restarts after its relation and its definition only for a key its
    /// runtime reads at its start (D8).
    #[test]
    fn a_run_in_place_never_writes_the_person_and_gives_a_new_config_live() {
        let mut desired = desired();
        desired.in_place = true;
        assert_eq!(
            labels(&build_steps(&desired, &Observed::default())),
            [
                "write_assets:conscious",
                "run_node:conscious",
                "set_ilk_works_for:conscious",
                "set_ilk_definition:conscious",
                "run_node:mailbox",
                "set_ilk_works_for:mailbox",
                "vault_assign:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        let conscious = &desired.nodes[0];
        let mut done = all_done(&desired);
        done.given
            .insert("conscious".to_string(), conscious.config.clone());
        done.given
            .insert("mailbox".to_string(), desired.nodes[1].config.clone());
        assert_eq!(labels(&build_steps(&desired, &done)), ["record_active"]);

        // Last given another model: its new config alone, live.
        let mut before = conscious.config.clone();
        before["behavior"]["model"] = json!("claude-haiku-5-5");
        done.given.insert("conscious".to_string(), before);
        let steps = build_steps(&desired, &done);
        assert_eq!(
            labels(&steps),
            ["node_control_config_set:conscious", "record_active"]
        );
        assert_eq!(
            steps[0].kind,
            StepKind::SetConfig {
                role: "conscious".to_string(),
                restart: false
            }
        );
        let call = steps[0].call.clone().expect("the config set");
        assert_eq!(
            (call.action.as_str(), call.target.as_str()),
            ("node_control_config_set", "worker1")
        );
        assert_eq!(
            call.params,
            json!({
                "node_name": "AI.ed4qm7k2xa@worker1",
                "subsystem": "ai_node",
                "schema_version": 1,
                "config_version": 0,
                "apply_mode": "replace",
                "config": conscious.config,
                "requested_by": "SY.deploy",
            })
        );

        // Last given another person to speak as, its definition to set: restarted last.
        let mut before = conscious.config.clone();
        before["speaks_as"] = json!(AGENT);
        done.given.insert("conscious".to_string(), before);
        done.nodes
            .get_mut("conscious")
            .and_then(|seen| seen.ilk.as_mut())
            .expect("ilk")
            .role_hash = None;
        assert_eq!(
            labels(&build_steps(&desired, &done)),
            [
                "node_control_config_set:conscious",
                "set_ilk_definition:conscious",
                "restart_node:conscious",
                "record_active",
            ]
        );
        // A run that is no upgrade's never compares a config.
        desired.in_place = false;
        assert_eq!(
            labels(&build_steps(&desired, &done)),
            ["set_ilk_definition:conscious", "record_active"]
        );
    }

    #[test]
    fn a_capability_runs_its_agent_and_connector_then_compiles_its_door_and_reads_it_again() {
        let desired = desired_state(&billing(), &billing_record()).expect("desired");
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "write_assets:billing",
                "run_node:billing",
                "set_ilk_works_for:billing",
                "set_ilk_definition:billing",
                "run_node:crm",
                "set_ilk_works_for:crm",
                "wf_rules_compile_apply:door",
                "read_node:door",
            ]
        );
        assert_eq!(
            steps[2].call.as_ref().expect("call").params,
            json!({"ilk_id": AGENT, "works_for": PERSON, "work_role": "agent"})
        );
        assert_eq!(
            steps[5].call.as_ref().expect("call").params,
            json!({"ilk_id": CONNECTOR, "works_for": PERSON, "work_role": "connector"})
        );
        let compile = steps[6].call.clone().expect("the compile");
        assert_eq!(
            (compile.action.as_str(), compile.target.as_str()),
            ("wf_rules_compile_apply", "worker1")
        );
        assert_eq!(compile.timeout, WF_WAIT);
        assert_eq!(compile.params["workflow_name"], json!("billing.ed4qm7k2xa"));
        assert_eq!(compile.params["auto_spawn"], json!(true));
        assert_eq!(compile.params["tenant_id"], json!(desired.tenant_id));
        assert_eq!(
            compile.params["definition"]["start_from"],
            json!(["AI.ed4qm7k2xa@worker1"])
        );
        assert!(steps[7].call.is_none());

        // The door runs, its ILK read from its status into the record: its relation, the
        // connector's key, the record.
        let mut record = billing_record();
        record.nodes[2].ilk_id = DOOR.to_string();
        let desired = desired_state(&billing(), &record).expect("desired");
        let agent_ilk = IlkView {
            role_hash: desired.nodes[0]
                .definition
                .as_ref()
                .and_then(|d| d.role.as_ref())
                .map(|asset| asset.hash.clone()),
            ..working_for(AGENT, "agent")
        };
        let mut observed = Observed {
            nodes: BTreeMap::from([
                ("billing".to_string(), running(agent_ilk)),
                (
                    "crm".to_string(),
                    running(working_for(CONNECTOR, "connector")),
                ),
                (
                    "door".to_string(),
                    running(IlkView {
                        ilk_id: DOOR.to_string(),
                        ..IlkView::default()
                    }),
                ),
            ]),
            assets_present: desired.nodes[0]
                .definition
                .as_ref()
                .expect("definition")
                .assets()
                .iter()
                .map(|asset| asset.hash.clone())
                .collect(),
            ..Observed::default()
        };
        let steps = build_steps(&desired, &observed);
        assert_eq!(
            labels(&steps),
            [
                "set_ilk_works_for:door",
                "set_capability_document:door",
                "vault_assign:crm",
                "record_active"
            ]
        );
        assert_eq!(
            steps[0].call.as_ref().expect("call").params,
            json!({"ilk_id": DOOR, "works_for": PERSON, "work_role": "capability"})
        );
        // Its document: the capability's id and version, and no particular responsibility.
        let document = json!({
            "schema": 1,
            "capability": "billing",
            "version": "1",
            "responsibilities": [],
        });
        assert_eq!(
            steps[1].call.as_ref().expect("call").params,
            json!({"ilk_id": DOOR, "document": document})
        );
        observed.nodes.insert(
            "door".to_string(),
            running(IlkView {
                document_hash: Some(hash16(&document)),
                ..working_for(DOOR, "capability")
            }),
        );
        observed
            .vault_assigned
            .insert("acme-crm".to_string(), vec![CONNECTOR.to_string()]);
        assert_eq!(labels(&build_steps(&desired, &observed)), ["record_active"]);

        // A door that runs with no ILK in its status yet is waited for.
        let desired = desired_state(&billing(), &billing_record()).expect("desired");
        let steps = build_steps(&desired, &observed);
        assert_eq!(
            labels(&steps).last().map(String::as_str),
            Some("await_ilk:door")
        );
    }

    /// A connection's IO works for its ED before its connection is checked: it says `connected`
    /// once identity holds its channel, which it writes for the ED it works for (FINDINGS A-537).
    #[test]
    fn a_connection_is_checked_once_a_run_until_its_record_holds_the_check() {
        let desired = desired_state(&email_imap(), &mailbox_record()).expect("desired");
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "run_node:mailbox",
                "vault_assign:mailbox",
                "set_ilk_works_for:mailbox",
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        // Its own credential's key, which the order does not require: given with its type, so
        // SY.vault reserves it for the IO when the tenant holds none yet (FINDINGS A-424).
        assert_eq!(
            steps[1].call.as_ref().expect("the assign").params,
            json!({
                "key": "acme-laura-imap",
                "tenant_id": desired.tenant_id,
                "assigned_ilks": [MAILBOX],
                "resource_type": "imap",
            })
        );
        // Running, its key given, its relation held: its connection checked all the same while
        // the record does not hold this run's check (FINDINGS A-429), and its person read until
        // identity confirms it.
        let mut observed = Observed {
            nodes: BTreeMap::from([(
                "mailbox".to_string(),
                running(working_for(MAILBOX, "channel")),
            )]),
            vault_assigned: BTreeMap::from([(
                "acme-laura-imap".to_string(),
                vec![MAILBOX.to_string()],
            )]),
            ..Observed::default()
        };
        assert_eq!(
            labels(&build_steps(&desired, &observed)),
            [
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active"
            ]
        );
        observed
            .nodes
            .get_mut("mailbox")
            .expect("mailbox")
            .person_confirmed = true;
        assert_eq!(
            labels(&build_steps(&desired, &observed)),
            ["check_connection:mailbox", "record_active"]
        );
        // Its check recorded, whatever it read: not checked again in the run, whatever else is
        // still missing.
        let mut checked = desired.clone();
        checked.connection.as_mut().expect("connection").checked = true;
        assert_eq!(labels(&build_steps(&checked, &observed)), ["record_active"]);
        assert_eq!(
            labels(&build_steps(&checked, &Observed::default())),
            [
                "run_node:mailbox",
                "vault_assign:mailbox",
                "set_ilk_works_for:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        // An IO that reports no connection is not checked.
        let mut desired = desired;
        desired
            .connection
            .as_mut()
            .expect("connection")
            .reports_connection = false;
        assert_eq!(
            labels(&build_steps(&desired, &Observed::default())),
            [
                "run_node:mailbox",
                "vault_assign:mailbox",
                "set_ilk_works_for:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
    }

    /// A connection's order that changes nothing is the order to try again (FINDINGS A-538): its
    /// start forgot what its IO was last given, so the run in place gives the IO its config
    /// again, with no restart (a new instance of its channel is its new login), and checks its
    /// connection again. Once the record holds what the IO was given, a retry gives it no more;
    /// an IO that holds what it was given is given nothing.
    #[test]
    fn a_connection_tried_again_is_given_its_config_once_and_checked() {
        let mut desired = desired_state(&email_imap(), &mailbox_record()).expect("desired");
        desired.in_place = true;
        let mut observed = Observed {
            nodes: BTreeMap::from([(
                "mailbox".to_string(),
                NodeObserved {
                    person_confirmed: true,
                    ..running(working_for(MAILBOX, "channel"))
                },
            )]),
            vault_assigned: BTreeMap::from([(
                "acme-laura-imap".to_string(),
                vec![MAILBOX.to_string()],
            )]),
            ..Observed::default()
        };
        let steps = build_steps(&desired, &observed);
        assert_eq!(
            labels(&steps),
            [
                "node_control_config_set:mailbox",
                "check_connection:mailbox",
                "record_active",
            ]
        );
        assert_eq!(
            steps[0].kind,
            StepKind::SetConfig {
                role: "mailbox".to_string(),
                restart: false,
            }
        );
        let set = steps[0].call.as_ref().expect("the config set");
        assert_eq!(set.action, "node_control_config_set");
        assert_eq!(set.params["config"], desired.nodes[0].config);
        assert_eq!(set.params["apply_mode"], json!("replace"));

        // Given: the record holds it, and the run's retry gives it no more.
        observed
            .given
            .insert("mailbox".to_string(), desired.nodes[0].config.clone());
        assert_eq!(
            labels(&build_steps(&desired, &observed)),
            ["check_connection:mailbox", "record_active"]
        );
        // An IO that is not there is launched with its config, which is the same new instance.
        let absent = Observed {
            vault_assigned: observed.vault_assigned.clone(),
            ..Observed::default()
        };
        assert_eq!(
            labels(&build_steps(&desired, &absent)),
            [
                "run_node:mailbox",
                "set_ilk_works_for:mailbox",
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
    }

    /// A removed mailbox's record, added again into its ED: its IO takes back the retired ILK
    /// (FINDINGS A-373).
    fn revived_mailbox() -> DesiredState {
        let mut record = mailbox_record();
        record.nodes[0].revived_from = Some("dp6rrrrrrr".to_string());
        desired_state(&email_imap(), &record).expect("desired")
    }

    #[test]
    fn a_revived_connection_restores_its_ilk_first() {
        let desired = revived_mailbox();
        assert!(desired.nodes[0].revived);
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "restore_ilk:mailbox",
                "run_node:mailbox",
                "vault_assign:mailbox",
                "set_ilk_works_for:mailbox",
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        let restore = steps[0].call.clone().expect("the restore");
        assert_eq!(
            (restore.action.as_str(), restore.target.as_str()),
            ("restore_ilk", "motherbee")
        );
        assert_eq!(
            restore.params,
            json!({"ilk_id": MAILBOX, "tenant_id": desired.tenant_id})
        );
        assert_eq!(
            steps[1].call.as_ref().expect("the launch").params["ilk_id"],
            json!(MAILBOX)
        );
        // Restored: its ILK active, with the relation and the key it kept from its former life.
        // It is launched on it, and its connection checked as in any run, until the record holds
        // the check.
        let restored = Observed {
            nodes: BTreeMap::from([(
                "mailbox".to_string(),
                NodeObserved {
                    ilk: Some(working_for(MAILBOX, "channel")),
                    ..NodeObserved::default()
                },
            )]),
            vault_assigned: BTreeMap::from([(
                "acme-laura-imap".to_string(),
                vec![MAILBOX.to_string()],
            )]),
            ..Observed::default()
        };
        assert_eq!(
            labels(&build_steps(&desired, &restored)),
            [
                "run_node:mailbox",
                "check_connection:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        let mut checked = desired;
        checked.connection.as_mut().expect("connection").checked = true;
        assert_eq!(
            labels(&build_steps(&checked, &restored)),
            ["run_node:mailbox", "check_person:mailbox", "record_active"]
        );
    }

    #[test]
    fn a_revived_capability_restores_each_ilk_before_its_launch_and_its_door_before_its_compile() {
        let mut record = billing_record();
        record.nodes[2].ilk_id = DOOR.to_string();
        for node in &mut record.nodes {
            node.revived_from = Some("dp6rrrrrrr".to_string());
        }
        let desired = desired_state(&billing(), &record).expect("desired");
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "write_assets:billing",
                "restore_ilk:billing",
                "run_node:billing",
                "set_ilk_works_for:billing",
                "set_ilk_definition:billing",
                "restore_ilk:crm",
                "run_node:crm",
                "set_ilk_works_for:crm",
                "restore_ilk:door",
                "wf_rules_compile_apply:door",
                "read_node:door",
            ]
        );
        let restored: Vec<Value> = steps
            .iter()
            .filter(|step| matches!(step.kind, StepKind::RestoreIlk { .. }))
            .map(|step| step.call.clone().expect("call").params["ilk_id"].clone())
            .collect();
        assert_eq!(restored, [json!(AGENT), json!(CONNECTOR), json!(DOOR)]);
        // No node of a capability carries a person: none is read for one.
        assert!(!desired.nodes.iter().any(DesiredNode::carries_person));
        // A door that revives no ILK (its ILK was never known) is compiled as a new one.
        record.nodes[2].ilk_id = String::new();
        let desired = desired_state(&billing(), &record).expect("desired");
        let steps = build_steps(&desired, &Observed::default());
        let names = labels(&steps);
        assert!(
            !names.contains(&"restore_ilk:door".to_string()),
            "{names:?}"
        );
    }

    /// A capability's door's document (docs/digital-executive-v1-layer-3.md §14, step 4): its
    /// particular responsibilities, their limits filled, written right after the door's relation;
    /// not again while the identity SHM holds its hash; again when the SHM holds another's, as an
    /// upgrade's or a going back's run finds the version before it.
    #[test]
    fn a_capability_s_door_has_its_document_written_unless_identity_holds_its_hash() {
        let mut record = billing_record();
        record.nodes[2].ilk_id = DOOR.to_string();
        record.blanks = json!({"crm_key": "acme-crm", "discount_limits": "Up to 10%."});
        let desired = desired_state(&billing_responsible(), &record).expect("desired");
        let document = desired.nodes[2]
            .capability_document
            .clone()
            .expect("the door's document");
        assert_eq!(
            document["responsibilities"][1],
            json!({
                "id": "discounts",
                "text": "A discount on an overdue invoice.",
                "limits": "Up to 10%.",
            })
        );

        // Its relation not held yet: the relation, then the document.
        let door = IlkView {
            ilk_id: DOOR.to_string(),
            ..IlkView::default()
        };
        let steps = build_steps(&desired, &billing_done(&desired, door));
        assert_eq!(
            labels(&steps),
            [
                "set_ilk_works_for:door",
                "set_capability_document:door",
                "record_active"
            ]
        );
        assert_eq!(
            steps[1].kind,
            StepKind::SetCapabilityDocument {
                role: "door".to_string()
            }
        );
        let call = steps[1].call.clone().expect("the document");
        assert_eq!(
            (call.action.as_str(), call.target.as_str()),
            ("set_capability_document", MOTHERBEE)
        );
        assert_eq!(call.timeout, ACTION_WAIT);
        assert_eq!(call.params, json!({"ilk_id": DOOR, "document": document}));

        // Related, with no document yet: the document alone.
        let unwritten = billing_done(&desired, working_for(DOOR, "capability"));
        assert_eq!(
            labels(&build_steps(&desired, &unwritten)),
            ["set_capability_document:door", "record_active"]
        );

        // Identity holds its hash: nothing more.
        let held = IlkView {
            document_hash: Some(hash16(&document)),
            ..working_for(DOOR, "capability")
        };
        assert_eq!(
            labels(&build_steps(&desired, &billing_done(&desired, held))),
            ["record_active"]
        );

        // A run in place that finds another's hash, every node as it was last given: the
        // document alone, written again.
        let mut desired = desired;
        desired.in_place = true;
        let before = IlkView {
            document_hash: Some(hash16(&json!({
                "schema": 1,
                "capability": "billing",
                "version": "1",
                "responsibilities": [],
            }))),
            ..working_for(DOOR, "capability")
        };
        let mut observed = billing_done(&desired, before);
        for node in &desired.nodes {
            let given = node.workflow.clone().unwrap_or_else(|| node.config.clone());
            observed.given.insert(node.role.clone(), given);
        }
        assert_eq!(
            labels(&build_steps(&desired, &observed)),
            ["set_capability_document:door", "record_active"]
        );
    }
}
