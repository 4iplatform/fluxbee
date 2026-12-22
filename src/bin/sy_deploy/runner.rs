//! The runner (docs/digital-executive-v1-stage-2.md §3, §5.2, §9): the steps one by one, each
//! journaled before it is sent and after its answer. A try reads what runs first and sends only
//! what is missing (`build_steps`), so a retry, a restart or a resume converges and never replays.
//! A step that fails for good leaves the deployment `failed`, with the step and its error; nothing
//! is undone by itself.
//!
//! A WF node's ILK is the orchestrator's (stage 3 §4): after its `wf_rules_compile_apply` the run
//! reads the nodes again, takes the ILK from the WF's status into the record, and goes on with its
//! relation. A WF is removed with `wf_rules_delete` in its retire mode, the rest with
//! `kill_node`'s retire: every node's ILK is marked, never purged.
//!
//! A connection is always added to an ED that is there (docs/digital-executive-v1.md §61), and its
//! check (`check_connection`, docs/io/io-email-imap-v1.md §4), which comes once its IO works for
//! the ED, reads its IO's status until it says a state of its connection that is not `connecting`,
//! within `Timings::connection_wait`: the state is written into the connection's record, whatever
//! it says, and the run goes on. No state undoes anything: the IO heals by itself, or by a new
//! credential, a version, or the order to try again (an upgrade that changes nothing, FINDINGS
//! A-538). Each run checks once.
//!
//! An ED's removal marks its person with the reason `ed_removed`, which frees every address it
//! holds in identity (FINDINGS A-535), and ends with its system mailbox deleted, its password's
//! key with it (FINDINGS A-540).
//!
//! A node that takes back the retired ILK of a removed deployment (FINDINGS A-373) has it
//! restored (`restore_ilk`) before its launch; an ILK identity no longer holds (purged) is
//! replaced in the record by a new one (a WF's left to the orchestrator), and the plan is made
//! again within the try. Before the record goes active, each IO that carries a person has its
//! status read until it says identity confirms that person (`check_person`, FINDINGS A-382), within
//! `Timings::person_wait`; past it, `PERSON_NOT_CONFIRMED`, which the tries take again. An IO that
//! waits for its credential (`waiting_credential`) is not waited for: it confirms its person once
//! its channel runs, and takes nothing in before.
//!
//! A node is absent when its hive holds no instance of it (`node_absent`): `NODE_NOT_FOUND`, or a
//! status that says neither its config nor its state is on disk and its unit does not run, which
//! is how the orchestrator answers for a node retired a moment ago (FINDINGS A-373). The plan
//! launches it, and a check that reads its node absent does not wait for it: `NODE_ABSENT`, which
//! the tries take again.
//!
//! An upgrade's or a going back's run (docs/deployment-versions-v1.md §3.2) reads what each node
//! was last given from its record, which each launch, compile, CONFIG_SET and restart writes as it
//! ends, so a retry sends only what is still missing; a CONFIG_SET whose node restarts after it is
//! written once the restart ends. A CONFIG_SET's `config_version` is stamped as it is sent. A node
//! the version drops is retired, and its record says so.

use std::collections::BTreeMap;
use std::time::Instant;

use serde_json::{json, Map, Value};

use json_router::mesh_reply::bounded_value;

use crate::desired::{DesiredNode, DesiredState};
use crate::service::{secrets_of, vault_list_call, Deployer, Job};
use crate::steps::{
    build_steps, NodeObserved, NodePresence, Observed, Step, StepKind, ACTION_WAIT, KILL_WAIT,
    MAILBOX_WAIT, MOTHERBEE, WF_WAIT,
};
use crate::store::{DeploymentState, Failure, RecordNode, HOW_DEPLOY, HOW_ROLLBACK, HOW_UPGRADE};
use crate::world::{AdminCall, AdminOutcome};

/// A run's failure when an IO's status never said identity confirms the person it carries within
/// `Timings::person_wait`, on every try (FINDINGS A-382). Each try's is retryable.
pub const PERSON_NOT_CONFIRMED: &str = "PERSON_NOT_CONFIRMED";

/// A check's retry when it reads its node absent (FINDINGS A-373): no status of a node its hive
/// holds no instance of says what the check waits for, so it does not wait; the next try reads
/// the nodes first and launches it.
pub const NODE_ABSENT: &str = "NODE_ABSENT";

/// Whether an IO's `extensions.person_ilk` says identity confirms `person`: `confirmed`, for that
/// person (the IO skeleton's status: `{ilk, confirmed}`, and `reason` while not confirmed).
pub fn person_confirmed(said: &Value, person: &str) -> bool {
    said["confirmed"] == json!(true)
        && said["ilk"]
            .as_str()
            .is_some_and(|ilk| ilk.trim().eq_ignore_ascii_case(person))
}

/// Whether a node's status, as `get_node_status` answers it `ok` (`node_status`), says its hive
/// holds no instance of it (FINDINGS A-373): a managed node with neither its config nor its state
/// on disk, whose unit does not run. The orchestrator answers `NODE_NOT_FOUND` only once nothing
/// of the node is left, the router's view of it included (`local_node_view`), and a router
/// rewrites its own hive's link state at its hello, every 10 s: until then a node retired or
/// purged a moment ago reads `ok`, `lifecycle_state` `UNKNOWN`, `config.exists` and `state.exists`
/// false; so does any managed node while systemctl gives no answer for its unit. Its `run_node`
/// makes its instance; one whose unit runs after all is answered `already_running`.
pub fn holds_no_instance(status: &Value) -> bool {
    !matches!(
        status["lifecycle_state"].as_str(),
        Some("RUNNING" | "STARTING")
    ) && status["config"]["exists"] == json!(false)
        && status["state"]["exists"] == json!(false)
}

/// Whether a `get_node_status` answer says the node is not on its hive: `NODE_NOT_FOUND`, or an
/// `ok` whose status says its hive holds no instance of it (`holds_no_instance`).
pub fn node_absent(outcome: &AdminOutcome) -> bool {
    match outcome {
        AdminOutcome::Ok(payload) => holds_no_instance(&payload["node_status"]),
        AdminOutcome::Refused { code, .. } => code == "NODE_NOT_FOUND",
        AdminOutcome::Unanswered(_) => false,
    }
}

/// A check that read its node absent (`node_absent`), tried again at once (`NODE_ABSENT`), with
/// what the status said.
fn absent_retry(node: &DesiredNode, outcome: &AdminOutcome) -> StepOutcome {
    let said = match outcome {
        AdminOutcome::Ok(payload) => format!(
            "its status reads {} with neither its config nor its state",
            payload["node_status"]["lifecycle_state"]
                .as_str()
                .unwrap_or("no lifecycle")
        ),
        _ => "NODE_NOT_FOUND".to_string(),
    };
    StepOutcome::Retry {
        code: NODE_ABSENT.to_string(),
        detail: format!(
            "{} is not on {} ({said}): the next try launches it",
            node.node_name,
            node.hive()
        ),
    }
}

/// The codes of an answer that changed nothing and may pass when asked again, beside the answers
/// that say so (`payload.retryable`).
const RETRYABLE_CODES: &[&str] = &[
    "BUSY",
    "NOT_TAKEN",
    "TIMEOUT",
    "UNREACHABLE",
    "TRANSPORT_ERROR",
    "DB_NOT_READY",
    "DOCUMENT_WRITE_FAILED",
    "IDENTITY_UNAVAILABLE",
    "INVENTORY_UNAVAILABLE",
    "RUNTIME_NOT_PRESENT",
    "RUNTIME_MANIFEST_BUSY",
    "NODE_STATUS_GET_FAILED",
    // SY.wf-rules made the definition current and its node does not run it yet.
    "WF_NODE_NOT_DEPLOYED",
];

