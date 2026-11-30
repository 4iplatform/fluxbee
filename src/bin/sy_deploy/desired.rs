//! The desired state (docs/digital-executive-v1-stage-2.md §3, stage 3 §4, stage 4 §2): a package
//! plus its blanks' values, with every name and id made concrete: the grouping's refs first (the
//! ED's ILK, its short id, its tenant, its hive, its conscious), the deployment's creation, then
//! each node's name and ILK, each agent's assets, each config and WF definition, and whom each
//! node works for; a founded person with its email, and a connection's channel. It is computed
//! from the deployment's record (its ids, its hive, its pinned runtime versions, its creation) and
//! the package's copy, so a restart computes the same.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use json_router::agent_assets::{
    build_handbook_asset_value, build_personality_asset_value, build_role_asset_value,
    build_skill_asset_value, prepare_agent_asset, sha256_hex,
};

use json_router::solution_package::{
    asset_ref, canonical_bytes, connection_address, node_ilk_ref, node_name_ref, resolve_template,
    resolve_workflow, rfc3339_utc, ParsedPackage, NODE_IO, NODE_WF, REF_DEPLOYMENT_CREATED_AT,
    REF_GROUPING_CONSCIOUS, REF_GROUPING_HIVE, REF_GROUPING_ILK, REF_GROUPING_SHORT_ID,
    REF_GROUPING_TENANT, WORK_ROLE_CAPABILITY, WORK_ROLE_CHANNEL,
};

