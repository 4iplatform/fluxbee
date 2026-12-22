//! The desired state (docs/digital-executive-v1-stage-2.md §3, stage 3 §4, stage 4 §2): a package
//! plus its blanks' values, with every name and id made concrete: the grouping's refs first (the
//! ED's ILK, its short id, its tenant, its hive, its conscious), the deployment's creation, then
//! each node's name and ILK, each agent's assets, each config and WF definition, and whom each
//! node works for; a founded person with its email, its system mailbox
//! (docs/ed-system-mailbox-v1.md: the `mailbox.*` refs, from the record, and its credential given
//! to its IO), a connection's channel, and a capability's door's document, its particular
//! responsibilities (docs/digital-executive-v1-layer-3.md §14, step 4). It is computed from the deployment's record (its ids, its hive, its creation) and the
//! package's copy, whose nodes name their runtime versions (FINDINGS A-417), so a restart computes
//! the same.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use json_router::agent_assets::{
    build_handbook_asset_value, build_personality_asset_value, build_role_asset_value,
    build_skill_asset_value, prepare_agent_asset,
};

use json_router::solution_package::{
    asset_ref, capability_document, connection_address, node_ilk_ref, node_name_ref,
    resolve_template, resolve_workflow, rfc3339_utc, ParsedPackage, MAILBOX_RESOURCE_TYPE, NODE_IO,
    NODE_WF, REF_DEPLOYMENT_CREATED_AT, REF_GROUPING_CONSCIOUS, REF_GROUPING_HIVE,
    REF_GROUPING_ILK, REF_GROUPING_SHORT_ID, REF_GROUPING_TENANT, REF_MAILBOX_ADDRESS,
    REF_MAILBOX_CREDENTIAL_KEY, REF_MAILBOX_IMAP_HOST, REF_MAILBOX_IMAP_PORT,
    REF_MAILBOX_IMAP_SECURITY, REF_MAILBOX_SMTP_HOST, REF_MAILBOX_SMTP_PORT,
    REF_MAILBOX_SMTP_SECURITY, REF_MAILBOX_TLS_FINGERPRINT, WORK_ROLE_CAPABILITY,
    WORK_ROLE_CHANNEL,
};

use crate::store::{DeploymentRecord, GroupingRef, RecordAssets, RecordNode, RecordVault};

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredState {
    pub deployment_id: String,
    pub tenant_id: String,
    pub hive: String,
    pub grouping: GroupingRef,
    /// The person the deployment founds, when it founds one.
    pub person: Option<DesiredPerson>,
    /// Its ED's system mailbox, when it founds one (docs/ed-system-mailbox-v1.md).
    pub mailbox: Option<DesiredMailbox>,
    /// A connection's channel, when the deployment is a connection's.
    pub connection: Option<DesiredConnection>,
    pub nodes: Vec<DesiredNode>,
    pub vault: Vec<DesiredVault>,
    /// Whether the run is an upgrade's or a going back's, in place (docs/deployment-versions-v1.md
    /// §3.2): it never writes the person or its document again.
    pub in_place: bool,
    /// The record's nodes whose role the run's package does not name: its run retires them, their
    /// ILKs marked, never purged (§3.2).
    pub dropped: Vec<RecordNode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredPerson {
    pub ilk_id: String,
    pub display_name: String,
    pub company_name: Option<String>,
    /// The email that identifies the ED, its system mailbox's address (the record's,
    /// docs/ed-system-mailbox-v1.md).
    pub email: String,
    /// Its document, written at its birth only (`push_person`).
    pub document: Value,
}

/// An ED's system mailbox (docs/ed-system-mailbox-v1.md): made first at its birth
/// (`ed_mailbox_make`), its password put in the tenant's vault under `credential_key` and given
/// to its IO (`assigned_ilk`) at once, so no other node of the tenant reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct DesiredMailbox {
    pub address: String,
    pub credential_key: String,
    /// Its IO's ILK.
    pub assigned_ilk: String,
}

/// The `mailbox.*` refs of the installation's mail server, by the field of the record's `server`
/// that fills each.
const MAILBOX_SERVER_REFS: [(&str, &str); 7] = [
    ("imap_host", REF_MAILBOX_IMAP_HOST),
    ("imap_port", REF_MAILBOX_IMAP_PORT),
    ("imap_security", REF_MAILBOX_IMAP_SECURITY),
    ("smtp_host", REF_MAILBOX_SMTP_HOST),
    ("smtp_port", REF_MAILBOX_SMTP_PORT),
    ("smtp_security", REF_MAILBOX_SMTP_SECURITY),
    ("tls_fingerprint", REF_MAILBOX_TLS_FINGERPRINT),
];

