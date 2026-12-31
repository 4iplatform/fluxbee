//! The solution package (docs/digital-executive-v1-stage-3.md §1, §2): the one format of a
//! deployable solution, its checks, the templates its configs, documents, assets and WF
//! definitions are written with, and the checks of its blanks' values. Every package is read
//! through it: the stores' (`package_store`), by Archi and SY.deploy alike, and the copies
//! SY.deploy keeps.
//!
//! A package holds:
//! - its `kind`: `executive` (the base of an ED: it founds the ED and its conscious),
//!   `capability` (agents behind an ED, IOs to external systems, a WF at its door),
//!   `infrastructure` (general for all of a tenant's EDs) or `connection` (one IO, an ED's
//!   channel: its mailbox; docs/digital-executive-v1-stage-4.md §2);
//! - its offer: `origin` (`system`, `catalog`, `custom`) and `offered_to` (`{"tenants": "all"}` or
//!   `{"tenants": ["tnt:..."]}`, a custom package's one tenant; for a capability, `"eds": "all"` or
//!   the short ids of the EDs it is offered to);
//! - `blanks`: each with a name, a type that carries its check, and whether it is optional;
//! - `founds` (an executive only): the person it founds, its names from the blanks and its email,
//!   its mailbox's address (`mailbox.address`), and its document;
//! - `mailbox` (an executive only, always): the ED's system mailbox, made at its birth
//!   (docs/ed-system-mailbox-v1.md): the blank that holds its name, the part before the `@`, which
//!   Fluxbee Cloud gives as it chooses, and the role of the package's IO that reads and sends it
//!   (`io.email.imap`, one per mailbox). SY.deploy fills the `mailbox.*` refs from the
//!   installation's mail server, and gives that IO the mailbox's credential;
//! - `responsibilities` (a capability only): its particular responsibilities, each `{id, text,
//!   limits}`, which SY.deploy writes as the document of its door's ILK, the limits filled
//!   (`capability_document`; docs/digital-executive-v1-layer-3.md §14, step 4);
//! - a connection's `family` (`email`, ...), its `address` (the blank that holds it, or none when
//!   its channel learns it once connected, as an ED's Slack account; an email's always), its
//!   `credential` (what Cloud asks for and where it goes) and `reports_connection` (whether its IO's
//!   status says its connection's state, which SY.deploy waits for);
//! - `nodes`: each with its role, its kind (`AI`, `IO` or `WF`), its middle name part, its
//!   `work_role`, and, for an `AI` or an `IO`, its runtime and its config with the blanks in place
//!   (an agent's with its definition's assets), or, for a `WF`, its definition alone (no runtime,
//!   no config: SY.deploy deploys it with `wf_rules_compile_apply`, on `wf.engine`);
//! - `vault`: which blank's key goes to which node.
//!
//! Its configs, its document, its assets and its WF definitions are templates: an object
//! `{"$blank": "<name>[.<field>]"}` stands for a blank's value (with `"optional": true`, a missing
//! value drops its key), and an object `{"$ref": "<name>"}` for a name or an id SY.deploy makes
//! concrete (`REF_*`, `nodes.<role>.node_name|ilk_id`, `assets.<role>.role|personality`, an
//! executive's `mailbox.*`; with `"optional": true`, one with no value drops its key, as an
//! installation's mail server that names no port); one it does not know refuses the package. In a
//! WF definition, which uses `$ref` itself (`input.*`,
//! `state.*`, `event.*`), only a `$ref` whose path starts with `grouping.`, `deployment.`, `nodes.`
//! or `assets.` is SY.deploy's: every other one stays exactly as written, for the WF engine.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::agent_assets::{canonical_agent_asset_bytes, sha256_hex};

/// The one schema of a package this release reads.
pub const PACKAGE_SCHEMA: u64 = 1;

/// A package's most bytes, serialized compact (`PACKAGE_TOO_LARGE`;
/// docs/package-catalog-one-store-v1.md §5 P6).
pub const PACKAGE_MAX_BYTES: usize = 128 * 1024;

/// A package's sections.
const PACKAGE_SECTIONS: &[&str] = &[
    "schema",
    "id",
    "version",
    "kind",
    "origin",
    "offered_to",
    "title",
    "description",
    "blanks",
    "founds",
    "mailbox",
    "responsibilities",
    "family",
    "address",
    "credential",
    "reports_connection",
    "nodes",
    "vault",
];

/// The sections a package may hold one day that SY.deploy cannot build yet (stage 3 §10): a
/// package with one is refused before any step.
const SECTIONS_NOT_BUILT_YET: &[&str] = &[
    "workflows",
    "wfs",
    "routes",
    "vpns",
    "policy",
    "opa",
    "hives",
    "runtimes",
];

/// The refs a package's templates may name, filled by SY.deploy from the grouping: the ED's ILK
/// (its person), the grouping's short id, its tenant and its hive, and, for a capability of one ED
/// and a connection, the node name of the ED's conscious.
pub const REF_GROUPING_ILK: &str = "grouping.ilk_id";
pub const REF_GROUPING_SHORT_ID: &str = "grouping.short_id";
pub const REF_GROUPING_TENANT: &str = "grouping.tenant_id";
pub const REF_GROUPING_HIVE: &str = "grouping.hive";
pub const REF_GROUPING_CONSCIOUS: &str = "grouping.conscious";

/// The ref of the deployment's own creation, for any package: the RFC 3339 instant in UTC, to the
/// second, at which SY.deploy made its record (`rfc3339_utc`). A connection's IO takes it as where
/// the history of its channel ends for the ED (io.email.imap's `email.take_since`).
pub const REF_DEPLOYMENT_CREATED_AT: &str = "deployment.created_at";

/// The refs of an executive's system mailbox (docs/ed-system-mailbox-v1.md), filled by SY.deploy
/// from the order and the installation's mail server: its address (the name its blank holds, `@`,
/// the server's domain), the tenant's vault key that holds its password (`{password}`, of
/// `MAILBOX_RESOURCE_TYPE`), and the server's IMAP and SMTP data. The ports, the securities and
/// the certificate's fingerprint are the installation's to name or not: a template names them
/// with `"optional": true`.
pub const REF_MAILBOX_ADDRESS: &str = "mailbox.address";
pub const REF_MAILBOX_CREDENTIAL_KEY: &str = "mailbox.credential_key";
pub const REF_MAILBOX_IMAP_HOST: &str = "mailbox.imap_host";
pub const REF_MAILBOX_IMAP_PORT: &str = "mailbox.imap_port";
pub const REF_MAILBOX_IMAP_SECURITY: &str = "mailbox.imap_security";
pub const REF_MAILBOX_SMTP_HOST: &str = "mailbox.smtp_host";
pub const REF_MAILBOX_SMTP_PORT: &str = "mailbox.smtp_port";
pub const REF_MAILBOX_SMTP_SECURITY: &str = "mailbox.smtp_security";
pub const REF_MAILBOX_TLS_FINGERPRINT: &str = "mailbox.tls_fingerprint";

/// Every `mailbox.*` ref, in the order above.
pub const MAILBOX_REFS: &[&str] = &[
    REF_MAILBOX_ADDRESS,
    REF_MAILBOX_CREDENTIAL_KEY,
    REF_MAILBOX_IMAP_HOST,
    REF_MAILBOX_IMAP_PORT,
    REF_MAILBOX_IMAP_SECURITY,
    REF_MAILBOX_SMTP_HOST,
    REF_MAILBOX_SMTP_PORT,
    REF_MAILBOX_SMTP_SECURITY,
    REF_MAILBOX_TLS_FINGERPRINT,
];

/// The resource type of a system mailbox's password in the tenant's vault: what io.email.imap
/// reads its password as.
pub const MAILBOX_RESOURCE_TYPE: &str = "imap";

/// The family of an email connection (stage 4 §2.4): a customer's own mailbox, with its own
/// address (docs/ed-system-mailbox-v1.md §1.8).
pub const FAMILY_EMAIL: &str = "email";

/// The node kinds a package deploys.
pub const NODE_AI: &str = "AI";
pub const NODE_IO: &str = "IO";
pub const NODE_WF: &str = "WF";

/// The runtime of every WF node: SY.wf-rules packages each definition as `wf.<workflow name>` on
/// it.
pub const WF_ENGINE: &str = "wf.engine";

/// The one AI runtime: every AI node a package deploys runs it.
pub const RUNTIME_AI_GENERIC: &str = "ai.generic";

/// The runtime version a package's AI or IO runs when it names none: the installation's, as the
/// runtimes manifest's pointer moves (FINDINGS A-417).
pub const RUNTIME_VERSION_CURRENT: &str = "current";

/// The roles a part plays for its person (stage 3 §2): the same names as identity's `work_role`.
pub const WORK_ROLE_CONSCIOUS: &str = "conscious";
pub const WORK_ROLE_CHANNEL: &str = "channel";
pub const WORK_ROLE_AGENT: &str = "agent";
pub const WORK_ROLE_CONNECTOR: &str = "connector";
pub const WORK_ROLE_CAPABILITY: &str = "capability";

/// The AI providers an agent may name.
const AI_PROVIDERS: &[&str] = &["anthropic", "openai"];

/// A capability's particular responsibilities (docs/digital-executive-v1-layer-3.md §14, step 4's
/// contract, point 1): at most 16, each id of the structure's form (1 to 64 of `[a-z0-9-]`), its
/// text and its limits each at most 2048 bytes once trimmed, as SY.identity bounds a position's.
const RESPONSIBILITIES_MAX: usize = 16;
const RESPONSIBILITY_ID_MAX_BYTES: usize = 64;
const RESPONSIBILITY_TEXT_MAX_BYTES: usize = 2048;
const RESPONSIBILITY_LIMITS_MAX_BYTES: usize = 2048;

/// The schema of a capability's document (`capability_document`).
const CAPABILITY_DOCUMENT_SCHEMA: u64 = 1;

/// The most a capability's door's document may be in its canonical bytes, SY.identity's bound
/// (`check_capability_document`, 64 KiB as a person's): a capability whose document may pass it
/// is refused at its release (`check_responsibilities`).
const CAPABILITY_DOCUMENT_MAX_BYTES: usize = 64 * 1024;

/// The kinds of solution (stage 3 §1, stage 4 §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PackageKind {
    /// The base of an ED: it founds the ED, with its email, and its conscious, in a new ED
    /// grouping.
    Executive,
    /// An extension of an ED: agents behind it, IOs to external systems, a WF at its door; into an
    /// ED's grouping, or into its tenant's grouping for every ED of the tenant.
    Capability,
    /// General for all of a tenant's EDs, into the tenant's grouping.
    Infrastructure,
    /// One IO, an ED's channel to people (its mailbox), one instance per
    /// credential: into an ED's grouping, always after its birth.
    Connection,
}

impl PackageKind {
    pub const ALL: [PackageKind; 4] = [
        PackageKind::Executive,
        PackageKind::Capability,
        PackageKind::Infrastructure,
        PackageKind::Connection,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PackageKind::Executive => "executive",
            PackageKind::Capability => "capability",
            PackageKind::Infrastructure => "infrastructure",
            PackageKind::Connection => "connection",
        }
    }

    /// A kind by its name.
    pub fn parse(name: &str) -> Option<PackageKind> {
        match name {
            "executive" => Some(PackageKind::Executive),
            "capability" => Some(PackageKind::Capability),
            "infrastructure" => Some(PackageKind::Infrastructure),
            "connection" => Some(PackageKind::Connection),
            _ => None,
        }
    }

    /// The work roles of its nodes, each with the node kind that plays it.
    fn roles(self) -> &'static [(&'static str, &'static str)] {
        match self {
            // Its conscious, and the IO of its system mailbox (`mailbox.node`).
            PackageKind::Executive => {
                &[(WORK_ROLE_CONSCIOUS, NODE_AI), (WORK_ROLE_CHANNEL, NODE_IO)]
            }
            PackageKind::Capability => &[
                (WORK_ROLE_AGENT, NODE_AI),
                (WORK_ROLE_CONNECTOR, NODE_IO),
                (WORK_ROLE_CAPABILITY, NODE_WF),
            ],
            PackageKind::Infrastructure => {
                &[(WORK_ROLE_AGENT, NODE_AI), (WORK_ROLE_CONNECTOR, NODE_IO)]
            }
            PackageKind::Connection => &[(WORK_ROLE_CHANNEL, NODE_IO)],
        }
    }
}

/// Where a package comes from (stage 3 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Ships with Fluxbee (`/usr/share/fluxbee/solutions/`): Archi reads and derives it, never
    /// edits it.
    System,
    /// Archi's standard, for every tenant.
    Catalog,
    /// Made by Archi for one tenant.
    Custom,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::System => "system",
            Origin::Catalog => "catalog",
            Origin::Custom => "custom",
        }
    }

    pub fn parse(name: &str) -> Option<Origin> {
        match name {
            "system" => Some(Origin::System),
            "catalog" => Some(Origin::Catalog),
            "custom" => Some(Origin::Custom),
            _ => None,
        }
    }
}

/// Who a package is offered to: every one, or the ones named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    All,
    Only(Vec<String>),
}

impl Audience {
    pub fn admits(&self, who: &str) -> bool {
        match self {
            Audience::All => true,
            Audience::Only(names) => names.iter().any(|name| name == who),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Audience::All => json!("all"),
            Audience::Only(names) => json!(names),
        }
    }

    fn parse(value: &Value, what: &str, form: impl Fn(&str) -> bool) -> Result<Audience, String> {
        match value {
            Value::String(text) if text == "all" => Ok(Audience::All),
            Value::Array(items) => {
                let mut names = Vec::with_capacity(items.len());
                for item in items {
                    match item.as_str() {
                        Some(name) if form(name) => {
                            if !names.iter().any(|known| known == name) {
                                names.push(name.to_string());
                            }
                        }
                        _ => return Err(format!("{what} is \"all\" or a list of their ids")),
                    }
                }
                if names.is_empty() {
                    return Err(format!("{what} names at least one, or is \"all\""));
                }
                Ok(Audience::Only(names))
            }
            _ => Err(format!("{what} is \"all\" or a list of their ids")),
        }
    }
}

/// A package's offer: where it comes from, and who it is offered to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub origin: Origin,
    pub tenants: Audience,
    /// A capability's EDs, by short id; `All` for every other kind.
    pub eds: Audience,
}

impl Offer {
    /// Reads an offer: `origin` and `offered_to`, as a package of `kind` holds them.
    pub fn parse(kind: PackageKind, origin: &Value, offered_to: &Value) -> Result<Offer, String> {
        let origin = origin
            .as_str()
            .and_then(Origin::parse)
            .ok_or("a package's origin is one of system, catalog and custom")?;
        let Some(fields) = offered_to.as_object() else {
            return Err("a package's offered_to is an object: {\"tenants\", \"eds\"?}".to_string());
        };
        if let Some(extra) = fields.keys().find(|key| *key != "tenants" && *key != "eds") {
            return Err(format!(
                "a package's offered_to takes tenants and, for a capability, eds, not '{extra}'"
            ));
        }
        let tenants = Audience::parse(
            fields.get("tenants").unwrap_or(&Value::Null),
            "offered_to.tenants",
            is_tenant_id,
        )?;
        if origin == Origin::Custom
            && !matches!(&tenants, Audience::Only(names) if names.len() == 1)
        {
            return Err("a custom package is offered to exactly one tenant".to_string());
        }
        let eds = match fields.get("eds") {
            None | Some(Value::Null) => Audience::All,
            Some(_) if kind != PackageKind::Capability => {
                return Err("only a capability's offered_to names its eds".to_string())
            }
            Some(value) => Audience::parse(value, "offered_to.eds", is_ed_short_id)?,
        };
        Ok(Offer {
            origin,
            tenants,
            eds,
        })
    }

    /// Its `offered_to`, as a package writes it.
    pub fn offered_to_value(&self, kind: PackageKind) -> Value {
        let mut value = json!({"tenants": self.tenants.to_value()});
        if kind == PackageKind::Capability {
            value["eds"] = self.eds.to_value();
        }
        value
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BlankType {
    /// A name: a string of at most `max_bytes` (128 without it), no control characters.
    Name,
    /// A personality: timezone (a zone as the IANA database names it), country_code and
    /// primary_language, and optionally region_code, deals_with, description, biographical and
    /// narrative.
    Personality,
    /// A key of the blank's `resource_type` in the tenant.
    VaultKey,
    /// An ILK of the deployment's tenant.
    TenantIlk,
    /// Any JSON value.
    Value,
    /// An email address: one `@`, a local part and a domain with a dot, no white space.
    Email,
    /// A host name (letters, digits and hyphens, in labels joined by dots) or an IP address.
    Host,
    /// A port: a whole number from 1 to 65535.
    Port,
    /// One of the blank's `options`, a string.
    Choice,
    /// A certificate's fingerprint: 64 lowercase hex, the SHA-256 of its DER.
    Fingerprint,
    /// The name of an ED's system mailbox, the part before the `@` (docs/ed-system-mailbox-v1.md
    /// §1.6): 1 to 64 of `[a-z0-9._-]`, starting with a letter or a digit, no `..`, not ending in
    /// `.`, as the mail server's service takes it.
    MailboxName,
}

impl BlankType {
    pub fn as_str(self) -> &'static str {
        match self {
            BlankType::Name => "name",
            BlankType::Personality => "personality",
            BlankType::VaultKey => "vault_key",
            BlankType::TenantIlk => "tenant_ilk",
            BlankType::Value => "value",
            BlankType::Email => "email",
            BlankType::Host => "host",
            BlankType::Port => "port",
            BlankType::Choice => "choice",
            BlankType::Fingerprint => "fingerprint",
            BlankType::MailboxName => "mailbox_name",
        }
    }
}

/// A blank of a package: what the user fills in Cloud's form. Its description is the form's help;
/// an optional one may be left unfilled, and every `$blank` that names it is optional too, so its
/// key drops; a choice names its options.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BlankSpec {
    pub name: String,
    #[serde(rename = "type")]
    pub blank_type: BlankType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default)]
    pub description: String,
}

/// How a connection's credential is asked for (stage 4 §2.2): a password, a token of the
/// provider's console, or an OAuth login Cloud runs.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    Password,
    Token,
    Oauth,
}

