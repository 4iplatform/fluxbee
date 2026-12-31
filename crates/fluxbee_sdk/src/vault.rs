use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::protocol::{
    Destination, Message, Meta, Routing, WebExposureKeySlot, MSG_TTL_EXCEEDED, MSG_UNREACHABLE,
    PRIMARY_HIVE_ID, SYSTEM_KIND, VAULT_BOOTSTRAP_ACTION, WEB_EXPOSURE_ID_PREFIX,
};
use crate::rpc::{PendingMatcher, RouteMatch, RouterDispatcher, RpcError, RpcRequestLabels};
use crate::NodeError;

pub const VAULT_REF_PREFIX: &str = "vault://";

pub const MSG_VAULT_PUT: &str = "VAULT_PUT";
pub const MSG_VAULT_PUT_RESPONSE: &str = "VAULT_PUT_RESPONSE";
pub const MSG_VAULT_GET: &str = "VAULT_GET";
pub const MSG_VAULT_GET_RESPONSE: &str = "VAULT_GET_RESPONSE";
pub const MSG_VAULT_GET_METADATA: &str = "VAULT_GET_METADATA";
pub const MSG_VAULT_GET_METADATA_RESPONSE: &str = "VAULT_GET_METADATA_RESPONSE";
pub const MSG_VAULT_LIST: &str = "VAULT_LIST";
pub const MSG_VAULT_LIST_RESPONSE: &str = "VAULT_LIST_RESPONSE";
pub const MSG_VAULT_DELETE: &str = "VAULT_DELETE";
pub const MSG_VAULT_DELETE_RESPONSE: &str = "VAULT_DELETE_RESPONSE";
pub const MSG_VAULT_ROTATE: &str = "VAULT_ROTATE";
pub const MSG_VAULT_ROTATE_RESPONSE: &str = "VAULT_ROTATE_RESPONSE";
pub const MSG_VAULT_ROLLBACK: &str = "VAULT_ROLLBACK";
pub const MSG_VAULT_ROLLBACK_RESPONSE: &str = "VAULT_ROLLBACK_RESPONSE";
/// Replace the nodes a secret is assigned to, without touching its value (docs/ilk-tenant-model-v1.md
/// §2.2). Administrative: SY.admin (which relays Fluxbee Cloud) and SY.architect.
pub const MSG_VAULT_ASSIGN: &str = "VAULT_ASSIGN";
pub const MSG_VAULT_ASSIGN_RESPONSE: &str = "VAULT_ASSIGN_RESPONSE";

/// Canonical resource types vault knows about. Drives the consumer-side
/// match in Model D' (`resolve_resource(ResourceType::Openai, ...)` → vault
/// returns the most recent secret with `metadata.resource_type == "openai"`).
///
/// Serialized as a plain lowercase `snake_case` string on the wire so the
/// JSON payload is consistent regardless of which language/SDK builds the
/// request. `Custom` covers providers not yet in the enum; promote to a
/// dedicated variant once stable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceType {
    Postgres,
    Mysql,
    Redis,
    Mongodb,
    Openai,
    Anthropic,
    Gemini,
    Mistral,
    Cohere,
    Perplexity,
    GoogleCalendar,
    Gmail,
    GoogleDrive,
    GoogleSheets,
    GoogleDocs,
    GoogleSlides,
    GoogleCloud,
    MicrosoftGraph,
    OutlookEmail,
    OutlookCalendar,
    Teams,
    Sharepoint,
    Slack,
    Discord,
    Hubspot,
    Salesforce,
    LinkedHelper,
    Github,
    Gitlab,
    Jira,
    Linear,
    Notion,
    Stripe,
    Twilio,
    Sendgrid,
    Smtp,
    Imap,
    Aws,
    Azure,
    S3,
    Webhook,
    BearerToken,
    ApiKey,
    OAuthBundle,
    /// String must already be normalized (`normalize_resource_type`).
    Custom(String),
}

impl ResourceType {
    pub fn as_str(&self) -> &str {
        match self {
            ResourceType::Postgres => "postgres",
            ResourceType::Mysql => "mysql",
            ResourceType::Redis => "redis",
            ResourceType::Mongodb => "mongodb",
            ResourceType::Openai => "openai",
            ResourceType::Anthropic => "anthropic",
            ResourceType::Gemini => "gemini",
            ResourceType::Mistral => "mistral",
            ResourceType::Cohere => "cohere",
            ResourceType::Perplexity => "perplexity",
            ResourceType::GoogleCalendar => "google_calendar",
            ResourceType::Gmail => "gmail",
            ResourceType::GoogleDrive => "google_drive",
            ResourceType::GoogleSheets => "google_sheets",
            ResourceType::GoogleDocs => "google_docs",
            ResourceType::GoogleSlides => "google_slides",
            ResourceType::GoogleCloud => "google_cloud",
            ResourceType::MicrosoftGraph => "microsoft_graph",
            ResourceType::OutlookEmail => "outlook_email",
            ResourceType::OutlookCalendar => "outlook_calendar",
            ResourceType::Teams => "teams",
            ResourceType::Sharepoint => "sharepoint",
            ResourceType::Slack => "slack",
            ResourceType::Discord => "discord",
            ResourceType::Hubspot => "hubspot",
            ResourceType::Salesforce => "salesforce",
            ResourceType::LinkedHelper => "linked_helper",
            ResourceType::Github => "github",
            ResourceType::Gitlab => "gitlab",
            ResourceType::Jira => "jira",
            ResourceType::Linear => "linear",
            ResourceType::Notion => "notion",
            ResourceType::Stripe => "stripe",
            ResourceType::Twilio => "twilio",
            ResourceType::Sendgrid => "sendgrid",
            ResourceType::Smtp => "smtp",
            ResourceType::Imap => "imap",
            ResourceType::Aws => "aws",
            ResourceType::Azure => "azure",
            ResourceType::S3 => "s3",
            ResourceType::Webhook => "webhook",
            ResourceType::BearerToken => "bearer_token",
            ResourceType::ApiKey => "api_key",
            ResourceType::OAuthBundle => "oauth_bundle",
            ResourceType::Custom(s) => s.as_str(),
        }
    }

    /// Parse from the wire string (already normalized). Unknown values
    /// become `Custom`. Use [`normalize_resource_type`] first if the input
    /// might not be canonical.
    pub fn from_wire(s: &str) -> Self {
        match s {
            "postgres" => Self::Postgres,
            "mysql" => Self::Mysql,
            "redis" => Self::Redis,
            "mongodb" => Self::Mongodb,
            "openai" => Self::Openai,
            "anthropic" => Self::Anthropic,
            "gemini" => Self::Gemini,
            "mistral" => Self::Mistral,
            "cohere" => Self::Cohere,
            "perplexity" => Self::Perplexity,
            "google_calendar" => Self::GoogleCalendar,
            "gmail" => Self::Gmail,
            "google_drive" => Self::GoogleDrive,
            "google_sheets" => Self::GoogleSheets,
            "google_docs" => Self::GoogleDocs,
            "google_slides" => Self::GoogleSlides,
            "google_cloud" => Self::GoogleCloud,
            "microsoft_graph" => Self::MicrosoftGraph,
            "outlook_email" => Self::OutlookEmail,
            "outlook_calendar" => Self::OutlookCalendar,
            "teams" => Self::Teams,
            "sharepoint" => Self::Sharepoint,
            "slack" => Self::Slack,
            "discord" => Self::Discord,
            "hubspot" => Self::Hubspot,
            "salesforce" => Self::Salesforce,
            "linked_helper" => Self::LinkedHelper,
            "github" => Self::Github,
            "gitlab" => Self::Gitlab,
            "jira" => Self::Jira,
            "linear" => Self::Linear,
            "notion" => Self::Notion,
            "stripe" => Self::Stripe,
            "twilio" => Self::Twilio,
            "sendgrid" => Self::Sendgrid,
            "smtp" => Self::Smtp,
            "imap" => Self::Imap,
            "aws" => Self::Aws,
            "azure" => Self::Azure,
            "s3" => Self::S3,
            "webhook" => Self::Webhook,
            "bearer_token" => Self::BearerToken,
            "api_key" => Self::ApiKey,
            "oauth_bundle" => Self::OAuthBundle,
            other => Self::Custom(other.to_string()),
        }
    }