/// A connection's channel (stage 4 §2): its family and address, and its IO, whose connection
/// SY.deploy checks (when its status reports one) before the IO works for the ED, recording what
/// it reads (docs/io/io-email-imap-v1.md §4).
#[derive(Debug, Clone, PartialEq)]
pub struct DesiredConnection {
    pub family: String,
    /// None for a channel that learns its address once connected.
    pub address: Option<String>,
    pub reports_connection: bool,
    /// The role of its IO.
    pub role: String,
    /// Whether its run checked it already (the record's `connection_check`).
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredNode {
    pub role: String,
    pub kind: String,
    pub node_name: String,
    /// Its ILK; a WF's is empty until SY.deploy reads it from the node's status.
    pub ilk_id: String,
    pub runtime: String,
    pub runtime_version: String,
    pub work_role: String,
    /// An AI's or an IO's config; `{}` for a WF.
    pub config: Value,
    /// An agent's definition: its assets.
    pub definition: Option<DesiredDefinition>,
    /// A WF's definition, with its blanks and SY.deploy's refs in place.
    pub workflow: Option<Value>,
    /// Whom it works for, and as what (`set_ilk_works_for`); `None` for a node that carries no
    /// relation (an infrastructure's, an agent's or a connector's of every ED).
    pub relation: Option<Relation>,
    /// A capability's door's document (docs/digital-executive-v1-layer-3.md §14, step 4): its
    /// package's particular responsibilities, their limits filled (`capability_document`), which
    /// `set_capability_document` writes to the door's ILK; `None` for every other node.
    pub capability_document: Option<Value>,
    /// Whether it takes back the retired ILK a node of its name left, of a removed deployment
    /// (FINDINGS A-373): its ILK is restored before its launch.
    pub revived: bool,
}

impl DesiredNode {
    pub fn is_wf(&self) -> bool {
        self.kind == NODE_WF
    }

    /// Whether it carries a person (FINDINGS A-382): an IO that is a channel of the person it
    /// works for, its config assigning it that person (`io.person_ilk`), whose status says when
    /// identity confirms it (`extensions.person_ilk`).
    pub fn carries_person(&self) -> bool {
        self.person().is_some()
    }

    /// The person it carries, when it carries one.
    pub fn person(&self) -> Option<&str> {
        if self.kind != NODE_IO || self.work_role != WORK_ROLE_CHANNEL {
            return None;
        }
        let works_for = self.relation.as_ref()?.works_for.as_deref()?;
        let assigned = self.config["io"]["person_ilk"].as_str()?;
        assigned
            .trim()
            .eq_ignore_ascii_case(works_for)
            .then_some(works_for)
    }

    pub fn hive(&self) -> &str {
        self.node_name
            .rsplit_once('@')
            .map(|(_, hive)| hive)
            .unwrap_or(crate::steps::MOTHERBEE)
    }
}

/// A node's relation in identity: the person it works for (the ED; nobody for the door of a
/// capability of every ED), and its role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub works_for: Option<String>,
    pub work_role: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DesiredDefinition {
    pub role: Option<DesiredAsset>,
    pub skills: Vec<DesiredAsset>,
    pub handbooks: Vec<DesiredAsset>,
    pub personality: Option<DesiredAsset>,
}

impl DesiredDefinition {
    pub fn assets(&self) -> Vec<&DesiredAsset> {
        self.role
            .iter()
            .chain(self.skills.iter())
            .chain(self.handbooks.iter())
            .chain(self.personality.iter())
            .collect()
    }

    /// The definition `set_ilk_definition` takes.
    pub fn definition_value(&self) -> Value {
        json!({
            "role_hash": self.role.as_ref().map(|asset| asset.hash.clone()),
            "skill_hashes": self.skills.iter().map(|asset| asset.hash.clone()).collect::<Vec<_>>(),
            "handbook_hashes": self.handbooks.iter().map(|asset| asset.hash.clone()).collect::<Vec<_>>(),
            "personality_hash": self.personality.as_ref().map(|asset| asset.hash.clone()),
        })
    }