/// What a connection's check keeps of the IO's `extensions.connection`.
const CONNECTION_FIELDS: &[&str] = &["state", "detail", "fingerprint", "subject", "issuer"];
/// The reason an ED's person is marked with at its deployment's removal (`delete_ilk`'s `reason`,
/// SY.identity's `ed_removed`): with it SY.identity frees every address the person holds, so a new
/// ED takes its mailbox name with no purge (docs/ed-system-mailbox-v1.md §1, point 7; FINDINGS
/// A-535).
const ED_REMOVED_REASON: &str = "ed_removed";
/// The state an IO says while it connects, which a connection's check reads past.
const CONNECTING: &str = "connecting";
/// The state a connection's check records when its IO's status said nothing of its connection
/// within the wait: SY.deploy's word, which no IO says.
pub const CONNECTION_UNKNOWN: &str = "unknown";
/// The state an IO says while its credential has no value in SY.vault (docs/io/io-email-imap-v1.md
/// §4): its channel does not run, so it confirms no person yet.
const WAITING_CREDENTIAL: &str = "waiting_credential";

/// How much of an answer the journal keeps.
const JOURNAL_ANSWER_MAX_BYTES: usize = 2048;

/// How a step ended.
#[derive(Debug, Clone, PartialEq)]
pub enum StepOutcome {
    Done(Value),
    /// It may pass on the next try, which reads the state first.
    Retry {
        code: String,
        detail: String,
    },
    Fail {
        code: String,
        detail: String,
    },
    /// A retired ILK to restore that identity no longer holds (`ILK_NOT_FOUND`): it was purged,
    /// and the node takes a new one (FINDINGS A-373).
    IlkPurged,
}

fn outcome_of(outcome: AdminOutcome) -> StepOutcome {
    match outcome {
        AdminOutcome::Ok(payload) => StepOutcome::Done(payload),
        AdminOutcome::Refused {
            code,
            detail,
            retryable,
            ..
        } => {
            if retryable || RETRYABLE_CODES.contains(&code.as_str()) {
                StepOutcome::Retry { code, detail }
            } else {
                StepOutcome::Fail { code, detail }
            }
        }
        AdminOutcome::Unanswered(why) => StepOutcome::Retry {
            code: "NO_ANSWER".to_string(),
            detail: why,
        },
    }
}

/// The failure of `operation` at `step`.
pub fn failure(operation: &str, step: &str, code: &str, detail: &str, at_ms: u64) -> Failure {
    Failure {
        operation: operation.to_string(),
        step: step.to_string(),
        error_code: code.to_string(),
        error_detail: detail.to_string(),
        at_ms,
    }
}

/// What a node is given, as its record keeps it (D8): an AI's or an IO's config, a WF's
/// definition.
pub fn given(node: &DesiredNode) -> Value {
    match (&node.workflow, node.is_wf()) {
        (Some(definition), true) => definition.clone(),
        _ => node.config.clone(),
    }
}

/// What a connection's IO said of it, as its check keeps it: its state and its detail, and a
/// certificate's fingerprint, subject and issuer, the fields the IO skeleton's status writes.
fn connection_detail(connection: &Map<String, Value>) -> Value {
    Value::Object(
        CONNECTION_FIELDS
            .iter()
            .filter_map(|field| {
                connection
                    .get(*field)
                    .filter(|value| value.is_string())
                    .map(|value| (field.to_string(), value.clone()))
            })
            .collect(),
    )
}

impl Deployer {
    /// Runs the runner's jobs, one at a time, in the order they came.
    pub async fn run_jobs(
        self: std::sync::Arc<Self>,
        mut jobs: tokio::sync::mpsc::UnboundedReceiver<Job>,
    ) {
        while let Some(job) = jobs.recv().await {
            self.run_job(job).await;
        }
    }

    pub async fn run_job(&self, job: Job) {
        match job {
            Job::Deploy(deployment_id) => {
                let key = self
                    .record(&deployment_id)
                    .map(|record| record.grouping_key().to_string());
                self.run_deploy(&deployment_id).await;
                if let Some(key) = key {
                    self.release(&key);
                }
            }
            Job::Remove {
                grouping_key,
                deployment_ids,
                person,
                tenant_id,
            } => {
                self.run_remove(&deployment_ids, person.as_deref(), &tenant_id)
                    .await;
                self.release(&grouping_key);
            }
        }
    }

    async fn pause(&self, attempt: usize) {
        if let Some(wait) = self.timings.retry_backoff.get(attempt.saturating_sub(1)) {
            if !wait.is_zero() {
                tokio::time::sleep(*wait).await;
            }
        }
    }

    fn tries(&self) -> usize {
        self.timings.retry_backoff.len() + 1
    }

    fn fail(&self, deployment_id: &str, failure: Failure) {
        let Failure {
            operation,
            step,
            error_code: code,
            error_detail: detail,
            ..
        } = failure.clone();
        tracing::warn!(deployment_id = %deployment_id, operation, step, code, detail, "a deployment failed");
        let at_ms = failure.at_ms;
        self.update_record(deployment_id, |record| {
            record.state = DeploymentState::Failed;
            record.failure = Some(failure.clone());
            record.note(
                at_ms,
                "failed",
                "SY.deploy",
                Some(format!("{step}: {code}")),
            );
        });
        self.journal(
            deployment_id,
            json!({
                "event": "state", "state": "failed", "operation": operation, "step": step,
                "error_code": code, "error_detail": detail,
            }),
        );
    }

    /// Fails a run that is still under way at a step: a deployment's first (`deploy`), or an
    /// upgrade's or a going back's (its target's `how`), whose current version stays (D3).
    fn fail_run(&self, deployment_id: &str, step: &str, code: &str, detail: &str) {
        let Some(record) = self.record(deployment_id) else {
            return;
        };
        let operation = match record.state {
            DeploymentState::Deploying => HOW_DEPLOY,
            DeploymentState::Upgrading => record
                .target
                .as_ref()
                .map_or(HOW_UPGRADE, |target| target.how.as_str()),
            _ => return,
        };
        self.fail(
            deployment_id,
            failure(operation, step, code, detail, self.world.now_ms()),
        );
    }

    /// One step, journaled before and after.
    async fn journaled<F>(
        &self,
        deployment_id: &str,
        label: &str,
        call: Option<&AdminCall>,
        run: F,
    ) -> StepOutcome
    where
        F: std::future::Future<Output = StepOutcome>,
    {
        let mut start = json!({"event": "step", "phase": "start", "step": label});
        if let Some(call) = call {
            start["action"] = json!(call.action);
            start["target"] = json!(call.target);
            start["params"] = bounded_value(&call.params, JOURNAL_ANSWER_MAX_BYTES);
        }
        self.journal(deployment_id, start);
        let started = Instant::now();
        let outcome = run.await;
        let duration_ms = started.elapsed().as_millis() as u64;
        let end = match &outcome {
            StepOutcome::Done(answer) => json!({
                "event": "step", "phase": "done", "step": label, "duration_ms": duration_ms,
                "answer": bounded_value(answer, JOURNAL_ANSWER_MAX_BYTES),
            }),
            StepOutcome::Retry { code, detail } => json!({
                "event": "step", "phase": "retry", "step": label, "duration_ms": duration_ms,
                "error_code": code, "error_detail": detail,
            }),
            StepOutcome::Fail { code, detail } => json!({
                "event": "step", "phase": "failed", "step": label, "duration_ms": duration_ms,
                "error_code": code, "error_detail": detail,
            }),
            StepOutcome::IlkPurged => json!({
                "event": "step", "phase": "done", "step": label, "duration_ms": duration_ms,
                "answer": {"ilk_purged": true},
            }),
        };
        self.journal(deployment_id, end);
        outcome
    }