/// A field of a credential's value, as Cloud asks for it and writes it to the vault.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CredentialField {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// A connection's credential (stage 4 §2.2): what Cloud asks for, by its kind, and the vault key's
/// `resource_type` it writes it under (`put_token`), the one its credential blank names; never in
/// the order, which carries the key's name alone. A password and a token name the value's
/// `fields`; an OAuth login names its `provider` and its `scopes`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CredentialSpec {
    pub kind: CredentialKind,
    pub resource_type: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<CredentialField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

/// What a connection package adds (stage 4 §2.1): its family, the blank that holds its address,
/// its credential, and whether its IO's status says its connection's state
/// (`extensions.connection`), which SY.deploy reads once the IO works for the ED and records in
/// the connection's deployment. An IO that keeps no connection of its own (one its provider calls
/// by a webhook) reports none.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionSpec {
    pub family: String,
    /// The `$blank` path of the address: a blank's name, or a field of it
    /// (`mailbox.address`). `None` when the channel learns it once connected, as the node of an
    /// ED's Slack account does: the order then holds no address, and identity keeps it one ED's when
    /// the IO registers it (docs/io/io-skeleton-v1.md row 10, FINDINGS A-512). An email's is always
    /// named.
    pub address: Option<String>,
    pub credential: CredentialSpec,
    pub reports_connection: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FoundsSpec {
    pub person: PersonSpec,
    pub document: Value,
}

/// The person an executive founds: its names and its email, each a template. Its email is exactly
/// `{"$ref": "mailbox.address"}`, its system mailbox's (docs/ed-system-mailbox-v1.md): one that
/// names none (`null` here) is refused with that form.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PersonSpec {
    pub display_name: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_name: Option<Value>,
    #[serde(default)]
    pub email: Value,
}

/// An executive's system mailbox (docs/ed-system-mailbox-v1.md): the blank that holds its name
/// (exactly `{"$blank": "<a mailbox_name blank, not optional>"}` in the package) and the role of
/// the package's IO that reads and sends it, a channel. SY.deploy makes the mailbox first at the
/// birth, gives that IO its credential, and deletes the mailbox with the ED.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxSpec {
    /// The blank that holds its name.
    pub name: String,
    /// The role of its IO.
    pub node: String,
}

/// A particular responsibility a capability brings (docs/digital-executive-v1-layer-3.md §14, step
/// 4's contract, point 1): its id, unique in the package, which the ED reads as
/// `<capability>/<id>`; what it is about, written by whoever designs the capability; and its
/// limits, what the ED decides alone: a text, `""` for none, or exactly `{"$blank": "<name>"}` of
/// a blank of type `value` that is not optional, which Cloud's form asks for at deploy. Only the
/// ED the capability works for reads it, and beyond its limits the ED's boss approves.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ResponsibilitySpec {
    pub id: String,
    pub text: String,
    pub limits: Value,
}

/// An agent's definition: its assets, each a template.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DefinitionSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handbooks: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality: Option<Value>,
}

impl DefinitionSpec {
    pub fn templates(&self) -> impl Iterator<Item = &Value> {
        self.role
            .iter()
            .chain(self.skills.iter())
            .chain(self.handbooks.iter())
            .chain(self.personality.iter())
    }
}

/// A node a package deploys.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeSpec {
    pub role: String,
    /// `AI`, `IO` or `WF`.
    pub kind: String,
    pub middle: Option<String>,
    /// Its runtime, which an AI and an IO name; a WF names none, and runs on `wf.engine`.
    pub runtime: String,
    /// The version of its runtime it runs: `current`, which follows the installation's, unless
    /// the package names an exact one, its author's call where a change would be dangerous
    /// (FINDINGS A-417). A version of a runtime the .deb brings is gone at the next release.
    /// Empty for a WF, which SY.wf-rules versions.
    pub runtime_version: String,
    pub work_role: String,
    /// An agent's AI provider, whose key the tenant must hold (`AI_KEY_MISSING`).
    pub provider: Option<String>,
    /// An AI's or an IO's config, a template; `{}` for a WF.
    pub config: Value,
    /// An agent's definition: its assets.
    pub assets: Option<DefinitionSpec>,
    /// A WF's definition, a template.
    pub workflow: Option<Value>,
}

impl NodeSpec {
    pub fn is_wf(&self) -> bool {
        self.kind == NODE_WF
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VaultSpec {
    pub key: Value,
    pub resource_type: String,
    /// The role of the node the key is assigned to.
    pub to: String,
}

/// A package as read.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub schema: u64,
    pub id: String,
    pub version: String,
    pub kind: PackageKind,
    pub offer: Offer,
    pub title: String,
    pub description: String,
    pub blanks: Vec<BlankSpec>,
    pub founds: Option<FoundsSpec>,
    /// An executive's system mailbox (an executive only, always).
    pub mailbox: Option<MailboxSpec>,
    /// A capability's particular responsibilities (a capability only; none for every other kind).
    pub responsibilities: Vec<ResponsibilitySpec>,
    /// A connection's family, address, credential and status (a connection only).
    pub connection: Option<ConnectionSpec>,
    pub nodes: Vec<NodeSpec>,
    pub vault: Vec<VaultSpec>,
}

/// The kinds of grouping a package deploys into.
pub const GROUPING_ED: &str = "ed";
pub const GROUPING_TENANT: &str = "tenant";

impl Package {
    /// A capability's door: its one node of work role `capability`, a WF.
    pub fn door(&self) -> Option<&NodeSpec> {
        self.nodes
            .iter()
            .find(|node| node.work_role == WORK_ROLE_CAPABILITY)
    }

    /// Whether it is a capability of every ED of its tenant: its door's `start_from` is the
    /// consciouses marker.
    pub fn for_every_ed(&self) -> bool {
        self.kind == PackageKind::Capability
            && self
                .door()
                .and_then(|door| door.workflow.as_ref())
                .is_some_and(|definition| definition["start_from"] == json!([consciouses_marker()]))
    }

    /// The role of the node an address names (FINDINGS A-516): an executive's system mailbox's IO,
    /// or a connection's IO, its one node, when its order carries its address. `None` for every
    /// other package, and for a connection whose channel learns its address once connected (an
    /// ED's Slack account), whose IO keeps the name its short id gives.
    pub fn addressed_role(&self) -> Option<&str> {
        if let Some(mailbox) = &self.mailbox {
            return Some(mailbox.node.as_str());
        }
        match &self.connection {
            Some(connection) if connection.address.is_some() => {
                self.nodes.first().map(|node| node.role.as_str())
            }
            _ => None,
        }
    }

    /// The kind of grouping it deploys into: an executive a new ED grouping; a capability of one
    /// ED and a connection that ED's; infrastructure and a capability of every ED their tenant's.
    pub fn deploys_into(&self) -> &'static str {
        match self.kind {
            PackageKind::Executive | PackageKind::Connection => GROUPING_ED,
            PackageKind::Capability if !self.for_every_ed() => GROUPING_ED,
            _ => GROUPING_TENANT,
        }
    }

    /// The blank a template's `$blank` names, by the path's first part.
    pub fn blank(&self, path: &str) -> Option<&BlankSpec> {
        let name = path.split('.').next().unwrap_or_default();
        self.blanks.iter().find(|blank| blank.name == name)
    }

    /// A connection's IO: its one node.
    pub fn connection_node(&self) -> Option<&NodeSpec> {
        self.connection.as_ref()?;
        self.nodes.first()
    }

    /// Whether a vault entry gives the connection's own credential: its key to the connection's
    /// IO, of the type its sheet's credential names (docs/io/io-email-imap-v1.md §4). The IO waits
    /// for its value (`waiting_credential`), so an order does not require the key, and SY.deploy's
    /// assignment reserves it for the IO when the tenant holds none yet.
    pub fn is_connection_credential(&self, entry: &VaultSpec) -> bool {
        match (&self.connection, self.connection_node()) {
            (Some(connection), Some(node)) => {
                entry.to == node.role && entry.resource_type == connection.credential.resource_type
            }
            _ => false,
        }
    }
}

/// A package as read, with its hash.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedPackage {
    pub package: Package,
    /// `sha256:` and the SHA-256 of its canonical bytes: what a deployment pins.
    pub hash: String,
    /// The canonical bytes, what SY.deploy keeps as the package's copy.
    pub canonical: Vec<u8>,
}

/// The consciouses marker a door for every ED of its tenant writes in its `start_from`
/// (docs/wf-orchestration-v1.md §5.6).
pub fn consciouses_marker() -> Value {
    json!({"consciouses": "tenant"})
}

fn is_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'.' | b'_')
        })
}

fn is_name_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

fn is_uuid_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|uuid| uuid::Uuid::parse_str(uuid).is_ok())
}

/// Whether `id` is an ILK id, `ilk:<uuid>`.
pub fn is_ilk_id(id: &str) -> bool {
    is_uuid_id(id, "ilk:")
}

/// Whether `id` is a tenant id, `tnt:<uuid>`.
pub fn is_tenant_id(id: &str) -> bool {
    is_uuid_id(id, "tnt:")
}

/// Whether `id` is an ED grouping's short id: `ed`, a digit from 2 to 7, and 7 of `[a-z2-7]`.
pub fn is_ed_short_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("ed") else {
        return false;
    };
    let bytes = rest.as_bytes();
    bytes.len() == 8
        && matches!(bytes[0], b'2'..=b'7')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || matches!(byte, b'2'..=b'7'))
}

/// A JSON value with every object's keys sorted, at every depth, serialized compact: the bytes a
/// hash is taken of, as SY.identity takes a person's document's (`canonical_json`) and Archi an
/// asset's.
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    canonical_agent_asset_bytes(value).unwrap_or_else(|_| value.to_string().into_bytes())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackage {
    schema: u64,
    id: String,
    version: String,
    kind: String,
    #[serde(default)]
    origin: Option<Value>,
    #[serde(default)]
    offered_to: Option<Value>,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    blanks: Vec<BlankSpec>,
    #[serde(default)]
    founds: Option<FoundsSpec>,
    #[serde(default)]
    mailbox: Option<Value>,
    #[serde(default)]
    responsibilities: Option<Vec<ResponsibilitySpec>>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    address: Option<Value>,
    #[serde(default)]
    credential: Option<Value>,
    #[serde(default)]
    reports_connection: Option<bool>,
    nodes: Vec<RawNode>,
    #[serde(default)]
    vault: Vec<VaultSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    role: String,
    kind: String,
    #[serde(default)]
    middle: Option<String>,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    runtime_version: Option<String>,
    work_role: String,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    config: Option<Value>,
    #[serde(default)]
    definition: Option<Value>,
}

/// Reads a package and checks it: its sections, its fields, its kind's roles, its door, its offer
/// and the names its templates use. Any error names what is wrong, never a value.
pub fn parse_package(raw: &str) -> Result<ParsedPackage, String> {
    let value: Value =
        serde_json::from_str(raw).map_err(|err| format!("the package is not JSON: {err}"))?;
    parse_package_value(&value)
}

/// The same, of a package already read as JSON (a store's, or a release's).
pub fn parse_package_value(value: &Value) -> Result<ParsedPackage, String> {
    let Some(sections) = value.as_object() else {
        return Err("a package is a JSON object".to_string());
    };
    for key in sections.keys() {
        if SECTIONS_NOT_BUILT_YET.contains(&key.as_str()) {
            return Err(format!(
                "SY.deploy cannot build a package's '{key}' yet: the package is refused before any step"
            ));
        }
        if !PACKAGE_SECTIONS.contains(&key.as_str()) {
            return Err(format!("a package has no section '{key}'"));
        }
    }
    let raw: RawPackage = serde_json::from_value(value.clone())
        .map_err(|err| format!("the package does not read: {err}"))?;
    let package = read_package(raw)?;
    check_package(&package)?;
    let canonical = canonical_bytes(value);
    let hash = format!("sha256:{}", sha256_hex(&canonical));
    Ok(ParsedPackage {
        package,
        hash,
        canonical,
    })
}

fn read_package(raw: RawPackage) -> Result<Package, String> {
    let kind = PackageKind::parse(&raw.kind)
        .ok_or("a package's kind is one of executive, capability, infrastructure and connection")?;
    let offer = match (&raw.origin, &raw.offered_to) {
        (Some(origin), Some(offered_to)) => Offer::parse(kind, origin, offered_to)?,
        _ => return Err("a package names its origin and its offered_to".to_string()),
    };
    let connection = read_connection(
        kind,
        raw.family,
        raw.address,
        raw.credential,
        raw.reports_connection,
    )?;
    // Only a capability brings particular responsibilities (docs/digital-executive-v1-layer-3.md
    // §14, step 4): an executive's are the structure's, a position's.
    let responsibilities = match raw.responsibilities {
        Some(_) if kind != PackageKind::Capability => {
            return Err("only a capability brings particular responsibilities".to_string())
        }
        responsibilities => responsibilities.unwrap_or_default(),
    };
    let mailbox = read_mailbox(kind, raw.mailbox)?;
    let mut nodes = Vec::with_capacity(raw.nodes.len());
    for node in raw.nodes {
        nodes.push(read_node(node)?);
    }
    Ok(Package {
        schema: raw.schema,
        id: raw.id,
        version: raw.version,
        kind,
        offer,
        title: raw.title,
        description: raw.description,
        blanks: raw.blanks,
        founds: raw.founds,
        mailbox,
        responsibilities,
        connection,
        nodes,
        vault: raw.vault,
    })
}

/// How an executive names its system mailbox (docs/ed-system-mailbox-v1.md).
const MAILBOX_FORM: &str = "an executive names its system mailbox: {\"name\": {\"$blank\": \"<a mailbox_name blank>\"}, \"node\": \"<the role of its IO>\"}";