    pub fn record(&self) -> RecordAssets {
        RecordAssets {
            role: self.role.as_ref().map(|asset| asset.hash.clone()),
            skills: self.skills.iter().map(|asset| asset.hash.clone()).collect(),
            handbooks: self
                .handbooks
                .iter()
                .map(|asset| asset.hash.clone())
                .collect(),
            personality: self.personality.as_ref().map(|asset| asset.hash.clone()),
        }
    }
}

/// An agent asset, its canonical form and the 64 hex of its hash, which names its file.
#[derive(Debug, Clone, PartialEq)]
pub struct DesiredAsset {
    pub hash: String,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredVault {
    pub key: String,
    pub resource_type: String,
    pub node_role: String,
    pub node_name: String,
    pub ilk_id: String,
    /// A connection's own credential (`Package::is_connection_credential`): its assignment names
    /// its resource type, so SY.vault reserves the key for the IO when the tenant holds none yet.
    pub reserve: bool,
}

/// An asset in the form Archi writes it: through its type's builder, then checked and hashed.
fn desired_asset(
    template: &Value,
    blanks: &Value,
    refs: &BTreeMap<String, Value>,
) -> Result<DesiredAsset, String> {
    let resolved = resolve_template(template, blanks, refs)?;
    let normalized = match resolved.get("asset_type").and_then(Value::as_str) {
        Some("role") => build_role_asset_value(&resolved),
        Some("skill") => build_skill_asset_value(&resolved),
        Some("handbook") => build_handbook_asset_value(&resolved),
        Some("personality") => build_personality_asset_value(&resolved),
        _ => {
            return Err(
                "an asset names its asset_type: role, skill, handbook or personality".to_string(),
            )
        }
    }
    .map_err(|err| err.to_string())?;
    let prepared = prepare_agent_asset(&normalized).map_err(|err| err.to_string())?;
    Ok(DesiredAsset {
        hash: prepared.hash,
        value: normalized,
    })
}

fn text(value: Value, what: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{what} resolves to a non-empty string"))
}

/// Whether a grouping is an ED's: its id is the ED's ILK, which its nodes work for.
pub fn is_ed_grouping(grouping: &GroupingRef) -> bool {
    grouping.kind == "ed"
}

/// The desired state of `record`'s deployment of `parsed`. Its errors name what does not resolve:
/// a blank whose value does not make a valid asset, or a record that lacks a node of the package.
pub fn desired_state(
    parsed: &ParsedPackage,
    record: &DeploymentRecord,
) -> Result<DesiredState, String> {
    let package = &parsed.package;
    // An upgrade's or a going back's run converges on its target's values (D1).
    let (_, blanks) = record.run_source();
    let ed = is_ed_grouping(&record.grouping);
    let mut refs: BTreeMap<String, Value> = BTreeMap::new();
    if ed {
        refs.insert(REF_GROUPING_ILK.to_string(), json!(record.grouping.id));
    }
    refs.insert(
        REF_GROUPING_SHORT_ID.to_string(),
        json!(record.grouping.short_id),
    );
    refs.insert(REF_GROUPING_TENANT.to_string(), json!(record.tenant_id));
    refs.insert(REF_GROUPING_HIVE.to_string(), json!(record.hive));
    if let Some(conscious) = &record.grouping.conscious {
        refs.insert(REF_GROUPING_CONSCIOUS.to_string(), json!(conscious));
    }
    refs.insert(
        REF_DEPLOYMENT_CREATED_AT.to_string(),
        json!(rfc3339_utc(record.created_at_ms)),
    );
    // An ED's system mailbox: its address and its key, and the mail server's data as its order
    // fixed them; a field the installation does not name is no ref, and a template names it
    // optional.
    if package.mailbox.is_some() {
        let mailbox = record
            .mailbox
            .as_ref()
            .ok_or("the founding deployment's record names no system mailbox")?;
        refs.insert(REF_MAILBOX_ADDRESS.to_string(), json!(mailbox.address));
        refs.insert(
            REF_MAILBOX_CREDENTIAL_KEY.to_string(),
            json!(mailbox.credential_key),
        );
        for (field, name) in MAILBOX_SERVER_REFS {
            if let Some(value) = mailbox.server.get(field).filter(|value| !value.is_null()) {
                refs.insert(name.to_string(), value.clone());
            }
        }
    }
    for node in &package.nodes {
        let made = record
            .node(&node.role)
            .filter(|made| !made.retired)
            .ok_or_else(|| format!("the record holds no node of the role '{}'", node.role))?;
        refs.insert(node_name_ref(&node.role), json!(made.node_name));
        if !node.is_wf() {
            refs.insert(node_ilk_ref(&node.role), json!(made.ilk_id));
        }
    }
    // The assets first: the person's document and the configs may name them.
    let mut definitions: BTreeMap<String, DesiredDefinition> = BTreeMap::new();
    for node in &package.nodes {
        let Some(spec) = &node.assets else {
            continue;
        };
        let make = |template: &Value| desired_asset(template, blanks, &refs);
        let definition = DesiredDefinition {
            role: spec.role.as_ref().map(make).transpose()?,
            skills: spec.skills.iter().map(make).collect::<Result<_, _>>()?,
            handbooks: spec.handbooks.iter().map(make).collect::<Result<_, _>>()?,
            personality: spec.personality.as_ref().map(make).transpose()?,
        };
        if let Some(role) = &definition.role {
            refs.insert(
                asset_ref(&node.role, "role"),
                json!(format!("sha256:{}", role.hash)),
            );
        }
        if let Some(personality) = &definition.personality {
            refs.insert(
                asset_ref(&node.role, "personality"),
                json!(format!("sha256:{}", personality.hash)),
            );
        }
        definitions.insert(node.role.clone(), definition);
    }
    let person = match &package.founds {
        Some(founds) => {
            let display_name = text(
                resolve_template(&founds.person.display_name, blanks, &refs)?,
                "the person's display_name",
            )?;
            let company_name = founds
                .person
                .company_name
                .as_ref()
                .map(|template| {
                    resolve_template(template, blanks, &refs)
                        .and_then(|value| text(value, "the person's company_name"))
                })
                .transpose()?;
            let document = resolve_template(&founds.document, blanks, &refs)?;
            Some(DesiredPerson {
                ilk_id: record.grouping.id.clone(),
                display_name,
                company_name,
                email: record
                    .email
                    .clone()
                    .ok_or("the founding deployment's record names no email")?,
                document,
            })
        }
        None => None,
    };
    let connection = match (&package.connection, package.connection_node()) {
        (Some(spec), Some(node)) => Some(DesiredConnection {
            family: spec.family.clone(),
            address: match &spec.address {
                Some(_) => Some(
                    connection_address(package, blanks)
                        .ok_or("the connection's address blank has no value")?,
                ),
                None => None,
            },
            reports_connection: spec.reports_connection,
            role: node.role.clone(),
            checked: record.connection_check.is_some(),
        }),
        _ => None,
    };
    let mut nodes = Vec::with_capacity(package.nodes.len());
    for node in &package.nodes {
        let made = record
            .node(&node.role)
            .ok_or_else(|| format!("the record holds no node of the role '{}'", node.role))?;
        // In an ED's grouping every node works for the ED, in its role; in a tenant's, only the
        // door of a capability of every ED carries a relation, to nobody (0.1.162).
        let relation = if ed {
            Some(Relation {
                works_for: Some(record.grouping.id.clone()),
                work_role: node.work_role.clone(),
            })
        } else {
            (node.work_role == WORK_ROLE_CAPABILITY).then(|| Relation {
                works_for: None,
                work_role: node.work_role.clone(),
            })
        };
        let workflow = node
            .workflow
            .as_ref()
            .map(|template| resolve_workflow(template, blanks, &refs))
            .transpose()?;
        // A capability's door carries the capability's document, whatever its package brings
        // (`[]` for none): its particular responsibilities, their limits filled.
        let document = (node.work_role == WORK_ROLE_CAPABILITY)
            .then(|| capability_document(package, blanks))
            .transpose()?;
        nodes.push(DesiredNode {
            role: node.role.clone(),
            kind: node.kind.clone(),
            node_name: made.node_name.clone(),
            ilk_id: made.ilk_id.clone(),
            runtime: made.runtime.clone(),
            runtime_version: node.runtime_version.clone(),
            work_role: node.work_role.clone(),
            config: resolve_template(&node.config, blanks, &refs)?,
            definition: definitions.remove(&node.role),
            workflow,
            relation,
            capability_document: document,
            revived: made.revived_from.is_some(),
        });
    }
    let mut vault = Vec::with_capacity(package.vault.len());
    for entry in &package.vault {
        let key = text(
            resolve_template(&entry.key, blanks, &refs)?,
            "a vault entry's key",
        )?;
        let node = nodes
            .iter()
            .find(|node| node.role == entry.to)
            .ok_or_else(|| {
                format!(
                    "a vault entry goes to the role '{}', which has no node",
                    entry.to
                )
            })?;
        vault.push(DesiredVault {
            key,
            resource_type: entry.resource_type.clone(),
            node_role: node.role.clone(),
            node_name: node.node_name.clone(),
            ilk_id: node.ilk_id.clone(),
            reserve: package.is_connection_credential(entry),
        });
    }
    // The system mailbox's credential, given to its IO alone: SY.admin puts it so at the
    // mailbox's making, and the run reads its assignment as any key's.
    let mailbox = match (&package.mailbox, &record.mailbox) {
        (Some(spec), Some(made)) => {
            let node = nodes
                .iter()
                .find(|node| node.role == spec.node)
                .ok_or_else(|| format!("the mailbox's IO '{}' has no node", spec.node))?;
            vault.push(DesiredVault {
                key: made.credential_key.clone(),
                resource_type: MAILBOX_RESOURCE_TYPE.to_string(),
                node_role: node.role.clone(),
                node_name: node.node_name.clone(),
                ilk_id: node.ilk_id.clone(),
                reserve: false,
            });
            Some(DesiredMailbox {
                address: made.address.clone(),
                credential_key: made.credential_key.clone(),
                assigned_ilk: node.ilk_id.clone(),
            })
        }
        _ => None,
    };
    let dropped = record
        .live_nodes()
        .filter(|made| !package.nodes.iter().any(|node| node.role == made.role))
        .cloned()
        .collect();
    Ok(DesiredState {
        deployment_id: record.deployment_id.clone(),
        tenant_id: record.tenant_id.clone(),
        hive: record.hive.clone(),
        grouping: record.grouping.clone(),
        person,
        mailbox,
        connection,
        nodes,
        vault,
        in_place: record.target.is_some(),
        dropped,
    })
}

/// What a record keeps of a desired state: each agent's assets and the keys it assigns.
pub fn record_parts(desired: &DesiredState) -> (BTreeMap<String, RecordAssets>, Vec<RecordVault>) {
    let assets = desired
        .nodes
        .iter()
        .filter_map(|node| {
            node.definition
                .as_ref()
                .map(|definition| (node.role.clone(), definition.record()))
        })
        .collect();
    let vault = desired
        .vault
        .iter()
        .map(|entry| RecordVault {
            key: entry.key.clone(),
            resource_type: entry.resource_type.clone(),
            assigned_to: entry.node_name.clone(),
        })
        .collect();
    (assets, vault)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fixtures::{
        billing, billing_blanks, billing_responsible, ed_blanks, email_imap, every_ed, mail_server,
        plain_ed,
    };
    use crate::store::{DeploymentState, RecordNode, SourceRef};

    pub const PERSON: &str = "ilk:550e8400-e29b-41d4-a716-446655440001";
    pub const CONSCIOUS: &str = "ilk:550e8400-e29b-41d4-a716-446655440002";
    /// The IO of the ED's system mailbox.
    pub const ED_MAILBOX: &str = "ilk:550e8400-e29b-41d4-a716-446655440008";
    /// The vault key of the ED's system mailbox's password.
    pub const ED_MAILBOX_KEY: &str = "ed_mailbox:ed4qm7k2xa";

    /// plain-ed's founding record: an ED born with its system mailbox `laura@lab.test`, its
    /// conscious and its mailbox's IO.
    pub fn founding_record() -> DeploymentRecord {
        let parsed = plain_ed();
        DeploymentRecord {
            deployment_id: "dp7xk3m2qa".to_string(),
            grouping: GroupingRef {
                kind: "ed".to_string(),
                id: PERSON.to_string(),
                short_id: "ed4qm7k2xa".to_string(),
                conscious: None,
            },
            tenant_id: crate::world::fake::TENANT.to_string(),
            request_key: "cloud-ed-7f3a".to_string(),
            request_hash: "x".to_string(),
            source: SourceRef {
                id: "plain-ed".to_string(),
                version: "7".to_string(),
                hash: parsed.hash.clone(),
            },
            founding: true,
            email: Some("laura@lab.test".to_string()),
            mailbox: Some(crate::store::RecordMailbox {
                name: "laura".to_string(),
                address: "laura@lab.test".to_string(),
                credential_key: ED_MAILBOX_KEY.to_string(),
                server: mail_server(),
            }),
            connection: None,
            connection_check: None,
            blanks: ed_blanks("laura@lab.test"),
            hive: "worker1".to_string(),
            nodes: vec![
                RecordNode {
                    role: "conscious".to_string(),
                    node_name: "AI.ed4qm7k2xa@worker1".to_string(),
                    ilk_id: CONSCIOUS.to_string(),
                    runtime: "ai.generic".to_string(),
                    work_role: "conscious".to_string(),
                    revived_from: None,
                    config: None,
                    retired: false,
                },
                RecordNode {
                    role: "mailbox".to_string(),
                    node_name: "IO.imap.ed4qm7k2xa.laura_lab.test@worker1".to_string(),
                    ilk_id: ED_MAILBOX.to_string(),
                    runtime: "io.email.imap".to_string(),
                    work_role: "channel".to_string(),
                    revived_from: None,
                    config: None,
                    retired: false,
                },
            ],
            assets: BTreeMap::new(),
            vault: Vec::new(),
            versions: Vec::new(),
            current: None,
            target: None,
            state: DeploymentState::Deploying,
            failure: None,
            removal: None,
            requested_by: "cloud".to_string(),
            created_at_ms: 1,
            updated_at_ms: 1,
            history: Vec::new(),
        }
    }

    #[test]
    fn the_plain_ed_s_desired_state_has_every_name_and_id_concrete() {
        let mut record = founding_record();
        record.blanks["personality"]["narrative"] = json!({"voice": "calm"});
        record.blanks["personality"]["deals_with"] = json!("Invoices and payments.");
        let desired = desired_state(&plain_ed(), &record).expect("desired");
        let person = desired.person.as_ref().expect("a founded person");
        assert_eq!(person.ilk_id, PERSON);
        assert_eq!(person.display_name, "Laura Gómez");
        assert_eq!(person.company_name.as_deref(), Some("Acme"));
        assert_eq!(person.email, "laura@lab.test");
        let [conscious, mailbox] = &desired.nodes[..] else {
            panic!("its conscious and its mailbox's IO: {:?}", desired.nodes)
        };
        let definition = conscious.definition.as_ref().expect("its definition");
        let personality = definition.personality.as_ref().expect("a personality");
        assert_eq!(
            person.document,
            json!({
                "schema": 1,
                "display_name": "Laura Gómez",
                "company_name": "Acme",
                "short_id": "ed4qm7k2xa",
                "personality": {
                    "asset": format!("sha256:{}", personality.hash),
                    "timezone": "America/Argentina/Buenos_Aires",
                    "country_code": "AR",
                    "primary_language": "es",
                    "deals_with": "Invoices and payments."
                }
            })
        );
        assert_eq!(
            conscious.config,
            json!({
                "behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"},
                "speaks_as": PERSON,
                "system_mailbox": "IO.imap.ed4qm7k2xa.laura_lab.test@worker1"
            })
        );
        // Its mailbox's IO: the mail server's data as the record fixed them (no smtp_security
        // named, so none), its password by the ED's key, and the ED it carries.
        assert_eq!(
            mailbox.config,
            json!({
                "io": {"dst_node": "AI.ed4qm7k2xa@worker1", "person_ilk": PERSON},
                "email": {
                    "address": "laura@lab.test",
                    "imap_host": "mail.lab.test",
                    "imap_port": 993,
                    "imap_security": "tls",
                    "smtp_host": "mail.lab.test",
                    "smtp_port": 465,
                    "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
                    "take_since": "1970-01-01T00:00:00Z",
                    "password": {"type": "vault_ref", "resource_type": "imap", "key": ED_MAILBOX_KEY}
                }
            })
        );
        assert_eq!(mailbox.person(), Some(PERSON));
        assert_eq!(
            desired.mailbox,
            Some(DesiredMailbox {
                address: "laura@lab.test".to_string(),
                credential_key: ED_MAILBOX_KEY.to_string(),
                assigned_ilk: ED_MAILBOX.to_string(),
            })
        );
        let handbooks: Vec<&str> = definition
            .handbooks
            .iter()
            .filter_map(|handbook| handbook.value["name"].as_str())
            .collect();
        assert_eq!(
            handbooks,
            [
                "Working with people on messaging channels",
                "Working with the other Digital Executives of your company"
            ]
        );
        let role = definition.role.as_ref().expect("a role");
        assert!(role.value["description"]
            .as_str()
            .is_some_and(|text| text.starts_with("You are a digital executive of your company.")));
        assert_eq!(personality.value["name"], json!("Laura Gómez"));
        // Its settings are in its person's document alone.
        assert!(personality.value.get("system_fields").is_none());
        assert_eq!(personality.value["narrative"], json!({"voice": "calm"}));
        assert_eq!(
            definition.definition_value(),
            json!({
                "role_hash": role.hash,
                "skill_hashes": [],
                "handbook_hashes": [definition.handbooks[0].hash, definition.handbooks[1].hash],
                "personality_hash": personality.hash,
            })
        );
        assert!(desired.connection.is_none());
        assert_eq!(
            desired.vault,
            [DesiredVault {
                key: ED_MAILBOX_KEY.to_string(),
                resource_type: "imap".to_string(),
                node_role: "mailbox".to_string(),
                node_name: "IO.imap.ed4qm7k2xa.laura_lab.test@worker1".to_string(),
                ilk_id: ED_MAILBOX.to_string(),
                reserve: false,
            }]
        );
        // The same record always gives the same state: a resume converges on it.
        assert_eq!(desired_state(&plain_ed(), &record).expect("again"), desired);
    }