    // --- a deployment -----------------------------------------------------------------------------

    /// A deployment's run, while one is under way: its first (`deploying`), or an upgrade's or a
    /// going back's (`upgrading`), in place.
    async fn run_deploy(&self, deployment_id: &str) {
        let Some(record) = self.record(deployment_id) else {
            return;
        };
        if !record.state.runs() {
            return;
        }
        let operation = match &record.target {
            Some(target) => target.how.clone(),
            None => HOW_DEPLOY.to_string(),
        };
        let mut desired = match self.desired_for(&record) {
            Ok(desired) => desired,
            Err((code, detail)) => {
                self.fail_run(deployment_id, "desired_state", &code, &detail);
                return;
            }
        };
        let tries = self.tries();
        let mut attempt = 0;
        // The reads again a plan asks for (after a WF's compile), within one try.
        let mut reads_again = 0;
        let mut continues = false;
        loop {
            attempt += 1;
            let mut observed = match self.observe(&desired).await {
                Ok(observed) => observed,
                Err((code, detail)) => {
                    self.journal(
                        deployment_id,
                        json!({"event": "observe", "attempt": attempt, "error_code": code, "error_detail": detail}),
                    );
                    if attempt >= tries {
                        self.fail_run(deployment_id, "observe", &code, &detail);
                        return;
                    }
                    self.pause(attempt).await;
                    continue;
                }
            };
            observed.given = self.given_of(deployment_id);
            match self.learn_wf_ilks(deployment_id, &observed) {
                Ok(Some(learned)) => desired = learned,
                Ok(None) => {}
                Err((code, detail)) => {
                    self.fail_run(deployment_id, "desired_state", &code, &detail);
                    return;
                }
            }
            let steps = build_steps(&desired, &observed);
            let mut run = json!({
                "event": "run",
                "operation": operation,
                "attempt": attempt,
                "plan": steps.iter().map(|step| step.label.clone()).collect::<Vec<_>>(),
            });
            if continues {
                run["continues"] = json!(true);
            }
            self.journal(deployment_id, run);
            continues = false;
            let mut retry = None;
            let mut read_again = None;
            for step in &steps {
                if let StepKind::Reobserve { .. } = step.kind {
                    self.journal(
                        deployment_id,
                        json!({"event": "step", "phase": "done", "step": step.label, "duration_ms": 0}),
                    );
                    read_again = Some(step.label.clone());
                    break;
                }
                if step.kind == StepKind::RecordActive {
                    self.record_active(&desired, attempt);
                    return;
                }
                let step = &self.stamped(step);
                let outcome = self
                    .journaled(
                        deployment_id,
                        &step.label,
                        step.call.as_ref(),
                        self.execute(&desired, step),
                    )
                    .await;
                match outcome {
                    StepOutcome::Done(answer) => match &step.kind {
                        StepKind::CheckConnection { .. } => {
                            self.connection_checked(&mut desired, &answer)
                        }
                        // What the node runs now, so a retry does not send it again.
                        StepKind::RunNode { role }
                        | StepKind::CompileWorkflow { role }
                        | StepKind::SetConfig {
                            role,
                            restart: false,
                        }
                        | StepKind::RestartNode { role } => self.record_given(&desired, role),
                        StepKind::RetireNode { role } => {
                            desired.dropped.retain(|node| node.role != *role)
                        }
                        _ => {}
                    },
                    StepOutcome::Retry { code, detail } => {
                        retry = Some((step.label.clone(), code, detail));
                        break;
                    }
                    StepOutcome::Fail { code, detail } => {
                        self.fail_run(deployment_id, &step.label, &code, &detail);
                        return;
                    }
                    StepOutcome::IlkPurged => {
                        let StepKind::RestoreIlk { role } = &step.kind else {
                            self.fail_run(
                                deployment_id,
                                &step.label,
                                "UNEXPECTED",
                                "an ILK found purged at a step that restores none",
                            );
                            return;
                        };
                        match self.replace_purged_ilk(deployment_id, role) {
                            Ok(Some(minted)) => {
                                desired = minted;
                                // The plan again, with the new ILK: part of this try.
                                read_again = Some(step.label.clone());
                            }
                            Ok(None) => return,
                            Err((code, detail)) => {
                                retry = Some((step.label.clone(), code, detail));
                            }
                        }
                        break;
                    }
                }
            }
            if let Some(label) = read_again {
                reads_again += 1;
                // A WF's read again after its compile, and a revived node's plan again after its
                // ILK was found purged: at most one of each per node.
                if reads_again <= 2 * desired.nodes.len() + 1 {
                    // A read again is part of this try, not another one.
                    attempt -= 1;
                    continues = true;
                    continue;
                }
                retry = Some((
                    label,
                    "NODE_NOT_READY".to_string(),
                    "the plan was made again more often than the run has nodes: a WF's node is not read as running after its compile".to_string(),
                ));
            }
            let Some((label, code, detail)) = retry else {
                // The steps always end with the record's or a read again; this is never reached.
                return;
            };
            if attempt >= tries {
                self.fail_run(deployment_id, &label, &code, &detail);
                return;
            }
            self.pause(attempt).await;
        }
    }

