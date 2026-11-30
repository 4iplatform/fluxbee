//! The step builder (docs/digital-executive-v1-stage-2.md §3, §5.2): from the desired state and
//! what runs, the SY.admin actions still missing, in order, with their exact arguments. One builder
//! for every source: a new kind of part is one more section here.
//!
//! The plain ED's ten steps, from nothing: the ED and its document first; then each node, in the
//! package's order (the conscious before its IO), its assets, its launch (which makes its ILK), its
//! relation and its definition; then the keys; then the record. What runs already is not sent
//! again: a retry converges, it does not replay (§5.2).
//!
//! A WF node (stage 3 §4) is deployed by `wf_rules_compile_apply`, its definition with the blanks
//! in place, which SY.wf-rules makes its node from; its ILK is the orchestrator's, so the plan stops
//! there and SY.deploy reads the node again (`read_node`) before its relation.
//!
//! A connection (stage 4 §2) brings its IO first: its launch, its key, and, when its status reports
//! one, its connection checked (`check_connection`); only then its relation. An ED's birth with
//! its connections is one plan over their deployments (`birth_steps`): each connection's IO and its
//! check, then the ED as alone, then each IO's relation, then the ED's keys and the records. The
//! check stands while what it guards is not there: the ED's person at a birth; for a connection
//! added later, the IO's relation or, for an IO that revives a retired ILK (which keeps its
//! relation), the check's pass in the record; once it is, a retry never checks again.
//!
//! A node whose name a deployment of its grouping that holds nothing left (a removed one, FINDINGS
//! A-373; a connection's that did not connect, A-393) takes back that node's retired ILK:
//! `restore_ilk` right before its launch (`run_node` on that ILK) or, for a WF,
//! before its compile (the orchestrator registers the WF's node on the active ILK that holds its
//! name), unless the identity SHM holds the ILK active already.
//!
//! Before the records go active, each IO that carries a person (a channel of its ED) has its
//! status read until it says identity confirms that person (`check_person`, FINDINGS A-382), so
//! its first messages already name the ED; one whose status said so already is not read again.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{json, Value};

use crate::desired::{DesiredNode, DesiredState};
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
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepKind {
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
    /// A retired ILK a node of a deployment that holds nothing left, taken back (`restore_ilk`,
    /// FINDINGS A-373, A-393) before its node is launched on it. One identity no longer holds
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
    /// A connection's IO's status read until it says its connection's state (stage 4 §2.3):
    /// `connected` goes on, a failure fails the run with `CONNECTION_FAILED`.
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
    VaultAssign {
        key: String,
    },
    /// The record goes `active`: every record of the run, an ED's birth's all of them.
    RecordActive,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    /// Its name in the journal and in a failure.
    pub label: String,
    /// The deployment it is a step of: whose journal it goes in, whose desired state it acts on.
    pub deployment_id: String,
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

fn step(desired: &DesiredState, kind: StepKind, label: String, call: Option<AdminCall>) -> Step {
    Step {
        kind,
        label,
        deployment_id: desired.deployment_id.clone(),
        call,
    }
}

fn start_step(desired: &DesiredState, node: &DesiredNode, hive: &str) -> Step {
    step(
        desired,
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
fn push_relation(
    steps: &mut Vec<Step>,
    desired: &DesiredState,
    node: &DesiredNode,
    ilk: Option<&IlkView>,
) {
    let Some(relation) = &node.relation else {
        return;
    };
    if !related(node, ilk) {
        steps.push(step(
            desired,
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
        desired,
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
                desired,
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
            steps.push(start_step(desired, node, hive))
        }
        Some(NodePresence::Present(_)) => {}
    }
}

/// The founded person and its document: the person with its names and its email, unless the SHM
/// holds it; its document, unless the SHM names its hash.
fn push_person(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    let Some(person) = &desired.person else {
        return;
    };
    let document = step(
        desired,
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
            });
            if let Some(company) = &person.company_name {
                params["company_name"] = json!(company);
            }
            if let Some(email) = &person.email {
                params["email"] = json!(email);
            }
            steps.push(step(
                desired,
                StepKind::CreatePerson,
                "create_virtual_person".to_string(),
                admin("create_virtual_person", MOTHERBEE, params, ACTION_WAIT),
            ));
            steps.push(document);
        }
        Some(ilk) => {
            if ilk.document_hash.as_deref() != Some(person.document_hash16()) {
                steps.push(document);
            }
        }
    }
}

/// Whether the plan stops at a node: a WF compiled, to be read again, or one whose ILK is not
/// known yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Go,
    Stop,
}