    #[test]
    fn the_shared_texts_hash_the_same_for_every_ed_and_the_personality_differs() {
        let laura = desired_state(&plain_ed(), &founding_record()).expect("laura");
        let mut other = founding_record();
        other.blanks["display_name"] = json!("Ana");
        let ana = desired_state(&plain_ed(), &other).expect("ana");
        let def = |state: &DesiredState| state.nodes[0].definition.clone().expect("definition");
        assert_eq!(def(&laura).role, def(&ana).role);
        assert_eq!(def(&laura).handbooks, def(&ana).handbooks);
        assert_ne!(def(&laura).personality, def(&ana).personality);
    }

    pub const AGENT: &str = "ilk:550e8400-e29b-41d4-a716-446655440004";
    pub const CONNECTOR: &str = "ilk:550e8400-e29b-41d4-a716-446655440005";

    /// The billing capability's record, into the plain ED's grouping: its agent, its connector, and
    /// its door, whose ILK is not known yet.
    pub fn billing_record() -> DeploymentRecord {
        let parsed = billing();
        let mut record = founding_record();
        record.deployment_id = "dp3bbbbbbb".to_string();
        record.request_key = "cloud-billing-1".to_string();
        record.grouping.conscious = Some("AI.ed4qm7k2xa@worker1".to_string());
        record.source = SourceRef {
            id: "billing".to_string(),
            version: "1".to_string(),
            hash: parsed.hash.clone(),
        };
        record.founding = false;
        record.email = None;
        record.mailbox = None;
        record.blanks = billing_blanks();
        record.nodes = vec![
            RecordNode {
                role: "billing".to_string(),
                node_name: "AI.billing.ed4qm7k2xa@worker1".to_string(),
                ilk_id: AGENT.to_string(),
                runtime: "ai.generic".to_string(),
                work_role: "agent".to_string(),
                revived_from: None,
                config: None,
                retired: false,
            },
            RecordNode {
                role: "crm".to_string(),
                node_name: "IO.crm.ed4qm7k2xa@worker1".to_string(),
                ilk_id: CONNECTOR.to_string(),
                runtime: "io.crm".to_string(),
                work_role: "connector".to_string(),
                revived_from: None,
                config: None,
                retired: false,
            },
            RecordNode {
                role: "door".to_string(),
                node_name: "WF.billing.ed4qm7k2xa@worker1".to_string(),
                ilk_id: String::new(),
                runtime: "wf.billing.ed4qm7k2xa".to_string(),
                work_role: "capability".to_string(),
                revived_from: None,
                config: None,
                retired: false,
            },
        ];
        record
    }