    /// What each node of a deployment that is there was last given, by its role, as its record
    /// keeps it (D8).
    fn given_of(&self, deployment_id: &str) -> BTreeMap<String, Value> {
        self.record(deployment_id)
            .map(|record| {
                record
                    .live_nodes()
                    .filter_map(|node| Some((node.role.clone(), node.config.clone()?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A node's step ended well: what the node runs now (its config, a WF's definition) written
    /// into its record (D8).
    fn record_given(&self, desired: &DesiredState, role: &str) {
        let Some(node) = desired.nodes.iter().find(|node| node.role == role) else {
            return;
        };
        let given = given(node);
        self.update_record(&desired.deployment_id, |record| {
            if let Some(made) = record.nodes.iter_mut().find(|made| made.role == role) {
                made.config = Some(given);
            }
        });
    }

    /// A step as it is sent: a CONFIG_SET's `config_version` stamped now, in milliseconds, so it
    /// passes the one the node holds (SY.deploy is given no CONFIG_GET to read it, and each
    /// CONFIG_SET it sends is later than the one before).
    fn stamped(&self, step: &Step) -> Step {
        let mut step = step.clone();
        if let (StepKind::SetConfig { .. }, Some(call)) = (&step.kind, step.call.as_mut()) {
            call.params["config_version"] = json!(self.world.now_ms());
        }
        step
    }

    /// A node the run's version drops (§3.2), retired as a removal retires it (its ILK marked,
    /// never purged), then `retired` in its record, so no later run retires it again, and a
    /// version that brings its role back takes its ILK back.
    async fn retire_dropped(&self, desired: &DesiredState, role: &str) -> StepOutcome {
        let Some(node) = desired.dropped.iter().find(|node| node.role == role) else {
            return StepOutcome::Fail {
                code: "UNEXPECTED".to_string(),
                detail: format!("the run drops no node of the role {role}"),
            };
        };
        if let Err((label, code, detail, retry)) = self
            .retire_one(
                &desired.deployment_id,
                &desired.hive,
                node,
                &desired.tenant_id,
            )
            .await
        {
            let detail = format!("{label}: {detail}");
            return if retry {
                StepOutcome::Retry { code, detail }
            } else {
                StepOutcome::Fail { code, detail }
            };
        }
        let at_ms = self.world.now_ms();
        self.update_record(&desired.deployment_id, |record| {
            if let Some(made) = record.nodes.iter_mut().find(|made| made.role == role) {
                made.retired = true;
            }
            record.note(
                at_ms,
                "node_retired",
                "SY.deploy",
                Some(format!("{role}: {}", node.node_name)),
            );
        });
        tracing::info!(deployment_id = %desired.deployment_id, role, node_name = %node.node_name, "a node its version drops is retired");
        StepOutcome::Done(json!({"retired": node.node_name}))
    }

    /// The run ended well (D1, D3): the record makes its next version, of what the run ran, and
    /// goes `active` on it, journaled. Each node it runs is recorded with what it was given (its
    /// config, a WF's definition) and its role's work; a connection, with its address.
    fn record_active(&self, desired: &DesiredState, attempt: usize) {
        let deployment_id = desired.deployment_id.as_str();
        let at_ms = self.world.now_ms();
        self.journal(
            deployment_id,
            json!({"event": "step", "phase": "start", "step": "record_active"}),
        );
        let mut made = None;
        self.update_record(deployment_id, |record| {
            for node in &desired.nodes {
                if let Some(made) = record.nodes.iter_mut().find(|made| made.role == node.role) {
                    made.config = Some(given(node));
                    made.work_role = node.work_role.clone();
                }
            }
            if let (Some(connection), Some(held)) =
                (&desired.connection, record.connection.as_mut())
            {
                held.address = connection.address.clone();
            }
            let n = record.version_made(at_ms);
            let version = record.current_version().cloned();
            let (what, by) = match version.as_ref().map(|version| version.how.as_str()) {
                Some(HOW_UPGRADE) => ("upgraded", version.as_ref().map(|v| v.by.clone())),
                Some(HOW_ROLLBACK) => ("rolled_back", version.as_ref().map(|v| v.by.clone())),
                _ => ("deployed", Some(record.requested_by.clone())),
            };
            record.note(
                at_ms,
                what,
                &by.unwrap_or_else(|| "SY.deploy".to_string()),
                Some(format!("version {n}")),
            );
            made = version;
        });
        self.journal(
            deployment_id,
            json!({"event": "step", "phase": "done", "step": "record_active", "duration_ms": 0}),
        );
        let mut state = json!({"event": "state", "state": "active"});
        if let Some(version) = &made {
            state["version"] = json!({"n": version.n, "hash": version.hash, "how": version.how, "package": version.package});
        }
        self.journal(deployment_id, state);
        tracing::info!(deployment_id = %deployment_id, attempt, version = made.as_ref().map(|version| version.n), "a deployment is active");
    }

    /// A connection's check ended (docs/io/io-email-imap-v1.md §4): what it read written into its
    /// record (`connection_check`, with when) and its desired state's, so a retry or a restart does
    /// not check it again within the run. Whatever the state, the run goes on.
    fn connection_checked(&self, desired: &mut DesiredState, answer: &Value) {
        let mut check = answer["connection"].clone();
        if !check.is_object() {
            check = json!({"state": CONNECTION_UNKNOWN});
        }
        check["at_ms"] = json!(self.world.now_ms());
        let state = check["state"].as_str().unwrap_or_default().to_string();
        let recorded = self.update_record(&desired.deployment_id, |record| {
            record.connection_check = Some(check);
        });
        if recorded.is_none() {
            return;
        }
        tracing::info!(
            deployment_id = %desired.deployment_id,
            state,
            "a connection's check is recorded"
        );
        if let Some(connection) = desired.connection.as_mut() {
            connection.checked = true;
        }
    }

    /// A revived node whose retired ILK identity no longer holds (FINDINGS A-373: it was purged):
    /// the record takes a new ILK for it, as a deployment from nothing mints one (a WF's left to
    /// the orchestrator, which mints its own), and it revives nothing any more. Journaled
    /// (`minted`) and in the record's history. The desired state again; `None` when the record is
    /// gone; an error, a code and its detail for a retry, when no free ILK could be minted.
    fn replace_purged_ilk(
        &self,
        deployment_id: &str,
        role: &str,
    ) -> Result<Option<DesiredState>, (String, String)> {
        let Some(record) = self.record(deployment_id) else {
            return Ok(None);
        };
        let Some(node) = record.node(role) else {
            return Err((
                "UNEXPECTED".to_string(),
                format!("the record holds no node of the role {role}"),
            ));
        };
        let fresh = if node.is_wf() {
            String::new()
        } else {
            self.mint_free_ilk()?
        };
        let purged = node.ilk_id.clone();
        let revived_from = node.revived_from.clone();
        let at_ms = self.world.now_ms();
        let updated = self.update_record(deployment_id, |record| {
            if let Some(node) = record.nodes.iter_mut().find(|node| node.role == role) {
                node.ilk_id = fresh.clone();
                node.revived_from = None;
            }
            record.note(
                at_ms,
                "ilk_minted",
                "SY.deploy",
                Some(format!(
                    "{role}: the retired ILK {purged} was purged, so the node takes a new one"
                )),
            );
        });
        self.journal(
            deployment_id,
            json!({
                "event": "minted",
                "role": role,
                "ilk_id": fresh,
                "purged": purged,
                "revived_from": revived_from,
            }),
        );
        tracing::info!(deployment_id = %deployment_id, role, purged = %purged, "a retired ILK to revive was purged: the node takes a new one");
        match updated {
            Some(record) => self.desired_for(&record).map(Some),
            None => Ok(None),
        }
    }

    /// A WF's ILK, which its status names once its node runs, written into its record (stage 3
    /// §4); a node made again (compiled again after it was gone) names its new one. The desired
    /// state again when one was learned, or its failure (`desired_for`).
    fn learn_wf_ilks(
        &self,
        deployment_id: &str,
        observed: &Observed,
    ) -> Result<Option<DesiredState>, (String, String)> {
        let Some(record) = self.record(deployment_id) else {
            return Ok(None);
        };
        let learned: Vec<(String, String)> = record
            .nodes
            .iter()
            .filter(|node| node.is_wf())
            .filter_map(|node| {
                let ilk = observed.nodes.get(&node.role)?.status_ilk.clone()?;
                (!ilk.eq_ignore_ascii_case(&node.ilk_id)).then(|| (node.role.clone(), ilk))
            })
            .collect();
        if learned.is_empty() {
            return Ok(None);
        }
        let at_ms = self.world.now_ms();
        let updated = self.update_record(deployment_id, |record| {
            for (role, ilk) in &learned {
                if let Some(node) = record.nodes.iter_mut().find(|node| node.role == *role) {
                    node.ilk_id = ilk.clone();
                }
            }
            record.updated_at_ms = at_ms;
        });
        for (role, ilk) in &learned {
            self.journal(
                deployment_id,
                json!({"event": "learned", "role": role, "ilk_id": ilk}),
            );
        }
        match updated {
            Some(record) => self.desired_for(&record).map(Some),
            None => Ok(None),
        }
    }

    /// What runs of `desired` (§5.2): the ILKs, the document's hash, the relations and the
    /// definitions in the SHM; the assets on disk; each node through `get_node_status` (absent
    /// when its hive holds no instance of it, `node_absent`; a WF's ILK from it, and whether an IO
    /// that carries a person says identity confirms it); each key's assignment through
    /// `vault_list`. An error is a code and its detail, for a retry.
    pub async fn observe(&self, desired: &DesiredState) -> Result<Observed, (String, String)> {
        let ilks = self
            .world
            .identity()
            .map_err(|err| ("IDENTITY_UNAVAILABLE".to_string(), err))?;
        let find = |ilk_id: &str| {
            ilks.iter()
                .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(ilk_id))
                .cloned()
        };
        let mut observed = Observed {
            person: desired
                .person
                .as_ref()
                .and_then(|person| find(&person.ilk_id)),
            ..Observed::default()
        };
        for node in &desired.nodes {
            let call = AdminCall {
                action: "get_node_status".to_string(),
                target: node.hive().to_string(),
                params: json!({"node_name": node.node_name}),
                timeout: ACTION_WAIT,
            };
            let outcome = self.admin.call(&call).await;
            let (presence, status_ilk, person) = match outcome {
                // A node retired a moment ago reads `ok` with no instance (FINDINGS A-373).
                ref absent if node_absent(absent) => (NodePresence::Absent, None, false),
                AdminOutcome::Ok(payload) => (
                    NodePresence::Present(
                        payload["node_status"]["lifecycle_state"]
                            .as_str()
                            .unwrap_or("UNKNOWN")
                            .to_string(),
                    ),
                    payload["node_status"]["identity"]["ilk_id"]
                        .as_str()
                        .filter(|ilk| crate::ids::is_ilk_id(ilk))
                        .map(str::to_string),
                    node.person().is_some_and(|person| {
                        person_confirmed(
                            &payload["node_status"]["extensions"]["person_ilk"],
                            person,
                        )
                    }),
                ),
                AdminOutcome::Refused { code, detail, .. } => return Err((code, detail)),
                AdminOutcome::Unanswered(why) => return Err(("NO_ANSWER".to_string(), why)),
            };
            // A WF's ILK is the one its status names: the orchestrator's.
            let ilk_id = match (&status_ilk, node.is_wf()) {
                (Some(status_ilk), true) => status_ilk.as_str(),
                _ => node.ilk_id.as_str(),
            };
            observed.nodes.insert(
                node.role.clone(),
                NodeObserved {
                    presence,
                    ilk: find(ilk_id),
                    status_ilk,
                    person_confirmed: person,
                },
            );
            if let Some(definition) = &node.definition {
                for asset in definition.assets() {
                    if self.world.asset_present(&asset.hash) {
                        observed.assets_present.insert(asset.hash.clone());
                    }
                }
            }
        }
        for entry in &desired.vault {
            let call = vault_list_call(
                &desired.tenant_id,
                Some(&entry.resource_type),
                Some(&entry.key),
                ACTION_WAIT,
            );
            match self.admin.call(&call).await {
                AdminOutcome::Ok(payload) => {
                    if let Some(secret) = secrets_of(&payload)
                        .into_iter()
                        .find(|secret| secret.key == entry.key)
                    {
                        if secret.has_value {
                            observed.vault_valued.insert(entry.key.clone());
                        }
                        observed
                            .vault_assigned
                            .insert(entry.key.clone(), secret.assigned_ilks);
                    }
                }
                AdminOutcome::Refused { code, detail, .. } => return Err((code, detail)),
                AdminOutcome::Unanswered(why) => return Err(("NO_ANSWER".to_string(), why)),
            }
        }
        Ok(observed)
    }

    async fn execute(&self, desired: &DesiredState, step: &Step) -> StepOutcome {
        if let StepKind::AwaitIlk { role } = &step.kind {
            return StepOutcome::Retry {
                code: "NODE_ILK_UNKNOWN".to_string(),
                detail: format!("the WF of the role {role} runs and its status names no ILK yet"),
            };
        }
        if let StepKind::CheckConnection { role } = &step.kind {
            return self.await_connection(desired, role).await;
        }
        if let StepKind::CheckPerson { role } = &step.kind {
            return self.await_person(desired, role).await;
        }
        if let StepKind::WriteAssets { role, hashes } = &step.kind {
            let Some(definition) = desired
                .nodes
                .iter()
                .find(|node| node.role == *role)
                .and_then(|node| node.definition.as_ref())
            else {
                return StepOutcome::Fail {
                    code: "ASSET_WRITE_FAILED".to_string(),
                    detail: format!("the role {role} has no definition"),
                };
            };
            let mut written = Vec::new();
            for asset in definition.assets() {
                if !hashes.contains(&asset.hash) || written.contains(&asset.hash) {
                    continue;
                }
                match self.world.write_asset(&asset.value) {
                    Ok(hash) if hash == asset.hash => written.push(hash),
                    Ok(hash) => {
                        return StepOutcome::Fail {
                            code: "ASSET_WRITE_FAILED".to_string(),
                            detail: format!("an asset was written as {hash}, not {}", asset.hash),
                        }
                    }
                    Err(err) => {
                        return StepOutcome::Retry {
                            code: "ASSET_WRITE_FAILED".to_string(),
                            detail: err,
                        }
                    }
                }
            }
            return StepOutcome::Done(json!({"written": written}));
        }
        if let StepKind::RetireNode { role } = &step.kind {
            return self.retire_dropped(desired, role).await;
        }
        let Some(call) = &step.call else {
            return StepOutcome::Done(Value::Null);
        };
        match (self.admin.call(call).await, &step.kind) {
            // A node gone between the read and its new config: the next try launches it with it.
            (
                AdminOutcome::Refused { code, detail, .. },
                StepKind::SetConfig { .. } | StepKind::RestartNode { .. },
            ) if code == "NODE_NOT_FOUND" => StepOutcome::Retry {
                code: NODE_ABSENT.to_string(),
                detail: format!("{detail}: the next try launches it"),
            },
            // Another CONFIG_SET reached the node first: the next try stamps a later one.
            (AdminOutcome::Refused { code, detail, .. }, StepKind::SetConfig { .. })
                if code == "stale_config_version" =>
            {
                StepOutcome::Retry { code, detail }
            }
            // A node launched by an earlier try that read as absent: it is there.
            (AdminOutcome::Refused { code, .. }, StepKind::RunNode { .. })
                if code == "NODE_ALREADY_EXISTS" =>
            {
                StepOutcome::Done(json!({"already_exists": true}))
            }
            // An ILK an earlier try restored, which the SHM did not show yet: it is active.
            (AdminOutcome::Refused { code, .. }, StepKind::RestoreIlk { .. })
                if code == "ILK_NOT_DELETED" =>
            {
                StepOutcome::Done(json!({"already_active": true}))
            }
            // Identity holds the ILK no more: it was purged, and the node takes a new one.
            (AdminOutcome::Refused { code, .. }, StepKind::RestoreIlk { .. })
                if code == "ILK_NOT_FOUND" =>
            {
                StepOutcome::IlkPurged
            }
            (outcome, _) => outcome_of(outcome),
        }
    }

    /// An IO's person (FINDINGS A-382): its status read (`get_node_status`) every
    /// `Timings::person_poll` until its `extensions.person_ilk` says identity confirms the person
    /// its relation names. A status that does not say so yet (the IO checks every second until it
    /// does, and its hive's identity SHM follows the primary's) is read again, within
    /// `Timings::person_wait`, past which the step is tried again (`PERSON_NOT_CONFIRMED`, with
    /// what it last said). An IO whose status says it waits for its credential
    /// (`waiting_credential`) is not waited for: its channel does not run, and it confirms its
    /// person once it runs, taking nothing in before. An IO read absent (`node_absent`) is not
    /// waited for: the step is tried again at once (`NODE_ABSENT`).
    async fn await_person(&self, desired: &DesiredState, role: &str) -> StepOutcome {
        let Some(node) = desired.nodes.iter().find(|node| node.role == role) else {
            return StepOutcome::Fail {
                code: "PERSON_UNKNOWN".to_string(),
                detail: format!("the role {role} has no node"),
            };
        };
        let Some(person) = node.person() else {
            return StepOutcome::Done(json!({"carries_no_person": true}));
        };
        let wait = self.timings.person_wait;
        let deadline = tokio::time::Instant::now() + wait;
        let mut last = "no status".to_string();
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let call = AdminCall {
                action: "get_node_status".to_string(),
                target: node.hive().to_string(),
                params: json!({"node_name": node.node_name}),
                timeout: left.clamp(std::time::Duration::from_secs(1), ACTION_WAIT),
            };
            let outcome = self.admin.call(&call).await;
            if node_absent(&outcome) {
                return absent_retry(node, &outcome);
            }
            if let AdminOutcome::Ok(payload) = outcome {
                let extensions = &payload["node_status"]["extensions"];
                let said = &extensions["person_ilk"];
                if person_confirmed(said, person) {
                    return StepOutcome::Done(json!({"person_ilk": said}));
                }
                // Its channel does not run until its credential has a value, and the person is
                // confirmed then (docs/io/io-email-imap-v1.md §4).
                if extensions["connection"]["state"] == json!(WAITING_CREDENTIAL) {
                    return StepOutcome::Done(
                        json!({"person_ilk": said, "connection": {"state": WAITING_CREDENTIAL}}),
                    );
                }
                last = match said {
                    Value::Object(_) => match said["reason"].as_str() {
                        Some(reason) => format!("not confirmed: {reason}"),
                        None => "not confirmed".to_string(),
                    },
                    _ => "no person_ilk in its status".to_string(),
                };
            }
            if tokio::time::Instant::now() + self.timings.person_poll >= deadline {
                return StepOutcome::Retry {
                    code: PERSON_NOT_CONFIRMED.to_string(),
                    detail: format!(
                        "the IO's status did not say identity confirms its person within {} s; it last said {last}",
                        wait.as_secs()
                    ),
                };
            }
            tokio::time::sleep(self.timings.person_poll).await;
        }
    }

    /// A connection's check (docs/io/io-email-imap-v1.md §4): its IO's status read
    /// (`get_node_status`) every `Timings::connection_poll` until its `extensions.connection.state`
    /// says a state that is not `connecting` (`connected`, `waiting_credential`, `auth_failed`,
    /// `untrusted_certificate`, `unreachable`), answered with what the IO said of it. A status that
    /// says nothing of it yet (`connecting`, no extension, a node not answering) is read again,
    /// within `Timings::connection_wait`, past which the answer is what the IO last said, or
    /// `unknown` when it said nothing of its connection. No state fails the run. An IO read absent
    /// (`node_absent`) is tried again at once (`NODE_ABSENT`).
    async fn await_connection(&self, desired: &DesiredState, role: &str) -> StepOutcome {
        let Some(node) = desired.nodes.iter().find(|node| node.role == role) else {
            return StepOutcome::Fail {
                code: "CONNECTION_UNKNOWN".to_string(),
                detail: format!("the role {role} has no node"),
            };
        };
        let wait = self.timings.connection_wait;
        let deadline = tokio::time::Instant::now() + wait;
        let mut last: Option<Value> = None;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let call = AdminCall {
                action: "get_node_status".to_string(),
                target: node.hive().to_string(),
                params: json!({"node_name": node.node_name}),
                timeout: left.clamp(std::time::Duration::from_secs(1), ACTION_WAIT),
            };
            let outcome = self.admin.call(&call).await;
            if node_absent(&outcome) {
                return absent_retry(node, &outcome);
            }
            if let AdminOutcome::Ok(payload) = outcome {
                if let Some(connection) =
                    payload["node_status"]["extensions"]["connection"].as_object()
                {
                    let said = connection_detail(connection);
                    match said["state"].as_str() {
                        Some(state) if !state.is_empty() && state != CONNECTING => {
                            return StepOutcome::Done(json!({"connection": said}))
                        }
                        _ => last = Some(said),
                    }
                }
            }
            if tokio::time::Instant::now() + self.timings.connection_poll >= deadline {
                let said = last.unwrap_or_else(|| {
                    json!({
                        "state": CONNECTION_UNKNOWN,
                        "detail": format!(
                            "the IO's status said nothing of its connection within {} s",
                            wait.as_secs()
                        ),
                    })
                });
                return StepOutcome::Done(json!({"connection": said}));
            }
            tokio::time::sleep(self.timings.connection_poll).await;
        }
    }

    // --- a removal (§9) ---------------------------------------------------------------------------

    /// Retires each deployment's nodes, newest deployment first (an ED's connections before its
    /// founding deployment, so nothing more comes in before its conscious goes) and each one's
    /// nodes in the source's reverse order; when the whole grouping goes, marks the person with
    /// the removal's reason, which frees every address it holds (FINDINGS A-535), and last deletes
    /// its system mailbox with its mail and its password's key (docs/ed-system-mailbox-v1.md §1.7:
    /// its address stays held by the installation; a mailbox not there is done); then the records
    /// go `removed`.
    async fn run_remove(&self, deployment_ids: &[String], person: Option<&str>, tenant_id: &str) {
        let tries = self.tries();
        // The person's mark goes in the founding deployment's journal: the oldest, the list's last.
        let journal_id = deployment_ids.last().cloned().unwrap_or_default();
        let mut attempt = 0;
        'tries: loop {
            attempt += 1;
            for deployment_id in deployment_ids {
                let Some(record) = self.record(deployment_id) else {
                    continue;
                };
                if record.state != DeploymentState::Removing {
                    continue;
                }
                self.journal(
                    deployment_id,
                    json!({"event": "run", "operation": "remove", "attempt": attempt}),
                );
                // A node a version dropped is retired already.
                for node in record.live_nodes().collect::<Vec<_>>().into_iter().rev() {
                    if let Err((label, code, detail, retry)) = self
                        .retire_one(deployment_id, &record.hive, node, tenant_id)
                        .await
                    {
                        if retry && attempt < tries {
                            self.pause(attempt).await;
                            continue 'tries;
                        }
                        self.fail_removal(deployment_ids, &label, &code, &detail);
                        return;
                    }
                }
            }
            if let Some(person) = person {
                // Sent whether the SHM holds the person or not: one marked before its removal
                // (out of the SHM) keeps its addresses reserved until this mark frees them, and
                // one never made or purged answers ILK_NOT_FOUND, which is done.
                if let Err((code, detail, retry)) = self
                    .mark_ilk(
                        &journal_id,
                        "delete_ilk:person",
                        person,
                        tenant_id,
                        Some(ED_REMOVED_REASON),
                    )
                    .await
                {
                    if retry && attempt < tries {
                        self.pause(attempt).await;
                        continue 'tries;
                    }
                    self.fail_removal(deployment_ids, "delete_ilk:person", &code, &detail);
                    return;
                }
                // The founding deployment's mailbox, its IO retired above: the oldest, the list's
                // last.
                let mailbox = self.record(&journal_id).and_then(|record| record.mailbox);
                if let Some(mailbox) = mailbox {
                    if let Err((code, detail, retry)) = self
                        .delete_mailbox(
                            &journal_id,
                            &mailbox.address,
                            &mailbox.credential_key,
                            tenant_id,
                        )
                        .await
                    {
                        if retry && attempt < tries {
                            self.pause(attempt).await;
                            continue 'tries;
                        }
                        self.fail_removal(deployment_ids, "ed_mailbox_delete", &code, &detail);
                        return;
                    }
                }
            }
            break;
        }
        for deployment_id in deployment_ids {
            let at_ms = self.world.now_ms();
            self.update_record(deployment_id, |record| {
                if record.state == DeploymentState::Removing {
                    let by = record
                        .removal
                        .as_ref()
                        .map(|removal| removal.by.clone())
                        .unwrap_or_else(|| "SY.deploy".to_string());
                    record.state = DeploymentState::Removed;
                    record.note(at_ms, "removed", &by, None);
                }
            });
            self.journal(deployment_id, json!({"event": "state", "state": "removed"}));
        }
        tracing::info!(deployments = ?deployment_ids, "a removal is done");
    }

    /// One node retired, journaled in its deployment's journal: a WF by its workflow's delete, any
    /// other by `kill_node`'s retire (a node already gone is done); then its ILK marked by
    /// SY.deploy when the retire did not mark it. An error names the step, its code and detail,
    /// and whether it may pass when tried again.
    async fn retire_one(
        &self,
        deployment_id: &str,
        hive: &str,
        node: &RecordNode,
        tenant_id: &str,
    ) -> Result<(), (String, String, String, bool)> {
        // A WF's ILK is the one its record learned, else the one the SHM holds for its node, read
        // before its removal marks it: the record then keeps it, so a later deployment of the name
        // revives it (FINDINGS A-373).
        let ilk_id = if node.ilk_id.is_empty() {
            let held = self.ilk_of_node(&node.node_name).unwrap_or_default();
            if !held.is_empty() {
                self.update_record(deployment_id, |record| {
                    if let Some(made) = record
                        .nodes
                        .iter_mut()
                        .find(|made| made.role == node.role && made.ilk_id.is_empty())
                    {
                        made.ilk_id = held.clone();
                    }
                });
                self.journal(
                    deployment_id,
                    json!({"event": "learned", "role": node.role, "ilk_id": held}),
                );
            }
            held
        } else {
            node.ilk_id.clone()
        };
        let (label, call) = removal_call(hive, node);
        let gone = if node.is_wf() {
            "WORKFLOW_NOT_FOUND"
        } else {
            "NODE_NOT_FOUND"
        };
        let outcome = self
            .journaled(deployment_id, &label, Some(&call), async {
                match self.admin.call(&call).await {
                    AdminOutcome::Refused { code, .. } if code == gone => {
                        StepOutcome::Done(json!({"not_found": true}))
                    }
                    other => outcome_of(other),
                }
            })
            .await;
        let mark = match outcome {
            // A workflow's delete retires its node, as a kill_node's retire does: an ILK the SHM
            // still holds as active, its mark failed or unknown, is SY.deploy's to mark.
            StepOutcome::Done(_) if node.is_wf() => !ilk_id.is_empty() && self.ilk_present(&ilk_id),
            // The orchestrator drops the node's map entry before it marks its ILK, so a mark it
            // reports failed or unknown is SY.deploy's to make (0.1.159).
            StepOutcome::Done(answer) if answer["not_found"] == json!(true) => {
                self.ilk_present(&ilk_id)
            }
            StepOutcome::Done(answer) => answer["ilk_retired"] != json!(true),
            StepOutcome::Retry { code, detail } => return Err((label, code, detail, true)),
            StepOutcome::Fail { code, detail } => return Err((label, code, detail, false)),
            StepOutcome::IlkPurged => {
                return Err((label, "UNEXPECTED".to_string(), String::new(), false))
            }
        };
        if mark {
            let label = format!("delete_ilk:{}", node.role);
            if let Err((code, detail, retry)) = self
                .mark_ilk(deployment_id, &label, &ilk_id, tenant_id, None)
                .await
            {
                return Err((label, code, detail, retry));
            }
        }
        Ok(())
    }

    /// Whether the SHM holds an ILK; when it cannot be read, taken as held, so the mark is sent.
    fn ilk_present(&self, ilk_id: &str) -> bool {
        self.world
            .identity()
            .map(|ilks| {
                ilks.iter()
                    .any(|ilk| ilk.ilk_id.eq_ignore_ascii_case(ilk_id))
            })
            .unwrap_or(true)
    }

    /// The ILK the SHM holds for a node, by its name.
    fn ilk_of_node(&self, node_name: &str) -> Option<String> {
        self.world.identity().ok().and_then(|ilks| {
            ilks.into_iter()
                .find(|ilk| ilk.handler_node.as_deref() == Some(node_name))
                .map(|ilk| ilk.ilk_id)
        })
    }

    /// Marks an ILK with `delete_ilk` (never purged): an ILK already marked or gone is done. With
    /// `reason`, the mark's: an ED's person at its removal goes with `ED_REMOVED_REASON`, which
    /// SY.admin relays for SY.deploy alone and SY.identity frees the person's addresses with,
    /// those of one marked before too.
    async fn mark_ilk(
        &self,
        deployment_id: &str,
        label: &str,
        ilk_id: &str,
        tenant_id: &str,
        reason: Option<&str>,
    ) -> Result<(), (String, String, bool)> {
        let mut params = json!({"ilk_id": ilk_id, "tenant_id": tenant_id});
        if let Some(reason) = reason {
            params["reason"] = json!(reason);
        }
        let call = AdminCall {
            action: "delete_ilk".to_string(),
            target: MOTHERBEE.to_string(),
            params,
            timeout: ACTION_WAIT,
        };
        let outcome = self
            .journaled(deployment_id, label, Some(&call), async {
                match self.admin.call(&call).await {
                    AdminOutcome::Refused { code, .. } if code == "ILK_NOT_FOUND" => {
                        StepOutcome::Done(json!({"not_found": true}))
                    }
                    other => outcome_of(other),
                }
            })
            .await;
        match outcome {
            StepOutcome::Done(_) => Ok(()),
            StepOutcome::Retry { code, detail } => Err((code, detail, true)),
            StepOutcome::Fail { code, detail } => Err((code, detail, false)),
            // A mark's answer is an admin call's: never a restore's.
            StepOutcome::IlkPurged => Err(("UNEXPECTED".to_string(), String::new(), false)),
        }
    }

    /// Deletes an ED's system mailbox with its mail, and then its password's key
    /// (`ed_mailbox_delete`, docs/ed-system-mailbox-v1.md §1.7; FINDINGS A-540), if its birth made
    /// it: its key in the vault holds a value, which only the mailbox's making puts (a birth that
    /// failed at its first step, the name taken, made none, and the address is another's). The
    /// key goes last, so a try that finds none has nothing left to delete, and skips it; while
    /// the key is there the step is asked again, and a mailbox the mail server holds no more is
    /// done on SY.admin's side, its key going all the same.
    async fn delete_mailbox(
        &self,
        deployment_id: &str,
        address: &str,
        credential_key: &str,
        tenant_id: &str,
    ) -> Result<(), (String, String, bool)> {
        let read = vault_list_call(tenant_id, None, Some(credential_key), MAILBOX_WAIT);
        let made = match self.admin.call(&read).await {
            AdminOutcome::Ok(payload) => secrets_of(&payload)
                .iter()
                .any(|secret| secret.key == credential_key && secret.has_value),
            // A read that did not pass is tried again, as the removal's other steps are.
            AdminOutcome::Refused { code, detail, .. } => return Err((code, detail, true)),
            AdminOutcome::Unanswered(why) => return Err(("UNANSWERED".to_string(), why, true)),
        };
        if !made {
            self.journal(
                deployment_id,
                json!({"event": "skipped", "step": "ed_mailbox_delete", "why": "its key holds no value: its birth made no mailbox, or an earlier try deleted it with its key"}),
            );
            return Ok(());
        }
        let call = AdminCall {
            action: "ed_mailbox_delete".to_string(),
            target: MOTHERBEE.to_string(),
            params: json!({
                "tenant_id": tenant_id,
                "address": address,
                "credential_key": credential_key,
            }),
            timeout: MAILBOX_WAIT,
        };
        let outcome = self
            .journaled(deployment_id, "ed_mailbox_delete", Some(&call), async {
                outcome_of(self.admin.call(&call).await)
            })
            .await;
        match outcome {
            StepOutcome::Done(_) => Ok(()),
            StepOutcome::Retry { code, detail } => Err((code, detail, true)),
            StepOutcome::Fail { code, detail } => Err((code, detail, false)),
            StepOutcome::IlkPurged => Err(("UNEXPECTED".to_string(), String::new(), false)),
        }
    }

    fn fail_removal(&self, deployment_ids: &[String], step: &str, code: &str, detail: &str) {
        let at_ms = self.world.now_ms();
        for deployment_id in deployment_ids {
            if self
                .record(deployment_id)
                .is_some_and(|record| record.state == DeploymentState::Removing)
            {
                self.fail(deployment_id, failure("remove", step, code, detail, at_ms));
            }
        }
    }
}

/// How a node goes (stage 3 §4): a WF with its workflow's delete, forced, which takes its running
/// instances with it, in its retire mode (SY.wf-rules removes the node with the orchestrator's
/// retire, its ILK marked, never purged); any other node with `kill_node`'s retire.
fn removal_call(hive: &str, node: &RecordNode) -> (String, AdminCall) {
    match crate::ids::workflow_name(&node.node_name) {
        Some(workflow) => (
            format!("wf_rules_delete:{}", node.role),
            AdminCall {
                action: "wf_rules_delete".to_string(),
                target: hive.to_string(),
                params: json!({"workflow_name": workflow, "force": true, "retire": true}),
                timeout: WF_WAIT,
            },
        ),
        None => (
            format!("kill_node:{}", node.role),
            AdminCall {
                action: "kill_node".to_string(),
                target: hive.to_string(),
                params: json!({"node_name": node.node_name, "retire_instance": true}),
                timeout: KILL_WAIT,
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::desired::desired_state;
    use crate::desired::tests::mailbox_record;
    use crate::fixtures::email_imap;
    use crate::service::Timings;
    use crate::store::tests::temp_store;
    use crate::world::fake::Fake;
    use crate::world::{AdminApi, World};

    /// The orchestrator's `ok` answer to NODE_STATUS_GET (`get_node_status_flow`) as SY.admin
    /// passes it: a managed node's lifecycle, and whether its config and its state are on disk.
    fn status(lifecycle: &str, config: bool, state: bool) -> AdminOutcome {
        AdminOutcome::Ok(json!({
            "status": "ok",
            "node_name": "IO.imap.ed4qm7k2xa.laura_lab.test@worker1",
            "node_status": {
                "lifecycle_state": lifecycle,
                "config": {"exists": config, "valid": config},
                "state": {"exists": state},
            }
        }))
    }

    fn refused(code: &str) -> AdminOutcome {
        AdminOutcome::Refused {
            code: code.to_string(),
            detail: String::new(),
            retryable: false,
            payload: Value::Null,
        }
    }

    #[test]
    fn a_node_is_absent_when_its_hive_holds_no_instance_of_it() {
        // Its config or its state on disk: there, whatever its lifecycle (UNKNOWN: systemctl gave
        // no answer for its unit, which may run).
        for lifecycle in ["RUNNING", "STARTING", "STOPPED", "FAILED", "UNKNOWN"] {
            assert!(!node_absent(&status(lifecycle, true, false)), "{lifecycle}");
            assert!(!node_absent(&status(lifecycle, false, true)), "{lifecycle}");
        }
        // Neither, its unit not running: retired a moment ago (its router still lists it), or a
        // unit systemctl says nothing of.
        assert!(node_absent(&status("UNKNOWN", false, false)));
        assert!(node_absent(&status("FAILED", false, false)));
        // Its unit runs: there, whatever its files.
        assert!(!node_absent(&status("RUNNING", false, false)));
        assert!(!node_absent(&status("STARTING", false, false)));
        // A core node's status names no managed files: never read absent from them.
        let core = AdminOutcome::Ok(json!({
            "status": "ok",
            "node_status": {
                "lifecycle_state": "UNKNOWN",
                "config": {"managed": false},
                "state": {"managed": false},
            }
        }));
        assert!(!node_absent(&core));
        // NODE_NOT_FOUND is absent; any other refusal, or no answer, says nothing of the node.
        assert!(node_absent(&refused("NODE_NOT_FOUND")));
        assert!(!node_absent(&refused("NODE_STATUS_GET_FAILED")));
        assert!(!node_absent(&AdminOutcome::Unanswered(
            "timed out".to_string()
        )));
    }

    #[tokio::test]
    async fn a_check_that_reads_its_io_absent_is_tried_again_at_once() {
        let fake = Arc::new(Fake::installation());
        let store = temp_store();
        let (jobs, _rx) = tokio::sync::mpsc::unbounded_channel();
        let admin: Arc<dyn AdminApi> = fake.clone();
        let world: Arc<dyn World> = fake.clone();
        // Waits a check that waited for an absent IO would sit through.
        let timings = Timings {
            retry_backoff: Vec::new(),
            status_budget: Duration::from_secs(1),
            status_call: Duration::from_secs(1),
            check_call: Duration::from_secs(1),
            connection_wait: Duration::from_secs(5),
            connection_poll: Duration::from_millis(10),
            person_wait: Duration::from_secs(5),
            person_poll: Duration::from_millis(10),
        };
        let packages = json_router::package_store::PackageStores::new(
            store.root().join("solutions"),
            store.root().join("packages"),
        );
        let deployer =
            Deployer::open(admin, world, store.clone(), packages, timings, jobs).expect("opened");
        let desired = desired_state(&email_imap(), &mailbox_record()).expect("desired");
        let node = desired.nodes[0].node_name.clone();
        assert!(desired.nodes[0].carries_person());
        // Never on its hive (NODE_NOT_FOUND), then retired a moment ago (`ok`, UNKNOWN, with
        // neither config nor state): each check reads it once and is tried again.
        for listed in [false, true] {
            if listed {
                fake.state
                    .lock()
                    .expect("fake")
                    .listed_gone
                    .insert(node.clone());
            }
            for outcome in [
                deployer.await_connection(&desired, "mailbox").await,
                deployer.await_person(&desired, "mailbox").await,
            ] {
                let StepOutcome::Retry { code, detail } = outcome else {
                    panic!("{outcome:?}")
                };
                assert_eq!(code, NODE_ABSENT);
                assert!(
                    detail.contains(&node) && detail.contains("the next try launches it"),
                    "{detail}"
                );
                let said = if listed {
                    "its status reads UNKNOWN with neither its config nor its state"
                } else {
                    "NODE_NOT_FOUND"
                };
                assert!(detail.contains(said), "{detail}");
            }
        }
        let reads = fake
            .calls()
            .iter()
            .filter(|call| call.action == "get_node_status")
            .count();
        assert_eq!(reads, 4, "one read for each check");
        let _ = std::fs::remove_dir_all(store.root());
    }
}