/// An executive's `mailbox` (docs/ed-system-mailbox-v1.md), which every executive names and no
/// other kind: `name`, exactly `{"$blank": "<blank>"}`, and `node`, a role. The blank's type and
/// the node's kind are `check_mailbox`'s.
fn read_mailbox(kind: PackageKind, mailbox: Option<Value>) -> Result<Option<MailboxSpec>, String> {
    let Some(mailbox) = mailbox else {
        return match kind {
            PackageKind::Executive => Err(format!(
                "an executive is born with its system mailbox: {MAILBOX_FORM}"
            )),
            _ => Ok(None),
        };
    };
    if kind != PackageKind::Executive {
        return Err("only an executive names a system mailbox".to_string());
    }
    let fields = mailbox.as_object().ok_or(MAILBOX_FORM)?;
    if fields.keys().any(|key| key != "name" && key != "node") {
        return Err(MAILBOX_FORM.to_string());
    }
    let name = fields
        .get("name")
        .and_then(Value::as_object)
        .filter(|name| name.len() == 1)
        .and_then(|name| name.get("$blank"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or(MAILBOX_FORM)?;
    let node = fields
        .get("node")
        .and_then(Value::as_str)
        .filter(|node| !node.trim().is_empty())
        .ok_or(MAILBOX_FORM)?;
    Ok(Some(MailboxSpec {
        name: name.to_string(),
        node: node.to_string(),
    }))
}

/// An executive's system mailbox checked (docs/ed-system-mailbox-v1.md): its name's blank is a
/// `mailbox_name`, whole and not optional; its node is the package's one channel, an IO, which
/// carries the ED (its config's `io.person_ilk` is the ED's ILK, as a connection's IO's), so the
/// mailbox's mail reaches its ED from the first.
fn check_mailbox(package: &Package, mailbox: &MailboxSpec) -> Result<(), String> {
    if !package.blank(&mailbox.name).is_some_and(|blank| {
        blank.name == mailbox.name && blank.blank_type == BlankType::MailboxName && !blank.optional
    }) {
        return Err(format!(
            "an executive's mailbox names its name's blank, of type mailbox_name and not optional: not '{}'",
            mailbox.name
        ));
    }
    let channels: Vec<&NodeSpec> = package
        .nodes
        .iter()
        .filter(|node| node.work_role == WORK_ROLE_CHANNEL)
        .collect();
    match channels.as_slice() {
        [node] if node.role == mailbox.node => {}
        _ => {
            return Err(format!(
                "an executive's one channel is its mailbox's IO, the node '{}'",
                mailbox.node
            ))
        }
    }
    let node = channels[0];
    if node.config["io"]["person_ilk"] != json!({"$ref": REF_GROUPING_ILK}) {
        return Err(format!(
            "the mailbox's IO '{}' carries its ED: its config's io.person_ilk is {{\"$ref\": \"{REF_GROUPING_ILK}\"}}",
            node.role
        ));
    }
    Ok(())
}

/// A connection's own sections (stage 4 §2.1), refused on any other kind: `family`, a token;
/// `address`, exactly `{"$blank": "<path>"}`, or left out by a connection whose channel learns its
/// address once connected; `credential`; `reports_connection`, true or false.
fn read_connection(
    kind: PackageKind,
    family: Option<String>,
    address: Option<Value>,
    credential: Option<Value>,
    reports_connection: Option<bool>,
) -> Result<Option<ConnectionSpec>, String> {
    if kind != PackageKind::Connection {
        if family.is_some()
            || address.is_some()
            || credential.is_some()
            || reports_connection.is_some()
        {
            return Err(
                "only a connection names a family, an address, a credential and reports_connection"
                    .to_string(),
            );
        }
        return Ok(None);
    }
    let family = family
        .filter(|family| is_token(family))
        .ok_or("a connection names its family: 1 to 64 of [a-z0-9._-], as email")?;
    let address = match address {
        None => None,
        Some(address) => Some(
            match address.as_object() {
                Some(object) if object.len() == 1 => object
                    .get("$blank")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .filter(|path| !path.trim().is_empty()),
                _ => None,
            }
            .ok_or(
                "a connection's address names the blank that holds it, exactly {\"$blank\": \"<blank>[.<field>]\"}",
            )?,
        ),
    };
    let credential: CredentialSpec = serde_json::from_value(
        credential.ok_or("a connection names its credential: {kind, resource_type, ...}")?,
    )
    .map_err(|err| format!("a connection's credential does not read: {err}"))?;
    let reports_connection = reports_connection.ok_or(
        "a connection says whether its IO reports its connection's state: reports_connection, true or false",
    )?;
    Ok(Some(ConnectionSpec {
        family,
        address,
        credential,
        reports_connection,
    }))
}

fn read_node(raw: RawNode) -> Result<NodeSpec, String> {
    let role = raw.role;
    let mut node = NodeSpec {
        role: role.clone(),
        kind: raw.kind,
        middle: raw.middle,
        runtime: String::new(),
        runtime_version: String::new(),
        work_role: raw.work_role,
        provider: raw.provider,
        config: json!({}),
        assets: None,
        workflow: None,
    };
    match node.kind.as_str() {
        NODE_AI | NODE_IO => {
            node.runtime = raw
                .runtime
                .filter(|runtime| is_token(runtime))
                .ok_or_else(|| format!("the node '{role}' names its runtime"))?;
            node.runtime_version = match raw.runtime_version {
                None => RUNTIME_VERSION_CURRENT.to_string(),
                Some(version) if is_token(&version) => version,
                Some(_) => {
                    return Err(format!(
                        "the node '{role}' names its runtime version as `current` or a version, 1 to 64 of [a-z0-9._-]"
                    ))
                }
            };
            node.config = raw
                .config
                .filter(Value::is_object)
                .ok_or_else(|| format!("the node '{role}' has a config object"))?;
            if node.kind == NODE_AI {
                if !node
                    .provider
                    .as_deref()
                    .is_some_and(|provider| AI_PROVIDERS.contains(&provider))
                {
                    return Err(format!(
                        "the agent '{role}' names its provider, one of {AI_PROVIDERS:?}"
                    ));
                }
                node.assets = raw
                    .definition
                    .map(|definition| {
                        serde_json::from_value::<DefinitionSpec>(definition).map_err(|err| {
                            format!("the agent '{role}' has a definition of assets: {err}")
                        })
                    })
                    .transpose()?;
            } else if node.provider.is_some() || raw.definition.is_some() {
                return Err(format!(
                    "only an agent has a provider and a definition, not the node '{role}'"
                ));
            }
        }
        NODE_WF => {
            // SY.deploy deploys a WF with `wf_rules_compile_apply`, and SY.wf-rules runs it on
            // wf.engine: a package names no runtime for it.
            if raw.runtime.is_some() || raw.runtime_version.is_some() {
                return Err(format!(
                    "a WF has no runtime nor runtime version, SY.wf-rules runs it on {WF_ENGINE}: the node '{role}'"
                ));
            }
            node.runtime = WF_ENGINE.to_string();
            if raw.config.is_some() || node.provider.is_some() {
                return Err(format!(
                    "a WF carries its definition, and no config nor provider: the node '{role}'"
                ));
            }
            node.workflow = Some(
                raw.definition
                    .filter(Value::is_object)
                    .ok_or_else(|| format!("the WF '{role}' carries its definition, an object"))?,
            );
        }
        other => {
            return Err(format!(
                "a node is of kind AI, IO or WF, not '{other}': the node '{role}'"
            ))
        }
    }
    Ok(node)
}

fn check_package(package: &Package) -> Result<(), String> {
    if package.schema != PACKAGE_SCHEMA {
        return Err(format!("a package's schema is {PACKAGE_SCHEMA}"));
    }
    if !is_token(&package.id) {
        return Err("a package's id is 1 to 64 of [a-z0-9._-]".to_string());
    }
    if !is_token(&package.version) {
        return Err("a package's version is 1 to 64 of [a-z0-9._-]".to_string());
    }
    if package.title.trim().is_empty() {
        return Err("a package has a title".to_string());
    }
    let blank_names = check_blank_specs(&package.blanks)?;
    check_nodes(package)?;
    if let Some(connection) = &package.connection {
        check_connection(package, connection)?;
    }
    if let Some(mailbox) = &package.mailbox {
        check_mailbox(package, mailbox)?;
    }
    check_responsibilities(package)?;
    if package.for_every_ed() && package.offer.eds != Audience::All {
        return Err(
            "a capability for every ED of its tenant is offered to all of them: its offered_to names no eds"
                .to_string(),
        );
    }
    let refs = known_refs(package);
    let check = |template: &Value, what: &str| {
        check_template(template, &blank_names, &refs, what, TemplateKind::Plain)
    };
    match (&package.founds, package.kind) {
        (Some(founds), PackageKind::Executive) => {
            check(&founds.person.display_name, "the person's display_name")?;
            if let Some(company) = &founds.person.company_name {
                check(company, "the person's company_name")?;
            }
            check_person_email(&founds.person.email)?;
            check(&founds.person.email, "the person's email")?;
            if !founds.document.is_object() {
                return Err("the person's document is an object".to_string());
            }
            check(&founds.document, "the person's document")?;
        }
        (None, PackageKind::Executive) => {
            return Err("an executive founds its ED: it has founds".to_string())
        }
        (Some(_), _) => return Err("only an executive founds a person".to_string()),
        (None, _) => {}
    }
    for node in &package.nodes {
        check(&node.config, &format!("the node '{}' config", node.role))?;
        if let Some(assets) = &node.assets {
            // An asset is made before the refs to the assets exist.
            let free = asset_free_refs(&refs);
            for asset in assets.templates() {
                check_template(asset, &blank_names, &free, "an asset", TemplateKind::Plain)?;
            }
        }
        if let Some(definition) = &node.workflow {
            check_template(
                definition,
                &blank_names,
                &refs,
                &format!("the WF '{}' definition", node.role),
                TemplateKind::Workflow,
            )?;
        }
    }
    let mut given = BTreeSet::new();
    for vault in &package.vault {
        match package.nodes.iter().find(|node| node.role == vault.to) {
            None => {
                return Err(format!(
                    "a vault entry goes to the node role '{}', which the package does not declare",
                    vault.to
                ))
            }
            Some(node) if node.is_wf() => {
                return Err(format!(
                    "a vault entry goes to an AI or an IO, not to the WF '{}'",
                    vault.to
                ))
            }
            Some(_) => {}
        }
        if !is_token(&vault.resource_type) {
            return Err("a vault entry names an invalid resource_type".to_string());
        }
        // A key is always filled: never an optional $blank, which could drop it.
        if matches!(
            placeholder(&vault.key, TemplateKind::Plain),
            Ok(Some(Placeholder::Blank { optional: true, .. }))
        ) {
            return Err("a vault entry's key names its blank with no optional".to_string());
        }
        check(&vault.key, "a vault entry's key")?;
        check_vault_entry(package, vault, &mut given)?;
    }
    Ok(())
}

/// What a vault entry gives (FINDINGS A-400..A-402): one node the key of one blank, since
/// SY.vault keeps one list of the nodes that read a key and a deployment's `vault_assign`
/// replaces it. The key is exactly `{"$blank": ...}` naming a `vault_key` blank: never a literal
/// or a `$ref`, since a package deploys
/// more than once and each order names its own key. The entry is of its blank's `resource_type`,
/// the one SY.deploy checks the key by (`CREDENTIAL_MISSING`), and never an AI provider's: an
/// agent reads its tenant's general key, which the assignment would make one node's. And a blank
/// goes to one entry.
fn check_vault_entry<'a>(
    package: &'a Package,
    vault: &'a VaultSpec,
    given: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    let form =
        || "a vault entry's key is a blank's: {\"$blank\": \"<a vault_key blank>\"}".to_string();
    let Ok(Some(Placeholder::Blank { path, .. })) = placeholder(&vault.key, TemplateKind::Plain)
    else {
        return Err(form());
    };
    let blank = package.blank(path).ok_or_else(form)?;
    if blank.blank_type != BlankType::VaultKey || path != blank.name {
        return Err(form());
    }
    if blank.resource_type.as_deref() != Some(vault.resource_type.as_str()) {
        return Err(format!(
            "a vault entry is of its blank's resource_type: the blank '{}' is not of {}",
            blank.name, vault.resource_type
        ));
    }
    if AI_PROVIDERS.contains(&vault.resource_type.as_str()) {
        return Err(format!(
            "a vault entry never gives a node an AI provider's key ({}): every agent reads its \
             tenant's general key, which the assignment would make one node's",
            vault.resource_type
        ));
    }
    if !given.insert(path) {
        return Err(format!(
            "a key goes to one node: two vault entries give the blank '{path}'"
        ));
    }
    Ok(())
}

/// How an executive's person names its email (docs/ed-system-mailbox-v1.md).
const PERSON_EMAIL_FORM: &str = "an executive's person names its email, its system mailbox's address: {\"$ref\": \"mailbox.address\"}";

/// The email an executive's person names: exactly its system mailbox's address
/// (docs/ed-system-mailbox-v1.md), which the system makes, so no one else holds it.
fn check_person_email(email: &Value) -> Result<(), String> {
    if *email != json!({"$ref": REF_MAILBOX_ADDRESS}) {
        return Err(PERSON_EMAIL_FORM.to_string());
    }
    Ok(())
}

/// How a responsibility's limits are written (docs/digital-executive-v1-layer-3.md §14, step 4).
const RESPONSIBILITY_LIMITS_FORM: &str = "a text, \"\" for none, or exactly {\"$blank\": \"<blank>\"} of a blank of type value that is not optional";

/// A capability's particular responsibilities (docs/digital-executive-v1-layer-3.md §14, step 4's
/// contract, point 1): at most `RESPONSIBILITIES_MAX`; each id of the structure's form, once; its
/// text within its bounds once trimmed (`responsibility_text`); its limits such a text, `""`, or
/// exactly `{"$blank": "<name>"}`, whole and not optional, of a declared blank of type `value` that
/// is not optional, as an executive names its mailbox's blank (`check_mailbox`). Then
/// the door's document at its largest, each blank's limits filled with text at their bound, within
/// `CAPABILITY_DOCUMENT_MAX_BYTES`: one that may pass it would be refused by SY.identity at a
/// deployment's step, so the release refuses it first.
fn check_responsibilities(package: &Package) -> Result<(), String> {
    if package.responsibilities.len() > RESPONSIBILITIES_MAX {
        return Err(format!(
            "a capability brings at most {RESPONSIBILITIES_MAX} particular responsibilities"
        ));
    }
    let mut ids = BTreeSet::new();
    for responsibility in &package.responsibilities {
        let id = responsibility.id.as_str();
        if !is_structure_id(id) {
            return Err(format!(
                "a responsibility's id is 1 to {RESPONSIBILITY_ID_MAX_BYTES} lower case letters, \
                 digits and hyphens, not '{id}'"
            ));
        }
        if !ids.insert(id) {
            return Err(format!("the responsibility '{id}' is declared twice"));
        }
        if responsibility_text(&responsibility.text, RESPONSIBILITY_TEXT_MAX_BYTES).is_none() {
            return Err(format!(
                "the responsibility '{id}' has a text of {}",
                responsibility_text_form(RESPONSIBILITY_TEXT_MAX_BYTES)
            ));
        }
        let limits = match &responsibility.limits {
            Value::String(_) => responsibility_limits(&responsibility.limits).is_some(),
            limits => match placeholder(limits, TemplateKind::Plain) {
                Ok(Some(Placeholder::Blank {
                    path,
                    optional: false,
                })) => package.blank(path).is_some_and(|blank| {
                    blank.name == path && blank.blank_type == BlankType::Value && !blank.optional
                }),
                _ => false,
            },
        };
        if !limits {
            return Err(format!(
                "the responsibility '{id}' takes as its limits {RESPONSIBILITY_LIMITS_FORM}; a \
                 text of {}",
                responsibility_text_form(RESPONSIBILITY_LIMITS_MAX_BYTES)
            ));
        }
    }
    // The door's document at its largest: each blank a responsibility's limits name filled with
    // text at their bound, the texts and the written limits as they are.
    let at_their_bound: Map<String, Value> = package
        .responsibilities
        .iter()
        .filter_map(|responsibility| {
            match placeholder(&responsibility.limits, TemplateKind::Plain) {
                Ok(Some(Placeholder::Blank { path, .. })) => Some((
                    path.to_string(),
                    json!("x".repeat(RESPONSIBILITY_LIMITS_MAX_BYTES)),
                )),
                _ => None,
            }
        })
        .collect();
    let largest = canonical_bytes(&capability_document(
        package,
        &Value::Object(at_their_bound),
    )?);
    if largest.len() > CAPABILITY_DOCUMENT_MAX_BYTES {
        return Err(format!(
            "the capability's responsibilities may make its door's document {} bytes, each \
             blank's limits counted at {RESPONSIBILITY_LIMITS_MAX_BYTES} bytes: past the \
             {CAPABILITY_DOCUMENT_MAX_BYTES} (64 KiB) SY.identity keeps; shorten their texts or \
             their limits, or bring fewer",
            largest.len()
        ));
    }
    Ok(())
}

/// Whether `value` is an id of the structure's form (docs/digital-executive-v1-layer-3.md §14): 1
/// to 64 lower case letters, digits and hyphens, as SY.identity checks a position's.
fn is_structure_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= RESPONSIBILITY_ID_MAX_BYTES
        && value
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// What a responsibility's text and its limits take, for a refusal.
fn responsibility_text_form(max_bytes: usize) -> String {
    format!(
        "1 to {max_bytes} bytes once trimmed, with no control character but line breaks and tabs"
    )
}

/// A responsibility's text, trimmed: 1 to `max_bytes` bytes once trimmed, with no control
/// character but line breaks and tabs, as SY.identity checks the structure's texts; `None`
/// otherwise.
fn responsibility_text(value: &str, max_bytes: usize) -> Option<&str> {
    let text = value.trim();
    let control = text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t');
    (!text.is_empty() && text.len() <= max_bytes && !control).then_some(text)
}

/// A responsibility's limits as written or filled: a text within its bounds, trimmed, or `""` for
/// none (a text that trims to nothing is none, as SY.identity reads a position's limits); `None`
/// for anything else.
fn responsibility_limits(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    if text.trim().is_empty() {
        return Some(String::new());
    }
    responsibility_text(text, RESPONSIBILITY_LIMITS_MAX_BYTES).map(str::to_string)
}

/// The document of a capability's door (docs/digital-executive-v1-layer-3.md §14, step 4's
/// contract, point 2), which SY.deploy writes to the door's ILK (`set_capability_document`) and
/// SY.identity keeps as that ILK's: `{"schema": 1, "capability": <the package's id>, "version":
/// <its version>, "responsibilities": [{id, text, limits}]}`, each text trimmed and each limits
/// filled from `blanks` and trimmed, `""` for none; `[]` for a capability that brings none. A
/// filled limits that is not such a text is an error that names the responsibility, never the
/// value.
pub fn capability_document(package: &Package, blanks: &Value) -> Result<Value, String> {
    let mut responsibilities = Vec::with_capacity(package.responsibilities.len());
    for responsibility in &package.responsibilities {
        let id = responsibility.id.as_str();
        let text = responsibility_text(&responsibility.text, RESPONSIBILITY_TEXT_MAX_BYTES)
            .ok_or_else(|| {
                format!(
                    "the responsibility '{id}' has a text of {}",
                    responsibility_text_form(RESPONSIBILITY_TEXT_MAX_BYTES)
                )
            })?;
        // A responsibility's limits name a blank or none: never a ref.
        let filled = resolve_template(&responsibility.limits, blanks, &BTreeMap::new())
            .map_err(|err| format!("the responsibility '{id}' has no limits: {err}"))?;
        let limits = responsibility_limits(&filled).ok_or_else(|| {
            format!(
                "the responsibility '{id}' is given limits that are not \"\" nor text of {}",
                responsibility_text_form(RESPONSIBILITY_LIMITS_MAX_BYTES)
            )
        })?;
        responsibilities.push(json!({"id": id, "text": text, "limits": limits}));
    }
    Ok(json!({
        "schema": CAPABILITY_DOCUMENT_SCHEMA,
        "capability": package.id,
        "version": package.version,
        "responsibilities": responsibilities,
    }))
}

/// A connection's checks (stage 4 §2.1): one IO node, its `channel`; its address in a blank that
/// is filled, for an email a blank of type email, or no address for a channel that learns it once
/// connected (never an email); its credential, by its kind, and a vault entry that gives its IO the
/// credential blank's key, of the credential's resource type.
fn check_connection(package: &Package, connection: &ConnectionSpec) -> Result<(), String> {
    let [node] = &package.nodes[..] else {
        return Err("a connection deploys exactly one node, its IO".to_string());
    };
    match connection.address.as_deref() {
        None if connection.family == FAMILY_EMAIL => {
            return Err(
                "an email connection's address names the blank that holds it: the ED's email"
                    .to_string(),
            );
        }
        None => {}
        Some(path) => {
            let address = package.blank(path).ok_or_else(|| {
                format!(
                    "a connection's address names the blank '{path}', which the package does not declare"
                )
            })?;
            if address.optional {
                return Err(format!(
                    "a connection's address is always filled: the blank '{}' is not optional",
                    address.name
                ));
            }
            if connection.family == FAMILY_EMAIL
                && (address.blank_type != BlankType::Email || path != address.name)
            {
                return Err(format!(
                    "an email connection's address is a blank of type email, whole: not '{path}'"
                ));
            }
        }
    }
    let credential = &connection.credential;
    if !is_token(&credential.resource_type) {
        return Err("a connection's credential names its resource_type, a token".to_string());
    }
    match credential.kind {
        CredentialKind::Password | CredentialKind::Token => {
            if credential.fields.is_empty() {
                return Err(
                    "a password or token credential names the fields of its value".to_string(),
                );
            }
            let mut seen = BTreeSet::new();
            for field in &credential.fields {
                if !is_name_part(&field.name.replace('_', "")) || !seen.insert(field.name.as_str())
                {
                    return Err(format!(
                        "a credential's field is named once, with lowercase letters, digits and '_': not '{}'",
                        field.name
                    ));
                }
                if field.description.chars().any(char::is_control) {
                    return Err(format!(
                        "the credential field '{}' has a description with a control character",
                        field.name
                    ));
                }
            }
            if credential.provider.is_some() || !credential.scopes.is_empty() {
                return Err("only an oauth credential names a provider and its scopes".to_string());
            }
        }
        CredentialKind::Oauth => {
            if !credential.provider.as_deref().is_some_and(is_token) {
                return Err("an oauth credential names its provider, a token".to_string());
            }
            if !credential.fields.is_empty() {
                return Err(
                    "an oauth credential names no fields: its provider's login gives its value"
                        .to_string(),
                );
            }
            if credential.scopes.iter().any(|scope| {
                scope.is_empty()
                    || scope.len() > 256
                    || scope.chars().any(|c| c.is_whitespace() || c.is_control())
            }) {
                return Err(
                    "an oauth credential's scopes are each 1 to 256 characters with no white space"
                        .to_string(),
                );
            }
        }
    }
    // The credential blank: the key a vault entry gives the IO, of the credential's type.
    let given = package.vault.iter().any(|entry| {
        entry.to == node.role
            && entry.resource_type == credential.resource_type
            && match placeholder(&entry.key, TemplateKind::Plain) {
                Ok(Some(Placeholder::Blank { path, .. })) => {
                    package.blank(path).is_some_and(|blank| {
                        blank.resource_type.as_deref() == Some(credential.resource_type.as_str())
                    })
                }
                _ => false,
            }
    });
    if !given {
        return Err(format!(
            "a connection's vault gives its IO '{}' the key of its credential blank, of resource_type {}",
            node.role, credential.resource_type
        ));
    }
    Ok(())
}

fn check_blank_specs(blanks: &[BlankSpec]) -> Result<BTreeMap<&str, &BlankSpec>, String> {
    let mut names = BTreeMap::new();
    for blank in blanks {
        if !is_name_part(&blank.name.replace('_', "")) || blank.name.contains('.') {
            return Err(format!(
                "a blank's name is lowercase letters, digits and '_', not '{}'",
                blank.name
            ));
        }
        if names.insert(blank.name.as_str(), blank).is_some() {
            return Err(format!("the blank '{}' is declared twice", blank.name));
        }
        match (
            blank.blank_type == BlankType::Choice,
            blank.options.is_empty(),
        ) {
            (true, true) => return Err(format!("the choice '{}' names its options", blank.name)),
            (false, false) => {
                return Err(format!(
                    "only a choice names options, not the blank '{}'",
                    blank.name
                ))
            }
            _ => {}
        }
        let mut options = BTreeSet::new();
        for option in &blank.options {
            if option.trim().is_empty()
                || option.len() > 64
                || option.chars().any(char::is_control)
                || !options.insert(option.as_str())
            {
                return Err(format!(
                    "the choice '{}' names each option once, 1 to 64 bytes",
                    blank.name
                ));
            }
        }
        let needs_resource = blank.blank_type == BlankType::VaultKey;
        match (&blank.resource_type, needs_resource) {
            (None, true) => {
                return Err(format!(
                    "the blank '{}' names the resource_type of its key",
                    blank.name
                ))
            }
            (Some(_), false) => {
                return Err(format!(
                    "the blank '{}' is of a type that takes no resource_type",
                    blank.name
                ))
            }
            (Some(resource), true) if !is_token(resource) => {
                return Err(format!(
                    "the blank '{}' has an invalid resource_type",
                    blank.name
                ))
            }
            _ => {}
        }
        if blank.max_bytes.is_some() && blank.blank_type != BlankType::Name {
            return Err(format!(
                "only a name blank takes max_bytes, not '{}'",
                blank.name
            ));
        }
    }
    Ok(names)
}

/// The nodes' checks: their names, each one's kind for its work role, the roles of the package's
/// kind, an executive's one conscious, a capability's one door and its `start_from`.
fn check_nodes(package: &Package) -> Result<(), String> {
    if package.nodes.is_empty() {
        return Err("a package deploys at least one node".to_string());
    }
    let mut roles = BTreeSet::new();
    let mut names = BTreeSet::new();
    for node in &package.nodes {
        if !is_name_part(&node.role) {
            return Err(format!(
                "a node's role is lowercase letters and digits, not '{}'",
                node.role
            ));
        }
        if !roles.insert(node.role.as_str()) {
            return Err(format!("the node role '{}' is declared twice", node.role));
        }
        if let Some(middle) = &node.middle {
            if !is_name_part(middle) {
                return Err(format!(
                    "the node '{}' has a middle name part of lowercase letters and digits",
                    node.role
                ));
            }
        }
        // A capability's and an infrastructure's nodes share their grouping with others': each
        // one's middle part names it there.
        if package.kind != PackageKind::Executive && node.middle.is_none() {
            return Err(format!(
                "every node of a package of kind {} has a middle name part: the node '{}'",
                package.kind.as_str(),
                node.role
            ));
        }
        if node.is_wf()
            && !node
                .middle
                .as_deref()
                .is_some_and(|middle| middle.starts_with(|c: char| c.is_ascii_lowercase()))
        {
            return Err(format!(
                "a WF's middle name part starts with a letter: its workflow is <middle>.<short id>, the node '{}'",
                node.role
            ));
        }
        if !names.insert((node.kind.as_str(), node.middle.as_deref())) {
            return Err(format!(
                "two {} nodes would have one name: give the node '{}' another middle name part",
                node.kind, node.role
            ));
        }
        let allowed = package.kind.roles();
        match allowed.iter().find(|(role, _)| *role == node.work_role) {
            None => {
                return Err(format!(
                    "a node of a package of kind {} has a work_role of {:?}: not the node '{}'",
                    package.kind.as_str(),
                    allowed.iter().map(|(role, _)| *role).collect::<Vec<_>>(),
                    node.role
                ))
            }
            Some((role, kind)) if node.kind != *kind => {
                return Err(format!(
                    "the work_role {role} is a node of kind {kind}: not the node '{}'",
                    node.role
                ))
            }
            Some(_) => {}
        }
    }
    let count = |role: &str| {
        package
            .nodes
            .iter()
            .filter(|node| node.work_role == role)
            .count()
    };
    match package.kind {
        PackageKind::Executive if count(WORK_ROLE_CONSCIOUS) != 1 => {
            return Err("an executive has exactly one conscious".to_string())
        }
        PackageKind::Capability if count(WORK_ROLE_CAPABILITY) != 1 => {
            return Err(
                "a capability has exactly one door, a WF of work_role capability".to_string(),
            )
        }
        _ => {}
    }
    if let Some(door) = package.door() {
        let start_from = door
            .workflow
            .as_ref()
            .and_then(|definition| definition.get("start_from"));
        let of_one_ed = json!([{"$ref": REF_GROUPING_CONSCIOUS}]);
        let of_every_ed = json!([consciouses_marker()]);
        if start_from != Some(&of_one_ed) && start_from != Some(&of_every_ed) {
            return Err(format!(
                "a capability's door starts from its ED's conscious, {of_one_ed}, or from every conscious of its tenant, {of_every_ed}: the WF '{}'",
                door.role
            ));
        }
    }
    Ok(())
}

/// The refs a package's templates may name: the grouping's (the ED's ILK and its conscious only
/// where the grouping is an ED's), each AI's and IO's node name and ILK, each WF's node name (its
/// ILK is the orchestrator's, known once it runs), and the hash of each asset its agents'
/// definitions hold.
fn known_refs(package: &Package) -> BTreeSet<String> {
    let mut refs: BTreeSet<String> = [
        REF_GROUPING_SHORT_ID,
        REF_GROUPING_TENANT,
        REF_GROUPING_HIVE,
        REF_DEPLOYMENT_CREATED_AT,
    ]
    .iter()
    .map(|name| name.to_string())
    .collect();
    if package.mailbox.is_some() {
        refs.extend(MAILBOX_REFS.iter().map(|name| name.to_string()));
    }
    if package.deploys_into() == GROUPING_ED {
        refs.insert(REF_GROUPING_ILK.to_string());
        // The ED's conscious is known to what deploys into an ED it did not found.
        if matches!(
            package.kind,
            PackageKind::Capability | PackageKind::Connection
        ) {
            refs.insert(REF_GROUPING_CONSCIOUS.to_string());
        }
    }
    for node in &package.nodes {
        refs.insert(node_name_ref(&node.role));
        if !node.is_wf() {
            refs.insert(node_ilk_ref(&node.role));
        }
        if let Some(assets) = &node.assets {
            if assets.role.is_some() {
                refs.insert(asset_ref(&node.role, "role"));
            }
            if assets.personality.is_some() {
                refs.insert(asset_ref(&node.role, "personality"));
            }
        }
    }
    refs
}

fn asset_free_refs(refs: &BTreeSet<String>) -> BTreeSet<String> {
    refs.iter()
        .filter(|name| !name.starts_with("assets."))
        .cloned()
        .collect()
}

pub fn node_name_ref(role: &str) -> String {
    format!("nodes.{role}.node_name")
}

pub fn node_ilk_ref(role: &str) -> String {
    format!("nodes.{role}.ilk_id")
}

pub fn asset_ref(role: &str, part: &str) -> String {
    format!("assets.{role}.{part}")
}

/// Whether a `$ref`'s name is in SY.deploy's namespaces: the grouping's, the deployment's, the
/// nodes' and the assets'. In a WF definition any other `$ref` is the WF's own.
fn is_package_ref(name: &str) -> bool {
    ["grouping.", "deployment.", "nodes.", "assets."]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

/// What a template is: a config, a document or an asset (every `$` key is a placeholder), or a WF
/// definition (only `$blank` and SY.deploy's `$ref` are; the WF's own `$ref` and a JSON Schema's
/// `$` keys stay as they are).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TemplateKind {
    Plain,
    Workflow,
}

/// What a template's placeholder is, if it is one.
enum Placeholder<'a> {
    Blank {
        path: &'a str,
        optional: bool,
    },
    Ref {
        name: &'a str,
        optional: bool,
    },
    /// A value kept as it is: a WF's own `$ref`.
    Literal,
}