    #[test]
    fn a_capability_s_desired_state_has_the_ed_s_conscious_at_its_door_and_every_node_working_for_the_ed(
    ) {
        let desired = desired_state(&billing(), &billing_record()).expect("desired");
        assert!(desired.person.is_none());
        let [agent, connector, door] = &desired.nodes[..] else {
            panic!("three nodes: {:?}", desired.nodes)
        };
        assert_eq!(
            agent.config["crm"],
            json!("IO.crm.ed4qm7k2xa@worker1"),
            "the agent names its connector"
        );
        assert!(agent.definition.as_ref().is_some_and(|d| d.role.is_some()));
        assert_eq!(
            connector.config["dst_node"],
            json!("AI.billing.ed4qm7k2xa@worker1")
        );
        assert!(door.is_wf() && door.ilk_id.is_empty() && door.config == json!({}));
        let workflow = door.workflow.as_ref().expect("its definition");
        assert_eq!(workflow["start_from"], json!(["AI.ed4qm7k2xa@worker1"]));
        let send = &workflow["states"][0]["entry_actions"][0];
        assert_eq!(send["target"], json!("AI.billing.ed4qm7k2xa@worker1"));
        assert_eq!(send["vars"]["number"], json!({"$ref": "input.number"}));
        for (node, role) in [
            (agent, "agent"),
            (connector, "connector"),
            (door, "capability"),
        ] {
            assert_eq!(
                node.relation,
                Some(Relation {
                    works_for: Some(PERSON.to_string()),
                    work_role: role.to_string()
                }),
                "{}",
                node.role
            );
        }
        assert_eq!(desired.vault[0].node_name, "IO.crm.ed4qm7k2xa@worker1");
        assert_eq!(desired.vault[0].key, "acme-crm");
        // Its door alone carries the capability's document (docs/digital-executive-v1-layer-3.md
        // §14, step 4): its id and version, and no particular responsibility.
        assert_eq!(
            door.capability_document,
            Some(json!({
                "schema": 1,
                "capability": "billing",
                "version": "1",
                "responsibilities": [],
            }))
        );
        assert!(agent.capability_document.is_none() && connector.capability_document.is_none());
    }