/// Each node in the package's order: its assets, its launch, its relation and its definition; a
/// WF by its compile, read again before its relation.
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
                    desired,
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
                    steps.push(step(
                        desired,
                        StepKind::CompileWorkflow {
                            role: node.role.clone(),
                        },
                        format!("wf_rules_compile_apply:{}", node.role),
                        admin(
                            "wf_rules_compile_apply",
                            hive,
                            json!({
                                "workflow_name": crate::ids::workflow_name(&node.node_name),
                                "definition": node.workflow,
                                "auto_spawn": true,
                                "tenant_id": desired.tenant_id,
                            }),
                            WF_WAIT,
                        ),
                    ));
                    steps.push(step(
                        desired,
                        StepKind::Reobserve {
                            role: node.role.clone(),
                        },
                        format!("read_node:{}", node.role),
                        None,
                    ));
                    return Flow::Stop;
                }
                Some(NodePresence::Present(lifecycle)) if lifecycle == "STOPPED" => {
                    steps.push(start_step(desired, node, hive))
                }
                Some(NodePresence::Present(_)) => {}
            }
            if node.ilk_id.is_empty() {
                steps.push(step(
                    desired,
                    StepKind::AwaitIlk {
                        role: node.role.clone(),
                    },
                    format!("await_ilk:{}", node.role),
                    None,
                ));
                return Flow::Stop;
            }
            push_relation(steps, desired, node, ilk);
            continue;
        }
        push_launch(steps, desired, node, seen);
        push_relation(steps, desired, node, ilk);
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
                    desired,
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
            steps.push(step(
                desired,
                StepKind::VaultAssign {
                    key: entry.key.clone(),
                },
                format!("vault_assign:{}", entry.node_role),
                admin(
                    "vault_assign",
                    MOTHERBEE,
                    json!({
                        "key": entry.key,
                        "tenant_id": desired.tenant_id,
                        "assigned_ilks": [entry.ilk_id],
                    }),
                    ACTION_WAIT,
                ),
            ));
        }
    }
}

fn record_active(desired: &DesiredState) -> Step {
    step(
        desired,
        StepKind::RecordActive,
        "record_active".to_string(),
        None,
    )
}

/// Each IO that carries a person (a channel of its ED) read until its status says identity
/// confirms that person (FINDINGS A-382), unless the status said so when the try began: the
/// records go active only then, so the IO's first messages name the ED as `dst_ilk`.
fn push_person_checks(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for node in desired.nodes.iter().filter(|node| node.carries_person()) {
        let confirmed = observed
            .nodes
            .get(&node.role)
            .is_some_and(|seen| seen.person_confirmed);
        if !confirmed {
            steps.push(step(
                desired,
                StepKind::CheckPerson {
                    role: node.role.clone(),
                },
                format!("check_person:{}", node.role),
                None,
            ));
        }
    }
}

/// A connection's IO first (stage 4 §2.3, §2.4): its launch, its key, and its connection checked
/// while `check` holds and its status reports one.
fn push_connection_io(
    steps: &mut Vec<Step>,
    desired: &DesiredState,
    observed: &Observed,
    check: bool,
) {
    for node in &desired.nodes {
        push_launch(steps, desired, node, observed.nodes.get(&node.role));
    }
    push_vault(steps, desired, observed);
    if let Some(connection) = desired.connection.as_ref().filter(|_| check) {
        if connection.reports_connection {
            steps.push(step(
                desired,
                StepKind::CheckConnection {
                    role: connection.role.clone(),
                },
                format!("check_connection:{}", connection.role),
                None,
            ));
        }
    }
}

/// A connection's relations: its IO works for the ED, as its channel.
fn push_connection_relations(steps: &mut Vec<Step>, desired: &DesiredState, observed: &Observed) {
    for node in &desired.nodes {
        let ilk = observed
            .nodes
            .get(&node.role)
            .and_then(|seen| seen.ilk.as_ref());
        push_relation(steps, desired, node, ilk);
    }
}

/// The steps still missing, in order, the record's last; or, while a WF's ILK is not known yet,
/// up to the read of its node. A connection's: its IO, its key, its connection checked until its
/// check passed or its IO works for the ED (a revived IO's relation, kept from its former life,
/// does not count), then its relation. Each IO that carries a person is read until identity
/// confirms it, right before the record.
pub fn build_steps(desired: &DesiredState, observed: &Observed) -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(connection) = &desired.connection {
        let working = desired.nodes.iter().all(|node| {
            related(
                node,
                observed
                    .nodes
                    .get(&node.role)
                    .and_then(|seen| seen.ilk.as_ref()),
            )
        });
        let revived = desired.nodes.iter().any(|node| node.revived);
        let check = !connection.checked && (revived || !working);
        push_connection_io(&mut steps, desired, observed, check);
        push_connection_relations(&mut steps, desired, observed);
        push_person_checks(&mut steps, desired, observed);
        steps.push(record_active(desired));
        return steps;
    }
    push_person(&mut steps, desired, observed);
    if push_nodes(&mut steps, desired, observed) == Flow::Stop {
        return steps;
    }
    push_vault(&mut steps, desired, observed);
    push_person_checks(&mut steps, desired, observed);
    steps.push(record_active(desired));
    steps
}