fn placeholder(value: &Value, kind: TemplateKind) -> Result<Option<Placeholder<'_>>, String> {
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    if let Some(path) = object.get("$blank") {
        let path = path.as_str().ok_or("a $blank names a blank, a string")?;
        let optional = match object.get("optional") {
            None => false,
            Some(Value::Bool(optional)) => *optional,
            Some(_) => return Err("a $blank's optional is true or false".to_string()),
        };
        if object
            .keys()
            .any(|key| key != "$blank" && key != "optional")
        {
            return Err("a $blank takes only optional beside it".to_string());
        }
        return Ok(Some(Placeholder::Blank { path, optional }));
    }
    if let Some(name) = object.get("$ref") {
        let name = name.as_str().ok_or("a $ref names a ref, a string")?;
        if kind == TemplateKind::Workflow && !is_package_ref(name) {
            return Ok(Some(Placeholder::Literal));
        }
        let optional = match object.get("optional") {
            None => false,
            Some(Value::Bool(optional)) => *optional,
            Some(_) => return Err("a $ref's optional is true or false".to_string()),
        };
        if object.keys().any(|key| key != "$ref" && key != "optional") {
            return Err("a $ref takes only optional beside it".to_string());
        }
        return Ok(Some(Placeholder::Ref { name, optional }));
    }
    if kind == TemplateKind::Plain && object.keys().any(|key| key.starts_with('$')) {
        return Err("a template's only placeholders are $blank and $ref".to_string());
    }
    Ok(None)
}

fn check_template(
    template: &Value,
    blanks: &BTreeMap<&str, &BlankSpec>,
    refs: &BTreeSet<String>,
    what: &str,
    kind: TemplateKind,
) -> Result<(), String> {
    match placeholder(template, kind).map_err(|err| format!("{what}: {err}"))? {
        Some(Placeholder::Blank { path, optional }) => {
            let name = path.split('.').next().unwrap_or_default();
            let Some(blank) = blanks.get(name) else {
                return Err(format!(
                    "{what} names the blank '{name}', which the package does not declare"
                ));
            };
            // An optional blank may be left unfilled: what names it drops its key then.
            if blank.optional && !optional {
                return Err(format!(
                    "{what} names the optional blank '{name}': its $blank is optional too"
                ));
            }
            Ok(())
        }
        Some(Placeholder::Ref { name, .. }) => {
            if !refs.contains(name) {
                return Err(format!(
                    "{what} names the ref '{name}', which is none of this package's"
                ));
            }
            Ok(())
        }
        Some(Placeholder::Literal) => Ok(()),
        None => match template {
            Value::Object(fields) => fields
                .values()
                .try_for_each(|value| check_template(value, blanks, refs, what, kind)),
            Value::Array(items) => items
                .iter()
                .try_for_each(|value| check_template(value, blanks, refs, what, kind)),
            _ => Ok(()),
        },
    }
}

/// The blanks a template names, each `$blank` path once: where what it makes comes from (for an
/// executive's person, docs/deployment-versions-v1.md D4).
pub fn template_blanks(template: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    collect_template_blanks(template, &mut paths);
    paths
}

fn collect_template_blanks(template: &Value, paths: &mut Vec<String>) {
    match placeholder(template, TemplateKind::Plain) {
        Ok(Some(Placeholder::Blank { path, .. })) => {
            if !paths.iter().any(|known| known == path) {
                paths.push(path.to_string());
            }
        }
        Ok(Some(_)) => {}
        Ok(None) | Err(_) => match template {
            Value::Object(fields) => fields
                .values()
                .for_each(|value| collect_template_blanks(value, paths)),
            Value::Array(items) => items
                .iter()
                .for_each(|value| collect_template_blanks(value, paths)),
            _ => {}
        },
    }
}

/// The blanks whose values go into the person an executive founds: its names, its mailbox's name
/// (its email's), and its document's (docs/deployment-versions-v1.md D4). Identity holds that
/// person once it is born, and an edit changes it there (docs/digital-executive-v1-cloud-asks.md
/// §1), never a version; its mailbox is made once, at its birth.
pub fn person_blanks(package: &Package) -> Vec<String> {
    let mut paths: Vec<String> = package
        .mailbox
        .iter()
        .map(|mailbox| mailbox.name.clone())
        .collect();
    let Some(founds) = &package.founds else {
        return paths;
    };
    let person = &founds.person;
    for template in [
        Some(&person.display_name),
        person.company_name.as_ref(),
        Some(&person.email),
    ]
    .into_iter()
    .flatten()
    .chain(std::iter::once(&founds.document))
    {
        collect_template_blanks(template, &mut paths);
    }
    paths
}

/// `value` with every null object field dropped, at every depth: a field sent as null is one left
/// out (SY.admin drops the top-level ones before it forwards an order).
pub fn without_nulls(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key.clone(), without_nulls(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_nulls).collect()),
        other => other.clone(),
    }
}

/// The value at `path` in the blanks: a blank's name, then fields inside it. `None` when it is
/// missing or null.
pub fn blank_value<'a>(blanks: &'a Value, path: &str) -> Option<&'a Value> {
    let mut value = blanks;
    for part in path.split('.') {
        value = value.get(part)?;
    }
    (!value.is_null()).then_some(value)
}

/// Makes a config, a document or an asset concrete: each `$blank` from `blanks`, each `$ref` from
/// `refs`. A missing value of an optional `$blank` drops its key (or its item); any other missing
/// value is an error that names it.
pub fn resolve_template(
    template: &Value,
    blanks: &Value,
    refs: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    resolve_inner(template, blanks, refs, TemplateKind::Plain)?
        .ok_or_else(|| "a template resolved to nothing".to_string())
}

/// Makes a WF definition concrete: its `$blank`s and SY.deploy's `$ref`s, the WF's own `$ref`s and
/// a JSON Schema's `$` keys kept as they are.
pub fn resolve_workflow(
    template: &Value,
    blanks: &Value,
    refs: &BTreeMap<String, Value>,
) -> Result<Value, String> {
    resolve_inner(template, blanks, refs, TemplateKind::Workflow)?
        .ok_or_else(|| "a WF definition resolved to nothing".to_string())
}

fn resolve_inner(
    template: &Value,
    blanks: &Value,
    refs: &BTreeMap<String, Value>,
    kind: TemplateKind,
) -> Result<Option<Value>, String> {
    match placeholder(template, kind)? {
        Some(Placeholder::Blank { path, optional }) => match blank_value(blanks, path) {
            Some(value) => Ok(Some(value.clone())),
            None if optional => Ok(None),
            None => Err(format!("the blank '{path}' has no value")),
        },
        Some(Placeholder::Ref { name, optional }) => match refs.get(name) {
            Some(value) => Ok(Some(value.clone())),
            None if optional => Ok(None),
            None => Err(format!("the ref '{name}' has no value yet")),
        },
        Some(Placeholder::Literal) => Ok(Some(template.clone())),
        None => match template {
            Value::Object(fields) => {
                let mut out = Map::new();
                for (key, value) in fields {
                    if let Some(value) = resolve_inner(value, blanks, refs, kind)? {
                        out.insert(key.clone(), value);
                    }
                }
                Ok(Some(Value::Object(out)))
            }
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    if let Some(value) = resolve_inner(item, blanks, refs, kind)? {
                        out.push(value);
                    }
                }
                Ok(Some(Value::Array(out)))
            }
            other => Ok(Some(other.clone())),
        },
    }
}

/// A blank's value refused: which blank, and why, never the value (`BLANK_INVALID`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlankError {
    pub blank: String,
    pub reason: String,
}

impl std::fmt::Display for BlankError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the blank '{}' {}", self.blank, self.reason)
    }
}

fn blank_error(blank: &str, reason: impl Into<String>) -> BlankError {
    BlankError {
        blank: blank.to_string(),
        reason: reason.into(),
    }
}

/// The checks of the blanks' values: every blank the package declares is filled, but an optional
/// one, and nothing more, each checked by its type. The checks that need the tenant's keys or the
/// other deployments are the caller's (`key_requirements`, `connection_address`,
/// `person_email`).
pub fn check_blanks(package: &Package, blanks: &Value) -> Result<(), BlankError> {
    let Some(values) = blanks.as_object() else {
        return Err(blank_error(
            "blanks",
            "is an object of the package's blanks",
        ));
    };
    if let Some(extra) = values
        .keys()
        .find(|key| !package.blanks.iter().any(|blank| &blank.name == *key))
    {
        return Err(blank_error(extra, "is not a blank of this package"));
    }
    for blank in &package.blanks {
        let Some(value) = values.get(&blank.name).filter(|value| !value.is_null()) else {
            if blank.optional {
                continue;
            }
            return Err(blank_error(&blank.name, "is not filled"));
        };
        check_blank(blank, value)?;
    }
    Ok(())
}