    pub fn known_wire_values() -> &'static [&'static str] {
        &[
            "postgres",
            "mysql",
            "redis",
            "mongodb",
            "openai",
            "anthropic",
            "gemini",
            "mistral",
            "cohere",
            "perplexity",
            "google_calendar",
            "gmail",
            "google_drive",
            "google_sheets",
            "google_docs",
            "google_slides",
            "google_cloud",
            "microsoft_graph",
            "outlook_email",
            "outlook_calendar",
            "teams",
            "sharepoint",
            "slack",
            "discord",
            "hubspot",
            "salesforce",
            "linked_helper",
            "github",
            "gitlab",
            "jira",
            "linear",
            "notion",
            "stripe",
            "twilio",
            "sendgrid",
            "smtp",
            "imap",
            "aws",
            "azure",
            "s3",
            "webhook",
            "bearer_token",
            "api_key",
            "oauth_bundle",
        ]
    }
}

impl serde::Serialize for ResourceType {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        ser.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ResourceType {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let s = String::deserialize(de)?;
        Ok(ResourceType::from_wire(&s))
    }
}

/// Normalize a free-form resource type string into the canonical wire form.
/// Lowercase, replace runs of non-alphanumeric with single `_`, trim
/// leading/trailing `_`. Rejects empty / digits-only / over 64 chars.
///
/// Examples: `"OpenAI"` → `"openai"`, `"Google Calendar"` → `"google_calendar"`,
/// `"linked-helper"` → `"linked_helper"`.
pub fn normalize_resource_type(raw: &str) -> Result<String, String> {
    let lower = raw.trim().to_ascii_lowercase();
    let mut out = String::with_capacity(lower.len());
    let mut prev_underscore = true;
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        return Err(format!("resource_type '{raw}' normalized to empty string"));
    }
    if out.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "resource_type '{raw}' must contain at least one letter"
        ));
    }
    if out.len() > 64 {
        return Err(format!("resource_type '{out}' is too long (max 64 chars)"));
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultMetadata {
    pub tenant_id: String,
    /// Legacy field in the Phase J (pre-Model-D') schema. New consumers in
    /// Model D' should use `resource_type` + optional `ilk` instead and
    /// leave `owner_ilk` defaulted (empty string is acceptable on the wire
    /// during the transition; vault rewrites under Phase J' drop it).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner_ilk: String,
    /// Canonical resource type (e.g. "openai", "postgres"). Required in
    /// Model D' write paths; `None` only for legacy reads of older secrets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
    /// Owner ILK in Model D': a node, which reads it, or a person, whose secret it is (read by
    /// the nodes it is assigned to). With no owner and no assigned node the secret is its tenant's
    /// general secret: any node charged to the tenant reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ilk: Option<String>,
    /// The nodes (ILKs) the secret is assigned to, besides its owner (docs/ilk-tenant-model-v1.md
    /// §2.2). Each is charged to the secret's tenant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assigned_ilks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

/// `VAULT_ASSIGN`: replace the nodes a secret is assigned to (empty: none), in the tenant the
/// request names; the value and the owner stay.
///
/// With a `resource_type`, the request also reserves: a key that does not exist yet is made for
/// the nodes it names, of that type and with no value, until a put gives it one (a connection's
/// credential, assigned before Cloud gives it: docs/digital-executive-v1-cloud-asks.md §2.3). A key
/// that exists must be of that type (`RESOURCE_TYPE_MISMATCH`). Without one, a key that does not
/// exist answers `KEY_NOT_FOUND`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VaultAssignRequest {
    pub key: String,
    pub tenant_id: String,
    #[serde(default)]
    pub assigned_ilks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultPutRequest {
    pub key: String,
    pub value: Value,
    pub metadata: VaultMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultPutResponse {
    pub status: String,
    pub key: String,
    pub version: i64,
    #[serde(default)]
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultGetRequest {
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultGetMetadataRequest {
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultValueResponse {
    pub status: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<VaultMetadata>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<i64>,
    /// Whether the key holds a value: `false` for a key reserved for its node, which reads as no
    /// value (`value` absent) until a put gives it its first. Absent from an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_value: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

pub type VaultGetResponse = VaultValueResponse;
pub type VaultGetMetadataResponse = VaultValueResponse;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// Filter by resource type (canonical wire form, e.g. "openai"). New
    /// in Model D'; older vault servers ignore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
    /// Filter by owner ILK. Pass `Some("ilk:<uuid>")` to match secrets
    /// dedicated to that ILK; pass `Some("")` to match general secrets (no owner and no assigned
    /// node). `None` means "don't filter by owner".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ilk: Option<String>,
    /// Keep only the secrets assigned to this ILK.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_ilk: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultListRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<VaultFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultSecretSummary {
    pub key: String,
    pub metadata: VaultMetadata,
    /// 0 while the key is reserved, with no value; a put starts it at 1.
    pub version: i64,
    /// Whether the key holds a value: `false` for a key reserved for its node until a put gives it
    /// one (`VaultAssignRequest::resource_type`).
    pub has_value: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_accessed_at: Option<String>,
    pub access_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultListResponse {
    pub status: String,
    pub count: usize,
    #[serde(default)]
    pub secrets: Vec<VaultSecretSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultKeyRequest {
    pub key: String,
}

/// VAULT_DELETE and VAULT_ROLLBACK: the key and the tenant the caller acts for. Every write names
/// its tenant (a put through `metadata.tenant_id`): SY.vault refuses to touch a key that belongs to
/// another tenant and answers as if it did not exist, so one tenant can never delete, roll back or
/// rotate another's credential by naming it. Infrastructure keys live in the root tenant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultScopedKeyRequest {
    pub key: String,
    pub tenant_id: String,
}

/// VAULT_ROTATE: like [`VaultScopedKeyRequest`], with the new value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRotateRequest {
    pub key: String,
    pub tenant_id: String,
    pub value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultDeleteResponse {
    pub status: String,
    pub key: String,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRotateResponse {
    pub status: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRollbackResponse {
    pub status: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct VaultRetryPolicy {
    pub max_elapsed: Duration,
    pub initial_delay: Duration,
    pub max_delay: Duration,
    pub jitter_ratio: f64,
}

impl Default for VaultRetryPolicy {
    fn default() -> Self {
        Self {
            max_elapsed: Duration::from_secs(60),
            initial_delay: Duration::from_millis(250),
            max_delay: Duration::from_secs(5),
            jitter_ratio: 0.20,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("node error: {0}")]
    Node(#[from] NodeError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("vault action timed out action={action} trace_id={trace_id} target={target} timeout_ms={timeout_ms}")]
    ActionTimeout {
        action: String,
        trace_id: String,
        target: String,
        timeout_ms: u64,
    },
    /// The request never reached the vault: no route, no gateway, peer down.
    ///
    /// Distinct from [`VaultError::Service`] on purpose. Collapsing transport failures into
    /// `Service` told every consumer "the vault reached a verdict" when in fact nothing came
    /// back — and SY.edge, reading that, refused to retry a cert reload that a one-second WAN
    /// blip had interrupted, abandoning a legitimate rotation until the certificate expired.
    #[error("vault unreachable: reason={reason} original_dst={original_dst}")]
    Unreachable {
        reason: String,
        original_dst: String,
    },
    /// The request expired in the mesh before arriving. Also transport, also not a verdict.
    #[error("vault ttl exceeded: original_dst={original_dst} last_hop={last_hop}")]
    TtlExceeded {
        original_dst: String,
        last_hop: String,
    },
    #[error("vault returned error code={code} message={message}")]
    Service { code: String, message: String },
    #[error("invalid vault ref")]
    InvalidVaultRef,
    #[error("vault response missing value field for key={key}")]
    EmptyValue { key: String },
}

/// How many secrets one step of [`VaultClient::resolve_resource`] lists, newest first: the first
/// that holds a value is the one used, past the keys reserved with none yet.
const RESOLVE_LIST_LIMIT: u32 = 10;

/// How long a consumer waits for the vault's verdict at its boot before starting degraded, and one
/// that asks at each use and has no secret yet, as an agent at a turn's start
/// ([`VaultClient::resolve_resource_or_last`]). Generous on purpose: the cost of waiting is a slower
/// boot, while the cost of giving up too early is a node that stays broken until someone notices and
/// restarts it.
pub const VAULT_BOOT_WAIT: Duration = Duration::from_secs(60);
/// Gap between attempts while inside [`VAULT_BOOT_WAIT`].
pub const VAULT_BOOT_RETRY_INTERVAL: Duration = Duration::from_millis(750);

/// The secret a node runs with, kept for SY.vault's boot re-announcement (FINDINGS A-420): the
/// SHA-256 of the value [`VaultClient::resolve_resource`] answered, never the value.
///
/// SY.identity and SY.storage take a new postgres secret only by restarting, and at its own boot
/// SY.vault re-announces every secret it holds, changed or not ([`is_vault_bootstrap`]). With
/// this, that re-announcement restarts them only when the vault now answers another value
/// ([`VaultClient::still_resolves_to`]); a change restarts them as before. A patch: the
/// mechanism itself is to be reviewed (FINDINGS A-437).
#[derive(Clone, PartialEq, Eq)]
pub struct SecretInUse([u8; 32]);

impl SecretInUse {
    /// The secret in `value`, as the vault answered it.
    pub fn of(value: &Value) -> Self {
        Self(Sha256::digest(value.to_string().as_bytes()).into())
    }
}

/// Never the digest: it stands for a secret.
impl std::fmt::Debug for SecretInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretInUse(..)")
    }
}

/// Whether a `VAULT_SECRET_CHANGED` is SY.vault's boot re-announcement of a secret it already
/// held (`meta.action` [`VAULT_BOOTSTRAP_ACTION`]), not a change.
pub fn is_vault_bootstrap(meta: &Meta) -> bool {
    meta.action.as_deref() == Some(VAULT_BOOTSTRAP_ACTION)
}

/// The charset SY.vault accepts for a secret key: `[a-z0-9:_-]`, first char `[a-z0-9]`, 1..=256
/// bytes.
///
/// Lives here because the rule has TWO sides that ship in different cargo workspaces: SY.vault
/// enforces it, and every consumer that names a key in config (IO.slack's `slack.auth.key`, and
/// anything that follows the vault_ref family pattern) has to respect it. When only one side knew
/// the rule, the io.slack test fixtures modelled `slack/IO.slack@motherbee` — four illegal
/// characters — and stayed green forever because a unit test never calls the vault. Copying that
/// example into a real hive gets `INVALID_REQUEST: invalid key format`.
pub fn vault_key_is_valid(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 256 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b':' | b'_' | b'-'))
}

/// Vault key namespaces RESERVED for hive infrastructure — the Fluxbee Cloud provisioning relay
/// (SY.cloud `put_token` -> `vault_put`) must NEVER write one. These keys protect the mesh itself,
/// so letting a semi-trusted (or compromised) Cloud caller overwrite one is a DoS/takeover surface,
/// not the "store a provider token" operation put_token is for (io.cloud audit, MEDIUM):
/// - `edge_channel_secret:<ich>` — the shared-secret bearer guarding each externalized endpoint,
///   INCLUDING SY.cloud's own Cloud endpoint; overwriting it breaks/hijacks the very door the
///   request came through.
/// - `edge_tls` — the edge's TLS material.
/// - `ssh:<hive_id>` — held per-spoke SSH recovery keys until D32 removed that mode; nothing
///   writes it now, and it stays reserved so no Cloud caller takes the name.
/// - `edge_door_…` ([`crate::shared_door::DOOR_VAULT_KEY_PREFIX`]) — a shared door's two entries
///   (docs/edge-ingress-spec-v6.md §18.4): the unguessable part of its address and the token the
///   edge answers a provider's greeting with (Meta's `hub.challenge`); overwriting either breaks
///   or re-points that door.
/// - `acme_account:<16 hex>` — SY.admin's account at an ACME certificate authority, one per
///   directory URL (docs/acme-edge-certificates-v1.md §3); overwriting it swaps the account the
///   edge's certificate is ordered with.
/// - `web_exposure_key:<exposure uuid>:<slot>` ([`WEB_EXPOSURE_KEY_PREFIX`]) — the secret of an
///   exposure's enablement, which signs its links and sessions (docs/io-web-v2-stage-2-1.md §3.1).
///   Only SY.admin writes one: a key Cloud wrote first would hold its name (`KEY_TAKEN`), and
///   SY.admin could no longer enable the exposure.
/// - `ed_mailbox:<ED short id>` ([`ED_MAILBOX_KEY_PREFIX`]) — the password of an ED's system
///   mailbox (docs/ed-system-mailbox-v1.md §3), which SY.admin mints and writes at the ED's birth,
///   assigned to the mailbox's IO; and `ed_mailbox_service` ([`ED_MAILBOX_SERVICE_KEY`]), SY.admin's
///   own key to the mail server's service. A key Cloud wrote first would hold the name, and the ED
///   could not be born.
///
/// This is NOT a general vault ACL: only the Cloud-relay origin is bound, for writes and deletes
/// alike (enforced SERVER-SIDE in SY.admin's `enforce_cloud_relay_content`, mirrored in SY.cloud
/// for a clean early error). SY.* internals still write the edge keys normally. Lives here because both sides ship in different cargo
/// workspaces and must agree — same reason as [`vault_key_is_valid`].
pub const CLOUD_RESERVED_VAULT_KEY_PREFIXES: &[&str] = &[
    "edge_channel_secret:",
    "edge_tls",
    "ssh:",
    crate::shared_door::DOOR_VAULT_KEY_PREFIX,
    "acme_account",
    WEB_EXPOSURE_KEY_PREFIX,
    ED_MAILBOX_KEY_PREFIX,
    ED_MAILBOX_SERVICE_KEY,
];

/// The vault namespace of the EDs' system mailboxes' passwords (docs/ed-system-mailbox-v1.md §3):
/// one key per ED, `ed_mailbox:<the ED's short id>`, in the ED's tenant, resource type `imap`,
/// assigned to the ED's mailbox IO alone. SY.deploy names it at the order, SY.admin fills it at the
/// birth's first step; Cloud may never write one ([`CLOUD_RESERVED_VAULT_KEY_PREFIXES`]). It goes
/// with its mailbox when the ED is removed: SY.admin deletes it as the removal's last step, the
/// one secret of a tenant the hive deletes on its own, since the hive made it.
pub const ED_MAILBOX_KEY_PREFIX: &str = "ed_mailbox:";

/// SY.admin's own key to the service on the EDs' mail server (docs/ed-system-mailbox-v1.md §2), in
/// the root tenant: minted by SY.admin once, its SHA-256 registered on the mail server, never read
/// through the admin API.
pub const ED_MAILBOX_SERVICE_KEY: &str = "ed_mailbox_service";

/// The vault namespace of SY.web's session keys (docs/io-web-v2-stage-2-1.md §3.1): two keys per
/// exposure, one per slot, named by [`web_exposure_vault_key`]. At each enable SY.admin puts a new
/// secret of 32 random bytes in the slot the current enablement does not use, as `value {"secret":
/// <64 hex>}`, resource type [`WEB_SESSION_KEY_RESOURCE_TYPE`], in the root tenant and owned by
/// SY.web's system ILK, and keeps no copy; SY.web alone reads it. Cloud may never write one
/// ([`CLOUD_RESERVED_VAULT_KEY_PREFIXES`]).
pub const WEB_EXPOSURE_KEY_PREFIX: &str = "web_exposure_key:";

/// The resource type of a [`WEB_EXPOSURE_KEY_PREFIX`] key. io.web takes no key of another type.
pub const WEB_SESSION_KEY_RESOURCE_TYPE: &str = "web_session_key";

/// The vault key of one of an exposure's two key slots, `web_exposure_key:<uuid>:<a|b>`, from the
/// exposure's id (`exp:<uuid>`, [`WEB_EXPOSURE_ID_PREFIX`]). The uuid is written as the id writes
/// it, in the hyphenated lowercase form SY.admin mints; any other id gives `None`. SY.admin, which
/// writes the key, and io.web, which reads it, name it through this function, so they never name
/// two keys for one slot.
pub fn web_exposure_vault_key(exposure_id: &str, slot: WebExposureKeySlot) -> Option<String> {
    let uuid = exposure_id.strip_prefix(WEB_EXPOSURE_ID_PREFIX)?;
    let canonical = uuid::Uuid::parse_str(uuid).ok()?.hyphenated().to_string();
    (canonical == uuid).then(|| format!("{WEB_EXPOSURE_KEY_PREFIX}{uuid}:{}", slot.as_str()))
}

/// True when `key` falls in a hive-infrastructure namespace the Cloud relay may never write
/// ([`CLOUD_RESERVED_VAULT_KEY_PREFIXES`]). Prefix match (so `edge_tls` also covers `edge_tls:*`),
/// case- and whitespace-insensitive so a stray-cased variant cannot slip past the guard.
pub fn is_cloud_reserved_vault_key(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    CLOUD_RESERVED_VAULT_KEY_PREFIXES
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

/// What SY.vault answers of a secret, or of the request for it: asked again, it answers the same.
/// Any other code says that it could not do its job just then: `IDENTITY_UNAVAILABLE`, while
/// SY.identity's shared memory does not hold who asks, `STORAGE_ERROR`, one it may add.
const VAULT_VERDICTS: [&str; 5] = [
    "KEY_NOT_FOUND",
    "UNAUTHORIZED",
    "INVALID_REQUEST",
    "INVALID_VALUE",
    "REPLY_TOO_LARGE",
];

/// Whether a failed read says nothing of the secret: nothing came back, what came does not parse, or
/// SY.vault could not do its job (`VAULT_VERDICTS`). Who holds the secret keeps it, and asks again.
///
/// Keep this the single definition of that split: SY.edge's certificate, the lookups that wait for
/// the vault, the core's AI keys and an IO's credentials all depend on "no verdict" meaning the same
/// thing. An IO that took `IDENTITY_UNAVAILABLE` as a credential that is gone cut its mailbox at
/// every restart of the motherbee (FINDINGS A-465).
pub fn vault_gave_no_verdict(err: &VaultError) -> bool {
    match err {
        VaultError::Node(_)
        | VaultError::ActionTimeout { .. }
        | VaultError::Unreachable { .. }
        | VaultError::TtlExceeded { .. }
        | VaultError::Json(_) => true,
        VaultError::Service { code, .. } => !VAULT_VERDICTS.contains(&code.as_str()),
        VaultError::InvalidVaultRef | VaultError::EmptyValue { .. } => false,
    }
}

/// Identity of the caller of a vault L2 action.
///
/// Both fields are mandatory:
/// - `src_ilk`: caller's own ILK (`ilk:<uuid>`), resolved at boot from
///   identity SHM via `fluxbee_sdk::identity::wait_for_self_system_ilk_id`.
///   Vault uses it to look up the caller's `tenant_id` and `ilk_type` for
///   same-tenant/owner authorisation (vault spec D1, VA-D2/D4/D5).
/// - `src_l2_name`: caller's full L2 name (`SY.foo@motherbee`), used by vault
///   for the `SY.admin@*` / `SY.architect@*` override fast-path (VA-D3).
///
/// Callers that omit these will be rejected by vault for any tenant-scoped
/// auth path. The override fast-path only covers admin/architect.
#[derive(Debug, Clone, Copy)]
pub struct VaultCaller<'a> {
    pub src_ilk: &'a str,
    pub src_l2_name: &'a str,
}

impl<'a> VaultCaller<'a> {
    pub fn new(src_ilk: &'a str, src_l2_name: &'a str) -> Self {
        Self {
            src_ilk,
            src_l2_name,
        }
    }
}

fn ensure_ok(
    status: &str,
    error_code: Option<&str>,
    message: Option<&str>,
) -> Result<(), VaultError> {
    if status.eq_ignore_ascii_case("ok") {
        return Ok(());
    }
    Err(VaultError::Service {
        code: error_code.unwrap_or("VAULT_ERROR").to_string(),
        message: message
            .unwrap_or("vault returned non-ok status")
            .to_string(),
    })
}

/// The vault's verdict, read from the raw reply BEFORE it is parsed as a success. An error reply
/// carries only `status` / `error_code` / `message`, so parsing it first as a value or list
/// response failed on the missing `key` / `count` and turned KEY_NOT_FOUND (or FORBIDDEN) into a
/// JSON error — callers matching on the code never saw it.
fn ensure_raw_ok(raw: &Value) -> Result<(), VaultError> {
    let field = |name: &str| raw.get(name).and_then(Value::as_str);
    ensure_ok(
        field("status").unwrap_or_default(),
        field("error_code"),
        field("message"),
    )
}

/// Owned variant of [`VaultCaller`]. The dispatcher-backed [`VaultClient`]
/// stores it so callers don't need to keep the original `&str` slices alive
/// for the lifetime of the client.
#[derive(Debug, Clone)]
pub struct VaultCallerOwned {
    pub src_ilk: String,
    pub src_l2_name: String,
}

impl VaultCallerOwned {
    pub fn new(src_ilk: impl Into<String>, src_l2_name: impl Into<String>) -> Self {
        Self {
            src_ilk: src_ilk.into(),
            src_l2_name: src_l2_name.into(),
        }
    }

    fn as_borrowed(&self) -> VaultCaller<'_> {
        VaultCaller {
            src_ilk: &self.src_ilk,
            src_l2_name: &self.src_l2_name,
        }
    }
}

impl<'a> From<VaultCaller<'a>> for VaultCallerOwned {
    fn from(value: VaultCaller<'a>) -> Self {
        Self {
            src_ilk: value.src_ilk.to_string(),
            src_l2_name: value.src_l2_name.to_string(),
        }
    }
}

/// Typed Vault client built over the shared [`RouterDispatcher`]. Replaces
/// the legacy free `resolve_resource(&NodeSender, &mut NodeReceiver, …)` path
/// — same wire shape (same `meta.src_ilk`, same `routing.src_l2_name`, same
/// `MSG_VAULT_*` action codes), but the response is awaited through the
/// dispatcher's `send_with_matcher`, so concurrent vault calls multiplex by
/// `trace_id` and unrelated SYSTEM traffic doesn't satisfy our waiter.
///
/// `SY.vault` sees zero behavior change.
#[derive(Clone)]
pub struct VaultClient {
    dispatcher: Arc<RouterDispatcher>,
    hive_id: String,
    caller: VaultCallerOwned,
    /// The last secret the vault gave [`Self::resolve_resource_or_last`], by resource type and tenant:
    /// in memory alone, one for the client and its clones.
    last_given: Arc<Mutex<HashMap<(String, String), Value>>>,
}

/// Never `last_given`: it holds secrets.
impl std::fmt::Debug for VaultClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultClient")
            .field("hive_id", &self.hive_id)
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}

impl VaultClient {
    pub fn new(
        dispatcher: Arc<RouterDispatcher>,
        hive_id: impl Into<String>,
        caller: VaultCallerOwned,
    ) -> Self {
        Self {
            dispatcher,
            hive_id: hive_id.into(),
            caller,
            last_given: Arc::default(),
        }
    }

    /// Client for THE vault: `SY.vault@<primary hive>`. SY.vault runs only on the motherbee, so
    /// a node on a worker/ingress/egress must not derive the target from its own hive (there is
    /// no `SY.vault@worker1`; every lookup would go UNREACHABLE).
    pub fn for_primary(dispatcher: Arc<RouterDispatcher>, caller: VaultCallerOwned) -> Self {
        Self::new(dispatcher, PRIMARY_HIVE_ID, caller)
    }

    pub fn caller(&self) -> VaultCaller<'_> {
        self.caller.as_borrowed()
    }

    pub fn hive_id(&self) -> &str {
        &self.hive_id
    }

    /// The canonical router dispatcher this client rides on. Exposed so in-mesh tools
    /// (e.g. the AI publish action) can send an `ADMIN_COMMAND` to `SY.admin` over the
    /// same socket without the node threading a second dispatcher handle.
    pub fn dispatcher(&self) -> &std::sync::Arc<RouterDispatcher> {
        &self.dispatcher
    }

    /// Vault target node for this client's hive: `SY.vault@<hive>`.
    fn vault_target(&self) -> String {
        format!("SY.vault@{}", self.hive_id)
    }

    /// Build the on-wire message for an individual vault action. Preserves
    /// the exact shape used by the legacy `send_action_once` so SY.vault
    /// authorization (`src_ilk`, `src_l2_name`, `target`) is unchanged.
    fn build_vault_message(&self, target: &str, action: &str, payload: Value) -> Message {
        Message {
            routing: Routing {
                // dispatcher will substitute its own UUID if this is empty;
                // we leave it blank to let the dispatcher own connection
                // identity.
                src: String::new(),
                src_l2_name: Some(self.caller.src_l2_name.clone()),
                dst: Destination::Unicast(target.to_string()),
                ttl: 16,
                // dispatcher generates the trace_id when empty.
                trace_id: String::new(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(action.to_string()),
                src_ilk: Some(self.caller.src_ilk.clone()),
                target: Some(target.to_string()),
                ..Meta::default()
            },
            payload,
        }
    }

    fn vault_matcher(response_msg: &str) -> PendingMatcher {
        PendingMatcher::new(
            vec![RouteMatch::exact(SYSTEM_KIND, response_msg)],
            vec![
                RouteMatch::exact(SYSTEM_KIND, MSG_UNREACHABLE),
                RouteMatch::exact(SYSTEM_KIND, MSG_TTL_EXCEEDED),
            ],
            // Unrelated SYSTEM messages with a colliding trace are flagged
            // as malformed responses (same posture as send_system_rpc).
            vec![RouteMatch::any_msg_type(SYSTEM_KIND)],
        )
    }

    async fn send_vault_action(
        &self,
        action: &str,
        response_msg: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<Value, VaultError> {
        let target = self.vault_target();
        let outgoing = self.build_vault_message(&target, action, payload);
        let matcher = Self::vault_matcher(response_msg);
        let labels = RpcRequestLabels::new(&target, action, response_msg);
        let response = self
            .dispatcher
            .send_with_matcher(outgoing, matcher, labels, timeout)
            .await
            .map_err(map_rpc_error)?;
        Ok(response.payload)
    }

    /// Typed `VAULT_GET` over the shared dispatcher.
    pub async fn get(&self, key: &str, timeout: Duration) -> Result<VaultGetResponse, VaultError> {
        let payload = json!(VaultGetRequest {
            key: key.to_string()
        });
        let raw = self
            .send_vault_action(MSG_VAULT_GET, MSG_VAULT_GET_RESPONSE, payload, timeout)
            .await?;
        ensure_raw_ok(&raw)?;
        let parsed: VaultGetResponse = serde_json::from_value(raw)?;
        Ok(parsed)
    }

    /// Typed `VAULT_LIST` over the shared dispatcher.
    pub async fn list(
        &self,
        filter: Option<VaultFilter>,
        timeout: Duration,
    ) -> Result<VaultListResponse, VaultError> {
        let payload = json!(VaultListRequest { filter });
        let raw = self
            .send_vault_action(MSG_VAULT_LIST, MSG_VAULT_LIST_RESPONSE, payload, timeout)
            .await?;
        ensure_raw_ok(&raw)?;
        let parsed: VaultListResponse = serde_json::from_value(raw)?;
        Ok(parsed)
    }

    /// [`Self::resolve_resource`], but waiting out a vault that is not up YET.
    ///
    /// Boot-time consumers (SY.storage, SY.identity) need a secret before they can serve
    /// anything, and on a `.deb` upgrade systemd restarts the whole hive at once — so losing the
    /// race against `sy-vault` is normal, not exceptional. The push-based rescue those consumers
    /// already have (react to a later `VAULT_SECRET_CHANGED`) does not cover it: the vault's
    /// bootstrap announcements are a ONE-SHOT event, and a consumer that was not yet listening
    /// never gets a second one. It then sits degraded until a human restarts it — which is
    /// exactly how a hive's admin plane stayed down behind `STORAGE_NOT_READY`.
    ///
    /// So: PULL until the vault actually answers, and only then let the caller judge the answer.
    ///
    /// Asks again only without a verdict ([`vault_gave_no_verdict`]). A vault that reached one —
    /// "no such secret", "denied", an unusable payload — will reach the same one on the next
    /// attempt, and spinning on it would only delay an honest degraded start.
    pub async fn resolve_resource_awaiting_vault(
        &self,
        resource: ResourceType,
        my_tenant: &str,
        timeout: Duration,
        budget: Duration,
        who: &str,
    ) -> Result<Option<Value>, VaultError> {
        let started_at = Instant::now();
        loop {
            let attempt = self
                .resolve_resource(resource.clone(), my_tenant, timeout)
                .await;
            let err = match attempt {
                Err(err) if vault_gave_no_verdict(&err) => err,
                other => return other,
            };
            let waited = started_at.elapsed();
            if waited >= budget {
                tracing::warn!(
                    who = %who,
                    waited_secs = waited.as_secs(),
                    error = %err,
                    "the vault gave no verdict in the time there is to wait; giving up"
                );
                return Err(err);
            }
            tracing::warn!(
                who = %who,
                waited_secs = waited.as_secs(),
                budget_secs = budget.as_secs(),
                error = %err,
                "the vault gives no verdict yet; asking again"
            );
            tokio::time::sleep(VAULT_BOOT_RETRY_INTERVAL).await;
        }
    }

    /// [`Self::resolve_resource`] for a node that asks for its secret at each use, as an agent for its
    /// AI key at each turn.
    ///
    /// The vault's word is always taken: a secret takes the last one's place, and none, or a refusal,
    /// forgets it. While the vault gives no verdict ([`vault_gave_no_verdict`]), as with the motherbee
    /// down, the node goes on with the last one it gave, as an IO does with its password (FINDINGS
    /// A-466). With none yet, as after the node's own start, the vault is asked again for up to `wait`.
    pub async fn resolve_resource_or_last(
        &self,
        resource: ResourceType,
        my_tenant: &str,
        timeout: Duration,
        wait: Duration,
        who: &str,
    ) -> Result<Option<Value>, VaultError> {
        let of = (resource.as_str().to_string(), my_tenant.to_string());
        let last_given = || {
            self.last_given
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let last = last_given().get(&of).cloned();
        let word = match last {
            None => {
                self.resolve_resource_awaiting_vault(resource, my_tenant, timeout, wait, who)
                    .await
            }
            Some(last) => match self.resolve_resource(resource, my_tenant, timeout).await {
                Err(err) if vault_gave_no_verdict(&err) => {
                    tracing::warn!(
                        who = %who,
                        resource_type = %of.0,
                        error = %err,
                        "the vault gives no verdict: going on with the last secret it gave"
                    );
                    return Ok(Some(last));
                }
                word => word,
            },
        };
        match &word {
            Ok(Some(value)) => {
                last_given().insert(of, value.clone());
            }
            Err(err) if vault_gave_no_verdict(err) => {}
            Ok(None) | Err(_) => {
                last_given().remove(&of);
            }
        }
        word
    }

    /// The secret of `resource` this node uses (docs/ilk-tenant-model-v1.md §2.2): one it owns, else
    /// one assigned to it, else its tenant's general secret. Never another tenant's: the genesis
    /// tenant's general secrets are the core's, read by the core with the genesis tenant as theirs.
    pub async fn resolve_resource(
        &self,
        resource: ResourceType,
        my_tenant: &str,
        timeout: Duration,
    ) -> Result<Option<Value>, VaultError> {
        let resource_str = resource.as_str().to_string();

        if !self.caller.src_ilk.is_empty() {
            let me = self.caller.src_ilk.clone();
            for (owner, assigned) in [(Some(me.clone()), None), (None, Some(me))] {
                if let Some(value) = self
                    .list_then_get_first(&resource_str, my_tenant, owner, assigned, timeout)
                    .await?
                {
                    return Ok(Some(value));
                }
            }
        }

        self.list_then_get_first(&resource_str, my_tenant, Some(String::new()), None, timeout)
            .await
    }

    /// Whether `resource` still resolves, for this node, to the secret it runs with: one
    /// [`Self::resolve_resource`], without waiting for the vault, since the vault that just
    /// re-announced it is up (FINDINGS A-420). `Ok(false)` when the vault answers another value
    /// or none; the caller restarts on that and on an error alike, as for a change.
    pub async fn still_resolves_to(
        &self,
        resource: ResourceType,
        my_tenant: &str,
        in_use: &SecretInUse,
        timeout: Duration,
    ) -> Result<bool, VaultError> {
        let value = self.resolve_resource(resource, my_tenant, timeout).await?;
        Ok(value.is_some_and(|value| SecretInUse::of(&value) == *in_use))
    }

    /// The value of the newest secret the filter matches that holds one. A key reserved for this
    /// node with no value yet (`has_value: false`, FINDINGS A-424) is passed over with a WARN, so
    /// the node goes on to its next source, its tenant's general key, rather than failing; and it
    /// comes back to its own key once a put gives it its value, since the put's notice names it
    /// (`VaultSecretChangedPayload::matches_interest`).
    async fn list_then_get_first(
        &self,
        resource_type: &str,
        tenant_id: &str,
        ilk_filter: Option<String>,
        assigned_filter: Option<String>,
        timeout: Duration,
    ) -> Result<Option<Value>, VaultError> {
        let filter = VaultFilter {
            prefix: None,
            tenant_id: Some(tenant_id.to_string()),
            resource_type: Some(resource_type.to_string()),
            ilk: ilk_filter,
            assigned_ilk: assigned_filter,
            tags: Vec::new(),
            limit: Some(RESOLVE_LIST_LIMIT),
        };
        let list = self.list(Some(filter), timeout).await?;
        for summary in list.secrets {
            if !summary.has_value {
                tracing::warn!(
                    key = %summary.key,
                    resource_type,
                    "the secret this node would read has no value yet (reserved for it): going on to the next source"
                );
                continue;
            }
            let response = self.get(&summary.key, timeout).await?;
            return Ok(response.value);
        }
        Ok(None)
    }
}

/// Bridge `RpcError` → `VaultError`. Vault callers care about three things:
/// transport disconnect, action timeout, and everything else (`Service`).
fn map_rpc_error(err: RpcError) -> VaultError {
    match err {
        RpcError::Node(node) => VaultError::Node(node),
        RpcError::Disconnected => VaultError::Node(NodeError::Disconnected),
        RpcError::Timeout {
            trace_id,
            target,
            request_msg,
            timeout_ms,
            ..
        } => VaultError::ActionTimeout {
            action: request_msg,
            trace_id,
            target,
            timeout_ms,
        },
        RpcError::Unreachable {
            reason,
            original_dst,
        } => VaultError::Unreachable {
            reason,
            original_dst,
        },
        RpcError::TtlExceeded {
            original_dst,
            last_hop,
        } => VaultError::TtlExceeded {
            original_dst,
            last_hop,
        },
        other => VaultError::Service {
            code: "VAULT_RPC_ERROR".to_string(),
            message: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FINDINGS A-420: the digest tells one secret from another, and never shows itself.
    #[test]
    fn a_secret_in_use_tells_values_apart_and_never_prints_itself() {
        let one = json!({"postgres_url": "postgresql://fluxbee@db-one:5432"});
        assert_eq!(SecretInUse::of(&one), SecretInUse::of(&one.clone()));
        assert_ne!(
            SecretInUse::of(&one),
            SecretInUse::of(&json!({"postgres_url": "postgresql://fluxbee@db-two:5432"}))
        );
        assert_ne!(
            SecretInUse::of(&one),
            SecretInUse::of(&json!("postgresql://fluxbee@db-one:5432"))
        );
        assert_eq!(format!("{:?}", SecretInUse::of(&one)), "SecretInUse(..)");
    }

    /// FINDINGS A-420: only SY.vault's boot mark makes a notice a re-announcement; a change has no
    /// action, or another one.
    #[test]
    fn only_the_vault_s_boot_mark_is_a_re_announcement() {
        let mut meta = Meta::default();
        assert!(!is_vault_bootstrap(&meta));
        meta.action = Some("put".to_string());
        assert!(!is_vault_bootstrap(&meta));
        meta.action = Some(VAULT_BOOTSTRAP_ACTION.to_string());
        assert!(is_vault_bootstrap(&meta));
    }

    #[test]
    fn cloud_reserved_vault_keys_are_blocked_but_provider_tokens_pass() {
        // The concrete exploit surface: an endpoint's own bearer, edge TLS, and spoke recovery keys.
        for reserved in [
            "edge_channel_secret:ich:14b66389-d425-531c-a140-a591d25e8f39",
            "edge_tls",
            "edge_tls:motherbee",
            "ssh:motherbee",
            "edge_door_token:slack:ingress1",
            "edge_door_key:slack:ingress1",
            "acme_account:3f2a9c0d1b4e5f67", // SY.admin's ACME account, one per directory URL
            "  EDGE_CHANNEL_SECRET:ich:abc  ", // stray case/whitespace must not slip past
            " ACME_ACCOUNT:3f2a9c0d1b4e5f67",
        ] {
            assert!(
                is_cloud_reserved_vault_key(reserved),
                "expected {reserved:?} to be reserved"
            );
        }
        // Legitimate provider tokens the Cloud relay is MEANT to store must still pass.
        for ok in [
            "slack:auth:bot",
            "openai",
            "bearer_token",
            "acme:stripe:key", // a tenant named acme, not the ACME account namespace
            "sshkey_for_tenant", // does not start with the reserved `ssh:` namespace
        ] {
            assert!(
                !is_cloud_reserved_vault_key(ok),
                "expected {ok:?} to be allowed"
            );
        }
    }

    /// SY.web's session keys (docs/io-web-v2-stage-2-1.md §5.6): Cloud's `put_token`, and its
    /// `assign_token` and `delete_token`, may not touch one. SY.cloud refuses them through this
    /// check, and SY.admin again (`enforce_cloud_relay_content`).
    #[test]
    fn web_exposure_keys_are_reserved() {
        for reserved in [
            "web_exposure_key:x", // the gate's put_token (§8)
            "web_exposure_key:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b:a",
            "web_exposure_key:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b:b",
            " WEB_EXPOSURE_KEY:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b:a ",
        ] {
            assert!(
                is_cloud_reserved_vault_key(reserved),
                "expected {reserved:?} to be reserved"
            );
        }
        for ok in [
            "web_exposure_keys",  // not the namespace, which ends with its colon
            "web_session_key",    // the resource type's name, not a key of the namespace
            "webhook:shop:token", // a provider token
        ] {
            assert!(
                !is_cloud_reserved_vault_key(ok),
                "expected {ok:?} to be allowed"
            );
        }
    }

    /// One exposure's two slots are two keys of the reserved namespace, named only from the id
    /// SY.admin mints, so SY.admin and io.web never name different keys for one slot.
    #[test]
    fn web_exposure_vault_key_names_each_slot_of_a_minted_id() {
        let id = "exp:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";
        let a = web_exposure_vault_key(id, WebExposureKeySlot::A).expect("a key");
        let b = web_exposure_vault_key(id, WebExposureKeySlot::B).expect("b key");
        assert_eq!(a, "web_exposure_key:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b:a");
        assert_eq!(b, "web_exposure_key:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b:b");
        for key in [&a, &b] {
            assert!(vault_key_is_valid(key), "{key}");
            assert!(is_cloud_reserved_vault_key(key), "{key}");
        }
        assert_eq!(WEB_SESSION_KEY_RESOURCE_TYPE, "web_session_key");
        for other in [
            "exp:6F1C2A3B-4D5E-4F60-8A7B-9C0D1E2F3A4B", // not folded
            "exp:6f1c2a3b4d5e4f608a7b9c0d1e2f3a4b",     // the link's form, not the id's
            "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b",
            "enb:6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b",
            "exp:{6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b}",
            "exp:shop",
            "exp:",
        ] {
            assert_eq!(
                web_exposure_vault_key(other, WebExposureKeySlot::A),
                None,
                "{other}"
            );
        }
    }

    #[test]
    fn resource_type_known_values_round_trip_as_wire_strings() {
        let cases = [
            (ResourceType::Openai, "openai"),
            (ResourceType::GoogleCalendar, "google_calendar"),
            (ResourceType::GoogleSheets, "google_sheets"),
            (ResourceType::MicrosoftGraph, "microsoft_graph"),
            (ResourceType::OutlookCalendar, "outlook_calendar"),
            (ResourceType::LinkedHelper, "linked_helper"),
            (ResourceType::BearerToken, "bearer_token"),
            (ResourceType::OAuthBundle, "oauth_bundle"),
        ];
        for (resource, wire) in cases {
            assert_eq!(resource.as_str(), wire);
            assert_eq!(ResourceType::from_wire(wire), resource);
            assert_eq!(
                serde_json::to_string(&resource).unwrap(),
                format!("\"{wire}\"")
            );
            assert_eq!(
                serde_json::from_str::<ResourceType>(&format!("\"{wire}\"")).unwrap(),
                resource
            );
        }
    }

    #[test]
    fn resource_type_custom_preserves_normalized_unknown_values() {
        let resource = ResourceType::from_wire("new_provider");
        assert_eq!(resource, ResourceType::Custom("new_provider".to_string()));
        assert_eq!(
            serde_json::to_string(&resource).unwrap(),
            "\"new_provider\""
        );
    }

    #[test]
    fn normalize_resource_type_accepts_common_display_names() {
        let cases = [
            ("OpenAI", "openai"),
            ("Google Calendar", "google_calendar"),
            ("Linked-Helper", "linked_helper"),
            ("Bearer Token", "bearer_token"),
            ("OAuth Bundle", "oauth_bundle"),
            ("Microsoft Graph", "microsoft_graph"),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalize_resource_type(raw).unwrap(), expected);
        }
    }

    fn vault_test_profile() -> crate::rpc::OperationalRouteProfile {
        // Minimal: a single command channel, no pre-pending rules.
        // Vault responses must flow through the pending-matcher path; any
        // pre-pending rule covering SYSTEM_KIND would intercept them before
        // the matcher gets a chance.
        crate::rpc::OperationalRouteProfile::builder()
            .command_channel("system")
            .post_pending_rule(
                RouteMatch::any_msg_type(SYSTEM_KIND),
                crate::rpc::RouteTarget::Command("system"),
            )
            .build()
            .expect("profile builds")
    }

    fn caller() -> VaultCallerOwned {
        VaultCallerOwned::new("ilk:1111-test", "SY.test@motherbee")
    }

    fn ok_get_response(trace_id: &str, key: &str, value: Value) -> Message {
        Message {
            routing: Routing {
                src: "vault-uuid".to_string(),
                src_l2_name: Some("SY.vault@motherbee".to_string()),
                dst: Destination::Unicast("SY.test@motherbee".to_string()),
                ttl: 16,
                trace_id: trace_id.to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_VAULT_GET_RESPONSE.to_string()),
                ..Meta::default()
            },
            payload: json!({
                "status": "ok",
                "key": key,
                "value": value,
            }),
        }
    }

    #[tokio::test]
    async fn vault_client_preserves_src_ilk_and_src_l2_name_on_the_wire() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        let client = VaultClient::new(dispatcher.clone(), "motherbee".to_string(), caller());

        // Spawn a get; we don't care about the response for this test, only
        // about what shows up on the wire.
        let _bg = tokio::spawn({
            let client = client.clone();
            async move { client.get("kv/openai", Duration::from_millis(100)).await }
        });

        let outgoing = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("vault request reaches the wire");
        assert_eq!(outgoing.meta.msg.as_deref(), Some(MSG_VAULT_GET));
        assert_eq!(outgoing.meta.msg_type, SYSTEM_KIND);
        assert_eq!(outgoing.meta.src_ilk.as_deref(), Some("ilk:1111-test"));
        assert_eq!(
            outgoing.routing.src_l2_name.as_deref(),
            Some("SY.test@motherbee")
        );
        assert_eq!(outgoing.meta.target.as_deref(), Some("SY.vault@motherbee"));
        assert!(!outgoing.routing.trace_id.is_empty());
    }

    #[tokio::test]
    async fn vault_client_multiplexes_concurrent_calls_by_trace_id() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        let client = VaultClient::new(dispatcher.clone(), "motherbee".to_string(), caller());

        let a = tokio::spawn({
            let client = client.clone();
            async move { client.get("kv/a", Duration::from_secs(2)).await }
        });
        let b = tokio::spawn({
            let client = client.clone();
            async move { client.get("kv/b", Duration::from_secs(2)).await }
        });

        let out_a = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("first request hits the wire");
        let out_b = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("second request hits the wire");
        assert_ne!(
            out_a.routing.trace_id, out_b.routing.trace_id,
            "concurrent vault calls must get distinct trace_ids"
        );

        // Reply in reverse order — multiplexing must still route each reply
        // to the correct waiter.
        harness
            .inject(ok_get_response(
                &out_b.routing.trace_id,
                "kv/b",
                json!("secret_b"),
            ))
            .await
            .expect("inject b");
        harness
            .inject(ok_get_response(
                &out_a.routing.trace_id,
                "kv/a",
                json!("secret_a"),
            ))
            .await
            .expect("inject a");

        let response_a = a.await.expect("task a").expect("get a");
        let response_b = b.await.expect("task b").expect("get b");
        assert_eq!(response_a.value, Some(json!("secret_a")));
        assert_eq!(response_b.value, Some(json!("secret_b")));
    }

    /// A key reserved for this node with no value yet is passed over (FINDINGS A-424): the node
    /// goes on to its tenant's general key, and never reads the reserved one.
    #[tokio::test]
    async fn a_reserved_key_is_passed_over_for_the_next_source() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        let client = VaultClient::new(dispatcher.clone(), "motherbee".to_string(), caller());
        let resolving = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .resolve_resource(ResourceType::Openai, "tnt:a", Duration::from_secs(2))
                    .await
            }
        });
        let answer = |request: &Message, msg: &str, payload: Value| Message {
            routing: Routing {
                src: "vault-uuid".to_string(),
                src_l2_name: Some("SY.vault@motherbee".to_string()),
                dst: Destination::Unicast("SY.test@motherbee".to_string()),
                ttl: 16,
                trace_id: request.routing.trace_id.clone(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload,
        };
        let summary = |key: &str, has_value: bool| {
            json!({"key": key, "version": if has_value { 1 } else { 0 }, "has_value": has_value,
                   "access_count": 0,
                   "metadata": {"tenant_id": "tnt:a", "resource_type": "openai"}})
        };
        // Owned: none. Assigned: one reserved, with no value. General: one with a value.
        for secrets in [
            json!([]),
            json!([summary("openai:a:reserved", false)]),
            json!([summary("openai:a:general", true)]),
        ] {
            let list = harness
                .next_outgoing_within(Duration::from_secs(2))
                .await
                .expect("a listing");
            assert_eq!(list.meta.msg.as_deref(), Some(MSG_VAULT_LIST));
            let count = secrets.as_array().map(Vec::len).unwrap_or_default();
            harness
                .inject(answer(
                    &list,
                    MSG_VAULT_LIST_RESPONSE,
                    json!({"status": "ok", "count": count, "secrets": secrets}),
                ))
                .await
                .expect("inject the listing");
        }
        let get = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("a read");
        assert_eq!(get.meta.msg.as_deref(), Some(MSG_VAULT_GET));
        assert_eq!(get.payload["key"], json!("openai:a:general"));
        harness
            .inject(answer(
                &get,
                MSG_VAULT_GET_RESPONSE,
                json!({"status": "ok", "key": "openai:a:general", "has_value": true,
                       "value": {"api_key": "general"}}),
            ))
            .await
            .expect("inject the read");
        let value = resolving.await.expect("the task").expect("resolved");
        assert_eq!(value, Some(json!({"api_key": "general"})));
    }

    /// FINDINGS A-466: a node that asks at each use goes on with the last secret while the vault gives
    /// no verdict, and only then: the vault's word that there is none forgets it.
    #[tokio::test]
    async fn the_last_secret_goes_on_only_while_the_vault_gives_no_verdict() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        // No ILK of its own: only its tenant's general secret is listed.
        let client = VaultClient::new(
            dispatcher,
            "motherbee",
            VaultCallerOwned::new("", "SY.test@motherbee"),
        );
        let gone = (
            MSG_UNREACHABLE,
            json!({"reason": "NODE_NOT_FOUND", "original_dst": "SY.vault@motherbee"}),
        );
        let cannot_say = (
            MSG_VAULT_LIST_RESPONSE,
            json!({"status": "error", "error_code": "IDENTITY_UNAVAILABLE", "message": "not held"}),
        );
        let listed = |secrets: Value| {
            let count = secrets.as_array().map(Vec::len).unwrap_or_default();
            (
                MSG_VAULT_LIST_RESPONSE,
                json!({"status": "ok", "count": count, "secrets": secrets}),
            )
        };
        let one = listed(
            json!([{"key": "openai:a:general", "version": 1, "has_value": true, "access_count": 0,
                    "metadata": {"tenant_id": "tnt:a", "resource_type": "openai"}}]),
        );
        let given = |value: &str| {
            (
                MSG_VAULT_GET_RESPONSE,
                json!({"status": "ok", "key": "openai:a:general", "value": value}),
            )
        };
        for (what, answers, want) in [
            ("none given yet", vec![gone.clone()], None),
            ("given", vec![one.clone(), given("first")], Some("first")),
            ("the vault is down", vec![gone.clone()], Some("first")),
            ("it cannot say", vec![cannot_say], Some("first")),
            ("another given", vec![one, given("second")], Some("second")),
            ("down again", vec![gone.clone()], Some("second")),
            ("it says there is none", vec![listed(json!([]))], None),
            ("down after that", vec![gone], None),
        ] {
            let vault = async {
                for (msg, payload) in answers {
                    let request = harness
                        .next_outgoing_within(Duration::from_secs(2))
                        .await
                        .expect(what);
                    let mut answer = ok_get_response(&request.routing.trace_id, "", Value::Null);
                    answer.meta.msg = Some(msg.to_string());
                    answer.payload = payload;
                    harness.inject(answer).await.expect(what);
                }
            };
            let asked = client.resolve_resource_or_last(
                ResourceType::Openai,
                "tnt:a",
                Duration::from_secs(2),
                Duration::ZERO,
                "SY.test@motherbee",
            );
            let (word, ()) = tokio::join!(asked, vault);
            assert_eq!(
                word.ok().flatten(),
                want.map(|value| json!(value)),
                "{what}"
            );
        }
        assert!(!format!("{client:?}").contains("second"));
    }

    #[tokio::test]
    async fn vault_client_wrong_msg_for_same_trace_id_is_classified_invalid_response() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        let client = VaultClient::new(dispatcher.clone(), "motherbee".to_string(), caller());

        let call = tokio::spawn({
            let client = client.clone();
            async move { client.get("kv/x", Duration::from_millis(500)).await }
        });

        let outgoing = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("request hits the wire");
        let trace_id = outgoing.routing.trace_id.clone();

        // Inject a different SYSTEM message reusing the same trace_id. The
        // vault matcher classifies it as `invalid_response` (it shares
        // SYSTEM_KIND but is not MSG_VAULT_GET_RESPONSE / UNREACHABLE /
        // TTL_EXCEEDED), which surfaces as VaultError::Service through our
        // RpcError → VaultError bridge. The key property is that the call
        // does NOT silently treat the noise as a vault payload.
        let bogus = Message {
            routing: Routing {
                src: "noise-uuid".to_string(),
                src_l2_name: Some("SY.noise@motherbee".to_string()),
                dst: Destination::Unicast("SY.test@motherbee".to_string()),
                ttl: 16,
                trace_id: trace_id.clone(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some("UNRELATED_SYSTEM_MESSAGE".to_string()),
                ..Meta::default()
            },
            payload: json!({"junk": true}),
        };
        harness.inject(bogus).await.expect("inject noise");

        let result = call.await.expect("task").err();
        match result {
            Some(VaultError::Service { code, .. }) => {
                assert_eq!(code, "VAULT_RPC_ERROR");
            }
            other => panic!("expected VaultError::Service{{VAULT_RPC_ERROR}}, got {other:?}"),
        }
    }

    /// SY.vault's real error reply (`error_payload` in sy_vault.rs): status, error_code, message —
    /// no key, no count. Seen live on 2026-09-30 as "json error: missing field `key`", which hid
    /// KEY_NOT_FOUND from io-slack / io-wapp.
    #[tokio::test]
    async fn vault_error_reply_keeps_the_verdict() {
        let (dispatcher, mut harness) =
            crate::rpc::RouterDispatcherTestHarness::new("SY.test@motherbee", vault_test_profile());
        let client = VaultClient::new(dispatcher.clone(), "motherbee".to_string(), caller());
        let error_reply = |trace_id: &str, msg: &str| Message {
            routing: Routing {
                src: "vault-uuid".to_string(),
                src_l2_name: Some("SY.vault@motherbee".to_string()),
                dst: Destination::Unicast("SY.test@motherbee".to_string()),
                ttl: 16,
                trace_id: trace_id.to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(msg.to_string()),
                ..Meta::default()
            },
            payload: json!({
                "status": "error",
                "error_code": "KEY_NOT_FOUND",
                "message": "key not found",
            }),
        };

        let get = tokio::spawn({
            let client = client.clone();
            async move { client.get("openai_api_key", Duration::from_secs(2)).await }
        });
        let out = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("get reaches the wire");
        harness
            .inject(error_reply(&out.routing.trace_id, MSG_VAULT_GET_RESPONSE))
            .await
            .expect("inject get reply");
        match get.await.expect("get task") {
            Err(VaultError::Service { code, .. }) => assert_eq!(code, "KEY_NOT_FOUND"),
            other => panic!("expected the vault's KEY_NOT_FOUND, got {other:?}"),
        }

        let list = tokio::spawn({
            let client = client.clone();
            async move { client.list(None, Duration::from_secs(2)).await }
        });
        let out = harness
            .next_outgoing_within(Duration::from_secs(2))
            .await
            .expect("list reaches the wire");
        harness
            .inject(error_reply(&out.routing.trace_id, MSG_VAULT_LIST_RESPONSE))
            .await
            .expect("inject list reply");
        match list.await.expect("list task") {
            Err(VaultError::Service { code, .. }) => assert_eq!(code, "KEY_NOT_FOUND"),
            other => panic!("expected the vault's verdict, got {other:?}"),
        }
    }

    #[test]
    fn vault_response_serialization_parses_standard_error_shape() {
        let raw = r#"{
            "status": "error",
            "count": 0,
            "secrets": [],
            "error_code": "UNAUTHORIZED",
            "message": "denied"
        }"#;
        let response: VaultListResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(response.status, "error");
        assert_eq!(response.error_code.as_deref(), Some("UNAUTHORIZED"));
        assert_eq!(response.message.as_deref(), Some("denied"));
        assert!(response.secrets.is_empty());
    }

    /// The two failures SY.storage ACTUALLY hit on the live motherbee, verbatim from its
    /// journal, on a `.deb` upgrade that restarted vault and storage at the same instant:
    ///
    ///   vault resource lookup for postgres failed: vault unreachable:
    ///     reason=NODE_NOT_FOUND original_dst=SY.vault@motherbee
    ///   vault resource lookup for postgres failed: node error: disconnected
    ///
    /// Both mean "the vault had not announced yet", and both must be retryable. Six occurrences
    /// in one journal — losing this race is the NORMAL outcome of a simultaneous restart, not a
    /// rare one, and each left the hive's admin plane down behind STORAGE_NOT_READY until a
    /// human intervened.
    #[test]
    fn the_boot_race_failures_observed_in_production_are_retryable() {
        let node_not_found = VaultError::Unreachable {
            reason: "NODE_NOT_FOUND".to_string(),
            original_dst: "SY.vault@motherbee".to_string(),
        };
        assert!(
            vault_gave_no_verdict(&node_not_found),
            "NODE_NOT_FOUND is the router saying the vault has not announced yet, not a verdict"
        );
        assert!(
            node_not_found.to_string().contains("NODE_NOT_FOUND"),
            "the journal line this test is pinned to must stay recognizable"
        );

        let disconnected = VaultError::Node(NodeError::Disconnected);
        assert!(
            vault_gave_no_verdict(&disconnected),
            "a dropped connection carries no verdict either"
        );
    }

    /// FINDINGS A-465: a vault that answers it could not do its job says nothing of the secret.
    /// SY.vault answers `IDENTITY_UNAVAILABLE` for the first second or so after a restart of the
    /// motherbee, until SY.identity's shared memory holds who asks.
    #[test]
    fn a_vault_that_could_not_do_its_job_gave_no_verdict() {
        for code in [
            "IDENTITY_UNAVAILABLE",
            "STORAGE_ERROR",
            "A_CODE_ADDED_LATER",
        ] {
            let failure = VaultError::Service {
                code: code.to_string(),
                message: "caller IO.imap.ed1@worker1 is not held (yet)".to_string(),
            };
            assert!(vault_gave_no_verdict(&failure), "{failure}");
        }
    }

    /// The other half: a vault that ANSWERED must not be retried. Spinning on a settled verdict
    /// would only delay an honest degraded start, and would turn "there is no secret" — a real
    /// operator condition — into a node that hangs for the whole boot budget on every start.
    #[test]
    fn a_vault_that_answered_is_never_retried() {
        let mut settled = vec![
            VaultError::InvalidVaultRef,
            VaultError::EmptyValue {
                key: "postgres".to_string(),
            },
        ];
        settled.extend(VAULT_VERDICTS.map(|code| VaultError::Service {
            code: code.to_string(),
            message: "said".to_string(),
        }));
        for settled in settled {
            assert!(
                !vault_gave_no_verdict(&settled),
                "{settled} is a verdict; retrying it would just stall the boot"
            );
        }
    }

    /// Waiting must be bounded. A vault that never comes up has to end in a degraded start, not
    /// a process that hangs forever holding the hive's admin plane hostage.
    #[test]
    fn the_boot_wait_is_bounded_and_polls_more_than_once() {
        assert!(
            VAULT_BOOT_WAIT >= Duration::from_secs(30),
            "too short a budget re-creates the bug on a slow boot"
        );
        assert!(
            VAULT_BOOT_WAIT <= Duration::from_secs(300),
            "the wait must stay bounded so a vaultless hive still finishes booting"
        );
        assert!(
            VAULT_BOOT_RETRY_INTERVAL > Duration::ZERO
                && VAULT_BOOT_RETRY_INTERVAL * 10 <= VAULT_BOOT_WAIT,
            "the budget must allow many attempts, not one or two"
        );
    }
}