/// An ED's birth with its connections (stage 4 §2.3), one plan over their deployments: each
/// connection's IO first, its key and its connection checked while the ED's person is not there;
/// then the ED's person (with its email), its document and its nodes, as `build_steps` takes
/// them; then each IO's relation; then the ED's keys; then each IO that carries the ED read until
/// identity confirms it; then the records, the founding one's step.
pub fn birth_steps(
    founding: &DesiredState,
    founding_observed: &Observed,
    connections: &[(&DesiredState, &Observed)],
) -> Vec<Step> {
    let born = founding_observed.person.is_some();
    let mut steps = Vec::new();
    for (desired, observed) in connections {
        push_connection_io(&mut steps, desired, observed, !born);
    }
    push_person(&mut steps, founding, founding_observed);
    if push_nodes(&mut steps, founding, founding_observed) == Flow::Stop {
        return steps;
    }
    for (desired, observed) in connections {
        push_connection_relations(&mut steps, desired, observed);
    }
    push_vault(&mut steps, founding, founding_observed);
    push_person_checks(&mut steps, founding, founding_observed);
    for (desired, observed) in connections {
        push_person_checks(&mut steps, desired, observed);
    }
    steps.push(record_active(founding));
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desired::desired_state;
    use crate::desired::tests::{
        billing_record, plain_record, AGENT, CHANNEL, CONNECTOR, CONSCIOUS, PERSON,
    };
    use crate::fixtures::{billing, plain_ed};

    fn desired() -> DesiredState {
        desired_state(&plain_ed(), &plain_record()).expect("desired")
    }

    fn labels(steps: &[Step]) -> Vec<String> {
        steps.iter().map(|step| step.label.clone()).collect()
    }

    /// Everything the plain ED's deployment makes, as the SHM, the disk, the nodes and the vault
    /// show it once it is done.
    fn all_done(desired: &DesiredState) -> Observed {
        let person = desired.person.as_ref().expect("person");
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
                document_hash: Some(person.document_hash16().to_string()),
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
                    "channel".to_string(),
                    NodeObserved {
                        presence: NodePresence::Present("RUNNING".to_string()),
                        ilk: Some(node_ilk(&desired.nodes[1], false)),
                        status_ilk: None,
                        // The IO's status says identity confirms the ED it carries.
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
                "acme-laura-wapp".to_string(),
                vec![CHANNEL.to_string()],
            )]),
        }
    }

    #[test]
    fn from_nothing_the_plain_ed_takes_its_eleven_steps_in_order() {
        let desired = desired();
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "create_virtual_person",
                "set_person_document",
                "write_assets:conscious",
                "run_node:conscious",
                "set_ilk_works_for:conscious",
                "set_ilk_definition:conscious",
                "run_node:channel",
                "set_ilk_works_for:channel",
                "vault_assign:channel",
                "check_person:channel",
                "record_active",
            ]
        );
        let call = |n: usize| steps[n].call.clone().expect("an admin call");
        let create = call(0);
        assert_eq!(create.target, "motherbee");
        assert_eq!(
            create.params,
            json!({
                "tenant_id": desired.tenant_id,
                "display_name": "Laura Gómez",
                "company_name": "Acme",
                "ilk_id": PERSON,
            })
        );
        assert_eq!(call(1).params["ilk_id"], json!(PERSON));
        assert_eq!(call(1).params["document"]["short_id"], json!("ed4qm7k2xa"));
        let StepKind::WriteAssets { hashes, .. } = &steps[2].kind else {
            panic!("assets")
        };
        assert_eq!(hashes.len(), 3);
        let run = call(3);
        assert_eq!(run.target, "worker1");
        assert_eq!(run.timeout, ACTION_WAIT);
        assert_eq!(
            run.params,
            json!({
                "node_name": "AI.ed4qm7k2xa@worker1",
                "runtime": "ai.generic",
                "runtime_version": "0.1.159",
                "tenant_id": desired.tenant_id,
                "ilk_id": CONSCIOUS,
                "config": {"behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"}, "speaks_as": PERSON},
            })
        );
        assert_eq!(
            call(4).params,
            json!({"ilk_id": CONSCIOUS, "works_for": PERSON, "work_role": "conscious"})
        );
        assert_eq!(call(5).params["definition"]["skill_hashes"], json!([]));
        assert_eq!(
            call(6).params["config"]["io"]["dst_node"],
            json!("AI.ed4qm7k2xa@worker1")
        );
        assert_eq!(
            call(7).params,
            json!({"ilk_id": CHANNEL, "works_for": PERSON, "work_role": "channel"})
        );
        assert_eq!(
            call(8).params,
            json!({"key": "acme-laura-wapp", "tenant_id": desired.tenant_id, "assigned_ilks": [CHANNEL]})
        );
        // The channel, an IO that carries the ED, read until identity confirms it; the conscious
        // carries none.
        assert_eq!(
            steps[9].kind,
            StepKind::CheckPerson {
                role: "channel".to_string()
            }
        );
        assert!(steps[9].call.is_none() && steps[10].call.is_none());
        assert!(desired.nodes[1].carries_person() && !desired.nodes[0].carries_person());
        assert_eq!(desired.nodes[1].person(), Some(PERSON));
    }

    #[test]
    fn what_runs_already_is_not_sent_again() {
        let desired = desired();
        let done = all_done(&desired);
        assert_eq!(labels(&build_steps(&desired, &done)), ["record_active"]);

        // The person and its document there, the conscious launched but not related, nothing else.
        let mut partial = done.clone();
        partial
            .nodes
            .get_mut("conscious")
            .expect("conscious")
            .ilk
            .as_mut()
            .expect("ilk")
            .works_for = None;
        partial
            .nodes
            .get_mut("conscious")
            .expect("conscious")
            .ilk
            .as_mut()
            .expect("ilk")
            .role_hash = None;
        partial.nodes.remove("channel");
        partial.vault_assigned.clear();
        assert_eq!(
            labels(&build_steps(&desired, &partial)),
            [
                "set_ilk_works_for:conscious",
                "set_ilk_definition:conscious",
                "run_node:channel",
                "set_ilk_works_for:channel",
                "vault_assign:channel",
                "check_person:channel",
                "record_active",
            ]
        );

        // A document of another version is written again; a stopped node is started, not
        // launched; a missing asset is written alone.
        let mut drift = done.clone();
        drift.person.as_mut().expect("person").document_hash = Some("0000000000000000".to_string());
        drift.nodes.get_mut("channel").expect("channel").presence =
            NodePresence::Present("STOPPED".to_string());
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
                "set_person_document",
                "write_assets:conscious",
                "start_node:channel",
                "record_active"
            ]
        );
        assert_eq!(
            steps[1].kind,
            StepKind::WriteAssets {
                role: "conscious".to_string(),
                hashes: vec![personality]
            }
        );

        // A relation to another person, or in another role, is set again; the IO, which identity
        // does not confirm as the ED's channel meanwhile, is read until it does.
        let mut other = done;
        let channel = other.nodes.get_mut("channel").expect("channel");
        channel.ilk.as_mut().expect("ilk").work_role = Some("agent".to_string());
        channel.person_confirmed = false;
        assert_eq!(
            labels(&build_steps(&desired, &other)),
            [
                "set_ilk_works_for:channel",
                "check_person:channel",
                "record_active"
            ]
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
                "vault_assign:crm",
                "record_active"
            ]
        );
        assert_eq!(
            steps[0].call.as_ref().expect("call").params,
            json!({"ilk_id": DOOR, "works_for": PERSON, "work_role": "capability"})
        );
        observed
            .nodes
            .insert("door".to_string(), running(working_for(DOOR, "capability")));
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

    use crate::desired::tests::{founding_record, mailbox_record, MAILBOX};
    use crate::fixtures::{email_imap, plain_ed_2};

    fn birth() -> (DesiredState, DesiredState) {
        (
            desired_state(&plain_ed_2(), &founding_record()).expect("founding"),
            desired_state(&email_imap(), &mailbox_record()).expect("mailbox"),
        )
    }

    #[test]
    fn a_birth_brings_its_mailbox_its_key_and_its_check_first_then_the_ed_then_the_io_s_relation() {
        let (founding, mailbox) = birth();
        let empty = Observed::default();
        let steps = birth_steps(&founding, &empty, &[(&mailbox, &empty)]);
        let owned: Vec<(String, String)> = steps
            .iter()
            .map(|step| (step.deployment_id.clone(), step.label.clone()))
            .collect();
        let (f, m) = ("dp7xk3m2qa".to_string(), "dp5ccccccc".to_string());
        assert_eq!(
            owned,
            [
                (m.clone(), "run_node:mailbox".to_string()),
                (m.clone(), "vault_assign:mailbox".to_string()),
                (m.clone(), "check_connection:mailbox".to_string()),
                (f.clone(), "create_virtual_person".to_string()),
                (f.clone(), "set_person_document".to_string()),
                (f.clone(), "write_assets:conscious".to_string()),
                (f.clone(), "run_node:conscious".to_string()),
                (f.clone(), "set_ilk_works_for:conscious".to_string()),
                (f.clone(), "set_ilk_definition:conscious".to_string()),
                (m.clone(), "set_ilk_works_for:mailbox".to_string()),
                (m.clone(), "check_person:mailbox".to_string()),
                (f.clone(), "record_active".to_string()),
            ]
        );
        let call = |n: usize| steps[n].call.clone().expect("an admin call");
        let run = call(0);
        assert_eq!(
            (run.action.as_str(), run.target.as_str()),
            ("run_node", "worker1")
        );
        assert_eq!(run.params["runtime"], json!("io.imap"));
        assert_eq!(run.params["ilk_id"], json!(MAILBOX));
        assert_eq!(run.params["config"]["io"]["person_ilk"], json!(PERSON));
        assert_eq!(
            call(1).params,
            json!({"key": "acme-laura-imap", "tenant_id": founding.tenant_id, "assigned_ilks": [MAILBOX]})
        );
        assert!(steps[2].call.is_none());
        assert_eq!(
            steps[2].kind,
            StepKind::CheckConnection {
                role: "mailbox".to_string()
            }
        );
        // The ED is born with its email.
        assert_eq!(call(3).params["email"], json!("laura@lab.test"));
        assert_eq!(
            call(9).params,
            json!({"ilk_id": MAILBOX, "works_for": PERSON, "work_role": "channel"})
        );

        // Once the ED is born, its mailbox is checked no more: a relaunched IO goes on.
        let born = Observed {
            person: Some(IlkView {
                ilk_id: PERSON.to_string(),
                ilk_type: "human".to_string(),
                is_virtual: true,
                document_hash: Some(
                    founding
                        .person
                        .as_ref()
                        .expect("person")
                        .document_hash16()
                        .to_string(),
                ),
                ..IlkView::default()
            }),
            ..Observed::default()
        };
        let steps = birth_steps(&founding, &born, &[(&mailbox, &empty)]);
        let names = labels(&steps);
        assert!(
            !names
                .iter()
                .any(|label| label.starts_with("check_connection")),
            "{names:?}"
        );
        assert_eq!(names[..2], ["run_node:mailbox", "vault_assign:mailbox"]);
    }

    #[test]
    fn a_connection_added_later_is_checked_until_its_io_works_for_the_ed() {
        let mut record = mailbox_record();
        record.birth = None;
        let desired = desired_state(&email_imap(), &record).expect("desired");
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "run_node:mailbox",
                "vault_assign:mailbox",
                "check_connection:mailbox",
                "set_ilk_works_for:mailbox",
                "check_person:mailbox",
                "record_active",
            ]
        );
        // Running, its key given, its relation held: its person read until identity confirms it,
        // and once its status says so, nothing but the record.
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
            ["check_person:mailbox", "record_active"]
        );
        observed
            .nodes
            .get_mut("mailbox")
            .expect("mailbox")
            .person_confirmed = true;
        assert_eq!(labels(&build_steps(&desired, &observed)), ["record_active"]);
        // Its check passed, recorded: not checked again, its relation not held yet.
        let mut checked = desired.clone();
        checked.connection.as_mut().expect("connection").checked = true;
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

    /// A removed mailbox's record, added again into its ED: its IO takes back the retired ILK
    /// (FINDINGS A-373).
    fn revived_mailbox() -> DesiredState {
        let mut record = mailbox_record();
        record.birth = None;
        record.nodes[0].revived_from = Some("dp6rrrrrrr".to_string());
        desired_state(&email_imap(), &record).expect("desired")
    }

    #[test]
    fn a_revived_connection_restores_its_ilk_first_and_is_checked_though_it_works_for_the_ed() {
        let desired = revived_mailbox();
        assert!(desired.nodes[0].revived);
        let steps = build_steps(&desired, &Observed::default());
        assert_eq!(
            labels(&steps),
            [
                "restore_ilk:mailbox",
                "run_node:mailbox",
                "vault_assign:mailbox",
                "check_connection:mailbox",
                "set_ilk_works_for:mailbox",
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
        // It is launched on it, and its connection is checked all the same, until its pass is
        // recorded.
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
}