fn check_text(
    blank: &str,
    field: &str,
    value: Option<&Value>,
    max_bytes: usize,
) -> Result<(), BlankError> {
    let what = if field.is_empty() {
        String::new()
    } else {
        format!("'s {field}")
    };
    let Some(text) = value.and_then(Value::as_str) else {
        return Err(blank_error(
            blank,
            format!("{what} is a string").trim_start().to_string(),
        ));
    };
    if text.trim().is_empty() {
        return Err(blank_error(
            blank,
            format!("{what} is empty").trim_start().to_string(),
        ));
    }
    if text.len() > max_bytes {
        return Err(blank_error(
            blank,
            format!("{what} is at most {max_bytes} bytes")
                .trim_start()
                .to_string(),
        ));
    }
    if text.chars().any(char::is_control) {
        return Err(blank_error(
            blank,
            format!("{what} holds a control character")
                .trim_start()
                .to_string(),
        ));
    }
    Ok(())
}

fn only_fields(
    blank: &str,
    object: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), BlankError> {
    match object.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(extra) => Err(blank_error(
            blank,
            format!("takes only {allowed:?}, not '{extra}'"),
        )),
        None => Ok(()),
    }
}

/// The personality's fields: the ED's settings (docs/digital-executive-v1-cloud-asks.md §1.2), then
/// who it is.
const PERSONALITY_FIELDS: &[&str] = &[
    "timezone",
    "country_code",
    "region_code",
    "primary_language",
    "deals_with",
    "description",
    "biographical",
    "narrative",
];

fn check_blank(blank: &BlankSpec, value: &Value) -> Result<(), BlankError> {
    let name = blank.name.as_str();
    match blank.blank_type {
        BlankType::Name => check_text(name, "", Some(value), blank.max_bytes.unwrap_or(128)),
        BlankType::Personality => {
            let Some(object) = value.as_object() else {
                return Err(blank_error(name, "is an object"));
            };
            only_fields(name, object, PERSONALITY_FIELDS)?;
            for field in ["timezone", "country_code", "primary_language"] {
                check_text(name, field, object.get(field), 64)?;
            }
            // The zone as the conscious reads it and SY.identity checks it in every document: a
            // typo would leave the ED in UTC (docs/digital-executive-v1-cloud-asks.md §1.4).
            if !object
                .get("timezone")
                .and_then(Value::as_str)
                .is_some_and(fluxbee_ai_sdk::EdZone::is_iana_name)
            {
                return Err(blank_error(
                    name,
                    "'s timezone is a zone as the IANA database names it, such as America/Argentina/Buenos_Aires",
                ));
            }
            for (field, max_bytes) in [
                ("region_code", 64),
                ("deals_with", 1024),
                ("description", 4096),
            ] {
                if object.contains_key(field) {
                    check_text(name, field, object.get(field), max_bytes)?;
                }
            }
            for field in ["biographical", "narrative"] {
                if object.get(field).is_some_and(|value| !value.is_object()) {
                    return Err(blank_error(name, format!("'s {field} is an object")));
                }
            }
            Ok(())
        }
        BlankType::VaultKey => check_vault_key(name, "", Some(value)),
        BlankType::TenantIlk => {
            if value.as_str().is_some_and(is_ilk_id) {
                Ok(())
            } else {
                Err(blank_error(name, "is an ILK, ilk:<uuid>"))
            }
        }
        BlankType::Value => Ok(()),
        BlankType::Email => {
            if value.as_str().is_some_and(is_email_address) {
                Ok(())
            } else {
                Err(blank_error(
                    name,
                    "is an email address: local@domain, at most 254 bytes, no white space",
                ))
            }
        }
        BlankType::Host => {
            if value.as_str().is_some_and(is_host) {
                Ok(())
            } else {
                Err(blank_error(name, "is a host name or an IP address"))
            }
        }
        BlankType::Port => {
            if value
                .as_u64()
                .is_some_and(|port| (1..=u64::from(u16::MAX)).contains(&port))
            {
                Ok(())
            } else {
                Err(blank_error(
                    name,
                    "is a port, a whole number from 1 to 65535",
                ))
            }
        }
        BlankType::Choice => {
            if value
                .as_str()
                .is_some_and(|choice| blank.options.iter().any(|option| option == choice))
            {
                Ok(())
            } else {
                Err(blank_error(name, format!("is one of {:?}", blank.options)))
            }
        }
        BlankType::Fingerprint => {
            if value.as_str().is_some_and(is_fingerprint) {
                Ok(())
            } else {
                Err(blank_error(
                    name,
                    "is a certificate's fingerprint: 64 lowercase hex, the SHA-256 of its DER",
                ))
            }
        }
        BlankType::MailboxName => {
            if value.as_str().is_some_and(is_mailbox_name) {
                Ok(())
            } else {
                Err(blank_error(
                    name,
                    "is a mailbox's name, the part before the @: 1 to 64 of [a-z0-9._-], starting with a letter or a digit, no '..', not ending in '.'",
                ))
            }
        }
    }
}

/// A system mailbox's name, the part before the `@` (docs/ed-system-mailbox-v1.md §1.6): 1 to 64
/// of `[a-z0-9._-]`, starting with a letter or a digit, with no `..` and not ending in `.`, the
/// names the mail server's service makes (platform/ed-mailbox's `valid_name`).
pub fn is_mailbox_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
        && !name.contains("..")
        && !name.ends_with('.')
}

/// An email address's shape: one `@`, a local part of at most 64 bytes and a domain with a dot,
/// at most 254 bytes in all, with no white space, control character, bracket, comma, semicolon or
/// quote: an address io.email.imap takes as its `email.address`.
pub fn is_email_address(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    address.len() <= 254
        && !local.is_empty()
        && local.len() <= 64
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && !address.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || matches!(
                    ch,
                    '<' | '>' | ',' | ';' | '"' | '(' | ')' | '[' | ']' | '\\'
                )
        })
}

/// A host: an IP address, or a host name of labels of letters, digits and hyphens (1 to 63 each,
/// never starting or ending with a hyphen) joined by dots, at most 253 bytes.
pub fn is_host(host: &str) -> bool {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// A certificate's fingerprint: 64 lowercase hex.
pub fn is_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// A vault key's name, as SY.vault takes one.
fn check_vault_key(blank: &str, field: &str, value: Option<&Value>) -> Result<(), BlankError> {
    let what = if field.is_empty() {
        "is".to_string()
    } else {
        format!("'s {field} is")
    };
    let key = value.and_then(Value::as_str).unwrap_or_default();
    let first_ok = key
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    if key.len() > 256 || !first_ok || !fluxbee_sdk::vault_key_is_valid(key) {
        return Err(blank_error(
            blank,
            format!("{what} the name of a vault key, as SY.vault takes one"),
        ));
    }
    Ok(())
}

/// A key a deployment's blanks name: its name, its `resource_type` and the blank that names it.
/// The tenant must hold it with a value (`CREDENTIAL_MISSING`), but a connection's own credential
/// (`Package::is_connection_credential`), whose IO waits for its value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyRequirement {
    pub key: String,
    pub resource_type: String,
    pub blank: String,
    pub connection_credential: bool,
}