    /// A capability's particular responsibilities in its door's document (docs/digital-executive-
    /// v1-layer-3.md §14, step 4): each limits a text, or the value its blank is given, trimmed; a
    /// value that is no such text leaves no desired state, its responsibility named.
    #[test]
    fn a_capability_s_door_s_document_carries_its_responsibilities_with_their_limits_filled() {
        let parsed = billing_responsible();
        let mut record = billing_record();
        record.source.version = "2".to_string();
        record.source.hash = parsed.hash.clone();
        record.blanks = json!({"crm_key": "acme-crm", "discount_limits": "  Up to 10%.\n"});
        let desired = desired_state(&parsed, &record).expect("desired");
        assert_eq!(
            desired.nodes[2].capability_document,
            Some(json!({
                "schema": 1,
                "capability": "billing",
                "version": "2",
                "responsibilities": [
                    {
                        "id": "invoices",
                        "text": "The state of the ED's invoices, by their number.",
                        "limits": "Never another company's invoice.",
                    },
                    {
                        "id": "discounts",
                        "text": "A discount on an overdue invoice.",
                        "limits": "Up to 10%.",
                    },
                ],
            }))
        );
        for value in [json!(10), json!({"percent": 10}), json!("\u{7}")] {
            record.blanks["discount_limits"] = value.clone();
            let err = desired_state(&parsed, &record).expect_err("no text");
            assert!(
                err.contains("the responsibility 'discounts'"),
                "{value}: {err}"
            );
        }
    }