use crate::store::{DeploymentRecord, GroupingRef, RecordAssets, RecordVault};

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredState {
    pub deployment_id: String,
    pub tenant_id: String,
    pub hive: String,
    pub grouping: GroupingRef,
    /// The person the deployment founds, when it founds one.
    pub person: Option<DesiredPerson>,
    /// A connection's channel, when the deployment is a connection's.
    pub connection: Option<DesiredConnection>,
    pub nodes: Vec<DesiredNode>,
    pub vault: Vec<DesiredVault>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesiredPerson {
    pub ilk_id: String,
    pub display_name: String,
    pub company_name: Option<String>,
    /// The email that identifies the ED, its birth's email connection's address (stage 4 §2.3);
    /// `None` for an ED born without one, before release 4D.
    pub email: Option<String>,
    pub document: Value,
    /// The SHA-256 of the document's canonical bytes, as SY.identity takes it; the SHM holds its
    /// first 16 hex.
    pub document_hash: String,
}

/// A connection's channel (stage 4 §2): its family and address, and its IO, whose connection
/// SY.deploy checks (when its status reports one) before the ED is born or the IO works for it.
#[derive(Debug, Clone, PartialEq)]
pub struct DesiredConnection {
    pub family: String,
    pub address: String,
    pub reports_connection: bool,
    /// The role of its IO.
    pub role: String,
    /// Whether its check passed already (the record's `connection_checked_at_ms`).
    pub checked: bool,
}

impl DesiredPerson {
    pub fn document_hash16(&self) -> &str {
        &self.document_hash[..16]
    }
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
    /// Whether it takes back the retired ILK a node of its name left, of a deployment that holds
    /// nothing (removed, FINDINGS A-373; failed at its connection, A-393): its ILK is restored
    /// before its launch.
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
    let blanks = &record.blanks;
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
    for node in &package.nodes {
        let made = record
            .node(&node.role)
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
            let document_hash = sha256_hex(&canonical_bytes(&document));
            Some(DesiredPerson {
                ilk_id: record.grouping.id.clone(),
                display_name,
                company_name,
                email: record.email.clone(),
                document,
                document_hash,
            })
        }
        None => None,
    };
    let connection = match (&package.connection, package.connection_node()) {
        (Some(spec), Some(node)) => Some(DesiredConnection {
            family: spec.family.clone(),
            address: connection_address(package, blanks)
                .ok_or("the connection's address blank has no value")?,
            reports_connection: spec.reports_connection,
            role: node.role.clone(),
            checked: record.connection_checked_at_ms.is_some(),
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
        nodes.push(DesiredNode {
            role: node.role.clone(),
            kind: node.kind.clone(),
            node_name: made.node_name.clone(),
            ilk_id: made.ilk_id.clone(),
            runtime: made.runtime.clone(),
            runtime_version: made.runtime_version.clone(),
            work_role: node.work_role.clone(),
            config: resolve_template(&node.config, blanks, &refs)?,
            definition: definitions.remove(&node.role),
            workflow,
            relation,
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
        });
    }
    Ok(DesiredState {
        deployment_id: record.deployment_id.clone(),
        tenant_id: record.tenant_id.clone(),
        hive: record.hive.clone(),
        grouping: record.grouping.clone(),
        person,
        connection,
        nodes,
        vault,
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
    use crate::fixtures::{billing, billing_blanks, every_ed, plain_blanks, plain_ed};
    use crate::store::{DeploymentState, RecordNode, SourceRef};

    pub const PERSON: &str = "ilk:550e8400-e29b-41d4-a716-446655440001";
    pub const CONSCIOUS: &str = "ilk:550e8400-e29b-41d4-a716-446655440002";
    pub const CHANNEL: &str = "ilk:550e8400-e29b-41d4-a716-446655440003";

    pub fn plain_record() -> DeploymentRecord {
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
                version: "1".to_string(),
                hash: parsed.hash.clone(),
            },
            founding: true,
            email: None,
            connections: Vec::new(),
            birth: None,
            connection: None,
            connection_checked_at_ms: None,
            blanks: plain_blanks(),
            hive: "worker1".to_string(),
            nodes: vec![
                RecordNode {
                    role: "conscious".to_string(),
                    node_name: "AI.ed4qm7k2xa@worker1".to_string(),
                    ilk_id: CONSCIOUS.to_string(),
                    runtime: "ai.generic".to_string(),
                    runtime_version: "0.1.159".to_string(),
                    work_role: "conscious".to_string(),
                    revived_from: None,
                },
                RecordNode {
                    role: "channel".to_string(),
                    node_name: "IO.wapp.ed4qm7k2xa@worker1".to_string(),
                    ilk_id: CHANNEL.to_string(),
                    runtime: "io.wapp".to_string(),
                    runtime_version: "0.1.159".to_string(),
                    work_role: "channel".to_string(),
                    revived_from: None,
                },
            ],
            assets: BTreeMap::new(),
            vault: Vec::new(),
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
        let desired = desired_state(&plain_ed(), &plain_record()).expect("desired");
        let person = desired.person.as_ref().expect("a founded person");
        assert_eq!(person.ilk_id, PERSON);
        assert_eq!(person.display_name, "Laura Gómez");
        assert_eq!(person.company_name.as_deref(), Some("Acme"));
        let conscious = &desired.nodes[0];
        let channel = &desired.nodes[1];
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
                    "additional_languages": ["en"]
                },
                "channels": [{"type": "whatsapp", "address": "1234567890", "io_node": "IO.wapp.ed4qm7k2xa@worker1"}]
            })
        );
        assert_eq!(
            person.document_hash,
            sha256_hex(&canonical_bytes(&person.document))
        );
        assert_eq!(
            conscious.config,
            json!({"behavior": {"kind": "ai_chat", "model": "claude-sonnet-5-5"}, "speaks_as": PERSON})
        );
        assert_eq!(
            channel.config,
            json!({
                "wapp": {"auth": {"type": "vault_ref", "resource_type": "whatsapp", "key": "acme-laura-wapp"}},
                "io": {
                    "phone_number_id": "1234567890",
                    "waba_id": "998877",
                    "dst_node": "AI.ed4qm7k2xa@worker1",
                    "person_ilk": PERSON
                }
            })
        );
        assert!(channel.definition.is_none());
        assert_eq!(definition.handbooks.len(), 1);
        let role = definition.role.as_ref().expect("a role");
        assert!(role.value["description"]
            .as_str()
            .is_some_and(|text| text.starts_with("You are a digital executive of your company.")));
        assert_eq!(personality.value["name"], json!("Laura Gómez"));
        assert_eq!(
            personality.value["system_fields"]["timezone"],
            json!("America/Argentina/Buenos_Aires")
        );
        assert_eq!(personality.value["narrative"], json!({"voice": "calm"}));
        assert_eq!(
            definition.definition_value(),
            json!({
                "role_hash": role.hash,
                "skill_hashes": [],
                "handbook_hashes": [definition.handbooks[0].hash],
                "personality_hash": personality.hash,
            })
        );
        assert_eq!(
            desired.vault,
            [DesiredVault {
                key: "acme-laura-wapp".to_string(),
                resource_type: "whatsapp".to_string(),
                node_role: "channel".to_string(),
                node_name: "IO.wapp.ed4qm7k2xa@worker1".to_string(),
                ilk_id: CHANNEL.to_string(),
            }]
        );
        // The same record always gives the same state: a resume converges on it.
        assert_eq!(
            desired_state(&plain_ed(), &plain_record()).expect("again"),
            desired
        );
    }

    #[test]
    fn the_shared_texts_hash_the_same_for_every_ed_and_the_personality_differs() {
        let laura = desired_state(&plain_ed(), &plain_record()).expect("laura");
        let mut other = plain_record();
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
        let mut record = plain_record();
        record.deployment_id = "dp3bbbbbbb".to_string();
        record.request_key = "cloud-billing-1".to_string();
        record.grouping.conscious = Some("AI.ed4qm7k2xa@worker1".to_string());
        record.source = SourceRef {
            id: "billing".to_string(),
            version: "1".to_string(),
            hash: parsed.hash.clone(),
        };
        record.founding = false;
        record.blanks = billing_blanks();
        record.nodes = vec![
            RecordNode {
                role: "billing".to_string(),
                node_name: "AI.billing.ed4qm7k2xa@worker1".to_string(),
                ilk_id: AGENT.to_string(),
                runtime: "ai.generic".to_string(),
                runtime_version: "0.1.159".to_string(),
                work_role: "agent".to_string(),
                revived_from: None,
            },
            RecordNode {
                role: "crm".to_string(),
                node_name: "IO.crm.ed4qm7k2xa@worker1".to_string(),
                ilk_id: CONNECTOR.to_string(),
                runtime: "io.api".to_string(),
                runtime_version: "0.1.159".to_string(),
                work_role: "connector".to_string(),
                revived_from: None,
            },
            RecordNode {
                role: "door".to_string(),
                node_name: "WF.billing.ed4qm7k2xa@worker1".to_string(),
                ilk_id: String::new(),
                runtime: "wf.billing.ed4qm7k2xa".to_string(),
                runtime_version: String::new(),
                work_role: "capability".to_string(),
                revived_from: None,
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
    }

    pub const MAILBOX: &str = "ilk:550e8400-e29b-41d4-a716-446655440007";

    /// plain-ed 2's founding record of a birth with its mailbox (`mailbox_record`).
    pub fn founding_record() -> DeploymentRecord {
        let parsed = crate::fixtures::plain_ed_2();
        let mut record = plain_record();
        record.source = SourceRef {
            id: "plain-ed".to_string(),
            version: "2".to_string(),
            hash: parsed.hash.clone(),
        };
        record.blanks = crate::fixtures::ed_blanks();
        record.email = Some("laura@lab.test".to_string());
        record.connections = vec!["dp5ccccccc".to_string()];
        record.nodes.truncate(1);
        record
    }

    /// The mailbox of `founding_record`'s birth, created a second after it.
    pub fn mailbox_record() -> DeploymentRecord {
        let parsed = crate::fixtures::email_imap();
        let mut record = plain_record();
        record.deployment_id = "dp5ccccccc".to_string();
        record.grouping.conscious = Some("AI.ed4qm7k2xa@worker1".to_string());
        record.source = SourceRef {
            id: "email-imap".to_string(),
            version: "1".to_string(),
            hash: parsed.hash.clone(),
        };
        record.founding = false;
        record.birth = Some("dp7xk3m2qa".to_string());
        record.connection = Some(crate::store::RecordConnection {
            family: "email".to_string(),
            address: "laura@lab.test".to_string(),
        });
        record.blanks = crate::fixtures::mailbox_blanks("laura@lab.test");
        record.created_at_ms = 1_795_874_531_001;
        record.nodes = vec![RecordNode {
            role: "mailbox".to_string(),
            node_name: "IO.imap.ed4qm7k2xa@worker1".to_string(),
            ilk_id: MAILBOX.to_string(),
            runtime: "io.imap".to_string(),
            runtime_version: "0.1.167".to_string(),
            work_role: "channel".to_string(),
            revived_from: None,
        }];
        record
    }

    #[test]
    fn a_birth_s_person_takes_its_email_and_its_document_lists_no_channel() {
        let desired =
            desired_state(&crate::fixtures::plain_ed_2(), &founding_record()).expect("desired");
        let person = desired.person.as_ref().expect("a founded person");
        assert_eq!(person.email.as_deref(), Some("laura@lab.test"));
        assert!(
            person.document.get("channels").is_none(),
            "{}",
            person.document
        );
        assert!(desired.connection.is_none());
        assert_eq!(desired.nodes.len(), 1);
        assert!(desired.vault.is_empty());
        // plain-ed 1's founded person, born before stage 4, has none.
        let old = desired_state(&plain_ed(), &plain_record()).expect("desired");
        assert_eq!(old.person.expect("person").email, None);
    }

    #[test]
    fn a_connection_s_io_sends_to_the_ed_s_conscious_carries_the_ed_and_takes_mail_since_its_birth()
    {
        let desired =
            desired_state(&crate::fixtures::email_imap(), &mailbox_record()).expect("desired");
        assert!(desired.person.is_none());
        assert_eq!(
            desired.connection,
            Some(DesiredConnection {
                family: "email".to_string(),
                address: "laura@lab.test".to_string(),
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
            json!({
                "address": "laura@lab.test",
                "dst_node": "AI.ed4qm7k2xa@worker1",
                "person_ilk": PERSON,
                "take_since": "2026-11-28T14:02:11Z",
            })
        );
        assert_eq!(io.config["imap"]["auth"]["key"], json!("acme-laura-imap"));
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
                node_name: "IO.imap.ed4qm7k2xa@worker1".to_string(),
                ilk_id: MAILBOX.to_string(),
            }]
        );
        // The same record always gives the same instant: a resume writes the same config.
        assert_eq!(
            desired_state(&crate::fixtures::email_imap(), &mailbox_record()).expect("again"),
            desired
        );
        // It carries the ED its config assigns and it works for (FINDINGS A-382); it revives
        // nothing, its check not passed yet.
        assert_eq!(io.person(), Some(PERSON));
        assert!(!io.revived);
        let mut record = mailbox_record();
        record.nodes[0].revived_from = Some("dp6rrrrrrr".to_string());
        record.connection_checked_at_ms = Some(1_795_874_532_000);
        let revived = desired_state(&crate::fixtures::email_imap(), &record).expect("revived");
        assert!(revived.nodes[0].revived);
        assert!(revived.connection.as_ref().is_some_and(|c| c.checked));
    }

    #[test]
    fn only_a_channel_io_its_config_assigning_it_the_ed_carries_a_person() {
        let desired = desired_state(&plain_ed(), &plain_record()).expect("desired");
        let [conscious, channel] = &desired.nodes[..] else {
            panic!("two nodes: {:?}", desired.nodes)
        };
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
        let mut record = plain_record();
        record.nodes.pop();
        assert!(desired_state(&plain_ed(), &record)
            .expect_err("refused")
            .contains("channel"));
    }
}