/// The keys the blanks name, each of the resource type its blank says.
pub fn key_requirements(package: &Package, blanks: &Value) -> Vec<KeyRequirement> {
    let mut out = Vec::new();
    for blank in &package.blanks {
        let Some(resource_type) = blank.resource_type.clone() else {
            continue;
        };
        let key = match blank.blank_type {
            BlankType::VaultKey => blank_value(blanks, &blank.name),
            _ => None,
        };
        if let Some(key) = key.and_then(Value::as_str) {
            let connection_credential = package.vault.iter().any(|entry| {
                package.is_connection_credential(entry)
                    && entry.key.get("$blank").and_then(Value::as_str) == Some(blank.name.as_str())
            });
            out.push(KeyRequirement {
                key: key.to_string(),
                resource_type,
                blank: blank.name.clone(),
                connection_credential,
            });
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The name of an executive's system mailbox, as its blanks hold it (docs/ed-system-mailbox-v1.md
/// §1.6): the part before the `@`, taken as given; `None` for a package with no mailbox, or blanks
/// that do not hold it.
pub fn mailbox_name(package: &Package, blanks: &Value) -> Option<String> {
    let path = &package.mailbox.as_ref()?.name;
    let text = blank_value(blanks, path)?.as_str()?;
    (!text.is_empty()).then(|| text.to_string())
}

/// A connection's address as its blanks hold it (the value at its `address` path), trimmed; `None`
/// for a package that is no connection, one whose channel learns its address once connected, or
/// blanks that do not hold it. Letter case is the caller's to ignore: an address is compared as
/// identity compares one, lowercased.
pub fn connection_address(package: &Package, blanks: &Value) -> Option<String> {
    let path = package.connection.as_ref()?.address.as_deref()?;
    let text = match blank_value(blanks, path)? {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// An instant, in milliseconds since the epoch, as RFC 3339 in UTC to the second
/// (`2026-11-28T14:02:11Z`): `deployment.created_at` (`REF_DEPLOYMENT_CREATED_AT`).
pub fn rfc3339_utc(epoch_ms: u64) -> String {
    let secs = i64::try_from(epoch_ms / 1000).unwrap_or(i64::MAX);
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The AI providers the package's agents need a key of (`AI_KEY_MISSING`).
pub fn agent_providers(package: &Package) -> Vec<String> {
    let mut providers: Vec<String> = package
        .nodes
        .iter()
        .filter_map(|node| node.provider.clone())
        .collect();
    providers.sort();
    providers.dedup();
    providers
}

/// How two versions of a package compare: as numbers when both are, else as text; a number is
/// older than a word.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

/// The blanks of a package as the catalog shows them: Cloud's form, each with its type, its
/// description (the help) and whether it is optional, and a choice's options.
pub fn catalog_blanks(package: &Package) -> Value {
    Value::Array(
        package
            .blanks
            .iter()
            .map(|blank| {
                let mut entry = json!({
                    "name": blank.name,
                    "type": blank.blank_type.as_str(),
                    "description": blank.description,
                    "optional": blank.optional,
                });
                if let Some(max) = blank.max_bytes {
                    entry["max_bytes"] = json!(max);
                }
                if let Some(resource_type) = &blank.resource_type {
                    entry["resource_type"] = json!(resource_type);
                }
                if !blank.options.is_empty() {
                    entry["options"] = json!(blank.options);
                }
                entry
            })
            .collect(),
    )
}

/// A connection's sheet beside its blanks, as the catalog shows it (stage 4 §5): its `family`,
/// its `address` (the blank, or the blank's field, that holds it; `null` when its channel learns it
/// once connected, so Cloud asks for none), its `credential` (what Cloud asks for, by its kind, and
/// the resource type it writes it under) and `reports_connection`; `None` for any other kind.
pub fn catalog_connection(package: &Package) -> Option<Value> {
    package.connection.as_ref().map(|connection| {
        json!({
            "family": connection.family,
            "address": connection.address,
            "credential": connection.credential,
            "reports_connection": connection.reports_connection,
        })
    })
}

/// The parts of a package as the catalog shows them.
pub fn catalog_parts(package: &Package) -> Value {
    Value::Array(
        package
            .nodes
            .iter()
            .map(|node| {
                json!({
                    "role": node.role,
                    "kind": node.kind,
                    "middle": node.middle,
                    "runtime": node.runtime,
                    "work_role": node.work_role,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The plain ED, as the .deb ships it: born with its email and no connector
    /// (docs/digital-executive-v1.md §61).
    pub const PLAIN_ED: &str = include_str!("../packaging/solutions/plain-ed/7.json");

    /// The mailbox on a mail server, as the .deb ships it (docs/io/io-email-imap-v1.md §3): the
    /// generic connection's checks read it.
    pub const EMAIL_IMAP: &str = include_str!("../packaging/solutions/email-imap/2.json");

    /// An ED as a member of a Slack workspace, as the .deb ships it (docs/io/io-slack-v1.md): a
    /// connection whose channel learns its address once connected.
    pub const CHAT_SLACK: &str = include_str!("../packaging/solutions/chat-slack/2.json");

    pub fn plain_ed() -> ParsedPackage {
        shipped(PLAIN_ED)
    }

    fn shipped(raw: &str) -> ParsedPackage {
        parse_package(raw).expect("a shipped package parses")
    }

    fn json_of(raw: &str) -> Value {
        serde_json::from_str(raw).expect("json")
    }

    /// The billing capability, as JSON.
    const BILLING: &str = r#"{
      "schema": 1,
      "id": "billing",
      "version": "1",
      "kind": "capability",
      "origin": "catalog",
      "offered_to": {
        "tenants": "all",
        "eds": "all"
      },
      "title": "Billing",
      "description": "Invoices: the state of an invoice, by its number.",
      "blanks": [
        {
          "name": "crm_key",
          "type": "vault_key",
          "resource_type": "api_key",
          "description": "The CRM's key."
        }
      ],
      "nodes": [
        {
          "role": "billing",
          "kind": "AI",
          "middle": "billing",
          "runtime": "ai.generic",
          "work_role": "agent",
          "provider": "anthropic",
          "config": {
            "behavior": {
              "kind": "ai_chat",
              "model": "claude-sonnet-5-5"
            },
            "crm": {
              "$ref": "nodes.crm.node_name"
            }
          },
          "definition": {
            "role": {
              "asset_type": "role",
              "name": "Billing",
              "description": "You read invoices in the CRM."
            }
          }
        },
        {
          "role": "crm",
          "kind": "IO",
          "middle": "crm",
          "runtime": "io.crm",
          "work_role": "connector",
          "config": {
            "auth": {
              "key": {
                "$blank": "crm_key"
              }
            },
            "dst_node": {
              "$ref": "nodes.billing.node_name"
            }
          }
        },
        {
          "role": "door",
          "kind": "WF",
          "middle": "billing",
          "work_role": "capability",
          "definition": {
            "wf_schema_version": "1",
            "workflow_type": "capability.billing",
            "description": "Invoices: the state of an invoice, by its number.",
            "start_from": [
              {
                "$ref": "grouping.conscious"
              }
            ],
            "input_schema": {
              "$schema": "https://json-schema.org/draft/2020-12/schema",
              "type": "object",
              "required": [
                "number"
              ],
              "properties": {
                "number": {
                  "type": "string"
                }
              }
            },
            "initial_state": "reading",
            "terminal_states": [
              "answered"
            ],
            "states": [
              {
                "name": "reading",
                "entry_actions": [
                  {
                    "type": "send_message",
                    "target": {
                      "$ref": "nodes.billing.node_name"
                    },
                    "meta": {
                      "msg": "INVOICE_STATE"
                    },
                    "vars": {
                      "number": {
                        "$ref": "input.number"
                      },
                      "ed": {
                        "$ref": "grouping.short_id"
                      }
                    }
                  }
                ],
                "transitions": [
                  {
                    "event_match": {
                      "src": {
                        "$ref": "nodes.billing.node_name"
                      }
                    },
                    "guard": "true",
                    "target_state": "answered",
                    "actions": [
                      {
                        "type": "reply",
                        "status": "done",
                        "result": {
                          "state": {
                            "$ref": "event.context.evaluation.params.state",
                            "default": ""
                          }
                        }
                      }
                    ]
                  }
                ]
              },
              {
                "name": "answered"
              }
            ]
          }
        }
      ],
      "vault": [
        {
          "key": {
            "$blank": "crm_key"
          },
          "resource_type": "api_key",
          "to": "crm"
        }
      ]
    }"#;

    /// A capability of one ED: a WF at its door, an agent, a connector.
    pub fn billing() -> Value {
        serde_json::from_str(BILLING).expect("the billing fixture is JSON")
    }

    fn refused(value: &Value) -> String {
        parse_package_value(value).expect_err("refused")
    }

    #[test]
    fn a_vault_entry_gives_one_node_one_blank_s_key_of_its_type_never_an_ai_provider_s() {
        // FINDINGS A-400..A-402. A vault_key blank's, whole.
        assert!(parse_package_value(&billing()).is_ok());
        for raw in [PLAIN_ED, EMAIL_IMAP, CHAT_SLACK] {
            shipped(raw);
        }
        let change = |edit: &dyn Fn(&mut Value)| {
            let mut value = billing();
            edit(&mut value);
            value
        };
        let cases: Vec<(Value, &str)> = vec![
            // A literal key, or a $ref: a package deploys more than once (A-401).
            (
                change(&|v| v["vault"][0]["key"] = json!("acme-crm")),
                "is a blank's",
            ),
            (
                change(&|v| v["vault"][0]["key"] = json!({"$ref": "nodes.crm.node_name"})),
                "is a blank's",
            ),
            // A blank of another type, or a field of a vault_key blank.
            (
                change(&|v| {
                    v["blanks"]
                        .as_array_mut()
                        .expect("blanks")
                        .push(json!({"name": "label", "type": "value", "description": "A label."}));
                    v["vault"][0]["key"] = json!({"$blank": "label"});
                }),
                "is a blank's",
            ),
            (
                change(&|v| v["vault"][0]["key"] = json!({"$blank": "crm_key.x"})),
                "is a blank's",
            ),
            // Of another resource_type than its blank's: the key is checked by the blank's.
            (
                change(&|v| v["vault"][0]["resource_type"] = json!("other_key")),
                "its blank's resource_type",
            ),
            // An AI provider's key: every agent of the tenant reads the general one (A-402).
            (
                change(&|v| {
                    v["blanks"][0]["resource_type"] = json!("anthropic");
                    v["vault"][0]["resource_type"] = json!("anthropic");
                }),
                "AI provider's key",
            ),
            (
                change(&|v| {
                    v["blanks"][0]["resource_type"] = json!("openai");
                    v["vault"][0]["resource_type"] = json!("openai");
                }),
                "AI provider's key",
            ),
            // One blank to two nodes: SY.vault keeps the last assignment (A-400).
            (
                change(&|v| {
                    let mut second = v["vault"][0].clone();
                    second["to"] = json!("billing");
                    v["vault"].as_array_mut().expect("vault").push(second);
                }),
                "goes to one node",
            ),
        ];
        for (value, expected) in cases {
            let err = refused(&value);
            assert!(err.contains(expected), "{expected:?} not in {err:?}");
        }
    }

    #[test]
    fn the_shipped_plain_ed_is_a_system_executive_offered_to_every_tenant() {
        let parsed = plain_ed();
        let package = &parsed.package;
        assert_eq!(package.id, "plain-ed");
        assert_eq!(package.version, "7");
        assert_eq!(package.kind, PackageKind::Executive);
        assert_eq!(
            package.offer,
            Offer {
                origin: Origin::System,
                tenants: Audience::All,
                eds: Audience::All,
            }
        );
        assert_eq!(package.deploys_into(), GROUPING_ED);
        assert!(
            parsed.hash.starts_with("sha256:") && parsed.hash.len() == 71,
            "{}",
            parsed.hash
        );
        assert_eq!(agent_providers(package), ["anthropic"]);
        // The same bytes always give the same hash; a change gives another.
        assert_eq!(plain_ed().hash, parsed.hash);
        let changed = PLAIN_ED.replace("\"version\": \"7\"", "\"version\": \"8\"");
        assert_ne!(parse_package(&changed).expect("v8").hash, parsed.hash);
    }

    #[test]
    fn an_executive_s_person_blanks_are_those_its_founds_name() {
        let parsed = plain_ed();
        let mut named = person_blanks(&parsed.package);
        named.sort();
        assert_eq!(
            named,
            [
                "company_name",
                "display_name",
                "mailbox_name",
                "personality.country_code",
                "personality.deals_with",
                "personality.primary_language",
                "personality.region_code",
                "personality.timezone",
            ]
        );
        // A $ref is no blank, and a blank is named once.
        assert_eq!(
            template_blanks(&json!({
                "a": {"$blank": "x.y"},
                "b": [{"$ref": "grouping.short_id"}, {"$blank": "x.y", "optional": true}],
                "c": {"$blank": "z"}
            })),
            ["x.y", "z"]
        );
    }

    #[test]
    fn the_plain_ed_founds_its_person_with_its_system_mailbox() {
        let package = plain_ed().package;
        let sheet: Vec<(&str, &str, bool)> = package
            .blanks
            .iter()
            .map(|b| (b.name.as_str(), b.blank_type.as_str(), b.optional))
            .collect();
        assert_eq!(
            sheet,
            [
                ("display_name", "name", false),
                ("company_name", "name", false),
                ("mailbox_name", "mailbox_name", false),
                ("personality", "personality", false),
            ]
        );
        let founds = package.founds.as_ref().expect("founds");
        assert_eq!(founds.person.email, json!({"$ref": "mailbox.address"}));
        assert_eq!(
            package.mailbox,
            Some(MailboxSpec {
                name: "mailbox_name".to_string(),
                node: "mailbox".to_string(),
            })
        );
        assert!(
            founds.document.get("channels").is_none(),
            "{}",
            founds.document
        );
        // Its conscious, which names its system mailbox's node, and that mailbox's IO, which
        // carries the ED and sends to its conscious; no key of the package's own, no connection.
        let roles: Vec<(&str, &str, &str)> = package
            .nodes
            .iter()
            .map(|n| (n.role.as_str(), n.work_role.as_str(), n.runtime.as_str()))
            .collect();
        assert_eq!(
            roles,
            [
                ("conscious", "conscious", "ai.generic"),
                ("mailbox", "channel", "io.email.imap")
            ]
        );
        assert_eq!(
            package.nodes[0].config["system_mailbox"],
            json!({"$ref": "nodes.mailbox.node_name"})
        );
        let io = &package.nodes[1].config;
        assert_eq!(io["io"]["person_ilk"], json!({"$ref": "grouping.ilk_id"}));
        assert_eq!(
            io["io"]["dst_node"],
            json!({"$ref": "nodes.conscious.node_name"})
        );
        assert_eq!(
            io["email"]["password"]["key"],
            json!({"$ref": "mailbox.credential_key"})
        );
        assert!(package.vault.is_empty() && package.connection.is_none());
        // The ED's settings are in its document alone, its personality asset has none
        // (docs/digital-executive-v1-cloud-asks.md §1.3).
        let mut settings: Vec<&String> = founds.document["personality"]
            .as_object()
            .expect("the document's personality")
            .keys()
            .collect();
        settings.sort();
        assert_eq!(
            settings,
            [
                "asset",
                "country_code",
                "deals_with",
                "primary_language",
                "region_code",
                "timezone"
            ]
        );
        let personality = package.nodes[0]
            .assets
            .as_ref()
            .and_then(|assets| assets.personality.as_ref())
            .expect("its personality");
        assert!(personality.get("system_fields").is_none(), "{personality}");
        // Its mailbox's name, as the blanks hold it, taken as given.
        let blanks = json!({"display_name": "Laura", "mailbox_name": "psosa"});
        assert_eq!(mailbox_name(&package, &blanks), Some("psosa".to_string()));
        assert_eq!(mailbox_name(&package, &json!({})), None);
        let capability = parse_package_value(&billing()).expect("billing");
        assert_eq!(mailbox_name(&capability.package, &blanks), None);
        // Its blank is filled, a mailbox's name.
        let filled = json!({
            "display_name": "Laura", "company_name": "Acme", "mailbox_name": "laura.gomez",
            "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR", "primary_language": "es"}
        });
        assert_eq!(check_blanks(&package, &filled), Ok(()));
        // Its zone as the IANA database names it (an old name kept as a link passes), what it deals
        // with in one paragraph, and the default language alone: no additional_languages.
        let mut linked = filled.clone();
        linked["personality"]["timezone"] = json!("America/Buenos_Aires");
        linked["personality"]["deals_with"] = json!("x".repeat(1024));
        assert_eq!(check_blanks(&package, &linked), Ok(()));
        for (field, value) in [
            ("timezone", json!("Buenos Aires")),
            ("timezone", json!("america/argentina/buenos_aires")),
            ("deals_with", json!("x".repeat(1025))),
            ("deals_with", json!("Sales.\nInvoices.")),
            ("additional_languages", json!(["en"])),
        ] {
            let mut blanks = filled.clone();
            blanks["personality"][field] = value;
            assert_eq!(
                check_blanks(&package, &blanks).expect_err(field).blank,
                "personality"
            );
        }
        for good in ["pepita", "psosa", "a", "laura.g-1_x", "0ana"] {
            let mut blanks = filled.clone();
            blanks["mailbox_name"] = json!(good);
            assert_eq!(check_blanks(&package, &blanks), Ok(()), "{good}");
        }
        for bad in [
            json!("laura@acme.example"),
            json!("Laura"),
            json!(".ana"),
            json!("ana."),
            json!("an..a"),
            json!("ana gomez"),
            json!(""),
            json!("x".repeat(65)),
            json!(7),
            Value::Null,
        ] {
            let mut blanks = filled.clone();
            blanks["mailbox_name"] = bad.clone();
            assert_eq!(
                check_blanks(&package, &blanks).expect_err("refused").blank,
                "mailbox_name",
                "{bad}"
            );
        }
    }

    #[test]
    fn an_executive_names_its_system_mailbox_and_its_person_s_email_is_its_address() {
        let change = |edit: &dyn Fn(&mut Value)| {
            let mut value = json_of(PLAIN_ED);
            edit(&mut value);
            value
        };
        // The person's email is its mailbox's address, exactly.
        let mut no_email = json_of(PLAIN_ED);
        no_email["founds"]["person"]
            .as_object_mut()
            .expect("person")
            .remove("email");
        assert!(refused(&no_email).contains("names its email"));
        for email in [
            json!({"$blank": "mailbox_name"}),
            json!("laura@acme.example"),
            json!({"$ref": "grouping.short_id"}),
            json!({"$ref": "mailbox.address", "optional": true}),
        ] {
            let value = change(&|v| v["founds"]["person"]["email"] = email.clone());
            assert!(refused(&value).contains("names its email"), "{email}");
        }
        // Every executive names its mailbox; no other kind does.
        let no_mailbox = change(&|v| {
            v.as_object_mut().expect("package").remove("mailbox");
        });
        assert!(refused(&no_mailbox).contains("system mailbox"));
        let mut capability = billing();
        capability["mailbox"] = json!({"name": {"$blank": "x"}, "node": "x"});
        assert!(refused(&capability).contains("only an executive"));
        // Its name is a mailbox_name blank, whole, not optional; its node the one channel, an IO
        // that carries the ED.
        let cases: Vec<(Value, &str)> = vec![
            (
                change(&|v| v["mailbox"] = json!({"name": "pepita", "node": "mailbox"})),
                "names its system mailbox",
            ),
            (
                change(&|v| v["mailbox"]["extra"] = json!(1)),
                "names its system mailbox",
            ),
            (
                change(&|v| v["mailbox"]["name"] = json!({"$blank": "display_name"})),
                "mailbox_name",
            ),
            (
                change(&|v| v["mailbox"]["name"] = json!({"$blank": "nobody"})),
                "mailbox_name",
            ),
            (
                change(&|v| v["blanks"][2]["optional"] = json!(true)),
                "mailbox_name",
            ),
            (
                change(&|v| v["mailbox"]["node"] = json!("conscious")),
                "one channel",
            ),
            (
                change(&|v| v["nodes"][1]["config"]["io"]["person_ilk"] = json!("ilk:somebody")),
                "carries its ED",
            ),
            (
                change(&|v| {
                    let mut second = v["nodes"][1].clone();
                    second["role"] = json!("other");
                    second["middle"] = json!("other");
                    v["nodes"].as_array_mut().expect("nodes").push(second);
                }),
                "one channel",
            ),
        ];
        for (value, says) in cases {
            let err = refused(&value);
            assert!(err.contains(says), "{err}: {}", value["mailbox"]);
        }
        // An optional $ref drops its key when the ref has no value; a required one is an error.
        let refs: BTreeMap<String, Value> =
            BTreeMap::from([("mailbox.imap_host".to_string(), json!("mail.example"))]);
        assert_eq!(
            resolve_template(
                &json!({"h": {"$ref": "mailbox.imap_host"}, "p": {"$ref": "mailbox.imap_port", "optional": true}}),
                &json!({}),
                &refs
            ),
            Ok(json!({"h": "mail.example"}))
        );
        assert!(resolve_template(
            &json!({"p": {"$ref": "mailbox.imap_port"}}),
            &json!({}),
            &refs
        )
        .is_err());
        let bad_optional = change(&|v| {
            v["nodes"][1]["config"]["email"]["imap_port"] =
                json!({"$ref": "mailbox.imap_port", "optional": "yes"})
        });
        assert!(refused(&bad_optional).contains("optional is true or false"));
        // The mailbox's refs are an executive's alone.
        let mut connection = json_of(EMAIL_IMAP);
        connection["nodes"][0]["config"]["email"]["address"] = json!({"$ref": "mailbox.address"});
        assert!(refused(&connection).contains("mailbox.address"));
    }

    #[test]
    fn a_package_names_one_of_the_four_kinds_and_its_offer() {
        let mut unknown = json_of(PLAIN_ED);
        unknown["kind"] = json!("service");
        assert!(refused(&unknown).contains("kind"));
        for section in ["origin", "offered_to"] {
            let mut no_offer = json_of(PLAIN_ED);
            no_offer.as_object_mut().expect("o").remove(section);
            assert!(refused(&no_offer).contains("offered_to"), "{section}");
        }
    }

    /// FINDINGS A-417: an AI's or an IO's runtime version is `current` unless its package names
    /// one, its author's call; a WF names none.
    #[test]
    fn a_node_runs_current_unless_its_package_names_a_version() {
        let parsed = parse_package_value(&billing()).expect("billing reads");
        for node in &parsed.package.nodes {
            let expected = if node.is_wf() {
                ""
            } else {
                RUNTIME_VERSION_CURRENT
            };
            assert_eq!(node.runtime_version, expected, "{}", node.role);
        }

        let mut named = billing();
        named["nodes"][1]["runtime_version"] = json!("0.1.170");
        let parsed = parse_package_value(&named).expect("a version reads");
        assert_eq!(parsed.package.nodes[1].runtime_version, "0.1.170");

        let mut bad = billing();
        bad["nodes"][1]["runtime_version"] = json!("Latest!");
        assert!(refused(&bad).contains("names its runtime version"));
        let mut wf = billing();
        wf["nodes"][2]["runtime_version"] = json!("current");
        assert!(refused(&wf).contains("a WF has no runtime nor runtime version"));
    }

    #[test]
    fn a_capability_has_one_door_a_wf_and_agents_and_connectors() {
        let parsed = parse_package_value(&billing()).expect("billing reads");
        let package = &parsed.package;
        assert_eq!(package.kind, PackageKind::Capability);
        assert_eq!(package.deploys_into(), GROUPING_ED);
        assert!(!package.for_every_ed());
        let door = package.door().expect("its door");
        assert_eq!(
            (door.kind.as_str(), door.runtime.as_str()),
            (NODE_WF, WF_ENGINE)
        );
        assert!(door.workflow.is_some() && door.assets.is_none());
        assert_eq!(agent_providers(package), ["anthropic"]);

        let change = |edit: &dyn Fn(&mut Value)| {
            let mut value = billing();
            edit(&mut value);
            value
        };
        let cases: Vec<(Value, &str)> = vec![
            // Two doors, none, a door that is no WF, a WF that is no door.
            (
                change(&|v| {
                    let mut second = v["nodes"][2].clone();
                    second["role"] = json!("door2");
                    second["middle"] = json!("billing2");
                    v["nodes"].as_array_mut().expect("nodes").push(second);
                }),
                "exactly one door",
            ),
            (
                change(&|v| {
                    v["nodes"].as_array_mut().expect("nodes").pop();
                }),
                "exactly one door",
            ),
            (
                change(&|v| v["nodes"][1]["work_role"] = json!("capability")),
                "the work_role capability is a node of kind WF",
            ),
            (
                change(&|v| v["nodes"][2]["work_role"] = json!("agent")),
                "the work_role agent is a node of kind AI",
            ),
            // An executive's roles in a capability, a capability's in an executive.
            (
                change(&|v| v["nodes"][0]["work_role"] = json!("conscious")),
                "work_role",
            ),
            // A WF carries its definition and no config; a WF on another runtime.
            (
                change(&|v| v["nodes"][2]["config"] = json!({})),
                "no config",
            ),
            (
                change(&|v| {
                    v["nodes"][2]
                        .as_object_mut()
                        .expect("o")
                        .remove("definition");
                }),
                "carries its definition",
            ),
            (
                change(&|v| v["nodes"][2]["runtime"] = json!("wf.other")),
                "a WF has no runtime",
            ),
            (
                change(&|v| v["nodes"][2]["runtime"] = json!("wf.engine")),
                "a WF has no runtime",
            ),
            // An AI and an IO name theirs.
            (
                change(&|v| {
                    v["nodes"][1].as_object_mut().expect("o").remove("runtime");
                }),
                "names its runtime",
            ),
            // The door starts from its ED's conscious or from every conscious, nothing else.
            (
                change(&|v| {
                    v["nodes"][2]["definition"]["start_from"] = json!(["AI.ed4qm7k2xa@worker1"])
                }),
                "starts from",
            ),
            // Every node of a capability has a middle part; two nodes with one name.
            (
                change(&|v| {
                    v["nodes"][1].as_object_mut().expect("o").remove("middle");
                }),
                "middle name part",
            ),
            (
                change(&|v| {
                    let mut second = v["nodes"][0].clone();
                    second["role"] = json!("billing2");
                    v["nodes"].as_array_mut().expect("nodes").push(second);
                }),
                "another middle name part",
            ),
            (
                change(&|v| v["nodes"][2]["middle"] = json!("2billing")),
                "starts with a letter",
            ),
            // A WF's ILK is the orchestrator's: no template names it; no key goes to a WF.
            (
                change(&|v| v["nodes"][0]["config"]["door"] = json!({"$ref": "nodes.door.ilk_id"})),
                "nodes.door.ilk_id",
            ),
            (
                change(&|v| v["vault"][0]["to"] = json!("door")),
                "not to the WF",
            ),
            // A capability founds nobody.
            (
                change(&|v| v["founds"] = json!({"person": {"display_name": "x"}, "document": {}})),
                "only an executive",
            ),
            // The WF definition's SY.deploy refs are checked; its own are its own.
            (
                change(&|v| {
                    v["nodes"][2]["definition"]["states"][0]["entry_actions"][0]["target"] =
                        json!({"$ref": "nodes.nobody.node_name"})
                }),
                "nodes.nobody.node_name",
            ),
            (
                change(&|v| {
                    v["nodes"][2]["definition"]["description"] =
                        json!({"$ref": "grouping.short_id", "default": "x"})
                }),
                "a $ref takes only optional beside it",
            ),
        ];
        for (value, expected) in cases {
            let err = refused(&value);
            assert!(err.contains(expected), "{expected:?} not in {err:?}");
        }
    }

    #[test]
    fn a_capability_of_every_ed_starts_from_the_consciouses_and_names_no_ed() {
        let mut value = billing();
        value["nodes"][2]["definition"]["start_from"] = json!([consciouses_marker()]);
        let parsed = parse_package_value(&value).expect("every ED's");
        assert!(parsed.package.for_every_ed());
        assert_eq!(parsed.package.deploys_into(), GROUPING_TENANT);
        // It names no ED: neither its ILK nor its conscious.
        let mut named = value.clone();
        named["nodes"][0]["config"]["speaks_for"] = json!({"$ref": "grouping.ilk_id"});
        assert!(refused(&named).contains("grouping.ilk_id"));
        let mut named = value.clone();
        named["nodes"][0]["config"]["conscious"] = json!({"$ref": "grouping.conscious"});
        assert!(refused(&named).contains("grouping.conscious"));
        // It is offered to every ED of its tenant.
        let mut narrowed = value;
        narrowed["offered_to"]["eds"] = json!(["ed4qm7k2xa"]);
        assert!(refused(&narrowed).contains("all of them"));
    }

    /// The billing capability with `responsibilities`, and a blank of type value for a
    /// responsibility's limits, `oe_limits`.
    fn with_responsibilities(responsibilities: Value) -> Value {
        let mut value = billing();
        value["blanks"].as_array_mut().expect("blanks").push(json!({
            "name": "oe_limits",
            "type": "value",
            "description": "What the ED decides alone.",
        }));
        value["responsibilities"] = responsibilities;
        value
    }

    /// One responsibility with its limits, as a package writes it.
    fn responsibility(id: &str, text: &str, limits: Value) -> Value {
        json!({"id": id, "text": text, "limits": limits})
    }

    /// A capability's particular responsibilities (docs/digital-executive-v1-layer-3.md §14, step
    /// 4's contract, point 1), and its door's document (point 2): each text trimmed, each limits
    /// a text, `""`, or a value blank's, filled at deploy; a filled value that is not such a text
    /// names its responsibility, never the value.
    #[test]
    fn a_capability_brings_its_responsibilities_and_its_door_s_document_fills_their_limits() {
        let value = with_responsibilities(json!([
            responsibility(
                "invoices",
                "  Invoices: their state and their copies.\n\tBy their number.  ",
                json!("Copies to the client alone."),
            ),
            responsibility(
                "credit-notes",
                "Credit notes.",
                json!({"$blank": "oe_limits"}),
            ),
            responsibility("reminders", "Payment reminders.", json!("")),
        ]));
        let parsed = parse_package_value(&value).expect("a capability with its responsibilities");
        let package = &parsed.package;
        assert_eq!(package.responsibilities.len(), 3);
        assert_eq!(
            package.responsibilities[1].limits,
            json!({"$blank": "oe_limits"})
        );
        let blanks = json!({"crm_key": "acme-crm", "oe_limits": "  Up to 5%.\nNever twice.  "});
        assert_eq!(
            capability_document(package, &blanks).expect("its door's document"),
            json!({
                "schema": 1,
                "capability": "billing",
                "version": "1",
                "responsibilities": [
                    {
                        "id": "invoices",
                        "text": "Invoices: their state and their copies.\n\tBy their number.",
                        "limits": "Copies to the client alone.",
                    },
                    {
                        "id": "credit-notes",
                        "text": "Credit notes.",
                        "limits": "Up to 5%.\nNever twice.",
                    },
                    {"id": "reminders", "text": "Payment reminders.", "limits": ""},
                ],
            })
        );
        // A filled value that trims to nothing is no limits; one that is not such a text, or none,
        // names its responsibility and never the value.
        let none = capability_document(package, &json!({"oe_limits": " \n "})).expect("none");
        assert_eq!(none["responsibilities"][1]["limits"], json!(""));
        for filled in [
            json!(5),
            json!({"discount": "5%"}),
            json!(["5%"]),
            json!("discount\u{7}"),
            json!("discount".repeat(300)),
            Value::Null,
        ] {
            let err = capability_document(package, &json!({"oe_limits": filled}))
                .expect_err("not a responsibility's limits");
            assert!(err.contains("the responsibility 'credit-notes'"), "{err}");
            assert!(!err.contains("discount"), "{err}");
        }
        // A capability that brings none: its door's document lists none.
        let bare = parse_package_value(&billing()).expect("billing");
        assert!(bare.package.responsibilities.is_empty());
        assert_eq!(
            capability_document(&bare.package, &json!({"crm_key": "acme-crm"})).expect("none"),
            json!({"schema": 1, "capability": "billing", "version": "1", "responsibilities": []})
        );
    }

    /// A responsibility's checks at release (docs/digital-executive-v1-layer-3.md §14, step 4): at
    /// most 16; its id of the structure's form, once; its text 1 to 2048 bytes once trimmed, line
    /// breaks and tabs its only control characters; its limits such a text, `""`, or exactly
    /// `{"$blank": "<name>"}` of a blank of type value that is not optional. Only a capability
    /// brings them.
    #[test]
    fn a_responsibility_is_checked_at_release_and_only_a_capability_brings_one() {
        let sixteen: Vec<Value> = (0..16)
            .map(|n| responsibility(&format!("r{n}"), "A responsibility.", json!("")))
            .collect();
        parse_package_value(&with_responsibilities(json!(sixteen))).expect("sixteen");
        let edge = with_responsibilities(json!([responsibility(
            &"a".repeat(64),
            &format!(" {} ", "x".repeat(2048)),
            json!(format!("{}\n", "y".repeat(2048))),
        )]));
        parse_package_value(&edge).expect("each at its bound");
        let one = |id: &str, text: &str, limits: Value| {
            with_responsibilities(json!([responsibility(id, text, limits)]))
        };
        let seventeen: Vec<Value> = (0..17)
            .map(|n| responsibility(&format!("r{n}"), "A responsibility.", json!("")))
            .collect();
        let mut optional = one("discounts", "Discounts.", json!({"$blank": "oe_limits"}));
        optional["blanks"][1]["optional"] = json!(true);
        let mut unknown = one("discounts", "Discounts.", json!(""));
        unknown["responsibilities"][0]["approver"] = json!("ceo");
        let mut limitless = one("discounts", "Discounts.", json!(""));
        limitless["responsibilities"][0]
            .as_object_mut()
            .expect("o")
            .remove("limits");
        let cases: Vec<(Value, &str)> = vec![
            (with_responsibilities(json!(seventeen)), "at most 16"),
            (
                one("Discounts", "Discounts.", json!("")),
                "lower case letters",
            ),
            (
                one("dis_counts", "Discounts.", json!("")),
                "lower case letters",
            ),
            (one("", "Discounts.", json!("")), "lower case letters"),
            (
                one(&"a".repeat(65), "Discounts.", json!("")),
                "lower case letters",
            ),
            (
                with_responsibilities(json!([
                    responsibility("discounts", "Discounts.", json!("")),
                    responsibility("discounts", "Other discounts.", json!("")),
                ])),
                "declared twice",
            ),
            (one("discounts", " \n ", json!("")), "has a text of"),
            (
                one("discounts", &"x".repeat(2049), json!("")),
                "has a text of",
            ),
            (one("discounts", "Dis\rcounts.", json!("")), "has a text of"),
            (
                one("discounts", "Discounts.", json!("y".repeat(2049))),
                "its limits",
            ),
            (
                one("discounts", "Discounts.", json!("Up to\u{0}5%")),
                "its limits",
            ),
            (one("discounts", "Discounts.", Value::Null), "its limits"),
            (one("discounts", "Discounts.", json!(5)), "its limits"),
            (
                one("discounts", "Discounts.", json!({"text": "Up to 5%"})),
                "its limits",
            ),
            (
                one(
                    "discounts",
                    "Discounts.",
                    json!({"$ref": "grouping.short_id"}),
                ),
                "its limits",
            ),
            // A blank of another type, a field of one, an optional $blank, one not declared, and an
            // optional blank.
            (
                one("discounts", "Discounts.", json!({"$blank": "crm_key"})),
                "its limits",
            ),
            (
                one(
                    "discounts",
                    "Discounts.",
                    json!({"$blank": "oe_limits.max"}),
                ),
                "its limits",
            ),
            (
                one(
                    "discounts",
                    "Discounts.",
                    json!({"$blank": "oe_limits", "optional": true}),
                ),
                "its limits",
            ),
            (
                one("discounts", "Discounts.", json!({"$blank": "nobody"})),
                "its limits",
            ),
            (optional, "its limits"),
            // Exactly {id, text, limits}.
            (unknown, "does not read"),
            (limitless, "does not read"),
            (
                with_responsibilities(json!({"discounts": "x"})),
                "does not read",
            ),
        ];
        for (value, expected) in cases {
            let err = refused(&value);
            assert!(err.contains(expected), "{expected:?} not in {err:?}");
        }
        // Only a capability brings particular responsibilities, not even an empty list.
        for raw in [PLAIN_ED, EMAIL_IMAP, CHAT_SLACK] {
            let mut value = json_of(raw);
            value["responsibilities"] = json!([]);
            assert!(
                refused(&value).contains("only a capability brings particular responsibilities"),
                "{}",
                value["id"]
            );
        }
    }

    /// The door's document at its largest fits SY.identity's 64 KiB (docs/digital-executive-v1-
    /// layer-3.md §14, step 4), each blank's limits counted at 2048 bytes and the rest as written:
    /// sixteen texts of 2048 bytes fit with written limits and not when each takes a blank, which
    /// the refusal says; shorter texts fit with blanks.
    #[test]
    fn a_capability_s_door_s_document_at_its_largest_fits_identity_s_bound() {
        let sixteen = |text_bytes: usize, limits: Value| {
            let responsibilities: Vec<Value> = (0..16)
                .map(|n| responsibility(&format!("r{n}"), &"t".repeat(text_bytes), limits.clone()))
                .collect();
            with_responsibilities(json!(responsibilities))
        };
        let blank = json!({"$blank": "oe_limits"});
        parse_package_value(&sixteen(2048, json!("Up to 10%."))).expect("written limits");
        parse_package_value(&sixteen(1800, blank.clone())).expect("shorter texts");
        let err = refused(&sixteen(2048, blank));
        assert!(err.contains("may make its door's document"), "{err}");
        assert!(
            err.contains("each blank's limits counted at 2048 bytes"),
            "{err}"
        );
        assert!(err.contains("65536 (64 KiB) SY.identity keeps"), "{err}");
    }

    #[test]
    fn an_executive_and_an_infrastructure_hold_their_own_roles() {
        let plain = json_of(PLAIN_ED);
        let mut no_founds = plain.clone();
        no_founds.as_object_mut().expect("o").remove("founds");
        assert!(refused(&no_founds).contains("founds"));
        // One conscious, its mailbox's IO, and no other role: a customer's channel is a
        // connection's (stage 4 §2); a second channel is refused with the mailbox's check.
        let mut two = plain.clone();
        let mut second = plain["nodes"][0].clone();
        second["role"] = json!("second");
        two["nodes"].as_array_mut().expect("nodes").push(second);
        assert!(!refused(&two).is_empty());
        for (kind, work_role) in [("AI", "agent"), ("IO", "connector")] {
            let mut other = plain.clone();
            let mut node = plain["nodes"][0].clone();
            node["role"] = json!("other");
            node["middle"] = json!("other");
            node["kind"] = json!(kind);
            node["work_role"] = json!(work_role);
            if kind == "IO" {
                let fields = node.as_object_mut().expect("o");
                fields.remove("provider");
                fields.remove("definition");
                node["runtime"] = json!("io.email.imap");
                node["config"] = json!({});
            }
            other["nodes"].as_array_mut().expect("nodes").push(node);
            let why = refused(&other);
            assert!(why.contains("work_role"), "{kind} {work_role}: {why}");
        }
        // It founds the conscious, so it cannot name it as an ED's.
        let mut conscious_ref = plain.clone();
        conscious_ref["nodes"][0]["config"]["behavior"]["conscious"] =
            json!({"$ref": "grouping.conscious"});
        assert!(refused(&conscious_ref).contains("grouping.conscious"));
        let mut eds = plain;
        eds["offered_to"]["eds"] = json!("all");
        assert!(refused(&eds).contains("only a capability"));

        let mut infra = billing();
        infra["kind"] = json!("infrastructure");
        infra["offered_to"] = json!({"tenants": "all"});
        infra["nodes"].as_array_mut().expect("nodes").pop();
        let parsed = parse_package_value(&infra).expect("infrastructure");
        assert_eq!(parsed.package.deploys_into(), GROUPING_TENANT);
        let mut with_wf = billing();
        with_wf["kind"] = json!("infrastructure");
        with_wf["offered_to"] = json!({"tenants": "all"});
        assert!(refused(&with_wf).contains("work_role"));
        let mut named_ed = infra;
        named_ed["nodes"][0]["config"]["ed"] = json!({"$ref": "grouping.ilk_id"});
        assert!(refused(&named_ed).contains("grouping.ilk_id"));
    }

    #[test]
    fn an_offer_names_its_origin_and_a_custom_package_one_tenant() {
        let tenant = "tnt:43d576a3-d712-4d91-9245-5d5463dd693e";
        let other = "tnt:11111111-1111-4111-8111-111111111111";
        let mut custom = billing();
        custom["origin"] = json!("custom");
        custom["offered_to"] = json!({"tenants": [tenant], "eds": ["ed4qm7k2xa"]});
        let offer = parse_package_value(&custom).expect("custom").package.offer;
        assert_eq!(offer.origin, Origin::Custom);
        assert!(offer.tenants.admits(tenant) && !offer.tenants.admits(other));
        assert!(offer.eds.admits("ed4qm7k2xa") && !offer.eds.admits("ed5aaaaaaa"));
        assert_eq!(
            offer.offered_to_value(PackageKind::Capability),
            json!({"tenants": [tenant], "eds": ["ed4qm7k2xa"]})
        );
        let refused_offer = |origin: Value, offered_to: Value| {
            let mut value = billing();
            value["origin"] = origin;
            value["offered_to"] = offered_to;
            refused(&value)
        };
        assert!(refused_offer(json!("custom"), json!({"tenants": "all"})).contains("one tenant"));
        assert!(
            refused_offer(json!("custom"), json!({"tenants": [tenant, other]}))
                .contains("one tenant")
        );
        assert!(refused_offer(json!("mine"), json!({"tenants": "all"})).contains("origin"));
        assert!(refused_offer(json!("catalog"), json!({"tenants": ["acme"]})).contains("tenants"));
        assert!(refused_offer(json!("catalog"), json!({"tenants": []})).contains("tenants"));
        assert!(
            refused_offer(json!("catalog"), json!({"tenants": "all", "eds": ["ed1"]}))
                .contains("eds")
        );
        assert!(
            refused_offer(json!("catalog"), json!({"tenants": "all", "hives": "all"}))
                .contains("hives")
        );
    }

    #[test]
    fn a_section_it_cannot_build_refuses_the_package() {
        let mut value = json_of(PLAIN_ED);
        value["workflows"] = json!([]);
        let err = refused(&value);
        assert!(
            err.contains("cannot build") && err.contains("workflows"),
            "{err}"
        );
        let mut value = json_of(PLAIN_ED);
        value["extras"] = json!({});
        assert!(parse_package_value(&value).is_err());
    }

    #[test]
    fn a_template_naming_what_is_not_declared_refuses_the_package() {
        let plain = json_of(PLAIN_ED);
        let mut value = plain.clone();
        value["nodes"][0]["config"]["behavior"]["peer"] = json!({"$ref": "nodes.brain.node_name"});
        assert!(refused(&value).contains("nodes.brain.node_name"));
        let mut value = plain.clone();
        value["nodes"][0]["config"]["speaks_as"] = json!({"$blank": "boss"});
        assert!(refused(&value).contains("boss"));
        let mut value = plain.clone();
        value["nodes"][0]["config"]["x"] = json!({"$schema": "y"});
        assert!(refused(&value).contains("placeholders"));
        let mut value = plain;
        value["nodes"][0]["kind"] = json!("XX");
        assert!(parse_package_value(&value).is_err());
        let mut value = billing();
        value["vault"][0]["to"] = json!("nobody");
        assert!(parse_package_value(&value).is_err());
    }

    #[test]
    fn a_wf_definition_takes_its_blanks_and_sy_deploy_s_refs_and_keeps_its_own() {
        let parsed = parse_package_value(&billing()).expect("billing");
        let door = parsed.package.door().expect("door").clone();
        let refs = BTreeMap::from([
            (
                REF_GROUPING_CONSCIOUS.to_string(),
                json!("AI.ed4qm7k2xa@worker1"),
            ),
            (REF_GROUPING_SHORT_ID.to_string(), json!("ed4qm7k2xa")),
            (
                node_name_ref("billing"),
                json!("AI.billing.ed4qm7k2xa@worker1"),
            ),
        ]);
        let template = door.workflow.as_ref().expect("wf");
        let definition = resolve_workflow(template, &json!({}), &refs).expect("resolved");
        // SY.deploy's refs filled: the ED's conscious, the agent's node name, the short id.
        assert_eq!(definition["start_from"], json!(["AI.ed4qm7k2xa@worker1"]));
        let action = &definition["states"][0]["entry_actions"][0];
        assert_eq!(action["target"], json!("AI.billing.ed4qm7k2xa@worker1"));
        assert_eq!(action["vars"]["ed"], json!("ed4qm7k2xa"));
        assert_eq!(
            definition["states"][0]["transitions"][0]["event_match"]["src"],
            json!("AI.billing.ed4qm7k2xa@worker1")
        );
        // The WF's own, exactly as written: input.*, event.* with its default, and a JSON
        // Schema's $schema.
        assert_eq!(action["vars"]["number"], json!({"$ref": "input.number"}));
        assert_eq!(
            definition["states"][0]["transitions"][0]["actions"][0]["result"]["state"],
            json!({"$ref": "event.context.evaluation.params.state", "default": ""})
        );
        assert_eq!(
            definition["input_schema"]["$schema"],
            json!("https://json-schema.org/draft/2020-12/schema")
        );
        // Any other root passes too (state.*, vars.*): the WF engine checks its own refs.
        let own = json!({
            "a": {"$ref": "state.last_reply"},
            "b": {"$ref": "vars.number", "default": 0},
            "c": [{"$ref": "input.items"}, {"$ref": "grouping.short_id"}]
        });
        let blank_names = BTreeMap::new();
        let known: BTreeSet<String> = refs.keys().cloned().collect();
        check_template(&own, &blank_names, &known, "a WF", TemplateKind::Workflow)
            .expect("the WF's own refs pass the checks");
        assert_eq!(
            resolve_workflow(&own, &json!({}), &refs).expect("resolved"),
            json!({
                "a": {"$ref": "state.last_reply"},
                "b": {"$ref": "vars.number", "default": 0},
                "c": [{"$ref": "input.items"}, "ed4qm7k2xa"]
            })
        );
        // Outside a WF definition an unknown $ref is refused, as before.
        assert!(check_template(
            &json!({"x": {"$ref": "input.number"}}),
            &blank_names,
            &known,
            "a config",
            TemplateKind::Plain
        )
        .is_err());
        // The marker is written as it is.
        let marker = json!({"start_from": [consciouses_marker()]});
        assert_eq!(
            resolve_workflow(&marker, &json!({}), &BTreeMap::new()).expect("marker"),
            marker
        );
    }

    #[test]
    fn the_blanks_are_exactly_the_package_s_each_checked_by_its_type() {
        let package = plain_ed().package;
        let blanks = json!({
            "display_name": "Laura Gómez",
            "company_name": "Acme",
            "mailbox_name": "laura",
            "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR", "primary_language": "es"}
        });
        assert_eq!(check_blanks(&package, &blanks), Ok(()));
        let refused = |change: &dyn Fn(&mut Value), blank: &str| {
            let mut changed = blanks.clone();
            change(&mut changed);
            let err = check_blanks(&package, &changed).expect_err("refused");
            assert_eq!(err.blank, blank, "{err}");
            assert!(!err.to_string().contains("Laura"), "{err}");
        };
        refused(&|b| b["boss"] = json!("x"), "boss");
        refused(
            &|b| b["display_name"] = json!("x".repeat(129)),
            "display_name",
        );
        refused(
            &|b| b["display_name"] = json!("Laura\nGómez"),
            "display_name",
        );
        refused(&|b| b["personality"]["mood"] = json!("x"), "personality");
        refused(
            &|b| b["mailbox_name"] = json!("laura at acme"),
            "mailbox_name",
        );
        // An executive names no key: the tenant holds none for it (its mailbox's is made at its
        // birth).
        assert_eq!(key_requirements(&package, &blanks), []);
        let billing = parse_package_value(&billing()).expect("billing").package;
        assert_eq!(
            check_blanks(&billing, &json!({"crm_key": "Not A Key"}))
                .expect_err("refused")
                .blank,
            "crm_key"
        );
        assert_eq!(
            key_requirements(&billing, &json!({"crm_key": "acme-crm"})),
            [KeyRequirement {
                key: "acme-crm".to_string(),
                resource_type: "api_key".to_string(),
                blank: "crm_key".to_string(),
                connection_credential: false,
            }]
        );
        // A connection's own credential, whose IO waits for its value
        // (docs/io/io-email-imap-v1.md §4).
        let mailbox = json!({"address": "laura@acme.example", "imap_host": "mail.acme.example",
            "smtp_host": "mail.acme.example", "credential_key": "acme-laura-imap"});
        assert_eq!(
            key_requirements(&shipped(EMAIL_IMAP).package, &mailbox),
            [KeyRequirement {
                key: "acme-laura-imap".to_string(),
                resource_type: "imap".to_string(),
                blank: "credential_key".to_string(),
                connection_credential: true,
            }]
        );
    }

    #[test]
    fn a_template_takes_its_blanks_and_refs_and_drops_a_missing_optional() {
        let blanks = json!({"personality": {"timezone": "America/Argentina/Buenos_Aires"}});
        let template = json!({
            "a": {"$blank": "personality.timezone"},
            "b": {"$blank": "personality.region_code", "optional": true},
            "c": [{"$ref": "grouping.hive"}, {"$blank": "nope.x", "optional": true}],
            "d": 3
        });
        let refs = BTreeMap::from([(REF_GROUPING_HIVE.to_string(), json!("worker1"))]);
        assert_eq!(
            resolve_template(&template, &blanks, &refs).expect("resolved"),
            json!({"a": "America/Argentina/Buenos_Aires", "c": ["worker1"], "d": 3})
        );
        assert!(resolve_template(
            &json!({"$blank": "personality.region_code"}),
            &blanks,
            &refs
        )
        .is_err());
        assert!(resolve_template(&json!({"$ref": "grouping.tenant_id"}), &blanks, &refs).is_err());
    }

    #[test]
    fn versions_compare_as_numbers_when_both_are_and_a_number_is_older_than_a_word() {
        use std::cmp::Ordering;
        assert_eq!(compare_versions("9", "10"), Ordering::Less);
        assert_eq!(compare_versions("10", "10"), Ordering::Equal);
        assert_eq!(compare_versions("10", "beta"), Ordering::Less);
        assert_eq!(compare_versions("beta", "alpha"), Ordering::Greater);
    }

    // --- stage 4: connections ----------------------------------------------------------------

    #[test]
    fn a_connection_is_one_io_in_the_channel_role_with_its_family_address_and_credential() {
        let email = shipped(EMAIL_IMAP).package;
        assert_eq!(email.kind, PackageKind::Connection);
        assert_eq!(email.deploys_into(), GROUPING_ED);
        let connection = email.connection.as_ref().expect("a connection");
        assert_eq!(
            (connection.family.as_str(), connection.address.as_deref()),
            ("email", Some("address"))
        );
        assert!(connection.reports_connection);
        assert_eq!(
            connection.credential,
            CredentialSpec {
                kind: CredentialKind::Password,
                resource_type: "imap".to_string(),
                fields: vec![CredentialField {
                    name: "password".to_string(),
                    description: "The mailbox's password, for IMAP and SMTP.".to_string(),
                }],
                provider: None,
                scopes: Vec::new(),
            }
        );
        let node = email.connection_node().expect("its IO");
        assert_eq!(
            (
                node.kind.as_str(),
                node.middle.as_deref(),
                node.runtime.as_str(),
                node.work_role.as_str()
            ),
            ("IO", Some("imap"), "io.email.imap", "channel")
        );
        let sheet: Vec<(&str, &str, bool)> = email
            .blanks
            .iter()
            .map(|b| (b.name.as_str(), b.blank_type.as_str(), b.optional))
            .collect();
        assert_eq!(
            sheet,
            [
                ("address", "email", false),
                ("imap_host", "host", false),
                ("imap_port", "port", true),
                ("imap_security", "choice", true),
                ("smtp_host", "host", false),
                ("smtp_port", "port", true),
                ("smtp_security", "choice", true),
                ("username", "name", true),
                ("tls_fingerprint", "fingerprint", true),
                ("credential_key", "vault_key", false),
            ]
        );
        assert_eq!(
            catalog_connection(&email).expect("a sheet"),
            json!({
                "family": "email", "address": "address", "reports_connection": true,
                "credential": {"kind": "password", "resource_type": "imap",
                               "fields": [{"name": "password", "description": "The mailbox's password, for IMAP and SMTP."}]}
            })
        );
        let blanks = catalog_blanks(&email);
        assert_eq!(blanks[3]["options"], json!(["tls", "starttls"]));
        assert_eq!(blanks[3]["optional"], json!(true));
        assert_eq!(blanks[0]["optional"], json!(false));
        assert!(blanks[0].get("options").is_none());

        assert_eq!(
            connection_address(&email, &json!({"address": " Laura@Acme.example "})),
            Some("Laura@Acme.example".to_string())
        );
        assert_eq!(connection_address(&plain_ed().package, &json!({})), None);
    }

    #[test]
    fn a_connection_whose_channel_learns_its_address_names_none_and_an_email_always_does() {
        // The ED's account in its Slack workspace, learned once logged in.
        let chat = shipped(CHAT_SLACK).package;
        let connection = chat.connection.as_ref().expect("a connection");
        assert_eq!(connection.address, None);
        assert_eq!(
            connection_address(&chat, &json!({"address": "laura@acme.example"})),
            None,
            "it holds no address, whatever its blanks say"
        );
        assert_eq!(
            catalog_connection(&chat).expect("a sheet")["address"],
            Value::Null,
            "Cloud asks for none"
        );

        // An email's is always named.
        let mut email = json_of(EMAIL_IMAP);
        email.as_object_mut().expect("o").remove("address");
        let refused = parse_package_value(&email).expect_err("an email with no address");
        assert!(
            refused.contains("names the blank that holds it"),
            "{refused}"
        );
    }

    #[test]
    fn a_connection_is_refused_without_its_parts_and_its_parts_on_any_other_kind() {
        let change = |edit: &dyn Fn(&mut Value)| {
            let mut value = json_of(EMAIL_IMAP);
            edit(&mut value);
            value
        };
        let oauth = json!({"kind": "oauth", "resource_type": "imap", "provider": "google",
                           "scopes": ["https://mail.google.com/"]});
        let cases: Vec<(Value, &str)> = vec![
            (
                change(&|v| {
                    v.as_object_mut().expect("o").remove("family");
                }),
                "its family",
            ),
            (change(&|v| v["family"] = json!("E-Mail")), "its family"),
            (
                change(&|v| {
                    v.as_object_mut().expect("o").remove("credential");
                }),
                "its credential",
            ),
            (
                change(&|v| {
                    v.as_object_mut().expect("o").remove("reports_connection");
                }),
                "reports_connection",
            ),
            (
                change(&|v| v["address"] = json!("address")),
                "address names the blank",
            ),
            (
                change(&|v| v["address"] = json!({"$blank": "address", "optional": true})),
                "address names the blank",
            ),
            (
                change(&|v| v["address"] = json!({"$blank": "nobody"})),
                "does not declare",
            ),
            // An email's address is a blank of type email, whole.
            (
                change(&|v| v["address"] = json!({"$blank": "imap_host"})),
                "of type email",
            ),
            (
                change(&|v| v["blanks"][0]["optional"] = json!(true)),
                "optional",
            ),
            // A password names its fields; only an oauth names a provider; an oauth its provider.
            (
                change(&|v| v["credential"]["fields"] = json!([])),
                "fields of its value",
            ),
            (
                change(&|v| v["credential"]["provider"] = json!("google")),
                "only an oauth",
            ),
            (
                change(&|v| v["credential"]["kind"] = json!("certificate")),
                "credential does not read",
            ),
            (
                change(&|v| v["credential"]["fields"][0]["name"] = json!("Pass Word")),
                "a credential's field",
            ),
            (
                change(&|v| {
                    let mut oauth = oauth.clone();
                    oauth.as_object_mut().expect("o").remove("provider");
                    v["credential"] = oauth;
                }),
                "names its provider",
            ),
            (
                change(&|v| {
                    let mut oauth = oauth.clone();
                    oauth["fields"] = json!([{"name": "token"}]);
                    v["credential"] = oauth;
                }),
                "names no fields",
            ),
            // The credential's resource type is its credential blank's, given to its IO.
            (
                change(&|v| v["credential"]["resource_type"] = json!("smtp")),
                "credential blank",
            ),
            (change(&|v| v["vault"] = json!([])), "credential blank"),
            // One IO, in the channel role.
            (
                change(&|v| {
                    let mut second = v["nodes"][0].clone();
                    second["role"] = json!("second");
                    second["middle"] = json!("imap2");
                    v["nodes"].as_array_mut().expect("nodes").push(second);
                }),
                "exactly one node",
            ),
            (
                change(&|v| v["nodes"][0]["work_role"] = json!("connector")),
                "work_role",
            ),
            (
                change(&|v| {
                    v["nodes"][0].as_object_mut().expect("o").remove("middle");
                }),
                "middle name part",
            ),
            // A connection founds nobody.
            (
                change(&|v| v["founds"] = json!({"person": {"display_name": "x"}, "document": {}})),
                "only an executive",
            ),
        ];
        for (value, expected) in cases {
            let err = refused(&value);
            assert!(err.contains(expected), "{expected:?} not in {err:?}");
        }
        // An oauth credential, once whole, reads: its provider and scopes, no fields.
        let mut google = json_of(EMAIL_IMAP);
        google["id"] = json!("email-google");
        google["credential"] = oauth;
        let parsed = parse_package_value(&google).expect("an oauth connection");
        let credential = &parsed.package.connection.expect("connection").credential;
        assert_eq!(
            (credential.kind, credential.provider.as_deref()),
            (CredentialKind::Oauth, Some("google"))
        );
        // A connection's parts on another kind are refused.
        let mut executive = json_of(PLAIN_ED);
        executive["family"] = json!("email");
        assert!(refused(&executive).contains("only a connection"));
        let mut capability = billing();
        capability["reports_connection"] = json!(true);
        assert!(refused(&capability).contains("only a connection"));
        // The kind is read by its name, and listed among the four.
        assert_eq!(
            PackageKind::parse("connection"),
            Some(PackageKind::Connection)
        );
        assert_eq!(PackageKind::ALL.len(), 4);
    }

    #[test]
    fn the_sheet_s_blank_types_check_their_values_and_an_optional_blank_may_stay_unfilled() {
        let package = shipped(EMAIL_IMAP).package;
        let filled = json!({
            "address": "laura@acme.example",
            "imap_host": "mail.acme.example",
            "imap_port": 993,
            "imap_security": "tls",
            "smtp_host": "192.0.2.10",
            "smtp_port": 465,
            "smtp_security": "starttls",
            "username": "laura",
            "tls_fingerprint": "2e83aa0ce66dc5107f1c26fdb0bfda4413b238ea42a252d8c797c2f60efe4af0",
            "credential_key": "acme-laura-imap"
        });
        assert_eq!(check_blanks(&package, &filled), Ok(()));
        // The optional ones may be left out.
        let bare = json!({
            "address": "laura@acme.example", "imap_host": "mail.acme.example",
            "smtp_host": "mail.acme.example", "credential_key": "acme-laura-imap"
        });
        assert_eq!(check_blanks(&package, &bare), Ok(()));
        let refused_blank = |field: &str, value: Value| {
            let mut blanks = filled.clone();
            blanks[field] = value;
            let err = check_blanks(&package, &blanks).expect_err("refused");
            assert_eq!(err.blank, field, "{err}");
            err.to_string()
        };
        for bad in [
            json!("laura"),
            json!("laura@acme"),
            json!("laura @acme.example"),
            json!("laura@acme..example"),
            json!("<laura@acme.example>"),
            json!(7),
        ] {
            refused_blank("address", bad);
        }
        for bad in [
            json!("mail_server.example"),
            json!("-mail.example"),
            json!("mail.example/x"),
            json!(""),
            json!(993),
        ] {
            refused_blank("imap_host", bad);
        }
        assert!(is_host("mail.lab.test") && is_host("localhost") && is_host("::1"));
        for bad in [json!(0), json!(65536), json!("993"), json!(99.5), json!(-1)] {
            refused_blank("imap_port", bad);
        }
        assert!(refused_blank("imap_security", json!("ssl")).contains("tls"));
        refused_blank("imap_security", json!("TLS"));
        for bad in [json!("2E83"), json!("2e83".repeat(17)), json!(1)] {
            refused_blank("tls_fingerprint", bad);
        }
        // A required one is filled.
        let mut missing = bare.clone();
        missing.as_object_mut().expect("o").remove("smtp_host");
        assert_eq!(
            check_blanks(&package, &missing).expect_err("refused").blank,
            "smtp_host"
        );
        // An optional blank left out drops its key from the config.
        let config = resolve_template(
            &package.nodes[0].config,
            &bare,
            &BTreeMap::from([
                (
                    REF_GROUPING_CONSCIOUS.to_string(),
                    json!("AI.ed4qm7k2xa@worker1"),
                ),
                (
                    REF_GROUPING_ILK.to_string(),
                    json!("ilk:550e8400-e29b-41d4-a716-446655440001"),
                ),
                (
                    REF_DEPLOYMENT_CREATED_AT.to_string(),
                    json!("2026-11-28T14:02:11Z"),
                ),
            ]),
        )
        .expect("resolved");
        assert_eq!(
            config,
            json!({
                "io": {"dst_node": "AI.ed4qm7k2xa@worker1",
                       "person_ilk": "ilk:550e8400-e29b-41d4-a716-446655440001"},
                "email": {"address": "laura@acme.example", "imap_host": "mail.acme.example",
                          "smtp_host": "mail.acme.example", "take_since": "2026-11-28T14:02:11Z",
                          "password": {"type": "vault_ref", "resource_type": "imap", "key": "acme-laura-imap"}}
            })
        );
    }

    #[test]
    fn an_optional_blank_is_named_by_optional_placeholders_and_a_choice_by_its_options() {
        let change = |edit: &dyn Fn(&mut Value)| {
            let mut value = json_of(EMAIL_IMAP);
            edit(&mut value);
            value
        };
        for (value, expected) in [
            (
                change(&|v| {
                    v["nodes"][0]["config"]["email"]["imap_port"] = json!({"$blank": "imap_port"})
                }),
                "optional blank 'imap_port'",
            ),
            (
                change(&|v| {
                    v["blanks"][3].as_object_mut().expect("o").remove("options");
                }),
                "names its options",
            ),
            (
                change(&|v| v["blanks"][3]["options"] = json!(["tls", "tls"])),
                "each option once",
            ),
            (
                change(&|v| v["blanks"][1]["options"] = json!(["a"])),
                "only a choice",
            ),
            (
                change(&|v| v["blanks"][0]["required"] = json!(true)),
                "does not read",
            ),
            (
                change(&|v| {
                    v["vault"][0]["key"] = json!({"$blank": "credential_key", "optional": true})
                }),
                "no optional",
            ),
        ] {
            let err = refused(&value);
            assert!(err.contains(expected), "{expected:?} not in {err:?}");
        }
    }

    #[test]
    fn deployment_created_at_is_every_package_s_ref_an_instant_in_utc_to_the_second() {
        assert_eq!(rfc3339_utc(1_795_874_531_000), "2026-11-28T14:02:11Z");
        assert_eq!(rfc3339_utc(1_795_874_531_999), "2026-11-28T14:02:11Z");
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        // Known to every kind: a config, an asset, a WF definition (SY.deploy's namespace).
        let mut capability = billing();
        capability["nodes"][1]["config"]["since"] = json!({"$ref": REF_DEPLOYMENT_CREATED_AT});
        capability["nodes"][2]["definition"]["description"] =
            json!({"$ref": REF_DEPLOYMENT_CREATED_AT});
        let parsed = parse_package_value(&capability).expect("billing");
        let door = parsed.package.door().expect("door").clone();
        let refs = BTreeMap::from([(
            REF_DEPLOYMENT_CREATED_AT.to_string(),
            json!("2026-11-28T14:02:11Z"),
        )]);
        let definition = resolve_workflow(
            &json!({"description": door.workflow.as_ref().expect("wf")["description"].clone(),
                    "keep": {"$ref": "input.number"}}),
            &json!({}),
            &refs,
        )
        .expect("resolved");
        assert_eq!(
            definition,
            json!({"description": "2026-11-28T14:02:11Z", "keep": {"$ref": "input.number"}})
        );
        let mut executive = json_of(PLAIN_ED);
        executive["founds"]["document"]["born_at"] = json!({"$ref": REF_DEPLOYMENT_CREATED_AT});
        assert!(parse_package_value(&executive).is_ok());
        // Another name in the deployment's namespace is none of a package's.
        executive["founds"]["document"]["born_at"] = json!({"$ref": "deployment.id"});
        assert!(refused(&executive).contains("deployment.id"));
        // The ED's conscious is known to a connection, as to a capability of one ED.
        let mut connection = json_of(EMAIL_IMAP);
        connection["nodes"][0]["config"]["io"]["dst_node"] = json!({"$ref": "grouping.conscious"});
        assert!(parse_package_value(&connection).is_ok());
    }
}