    #[test]
    fn a_capability_of_every_ed_has_only_its_door_working_for_nobody() {
        let parsed = every_ed();
        let mut record = billing_record();
        record.grouping = GroupingRef {
            kind: "tenant".to_string(),
            id: crate::world::fake::TENANT.to_string(),
            short_id: "tn4qm7k2xa".to_string(),
            conscious: None,
        };
        record.source.hash = parsed.hash.clone();
        for node in &mut record.nodes {
            node.node_name = node.node_name.replace("ed4qm7k2xa", "tn4qm7k2xa");
        }
        let desired = desired_state(&parsed, &record).expect("desired");
        let relations: Vec<Option<Relation>> =
            desired.nodes.iter().map(|n| n.relation.clone()).collect();
        assert_eq!(
            relations,
            [
                None,
                None,
                Some(Relation {
                    works_for: None,
                    work_role: "capability".to_string()
                })
            ]
        );
        assert_eq!(
            desired.nodes[2].workflow.as_ref().expect("wf")["start_from"],
            json!([{"consciouses": "tenant"}])
        );
        // Its door has its document as a door of one ED's capability has.
        assert_eq!(
            desired.nodes[2].capability_document,
            Some(json!({
                "schema": 1,
                "capability": "billing-all",
                "version": "1",
                "responsibilities": [],
            }))
        );
    }

    pub const MAILBOX: &str = "ilk:550e8400-e29b-41d4-a716-446655440007";

    /// The mailbox added later to `founding_record`'s ED, with the ED's email.
    pub fn mailbox_record() -> DeploymentRecord {
        let parsed = email_imap();
        let mut record = founding_record();
        record.deployment_id = "dp5ccccccc".to_string();
        record.grouping.conscious = Some("AI.ed4qm7k2xa@worker1".to_string());
        record.source = SourceRef {
            id: "email-imap".to_string(),
            version: "2".to_string(),
            hash: parsed.hash.clone(),
        };
        record.founding = false;
        record.email = None;
        record.mailbox = None;
        record.connection = Some(crate::store::RecordConnection {
            family: "email".to_string(),
            address: Some("laura@lab.test".to_string()),
        });
        record.blanks = crate::fixtures::mailbox_blanks("laura@lab.test");
        record.created_at_ms = 1_795_874_531_001;
        record.nodes = vec![RecordNode {
            role: "mailbox".to_string(),
            node_name: "IO.imap.ed4qm7k2xa.laura_lab.test@worker1".to_string(),
            ilk_id: MAILBOX.to_string(),
            runtime: "io.email.imap".to_string(),
            work_role: "channel".to_string(),
            revived_from: None,
            config: None,
            retired: false,
        }];
        record
    }

    #[test]
    fn an_ed_s_person_is_born_with_its_mailbox_s_address_and_its_document_lists_no_channel() {
        let desired = desired_state(&plain_ed(), &founding_record()).expect("desired");
        let person = desired.person.as_ref().expect("a founded person");
        assert_eq!(person.email, "laura@lab.test");
        assert!(
            person.document.get("channels").is_none(),
            "{}",
            person.document
        );
        assert!(desired.connection.is_none());
        assert_eq!(desired.nodes.len(), 2);
        // A founding record that names no email, or no mailbox, has no desired state: an ED is
        // born with its mailbox.
        let mut no_email = founding_record();
        no_email.email = None;
        assert!(desired_state(&plain_ed(), &no_email)
            .expect_err("refused")
            .contains("email"));
        let mut no_mailbox = founding_record();
        no_mailbox.mailbox = None;
        assert!(desired_state(&plain_ed(), &no_mailbox)
            .expect_err("refused")
            .contains("system mailbox"));
        // A server that names no port: the IO's config has none, and the IO takes its default.
        let mut portless = founding_record();
        portless.mailbox.as_mut().expect("mailbox").server =
            json!({"imap_host": "mail.lab.test", "smtp_host": "mail.lab.test"});
        let desired = desired_state(&plain_ed(), &portless).expect("desired");
        let email = desired.nodes[1].config["email"].as_object().expect("email");
        let mut fields: Vec<&str> = email.keys().map(String::as_str).collect();
        fields.sort();
        assert_eq!(
            fields,
            [
                "address",
                "imap_host",
                "password",
                "smtp_host",
                "take_since"
            ]
        );
    }

    #[test]
    fn a_connection_s_io_sends_to_the_ed_s_conscious_carries_the_ed_and_takes_mail_since_it_is_added(
    ) {
        let desired = desired_state(&email_imap(), &mailbox_record()).expect("desired");
        assert!(desired.person.is_none());
        assert_eq!(
            desired.connection,
            Some(DesiredConnection {
                family: "email".to_string(),
                address: Some("laura@lab.test".to_string()),
                reports_connection: true,
                role: "mailbox".to_string(),
                checked: false,
            })
        );
        let [io] = &desired.nodes[..] else {
            panic!("one IO: {:?}", desired.nodes)
        };
        assert_eq!(
            io.config["io"],
            json!({"dst_node": "AI.ed4qm7k2xa@worker1", "person_ilk": PERSON})
        );
        assert_eq!(io.config["email"]["address"], json!("laura@lab.test"));
        assert_eq!(
            io.config["email"]["take_since"],
            json!("2026-11-28T14:02:11Z")
        );
        assert_eq!(
            io.config["email"]["password"],
            json!({"type": "vault_ref", "resource_type": "imap", "key": "acme-laura-imap"})
        );
        assert_eq!(
            io.relation,
            Some(Relation {
                works_for: Some(PERSON.to_string()),
                work_role: "channel".to_string()
            })
        );
        assert_eq!(
            desired.vault,
            [DesiredVault {
                key: "acme-laura-imap".to_string(),
                resource_type: "imap".to_string(),
                node_role: "mailbox".to_string(),
                node_name: "IO.imap.ed4qm7k2xa.laura_lab.test@worker1".to_string(),
                ilk_id: MAILBOX.to_string(),
                reserve: true,
            }]
        );
        // The same record always gives the same instant: a resume writes the same config.
        assert_eq!(
            desired_state(&email_imap(), &mailbox_record()).expect("again"),
            desired
        );
        // It carries the ED its config assigns and it works for (FINDINGS A-382); it revives
        // nothing, its run not checked yet.
        assert_eq!(io.person(), Some(PERSON));
        assert!(!io.revived);
        let mut record = mailbox_record();
        record.nodes[0].revived_from = Some("dp6rrrrrrr".to_string());
        record.connection_check =
            Some(json!({"state": "connected", "at_ms": 1_795_874_532_000u64}));
        let revived = desired_state(&email_imap(), &record).expect("revived");
        assert!(revived.nodes[0].revived);
        assert!(revived.connection.as_ref().is_some_and(|c| c.checked));
    }

    #[test]
    fn only_a_channel_io_its_config_assigning_it_the_ed_carries_a_person() {
        let founding = desired_state(&plain_ed(), &founding_record()).expect("founding");
        let mailbox = desired_state(&email_imap(), &mailbox_record()).expect("mailbox");
        let (conscious, channel) = (&founding.nodes[0], &mailbox.nodes[0]);
        assert_eq!(channel.person(), Some(PERSON));
        assert!(conscious.person().is_none(), "an AI carries none");
        let mut unassigned = channel.clone();
        unassigned.config["io"]
            .as_object_mut()
            .expect("io")
            .remove("person_ilk");
        assert!(!unassigned.carries_person(), "its config assigns none");
        let mut other = channel.clone();
        other.relation = Some(Relation {
            works_for: Some(AGENT.to_string()),
            work_role: "channel".to_string(),
        });
        assert!(!other.carries_person(), "it works for another person");
        let capability = desired_state(&billing(), &billing_record()).expect("desired");
        assert!(
            !capability.nodes.iter().any(DesiredNode::carries_person),
            "an agent, a connector and a door carry none"
        );
    }

    #[test]
    fn a_record_without_one_of_the_source_s_nodes_has_no_desired_state() {
        for role in ["conscious", "mailbox"] {
            let mut record = founding_record();
            record.nodes.retain(|node| node.role != role);
            assert!(desired_state(&plain_ed(), &record)
                .expect_err("refused")
                .contains(role));
        }
    }
}
