use std::ffi::CString;
use std::fs;
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::atomic::{self, AtomicU64, Ordering};
use std::time::{Duration as StdDuration, Instant as StdInstant};

use memmap2::{Mmap, MmapOptions};
use nix::fcntl::OFlag;
use nix::sys::mman::shm_open;
use nix::sys::stat::fstat;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::time::Duration;
use uuid::Uuid;

use crate::NodeError;

pub const MSG_ILK_PROVISION: &str = "ILK_PROVISION";
pub const MSG_ILK_PROVISION_RESPONSE: &str = "ILK_PROVISION_RESPONSE";
pub const MSG_ILK_REGISTER: &str = "ILK_REGISTER";
pub const MSG_ILK_ADD_CHANNEL: &str = "ILK_ADD_CHANNEL";
pub const MSG_ILK_UPDATE: &str = "ILK_UPDATE";
pub const MSG_ILK_SET_DEFINITION: &str = "ILK_SET_DEFINITION";
pub const MSG_ICH_SET_ENABLED: &str = "ICH_SET_ENABLED";
pub const MSG_ICH_SET_ENABLED_RESPONSE: &str = "ICH_SET_ENABLED_RESPONSE";
pub const MSG_TNT_CREATE: &str = "TNT_CREATE";
pub const MSG_TNT_UPDATE: &str = "TNT_UPDATE";
pub const MSG_TNT_SET_SPONSOR: &str = "TNT_SET_SPONSOR";
pub const MSG_IDENTITY_METRICS: &str = "IDENTITY_METRICS";
const IDENTITY_MAGIC: u32 = 0x4A534944; // "JSID"
/// `src/shm/mod.rs` `IDENTITY_VERSION`: 7 since `IlkEntry` carries `works_for` and `work_role`.
const IDENTITY_VERSION: u32 = 7;
const IDENTITY_DEFINITION_MAX_SKILLS: usize = 16;
const IDENTITY_DEFINITION_MAX_HANDBOOKS: usize = 8;
const REGION_ALIGNMENT: usize = 64;
const ICH_CHANNEL_TYPE_MAX_LEN: usize = 32;
const ICH_ADDRESS_MAX_LEN: usize = 256;
const ICH_MAP_FLAG_OCCUPIED: u16 = 0x0001;
const ICH_MAP_FLAG_TOMBSTONE: u16 = 0x0002;
const FLAG_ACTIVE: u16 = 0x0001;
/// A virtual person's ILK entry, a Digital Executive (`src/shm/mod.rs` `ILK_FLAG_VIRTUAL`).
const ILK_FLAG_VIRTUAL: u16 = 0x0100;
/// An ILK entry's `work_role` bytes (`src/shm/mod.rs` `ILK_WORK_ROLE_*`); 0 is none.
const SHM_WORK_ROLE_CONSCIOUS: u8 = 1;
const SHM_WORK_ROLE_CHANNEL: u8 = 2;
const SHM_WORK_ROLE_AGENT: u8 = 3;
const SHM_WORK_ROLE_CONNECTOR: u8 = 4;
const SHM_WORK_ROLE_CAPABILITY: u8 = 5;
const SEQLOCK_READ_TIMEOUT_MS: u64 = 5;
const SHM_ILK_TYPE_HUMAN: u8 = 0;
const SHM_ILK_TYPE_AGENT: u8 = 1;
const SHM_ILK_TYPE_SYSTEM: u8 = 2;
/// A tenant's legal entity (docs/digital-executive-v1-layer-3.md §3).
const SHM_ILK_TYPE_LEGAL_ENTITY: u8 = 3;
const SHM_REG_STATUS_TEMPORARY: u8 = 0;
const SHM_REG_STATUS_PARTIAL: u8 = 1;
const SHM_REG_STATUS_COMPLETE: u8 = 2;

#[derive(Debug, Clone)]
pub struct IlkProvisionRequest<'a> {
    pub target: &'a str,
    pub ich_id: &'a str,
    pub channel_type: &'a str,
    pub address: &'a str,
    pub tenant_id: Option<&'a str>,
    /// Caller-declared ilk type. Only the IO node knows whether the external
    /// counterpart is a human or an automated agent. Allowed values:
    /// `"human"` or `"agent"`. When `None`, SY.identity defaults to `"human"`.
    /// `"system"` is rejected by the server for IO-originated provisioning.
    pub ilk_type: Option<&'a str>,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct IlkProvisionResult {
    pub ilk_id: String,
    pub registration_status: String,
    pub trace_id: String,
}

#[derive(Debug, Clone)]
pub struct IlkAddChannelRequest<'a> {
    pub target: &'a str,
    pub ilk_id: &'a str,
    pub ich_id: &'a str,
    pub channel_type: &'a str,
    pub address: &'a str,
    pub change_reason: Option<&'a str>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IlkAddChannelResult {
    pub ilk_id: String,
    pub ich_id: String,
    pub owner_l2_name: Option<String>,
    pub enabled: bool,
    pub trace_id: String,
}

#[derive(Debug, Clone)]
pub struct IdentitySystemRequest<'a> {
    pub target: &'a str,
    pub fallback_target: Option<&'a str>,
    pub action: &'a str,
    pub payload: Value,
    pub timeout: Duration,
}

#[derive(Debug, Clone)]
pub struct IdentitySystemResult {
    pub payload: Value,
    pub effective_target: String,
    pub trace_id: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityIlkOption {
    pub ilk_id: String,
    pub tenant_id: String,
    pub display_name: Option<String>,
    pub handler_node: Option<String>,
    pub registration_status: String,
    pub ilk_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_hashes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handbook_hashes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personality_hash: Option<String>,
    /// A virtual person: a Digital Executive, a `human` ILK marked so in the identity SHM
    /// (docs/digital-executive-v1-design.md §3).
    #[serde(
        default,
        rename = "virtual",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub is_virtual: bool,
    /// The person this ILK works for, `ilk:<uuid>`; `None` for nobody
    /// (docs/digital-executive-v1-stage-2.md §1.1). Absent on the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub works_for: Option<String>,
    /// What this ILK is to that person: `conscious`, `channel`, `agent`, `connector` (an IO to an
    /// external system) or `capability` (a capability's entry WF); `None` for nobody. A
    /// `capability` with no `works_for` is a capability of every ED of its tenant
    /// (docs/digital-executive-v1-stage-3.md §2). Absent on the wire when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_role: Option<String>,
    /// An ILK's document: a person's (docs/digital-executive-v1-stage-2.md §1.2), a capability's
    /// door's (docs/digital-executive-v1-layer-3.md §14, step 4) or a legal entity's structure
    /// (§14): the 16 lowercase hex of the first 8 bytes of its SHA-256, which name its file in the
    /// people folder (`person-<uuid>_<hash16>.json`, `capability-<uuid>_<hash16>.json`,
    /// `legal-<uuid>_<hash16>.json`); `None` for none. Written from release 2C. Absent on the wire
    /// when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document_hash: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityIlkSnapshot {
    pub seq: u64,
    pub ilks: Vec<IdentityIlkOption>,
}

/// An ILK merged into another (a registration's merge, `update_person`'s): while the alias lasts its
/// id answers the ILK it merged into, and its own record, a nameless `temporary`, stays among the
/// region's ILKs; when the alias ends SY.identity marks it deleted. Not one of its tenant's people
/// meanwhile, so a listing of them leaves it out (FINDINGS A-507).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityIlkAlias {
    /// The merged ILK, `ilk:<uuid>`.
    pub old_ilk_id: String,
    /// The ILK it merged into, `ilk:<uuid>`.
    pub canonical_ilk_id: String,
    /// When the alias ends, in Unix milliseconds.
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityIchOption {
    pub ich_id: String,
    pub channel_type: String,
    pub address: String,
    /// The namespace the address lives in (`tnt:<uuid>`): the tenant whose IO nodes look it up, or
    /// the root tenant's for a Fluxbee Cloud account (docs/ilk-tenant-model-v1.md §2.1).
    #[serde(default)]
    pub scope: String,
    pub is_primary: bool,
    pub owner_l2_name: Option<String>,
    pub enabled: bool,
    pub ilks: Vec<IdentityIlkOption>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ResolvedIdentityOption {
    pub ich_id: String,
    pub channel_type: String,
    pub address: String,
    pub is_primary: bool,
    pub owner_l2_name: Option<String>,
    pub enabled: bool,
    pub ilk: IdentityIlkOption,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IchSetEnabledResponse {
    pub ich_id: String,
    pub enabled: bool,
    pub owner_l2_name: Option<String>,
    pub trace_id: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct TenantUpdateResponse {
    pub tenant_id: String,
    pub sponsor_tenant_id: Option<String>,
    pub trace_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("node error: {0}")]
    Node(#[from] NodeError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    #[error("identity transport unreachable: reason={reason}, original_dst={original_dst}")]
    Unreachable {
        reason: String,
        original_dst: String,
    },
    #[error("identity transport ttl exceeded: original_dst={original_dst}, last_hop={last_hop}")]
    TtlExceeded {
        original_dst: String,
        last_hop: String,
    },
    #[error("ILK_PROVISION rejected: error_code={error_code}, message={message}")]
    ProvisionRejected { error_code: String, message: String },
    #[error(
        "identity action rejected: action={action}, error_code={error_code}, message={message}"
    )]
    SystemRejected {
        action: String,
        error_code: String,
        message: String,
    },
    #[error("timeout waiting ILK_PROVISION_RESPONSE trace_id={trace_id} target={target} timeout_ms={timeout_ms}")]
    Timeout {
        trace_id: String,
        target: String,
        timeout_ms: u64,
    },
    #[error("timeout waiting identity response: action={action} trace_id={trace_id} target={target} timeout_ms={timeout_ms}")]
    ActionTimeout {
        action: String,
        trace_id: String,
        target: String,
        timeout_ms: u64,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum IdentityShmError {
    #[error("invalid channel input: channel_type/address must be non-empty")]
    InvalidChannelInput,
    #[error("invalid hive_id")]
    InvalidHiveId,
    #[error("invalid identity SHM name")]
    InvalidShmName,
    #[error("invalid identity SHM header/layout")]
    InvalidShmHeader,
    #[error("identity SHM seqlock read timeout")]
    SeqLockTimeout,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("nix error: {0}")]
    Nix(#[from] nix::Error),
    #[error("{0}")]
    Custom(String),
}

#[derive(Debug, Deserialize)]
struct HiveFile {
    hive_id: String,
}

#[derive(Clone, Copy, Debug)]
struct IdentityRegionLimits {
    max_ilks: u32,
    max_tenants: u32,
    max_vocabulary: u32,
    max_ilk_aliases: u32,
}

impl IdentityRegionLimits {
    fn max_ichs(self) -> u32 {
        self.max_ilks.saturating_mul(4)
    }

    fn max_ich_mappings(self) -> u32 {
        self.max_ichs().saturating_mul(2)
    }
}

#[derive(Clone, Copy)]
struct IdentityRegionLayout {
    header_offset: usize,
    tenant_offset: usize,
    ilk_offset: usize,
    ich_offset: usize,
    ich_mapping_offset: usize,
    ilk_alias_offset: usize,
    total_len: usize,
    limits: IdentityRegionLimits,
}

#[repr(C)]
struct IdentityHeader {
    magic: u32,
    version: u32,
    seq: AtomicU64,
    tenant_count: u32,
    ilk_count: u32,
    ich_count: u32,
    ich_mapping_count: u32,
    vocabulary_count: u32,
    ilk_alias_count: u32,
    max_ilks: u32,
    max_tenants: u32,
    max_ichs: u32,
    max_ich_mappings: u32,
    max_vocabulary: u32,
    max_ilk_aliases: u32,
    updated_at: u64,
    heartbeat: u64,
    owner_uuid: [u8; 16],
    owner_pid: u32,
    is_primary: u8,
    _pad0: [u8; 3],
    hive_id: [u8; 64],
    hive_id_len: u16,
    _reserved: [u8; 6],
}

#[repr(C)]
struct TenantEntry {
    tenant_id: [u8; 16],
    name: [u8; 128],
    domain: [u8; 128],
    status: u8,
    flags: u16,
    _pad0: [u8; 5],
    max_ilks: u32,
    sponsor_tenant_id: [u8; 16],
    created_at: u64,
    updated_at: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IlkEntry {
    ilk_id: [u8; 16],
    ilk_type: u8,
    registration_status: u8,
    flags: u16,
    tenant_id: [u8; 16],
    display_name: [u8; 128],
    handler_node: [u8; 128],
    ich_offset: u32,
    ich_count: u16,
    _pad0: [u8; 2],
    role_hash: [u8; 32],
    skill_hashes: [[u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
    skill_count: u16,
    handbook_count: u16,
    handbook_hashes: [[u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
    created_at: u64,
    updated_at: u64,
    personality_hash: [u8; 32],
    works_for: [u8; 16],
    work_role: u8,
    _pad1: [u8; 7],
    /// A person's document: the first 8 bytes of its SHA-256; all zeros for none
    /// (`src/shm/mod.rs` `IlkEntry::document_hash`).
    document_hash: [u8; 8],
}

// The layout of `src/shm/mod.rs`'s `IlkEntry`, which asserts the same numbers
// (go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json holds them for all three copies).
const _: () = {
    assert!(std::mem::size_of::<IlkEntry>() == 1184);
    assert!(std::mem::offset_of!(IlkEntry, personality_hash) == 1120);
    assert!(std::mem::offset_of!(IlkEntry, works_for) == 1152);
    assert!(std::mem::offset_of!(IlkEntry, work_role) == 1168);
    assert!(std::mem::offset_of!(IlkEntry, document_hash) == 1176);
};

#[repr(C)]
#[derive(Clone, Copy)]
struct IchEntry {
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    tenant_id: [u8; 16],
    channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    address: [u8; ICH_ADDRESS_MAX_LEN],
    flags: u16,
    owner_l2_name: [u8; 128],
    is_primary: u8,
    enabled: u8,
    _pad0: [u8; 5],
    added_at: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IchMappingEntry {
    hash: u64,
    channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    address: [u8; ICH_ADDRESS_MAX_LEN],
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    tenant_id: [u8; 16],
    flags: u16,
    _reserved: [u8; 38],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IlkAliasEntry {
    old_ilk_id: [u8; 16],
    canonical_ilk_id: [u8; 16],
    expires_at: u64,
    flags: u16,
    _reserved: [u8; 22],
}

#[repr(C)]
struct VocabularyEntry {
    tag: [u8; 64],
    tag_len: u16,
    category: u8,
    flags: u8,
    description: [u8; 128],
    description_len: u16,
    _pad0: [u8; 6],
    created_at: u64,
    deprecated_at: u64,
    _reserved: [u8; 8],
}

/// Sends any identity action to `SY.identity@<hive>` and waits for
/// Deterministic ICH id derived from `(tenant_id, channel_type, address)`. Used
/// by callers that need to compute the same ICH UUID independently of any
/// identity RPC round-trip.
pub fn stable_ich_id(
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<String, IdentityError> {
    let channel_type = channel_type.trim().to_ascii_lowercase();
    let address = address.trim().to_ascii_lowercase();
    let tenant_id = tenant_id.trim().to_ascii_lowercase();
    if channel_type.is_empty() || address.is_empty() || tenant_id.is_empty() {
        return Err(IdentityError::InvalidRequest(
            "channel_type, address and tenant_id must be non-empty".to_string(),
        ));
    }
    let key = format!("{tenant_id}:{channel_type}:{address}");
    let uuid = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes());
    Ok(format!("ich:{uuid}"))
}

/// A phone as the key of its `phone` channel (docs/digital-executive-v1-layer-3.md §14, step 2's
/// contract, point 1): its digits, with the `+` when it starts with one; spaces, dots, hyphens and
/// brackets dropped. None for anything else, past `PHONE_MAX_BYTES`, or for fewer than
/// `PHONE_DIGITS_MIN` or more than `PHONE_DIGITS_MAX` digits. Identity keys phones with it, and
/// SY.cloud refuses a registration's phone with it before anything is created (FINDINGS A-495).
pub fn phone_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() > PHONE_MAX_BYTES {
        return None;
    }
    let (plus, rest) = match raw.strip_prefix('+') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let mut digits = String::new();
    for c in rest.chars() {
        match c {
            '0'..='9' => digits.push(c),
            ' ' | '.' | '-' | '(' | ')' => {}
            _ => return None,
        }
    }
    (PHONE_DIGITS_MIN..=PHONE_DIGITS_MAX)
        .contains(&digits.len())
        .then(|| if plus { format!("+{digits}") } else { digits })
}

/// The longest text `phone_key` reads as a phone.
pub const PHONE_MAX_BYTES: usize = 64;
/// The fewest digits of a phone.
pub const PHONE_DIGITS_MIN: usize = 6;
/// The most digits of a phone (E.164's 15).
pub const PHONE_DIGITS_MAX: usize = 15;
/// What `phone_key` takes, in words, for the refusals that name it.
pub const PHONE_RULE: &str =
    "6 to 15 digits, with a + first if it has one, and only spaces, dots, hyphens or brackets between";

/// Canonical identity SHM name for a hive.
pub fn identity_shm_name_for_hive(hive_id: &str) -> Result<String, IdentityShmError> {
    let trimmed = hive_id.trim();
    if trimmed.is_empty() {
        return Err(IdentityShmError::InvalidHiveId);
    }
    let name = format!("/jsr-identity-{trimmed}");
    if name.len() > 64 {
        return Err(IdentityShmError::InvalidShmName);
    }
    Ok(name)
}

/// Loads `hive_id` from `<config_dir>/hive.yaml`.
pub fn load_hive_id(config_dir: &Path) -> Result<String, IdentityShmError> {
    let raw = fs::read_to_string(config_dir.join("hive.yaml"))?;
    let hive: HiveFile = serde_yaml::from_str(&raw)?;
    let hive_id = hive.hive_id.trim().to_string();
    if hive_id.is_empty() {
        return Err(IdentityShmError::InvalidHiveId);
    }
    Ok(hive_id)
}

/// Resolve ILK from identity SHM by `(channel_type, address, tenant_id)`.
/// Returns canonical external format (`ilk:<uuid-v4>`) when found.
pub fn resolve_ilk_from_shm_name(
    identity_shm_name: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let normalized_channel = channel_type.trim().to_ascii_lowercase();
    let normalized_address = address.trim().to_ascii_lowercase();
    let normalized_tenant = tenant_id.trim().to_ascii_lowercase();
    if normalized_channel.is_empty() || normalized_address.is_empty() {
        return Err(IdentityShmError::InvalidChannelInput);
    }
    let reader = match open_identity_shm_reader(identity_shm_name) {
        Ok(reader) => reader,
        Err(err) if is_permission_lookup_unavailable(&err) => return Ok(None),
        Err(err) => return Err(err),
    };
    let ilk = match reader.resolve_ich_mapping(
        &normalized_channel,
        &normalized_address,
        &normalized_tenant,
    ) {
        Ok(ilk) => ilk,
        Err(err) if is_permission_lookup_unavailable(&err) => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(ilk.map(|ilk_id| format!("ilk:{}", Uuid::from_bytes(ilk_id))))
}

/// Resolve ILK via explicit hive id (`/jsr-identity-<hive_id>`).
pub fn resolve_ilk_from_hive_id(
    hive_id: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    resolve_ilk_from_shm_name(&shm_name, channel_type, address, tenant_id)
}

/// Resolve ILK using `hive.yaml` from config dir.
pub fn resolve_ilk_from_hive_config(
    config_dir: &Path,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    resolve_ilk_from_hive_id(&hive_id, channel_type, address, tenant_id)
}

/// Resolve the full identity option from identity SHM by `(channel_type, address, tenant_id)`.
/// Returns the matched ICH plus canonical ILK metadata when found.
///
/// LENIENT permission semantics (F-09): a present-but-unreadable SHM (EACCES/EPERM misinstall)
/// degrades to `Ok(None)` — built for io.api's inbound path, where a miss falls through to
/// provisioning. An AUTHORITATIVE read API must NOT report "does not exist" for a permission
/// fault: use the `_strict` variant, which surfaces those errors as `Err`.
pub fn resolve_identity_option_from_shm_name(
    identity_shm_name: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    resolve_identity_option_from_shm_name_impl(
        identity_shm_name,
        channel_type,
        address,
        tenant_id,
        true,
    )
}

/// [`resolve_identity_option_from_shm_name`] with STRICT permission semantics: an unreadable
/// SHM is an `Err`, never a silent miss. For authoritative read APIs (SY.cloud's Cloud
/// `get_ilk`-by-email) where `Ok(None)` means "this identity genuinely does not exist".
pub fn resolve_identity_option_from_shm_name_strict(
    identity_shm_name: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    resolve_identity_option_from_shm_name_impl(
        identity_shm_name,
        channel_type,
        address,
        tenant_id,
        false,
    )
}

fn resolve_identity_option_from_shm_name_impl(
    identity_shm_name: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
    lenient_permissions: bool,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    let normalized_channel = channel_type.trim().to_ascii_lowercase();
    let normalized_address = address.trim().to_ascii_lowercase();
    let normalized_tenant = tenant_id.trim().to_ascii_lowercase();
    if normalized_channel.is_empty() || normalized_address.is_empty() {
        return Err(IdentityShmError::InvalidChannelInput);
    }
    let reader = match open_identity_shm_reader(identity_shm_name) {
        Ok(reader) => reader,
        Err(err) if lenient_permissions && is_permission_lookup_unavailable(&err) => {
            return Ok(None)
        }
        Err(err) => return Err(err),
    };
    let resolved = match reader.resolve_identity_option(
        &normalized_channel,
        &normalized_address,
        &normalized_tenant,
    ) {
        Ok(value) => value,
        Err(err) if lenient_permissions && is_permission_lookup_unavailable(&err) => {
            return Ok(None)
        }
        Err(err) => return Err(err),
    };
    Ok(resolved)
}

/// Resolve the full identity option via explicit hive id (`/jsr-identity-<hive_id>`)
/// using tenant-aware ICH lookup. Lenient permission semantics — see
/// [`resolve_identity_option_from_shm_name`]; authoritative readers use the `_strict` variant.
pub fn resolve_identity_option_from_hive_id(
    hive_id: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    resolve_identity_option_from_shm_name(&shm_name, channel_type, address, tenant_id)
}

/// [`resolve_identity_option_from_hive_id`] with STRICT permission semantics (unreadable SHM
/// = `Err`, never a silent miss). For authoritative read APIs.
pub fn resolve_identity_option_from_hive_id_strict(
    hive_id: &str,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    resolve_identity_option_from_shm_name_strict(&shm_name, channel_type, address, tenant_id)
}

/// Resolve the full identity option using `hive.yaml` from config dir
/// using tenant-aware ICH lookup.
pub fn resolve_identity_option_from_hive_config(
    config_dir: &Path,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    resolve_identity_option_from_hive_id(&hive_id, channel_type, address, tenant_id)
}

/// Check whether a tenant exists in identity SHM by canonical tenant id (`tnt:<uuid>`).
pub fn tenant_exists_in_shm_name(
    identity_shm_name: &str,
    tenant_id: &str,
) -> Result<bool, IdentityShmError> {
    let tenant_uuid = parse_prefixed_uuid(tenant_id, "tnt")?;
    let reader = match open_identity_shm_reader(identity_shm_name) {
        Ok(reader) => reader,
        Err(err) if is_permission_lookup_unavailable(&err) => return Ok(false),
        Err(err) => return Err(err),
    };
    match reader.tenant_exists(tenant_uuid.into_bytes()) {
        Ok(exists) => Ok(exists),
        Err(err) if is_permission_lookup_unavailable(&err) => Ok(false),
        Err(err) => Err(err),
    }
}

/// Check whether a tenant exists for one hive by canonical tenant id (`tnt:<uuid>`).
pub fn tenant_exists_in_hive_id(hive_id: &str, tenant_id: &str) -> Result<bool, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    tenant_exists_in_shm_name(&shm_name, tenant_id)
}

/// Check whether a tenant exists using `hive.yaml` from config dir.
pub fn tenant_exists_in_hive_config(
    config_dir: &Path,
    tenant_id: &str,
) -> Result<bool, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    tenant_exists_in_hive_id(&hive_id, tenant_id)
}

/// A tenant's status in the identity SHM (`pending`, `active`, `suspended`), or `None` when it is
/// not there: it does not exist, or it is marked deleted (the SHM leaves those out).
pub fn tenant_status_in_shm_name(
    identity_shm_name: &str,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let tenant_uuid = parse_prefixed_uuid(tenant_id, "tnt")?;
    let reader = open_identity_shm_reader(identity_shm_name)?;
    Ok(reader
        .tenant_status(tenant_uuid.into_bytes())?
        .map(tenant_status_from_shm))
}

/// A tenant's status for one hive (see `tenant_status_in_shm_name`).
pub fn tenant_status_in_hive_id(
    hive_id: &str,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    tenant_status_in_shm_name(&shm_name, tenant_id)
}

/// A tenant's status using `hive.yaml` from config dir (see `tenant_status_in_shm_name`).
pub fn tenant_status_in_hive_config(
    config_dir: &Path,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    tenant_status_in_hive_id(&hive_id, tenant_id)
}

/// Check whether an ILK exists in identity SHM by canonical ilk id (`ilk:<uuid>`).
pub fn ilk_exists_in_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<bool, IdentityShmError> {
    let ilk_uuid = parse_prefixed_uuid(ilk_id, "ilk")?;
    let reader = match open_identity_shm_reader(identity_shm_name) {
        Ok(reader) => reader,
        Err(err) if is_permission_lookup_unavailable(&err) => return Ok(false),
        Err(err) => return Err(err),
    };
    match reader.ilk_exists(ilk_uuid.into_bytes()) {
        Ok(exists) => Ok(exists),
        Err(err) if is_permission_lookup_unavailable(&err) => Ok(false),
        Err(err) => Err(err),
    }
}

/// Check whether an ILK exists for one hive by canonical ilk id (`ilk:<uuid>`).
pub fn ilk_exists_in_hive_id(hive_id: &str, ilk_id: &str) -> Result<bool, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    ilk_exists_in_shm_name(&shm_name, ilk_id)
}

/// Check whether an ILK exists using `hive.yaml` from config dir.
pub fn ilk_exists_in_hive_config(
    config_dir: &Path,
    ilk_id: &str,
) -> Result<bool, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    ilk_exists_in_hive_id(&hive_id, ilk_id)
}

/// List active ICH entries from identity SHM together with their candidate ILKs.
pub fn list_ich_options_from_shm_name(
    identity_shm_name: &str,
) -> Result<Vec<IdentityIchOption>, IdentityShmError> {
    let reader = open_identity_shm_reader(identity_shm_name)?;
    reader.list_ich_options()
}

/// List active ICH entries from identity SHM for one hive.
pub fn list_ich_options_from_hive_id(
    hive_id: &str,
) -> Result<Vec<IdentityIchOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    list_ich_options_from_shm_name(&shm_name)
}

/// The channel of a mail address, in identity's entries.
const EMAIL_CHANNEL_TYPE: &str = "email";

/// A person's address in `channel`, from identity's ICH entries (`list_ich_options_*`), in
/// SY.identity's order: the order an arrival's writer is found in, from the person to the address
/// (docs/digital-executive-v1-writes-first.md §4). An ED's address, in the root scope; for mail, a
/// Fluxbee Cloud account's login; then the address in `tenant`. Each held by `person`, enabled or
/// not, as a writer is found: identity enables only an address an IO serves for an ED, never a
/// person's (FINDINGS A-114). In each, the enabled first, then the primary, then the lowest
/// `ich_id`, so the same entries always give the same address. An IO opens a conversation to it,
/// and the ED that asks for the open names it.
pub fn person_address(
    options: &[IdentityIchOption],
    channel: &str,
    tenant: &str,
    person: &str,
) -> Option<String> {
    let held = |channel: &str, scope: &str, fits: fn(&IdentityIlkOption) -> bool| {
        options
            .iter()
            .filter(|option| {
                option.channel_type.eq_ignore_ascii_case(channel)
                    && option.scope.eq_ignore_ascii_case(scope)
                    && option
                        .ilks
                        .iter()
                        .any(|ilk| ilk.ilk_id.eq_ignore_ascii_case(person) && fits(ilk))
            })
            .min_by(|a, b| {
                (!a.enabled, !a.is_primary, &a.ich_id).cmp(&(!b.enabled, !b.is_primary, &b.ich_id))
            })
            .map(|option| option.address.clone())
    };
    let ed = held(channel, DEFAULT_ROOT_TENANT_ID, |ilk| ilk.is_virtual);
    let login = || {
        if channel.eq_ignore_ascii_case(EMAIL_CHANNEL_TYPE) {
            held(
                crate::cloud::CLOUD_DOOR_CHANNEL_TYPE,
                DEFAULT_ROOT_TENANT_ID,
                |ilk| ilk.ilk_type.trim() == "human",
            )
        } else {
            None
        }
    };
    ed.or_else(login)
        .or_else(|| held(channel, tenant, |_| true))
}

/// List active ICH entries from identity SHM using `hive.yaml` from config dir.
pub fn list_ich_options_from_hive_config(
    config_dir: &Path,
) -> Result<Vec<IdentityIchOption>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    list_ich_options_from_hive_id(&hive_id)
}

/// Read the current identity SHM sequence for one SHM name.
pub fn identity_shm_seq_from_shm_name(identity_shm_name: &str) -> Result<u64, IdentityShmError> {
    let reader = open_identity_shm_reader(identity_shm_name)?;
    reader.seq()
}

/// Read the current identity SHM sequence for one hive.
pub fn identity_shm_seq_from_hive_id(hive_id: &str) -> Result<u64, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    identity_shm_seq_from_shm_name(&shm_name)
}

/// Read the current identity SHM sequence using `hive.yaml` from config dir.
pub fn identity_shm_seq_from_hive_config(config_dir: &Path) -> Result<u64, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    identity_shm_seq_from_hive_id(&hive_id)
}

/// List active ILKs directly from identity SHM.
pub fn list_ilks_from_shm_name(
    identity_shm_name: &str,
) -> Result<IdentityIlkSnapshot, IdentityShmError> {
    let reader = open_identity_shm_reader(identity_shm_name)?;
    reader.list_ilk_options()
}

/// List active ILKs directly from identity SHM for one hive.
pub fn list_ilks_from_hive_id(hive_id: &str) -> Result<IdentityIlkSnapshot, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    list_ilks_from_shm_name(&shm_name)
}

/// List active ILKs directly from identity SHM using `hive.yaml` from config dir.
pub fn list_ilks_from_hive_config(
    config_dir: &Path,
) -> Result<IdentityIlkSnapshot, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    list_ilks_from_hive_id(&hive_id)
}

/// The ILKs merged into another while their aliases last, from identity SHM (FINDINGS A-507): a
/// listing of a tenant's people leaves them out, as SY.identity's own listings do. Every active
/// entry, its end included: SY.identity drops an alias, and marks its ILK deleted, at its next
/// sweep after the end.
pub fn list_ilk_aliases_from_shm_name(
    identity_shm_name: &str,
) -> Result<Vec<IdentityIlkAlias>, IdentityShmError> {
    let reader = open_identity_shm_reader(identity_shm_name)?;
    reader.list_ilk_aliases()
}

/// The ILKs merged into another, from identity SHM for one hive (`list_ilk_aliases_from_shm_name`).
pub fn list_ilk_aliases_from_hive_id(
    hive_id: &str,
) -> Result<Vec<IdentityIlkAlias>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    list_ilk_aliases_from_shm_name(&shm_name)
}

/// Resolve one active ILK by its handler node name.
pub fn find_ilk_by_handler_node_from_shm_name(
    identity_shm_name: &str,
    handler_node: &str,
) -> Result<Option<(u64, IdentityIlkOption)>, IdentityShmError> {
    let wanted = handler_node.trim();
    if wanted.is_empty() {
        return Ok(None);
    }
    let snapshot = list_ilks_from_shm_name(identity_shm_name)?;
    let found = snapshot
        .ilks
        .into_iter()
        .find(|ilk| ilk.handler_node.as_deref() == Some(wanted));
    Ok(found.map(|ilk| (snapshot.seq, ilk)))
}

/// Resolve one active ILK by handler node name for one hive.
pub fn find_ilk_by_handler_node_from_hive_id(
    hive_id: &str,
    handler_node: &str,
) -> Result<Option<(u64, IdentityIlkOption)>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    find_ilk_by_handler_node_from_shm_name(&shm_name, handler_node)
}

/// Resolve one active ILK by handler node name using `hive.yaml` from config dir.
pub fn find_ilk_by_handler_node_from_hive_config(
    config_dir: &Path,
    handler_node: &str,
) -> Result<Option<(u64, IdentityIlkOption)>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    find_ilk_by_handler_node_from_hive_id(&hive_id, handler_node)
}

/// Resolve one active ILK by its id (`ilk:<uuid>`): its type and display name among the rest.
pub fn find_ilk_by_id_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let wanted = ilk_id.trim();
    if wanted.is_empty() {
        return Ok(None);
    }
    let snapshot = list_ilks_from_shm_name(identity_shm_name)?;
    Ok(snapshot
        .ilks
        .into_iter()
        .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(wanted)))
}

/// Resolve one active ILK by its id for one hive.
pub fn find_ilk_by_id_from_hive_id(
    hive_id: &str,
    ilk_id: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    find_ilk_by_id_from_shm_name(&shm_name, ilk_id)
}

/// Block until a SY node's own ILK is visible in identity SHM, polling every
/// `poll_interval`. Returns the resolved ILK id (e.g. `"ilk:<uuid>"`).
///
/// Use at boot in every SY binary to cache the process's own ILK for outgoing
/// `meta.src_ilk` (e.g. SY.vault calls) without a network round-trip. Identity
/// seeds these deterministically in its own boot before announcing to the
/// router, so the wait is short under normal operation.
pub fn wait_for_self_system_ilk_id(
    config_dir: &Path,
    self_base_name: &str,
    timeout: std::time::Duration,
    poll_interval: std::time::Duration,
) -> Result<String, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    let handler_node = if self_base_name.contains('@') {
        self_base_name.to_string()
    } else {
        format!("{}@{}", self_base_name.trim(), hive_id)
    };
    let started = std::time::Instant::now();
    let mut last_err: Option<IdentityShmError> = None;
    loop {
        match find_ilk_by_handler_node_from_hive_id(&hive_id, &handler_node) {
            Ok(Some((_seq, ilk))) => return Ok(ilk.ilk_id),
            Ok(None) => {}
            Err(err) => last_err = Some(err),
        }
        if started.elapsed() >= timeout {
            return Err(last_err.unwrap_or_else(|| {
                IdentityShmError::Custom(format!(
                    "self system ILK not visible for handler_node='{handler_node}' after {}ms",
                    timeout.as_millis()
                ))
            }));
        }
        std::thread::sleep(poll_interval);
    }
}

/// The well-known root tenant ID every SY system node belongs to after
/// `SY.identity` seeds the SHM. AI/IO/WF dynamic nodes get their tenant via
/// `FLUXBEE_NODE_TENANT_ID` env from the orchestrator and may belong to
/// any `tnt:<uuid>`. Operators reading or writing shared system secrets
/// should target the fixed Fluxbee root tenant (which any system-type caller can read).
pub const DEFAULT_ROOT_TENANT_ID: &str = "tnt:00000000-0000-0000-0000-000000000001";

/// Compute the deterministic ILK assigned by `SY.identity` to a `SY.*` system
/// node of its hive's role (the release's list, `src/release_settings.rs`).
/// Managed nodes do not receive deterministic system ILKs.
///
/// `node_name` must be the fully qualified L2 name (e.g.
/// `"SY.admin@motherbee"`). The function is pure — same input always yields
/// the same `ilk:<uuid>`. Used by:
///
/// - `sy_identity` at boot to seed the SHM with the well-known SY ILKs.
/// - `sy_vault` at boot to build the well-known admin/architect ILK set
///   (the only ILKs allowed to call `vault_put` and administrative actions
///   in Model D').
/// - `sy_admin`'s `vault_put` HTTP path to resolve `owner_node` to the
///   exact `owner_ilk` of the target consumer.
///
/// Algorithm: `sha256("fluxbee:identity:system-ilk:v1:" || node_name)`,
/// take the first 16 bytes, force the version (5) and variant (RFC4122)
/// bits, and emit as a UUID.
pub fn deterministic_system_ilk_id(node_name: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"fluxbee:identity:system-ilk:v1:");
    hasher.update(node_name.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!("ilk:{}", Uuid::from_bytes(bytes))
}

/// The ILK of a tenant's legal entity (docs/digital-executive-v1-layer-3.md §3): one per tenant,
/// its id fixed by the tenant's (`tnt:<uuid>`, as identity writes it), so a second naming renames
/// it and never makes another, and a reader finds its tenant's without asking. A name-based UUID
/// (version 5's bits) of a SHA-256 over a prefix of its own and the tenant id, as
/// `deterministic_system_ilk_id` does for a system node.
pub fn legal_entity_ilk_id(tenant_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"fluxbee:identity:legal-entity:v1:");
    hasher.update(tenant_id.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!("ilk:{}", Uuid::from_bytes(bytes))
}

/// Environment variable that the orchestrator injects when spawning a
/// dynamic node (`AI.*`, `IO.*`, `WF.*`). Holds the `ilk:<uuid>` assigned
/// by `SY.identity` at registration time. SY system nodes do not use this;
/// they resolve their own ILK via [`wait_for_self_system_ilk_id`].
pub const ENV_SELF_ILK_ID: &str = "FLUXBEE_NODE_ILK_ID";

/// Environment variable that the orchestrator injects when spawning a
/// dynamic node. Holds the `tnt:<uuid>` the node belongs to.
pub const ENV_SELF_TENANT_ID: &str = "FLUXBEE_NODE_TENANT_ID";

/// Read the node's own ILK from the `FLUXBEE_NODE_ILK_ID` env var.
///
/// Used by dynamically spawned nodes (`AI.*`, `IO.*`, `WF.*`) at boot.
/// The orchestrator sets this variable in the `systemd-run` command after
/// a successful `ILK_REGISTER` to `SY.identity`. Returns `None` if the
/// variable is missing or empty (node should run degraded and not attempt
/// secure vault calls until a future restart re-injects it).
///
/// The SY system nodes of a hive's role should not call this: their ILK is
/// deterministic and resolved via [`wait_for_self_system_ilk_id`].
pub fn read_self_ilk_from_env() -> Option<String> {
    std::env::var(ENV_SELF_ILK_ID)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && v.starts_with("ilk:"))
}

/// Read the node's tenant id from the `FLUXBEE_NODE_TENANT_ID` env var.
/// Same lifecycle as [`read_self_ilk_from_env`]; injected together by the
/// orchestrator. Returns `None` if missing or not in `tnt:<uuid>` form.
pub fn read_self_tenant_from_env() -> Option<String> {
    std::env::var(ENV_SELF_TENANT_ID)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && v.starts_with("tnt:"))
}

struct IdentityShmReader {
    mmap: Mmap,
    layout: IdentityRegionLayout,
}

impl IdentityShmReader {
    fn seq(&self) -> Result<u64, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        Ok(header.seq.load(Ordering::Acquire))
    }

    fn list_ilk_options(&self) -> Result<IdentityIlkSnapshot, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_ilk_options_from_region(header, self.mmap.as_ref(), &self.layout)
    }

    fn list_ilk_aliases(&self) -> Result<Vec<IdentityIlkAlias>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_ilk_aliases_from_region(header, self.mmap.as_ref(), &self.layout)
    }

    fn resolve_ich_mapping(
        &self,
        channel_type: &str,
        address: &str,
        tenant_id: &str,
    ) -> Result<Option<[u8; 16]>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        resolve_ich_mapping_from_region(
            header,
            self.mmap.as_ref(),
            &self.layout,
            channel_type,
            address,
            tenant_id,
        )
    }

    fn list_ich_options(&self) -> Result<Vec<IdentityIchOption>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_ich_options_from_region(header, self.mmap.as_ref(), &self.layout)
    }

    fn resolve_identity_option(
        &self,
        channel_type: &str,
        address: &str,
        tenant_id: &str,
    ) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_resolved_identity_option_from_region(
            header,
            self.mmap.as_ref(),
            &self.layout,
            channel_type,
            address,
            tenant_id,
        )
    }

    fn tenant_exists(&self, tenant_id: [u8; 16]) -> Result<bool, IdentityShmError> {
        Ok(self.tenant_status(tenant_id)?.is_some())
    }

    fn tenant_status(&self, tenant_id: [u8; 16]) -> Result<Option<u8>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_tenant_status_from_region(header, self.mmap.as_ref(), &self.layout, tenant_id)
    }

    fn ilk_exists(&self, ilk_id: [u8; 16]) -> Result<bool, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_ilk_exists_from_region(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }
}

fn open_identity_shm_reader(name: &str) -> Result<IdentityShmReader, IdentityShmError> {
    if name.trim().is_empty() || name.len() > 64 {
        return Err(IdentityShmError::InvalidShmName);
    }
    let cstr = CString::new(name).map_err(|_| IdentityShmError::InvalidShmName)?;
    let fd = shm_open(
        cstr.as_c_str(),
        OFlag::O_RDONLY,
        nix::sys::stat::Mode::empty(),
    )?;
    let stat = fstat(fd.as_raw_fd())?;
    if stat.st_size <= 0 {
        return Err(IdentityShmError::InvalidShmHeader);
    }
    let mmap = unsafe {
        MmapOptions::new()
            .len(stat.st_size as usize)
            .map(fd.as_raw_fd())?
    };
    if !is_region_valid(mmap.as_ref()) {
        return Err(IdentityShmError::InvalidShmHeader);
    }
    let header =
        header_ref::<IdentityHeader>(mmap.as_ref(), 0).ok_or(IdentityShmError::InvalidShmHeader)?;
    if header.version != IDENTITY_VERSION {
        return Err(IdentityShmError::InvalidShmHeader);
    }
    let limits = IdentityRegionLimits {
        max_ilks: header.max_ilks,
        max_tenants: header.max_tenants,
        max_vocabulary: header.max_vocabulary,
        max_ilk_aliases: header.max_ilk_aliases,
    };
    let layout = layout_identity(limits);
    if layout.total_len > stat.st_size as usize {
        return Err(IdentityShmError::InvalidShmHeader);
    }
    Ok(IdentityShmReader { mmap, layout })
}

fn is_permission_lookup_unavailable(err: &IdentityShmError) -> bool {
    let is_perm = match err {
        IdentityShmError::Nix(errno) => {
            matches!(*errno, nix::errno::Errno::EACCES | nix::errno::Errno::EPERM)
        }
        IdentityShmError::Io(io_err) => io_err.kind() == std::io::ErrorKind::PermissionDenied,
        _ => false,
    };
    if is_perm {
        // F-09: an EXISTING identity SHM region that is present but unreadable
        // (EACCES/EPERM) is otherwise laundered into a clean "not found",
        // silently degrading lookups to RPC/provisioning and hiding a uid/gid
        // mismatch between sy.identity and this consumer. Surface it loudly, once
        // per process, so the misinstall is diagnosable (behavior unchanged —
        // still fail-closed toward miss).
        static WARNED: atomic::AtomicBool = atomic::AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            tracing::error!(
                "identity SHM present but unreadable (EACCES/EPERM): identity lookups will \
                 degrade to miss/provisioning. sy.identity and this consumer likely run under \
                 different uid/gid — align the service user/group so the 0600 region is readable."
            );
        }
    }
    is_perm
}

fn resolve_ich_mapping_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<[u8; 16]>, IdentityShmError> {
    let start = StdInstant::now();
    let mut odd_seq_spins = 0u64;
    let mut seq_retry_count = 0u64;
    let mut last_seq = 0u64;
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            tracing::warn!(
                elapsed_us = start.elapsed().as_micros() as u64,
                odd_seq_spins,
                seq_retry_count,
                last_seq,
                tenant_count = header.tenant_count,
                ilk_count = header.ilk_count,
                ich_count = header.ich_count,
                ich_mapping_count = header.ich_mapping_count,
                ilk_alias_count = header.ilk_alias_count,
                "sdk identity shm read timed out under seqlock"
            );
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        last_seq = s1;
        if s1 & 1 != 0 {
            odd_seq_spins = odd_seq_spins.saturating_add(1);
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let mappings = read_slice::<IchMappingEntry>(
            mmap,
            layout.ich_mapping_offset,
            layout.limits.max_ich_mappings() as usize,
        )
        .ok_or(IdentityShmError::InvalidShmHeader)?;
        let resolved = resolve_ich_mapping_from_entries(mappings, channel_type, address, tenant_id);
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(resolved);
        }
        seq_retry_count = seq_retry_count.saturating_add(1);
        last_seq = s2;
    }
}

fn read_ich_options_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
) -> Result<Vec<IdentityIchOption>, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            // Same loud timeout its sibling reader (resolve_ich_mapping) emits — this listing
            // backs SY.cloud's first-login lookup by email, and a silent SeqLockTimeout there
            // reads as an undiagnosable outage during identity write churn.
            tracing::warn!(
                elapsed_us = start.elapsed().as_micros() as u64,
                ilk_count = header.ilk_count,
                ich_count = header.ich_count,
                "sdk identity shm ich-options read timed out under seqlock"
            );
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let max_ilks = usize::min(header.ilk_count as usize, layout.limits.max_ilks as usize);
        let max_ichs = usize::min(header.ich_count as usize, layout.limits.max_ichs() as usize);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, layout.limits.max_ilks as usize)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        let ichs =
            read_slice::<IchEntry>(mmap, layout.ich_offset, layout.limits.max_ichs() as usize)
                .ok_or(IdentityShmError::InvalidShmHeader)?;
        let ilk_snapshot = ilks[..max_ilks].to_vec();
        let ich_snapshot = ichs[..max_ichs].to_vec();

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(build_ich_options(&ilk_snapshot, &ich_snapshot));
        }
    }
}

fn read_ilk_options_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
) -> Result<IdentityIlkSnapshot, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let max_ilks = usize::min(header.ilk_count as usize, layout.limits.max_ilks as usize);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, layout.limits.max_ilks as usize)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        let snapshot = ilks[..max_ilks]
            .iter()
            .filter(|entry| entry.flags & FLAG_ACTIVE != 0)
            .map(identity_ilk_option_from_entry)
            .collect::<Vec<_>>();

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(IdentityIlkSnapshot {
                seq: s1,
                ilks: snapshot,
            });
        }
    }
}

fn read_ilk_aliases_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
) -> Result<Vec<IdentityIlkAlias>, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let max_aliases = layout.limits.max_ilk_aliases as usize;
        let used = usize::min(header.ilk_alias_count as usize, max_aliases);
        let entries = read_slice::<IlkAliasEntry>(mmap, layout.ilk_alias_offset, max_aliases)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        let snapshot = entries[..used]
            .iter()
            .filter(|entry| entry.flags & FLAG_ACTIVE != 0)
            .copied()
            .collect::<Vec<_>>();

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(snapshot
                .iter()
                .map(|entry| IdentityIlkAlias {
                    old_ilk_id: prefixed_uuid_from_bytes("ilk", entry.old_ilk_id),
                    canonical_ilk_id: prefixed_uuid_from_bytes("ilk", entry.canonical_ilk_id),
                    expires_at_ms: entry.expires_at,
                })
                .collect());
        }
    }
}

fn read_resolved_identity_option_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Result<Option<ResolvedIdentityOption>, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let mappings = read_slice::<IchMappingEntry>(
            mmap,
            layout.ich_mapping_offset,
            layout.limits.max_ich_mappings() as usize,
        )
        .ok_or(IdentityShmError::InvalidShmHeader)?;
        let mapping =
            resolve_ich_mapping_details_from_entries(mappings, channel_type, address, tenant_id);

        let max_ilks = usize::min(header.ilk_count as usize, layout.limits.max_ilks as usize);
        let max_ichs = usize::min(header.ich_count as usize, layout.limits.max_ichs() as usize);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, layout.limits.max_ilks as usize)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        let ichs =
            read_slice::<IchEntry>(mmap, layout.ich_offset, layout.limits.max_ichs() as usize)
                .ok_or(IdentityShmError::InvalidShmHeader)?;
        let resolved = mapping.and_then(|(ich_id, ilk_id)| {
            build_resolved_identity_option(&ilks[..max_ilks], &ichs[..max_ichs], ich_id, ilk_id)
        });

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(resolved);
        }
    }
}

/// The status byte of the tenant's live entry, or `None` when it has none.
fn read_tenant_status_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    tenant_id: [u8; 16],
) -> Result<Option<u8>, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let max_tenants = usize::min(
            header.tenant_count as usize,
            layout.limits.max_tenants as usize,
        );
        let tenants = read_slice::<TenantEntry>(
            mmap,
            layout.tenant_offset,
            layout.limits.max_tenants as usize,
        )
        .ok_or(IdentityShmError::InvalidShmHeader)?;
        let status = tenants[..max_tenants]
            .iter()
            .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.tenant_id == tenant_id)
            .map(|entry| entry.status);

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(status);
        }
    }
}

fn read_ilk_exists_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Result<bool, IdentityShmError> {
    let start = StdInstant::now();
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let max_ilks = usize::min(header.ilk_count as usize, layout.limits.max_ilks as usize);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, layout.limits.max_ilks as usize)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        let exists = ilks[..max_ilks]
            .iter()
            .any(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id);

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(exists);
        }
    }
}

fn is_region_valid(mmap: &[u8]) -> bool {
    let Some(magic_bytes) = mmap.get(0..4) else {
        return false;
    };
    let Ok(magic_bytes) = <[u8; 4]>::try_from(magic_bytes) else {
        return false;
    };
    let magic = u32::from_ne_bytes(magic_bytes);
    match magic {
        IDENTITY_MAGIC => header_ref::<IdentityHeader>(mmap, 0)
            .is_some_and(|header| header.version == IDENTITY_VERSION),
        _ => false,
    }
}

fn resolve_ich_mapping_from_entries(
    mappings: &[IchMappingEntry],
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Option<[u8; 16]> {
    resolve_ich_mapping_details_from_entries(mappings, channel_type, address, tenant_id)
        .map(|(_, ilk_id)| ilk_id)
}

fn resolve_ich_mapping_details_from_entries(
    mappings: &[IchMappingEntry],
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> Option<([u8; 16], [u8; 16])> {
    if mappings.is_empty() {
        return None;
    }
    let tenant_bytes = tenant_id_to_bytes(tenant_id);
    let hash = compute_ich_hash(channel_type, address, tenant_bytes);
    let table_len = mappings.len();
    let mut idx = (hash as usize) % table_len;
    for _ in 0..table_len {
        let entry = mappings[idx];
        if entry.flags == 0 {
            return None;
        }
        if entry.flags & ICH_MAP_FLAG_TOMBSTONE != 0 {
            idx = (idx + 1) % table_len;
            continue;
        }
        if entry.flags & ICH_MAP_FLAG_OCCUPIED != 0
            && entry.hash == hash
            && fixed_str_matches(&entry.channel_type, channel_type)
            && fixed_str_matches(&entry.address, address)
            && entry.tenant_id == tenant_bytes
        {
            return Some((entry.ich_id, entry.ilk_id));
        }
        idx = (idx + 1) % table_len;
    }
    None
}

fn fixed_str_matches(buf: &[u8], value: &str) -> bool {
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).unwrap_or("") == value
}

fn fixed_str_to_string(buf: &[u8]) -> String {
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end])
        .unwrap_or("")
        .trim()
        .to_string()
}

fn prefixed_uuid_from_bytes(prefix: &str, bytes: [u8; 16]) -> String {
    format!("{prefix}:{}", Uuid::from_bytes(bytes))
}

fn sha256_bytes_to_hex(bytes: &[u8; 32]) -> String {
    bytes_to_hex(bytes)
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn sha256_bytes_is_zero(bytes: &[u8; 32]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn definition_hashes_from_ilk(
    ilk: &IlkEntry,
) -> (Option<String>, Vec<String>, Vec<String>, Option<String>) {
    let role_hash =
        (!sha256_bytes_is_zero(&ilk.role_hash)).then(|| sha256_bytes_to_hex(&ilk.role_hash));
    let skill_count = usize::min(ilk.skill_count as usize, IDENTITY_DEFINITION_MAX_SKILLS);
    let handbook_count = usize::min(
        ilk.handbook_count as usize,
        IDENTITY_DEFINITION_MAX_HANDBOOKS,
    );
    let skill_hashes = ilk.skill_hashes[..skill_count]
        .iter()
        .map(sha256_bytes_to_hex)
        .collect();
    let handbook_hashes = ilk.handbook_hashes[..handbook_count]
        .iter()
        .map(sha256_bytes_to_hex)
        .collect();
    let personality_hash = (!sha256_bytes_is_zero(&ilk.personality_hash))
        .then(|| sha256_bytes_to_hex(&ilk.personality_hash));
    (role_hash, skill_hashes, handbook_hashes, personality_hash)
}

fn identity_ilk_option_from_entry(ilk: &IlkEntry) -> IdentityIlkOption {
    let (role_hash, skill_hashes, handbook_hashes, personality_hash) =
        definition_hashes_from_ilk(ilk);
    IdentityIlkOption {
        ilk_id: prefixed_uuid_from_bytes("ilk", ilk.ilk_id),
        tenant_id: prefixed_uuid_from_bytes("tnt", ilk.tenant_id),
        display_name: {
            let value = fixed_str_to_string(&ilk.display_name);
            (!value.is_empty()).then_some(value)
        },
        handler_node: {
            let value = fixed_str_to_string(&ilk.handler_node);
            (!value.is_empty()).then_some(value)
        },
        registration_status: registration_status_from_shm(ilk.registration_status),
        ilk_type: ilk_type_from_shm(ilk.ilk_type),
        role_hash,
        skill_hashes,
        handbook_hashes,
        personality_hash,
        is_virtual: ilk.flags & ILK_FLAG_VIRTUAL != 0,
        works_for: ilk
            .works_for
            .iter()
            .any(|byte| *byte != 0)
            .then(|| prefixed_uuid_from_bytes("ilk", ilk.works_for)),
        work_role: work_role_from_shm(ilk.work_role).map(str::to_string),
        document_hash: document_hash_from_shm(&ilk.document_hash),
    }
}

/// An ILK's document's hash prefix (a person's, a capability's door's or a legal entity's) as 16
/// lowercase hex; `None` for all zeros (none).
fn document_hash_from_shm(bytes: &[u8; 8]) -> Option<String> {
    bytes
        .iter()
        .any(|byte| *byte != 0)
        .then(|| bytes_to_hex(bytes))
}

/// A `work_role` byte's name; `None` for none (0) and for any byte no writer of this version
/// writes.
fn work_role_from_shm(value: u8) -> Option<&'static str> {
    match value {
        SHM_WORK_ROLE_CONSCIOUS => Some("conscious"),
        SHM_WORK_ROLE_CHANNEL => Some("channel"),
        SHM_WORK_ROLE_AGENT => Some("agent"),
        SHM_WORK_ROLE_CONNECTOR => Some("connector"),
        SHM_WORK_ROLE_CAPABILITY => Some("capability"),
        _ => None,
    }
}

fn ilk_type_from_shm(value: u8) -> String {
    match value {
        SHM_ILK_TYPE_HUMAN => "human",
        SHM_ILK_TYPE_AGENT => "agent",
        SHM_ILK_TYPE_SYSTEM => "system",
        SHM_ILK_TYPE_LEGAL_ENTITY => "legal_entity",
        _ => "unknown",
    }
    .to_string()
}

/// The tenant status codes SY.identity writes (0 pending, 1 active, 2 suspended).
fn tenant_status_from_shm(value: u8) -> String {
    match value {
        0 => "pending",
        1 => "active",
        2 => "suspended",
        _ => "unknown",
    }
    .to_string()
}

fn registration_status_from_shm(value: u8) -> String {
    match value {
        SHM_REG_STATUS_TEMPORARY => "temporary",
        SHM_REG_STATUS_PARTIAL => "partial",
        SHM_REG_STATUS_COMPLETE => "complete",
        _ => "unknown",
    }
    .to_string()
}

fn build_ich_options(ilks: &[IlkEntry], ichs: &[IchEntry]) -> Vec<IdentityIchOption> {
    let mut ilk_map: std::collections::HashMap<[u8; 16], IdentityIlkOption> =
        std::collections::HashMap::new();
    for ilk in ilks {
        if ilk.flags & FLAG_ACTIVE == 0 {
            continue;
        }
        ilk_map.insert(ilk.ilk_id, identity_ilk_option_from_entry(ilk));
    }

    let mut grouped: std::collections::BTreeMap<(String, String, String), IdentityIchOption> =
        std::collections::BTreeMap::new();
    for ich in ichs {
        if ich.flags & FLAG_ACTIVE == 0 {
            continue;
        }
        let ich_id = prefixed_uuid_from_bytes("ich", ich.ich_id);
        let channel_type = fixed_str_to_string(&ich.channel_type);
        let address = fixed_str_to_string(&ich.address);
        if ich_id.is_empty() || channel_type.is_empty() || address.is_empty() {
            continue;
        }
        let ilk = ilk_map.get(&ich.ilk_id).cloned();
        let entry = grouped
            .entry((ich_id.clone(), channel_type.clone(), address.clone()))
            .or_insert_with(|| IdentityIchOption {
                ich_id: ich_id.clone(),
                channel_type: channel_type.clone(),
                address: address.clone(),
                scope: prefixed_uuid_from_bytes("tnt", ich.tenant_id),
                is_primary: ich.is_primary != 0,
                owner_l2_name: {
                    let value = fixed_str_to_string(&ich.owner_l2_name);
                    (!value.is_empty()).then_some(value)
                },
                enabled: ich.enabled != 0,
                ilks: Vec::new(),
            });
        entry.is_primary = entry.is_primary || ich.is_primary != 0;
        if entry.owner_l2_name.is_none() {
            let value = fixed_str_to_string(&ich.owner_l2_name);
            if !value.is_empty() {
                entry.owner_l2_name = Some(value);
            }
        }
        entry.enabled = entry.enabled || ich.enabled != 0;
        if let Some(ilk) = ilk {
            if !entry
                .ilks
                .iter()
                .any(|candidate| candidate.ilk_id == ilk.ilk_id)
            {
                entry.ilks.push(ilk);
            }
        }
    }

    let mut out: Vec<_> = grouped.into_values().collect();
    for option in &mut out {
        option.ilks.sort_by(|a, b| {
            a.ilk_id
                .cmp(&b.ilk_id)
                .then_with(|| a.display_name.cmp(&b.display_name))
        });
    }
    out.sort_by(|a, b| {
        a.channel_type
            .cmp(&b.channel_type)
            .then_with(|| a.address.cmp(&b.address))
            .then_with(|| a.ich_id.cmp(&b.ich_id))
    });
    out
}

fn build_resolved_identity_option(
    ilks: &[IlkEntry],
    ichs: &[IchEntry],
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
) -> Option<ResolvedIdentityOption> {
    let ilk = ilks
        .iter()
        .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id)?;
    let ich = ichs.iter().find(|entry| {
        entry.flags & FLAG_ACTIVE != 0 && entry.ich_id == ich_id && entry.ilk_id == ilk_id
    })?;
    let channel_type = fixed_str_to_string(&ich.channel_type);
    let address = fixed_str_to_string(&ich.address);
    if channel_type.is_empty() || address.is_empty() {
        return None;
    }
    Some(ResolvedIdentityOption {
        ich_id: prefixed_uuid_from_bytes("ich", ich.ich_id),
        channel_type,
        address,
        is_primary: ich.is_primary != 0,
        owner_l2_name: {
            let value = fixed_str_to_string(&ich.owner_l2_name);
            (!value.is_empty()).then_some(value)
        },
        enabled: ich.enabled != 0,
        ilk: identity_ilk_option_from_entry(ilk),
    })
}

fn compute_ich_hash(channel_type: &str, address: &str, tenant_id: [u8; 16]) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET_BASIS;
    for b in channel_type.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash ^= 0xff;
    hash = hash.wrapping_mul(FNV_PRIME);
    for b in address.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash ^= 0xfe;
    hash = hash.wrapping_mul(FNV_PRIME);
    for b in tenant_id {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Convert a prefixed UUID string (`tnt:<uuid>`) to raw bytes, or return zeroes.
fn tenant_id_to_bytes(tenant_id: &str) -> [u8; 16] {
    let s = tenant_id.trim();
    let s = s.strip_prefix("tnt:").unwrap_or(s);
    Uuid::parse_str(s)
        .map(|u| *u.as_bytes())
        .unwrap_or([0u8; 16])
}

fn layout_identity(limits: IdentityRegionLimits) -> IdentityRegionLayout {
    let max_tenants = limits.max_tenants as usize;
    let max_ilks = limits.max_ilks as usize;
    let max_ichs = limits.max_ichs() as usize;
    let max_ich_mappings = limits.max_ich_mappings() as usize;
    let max_ilk_aliases = limits.max_ilk_aliases as usize;
    let max_vocabulary = limits.max_vocabulary as usize;

    let header_size = size_of::<IdentityHeader>();
    let tenant_size = size_of::<TenantEntry>() * max_tenants;
    let ilk_size = size_of::<IlkEntry>() * max_ilks;
    let ich_size = size_of::<IchEntry>() * max_ichs;
    let mapping_size = size_of::<IchMappingEntry>() * max_ich_mappings;
    let alias_size = size_of::<IlkAliasEntry>() * max_ilk_aliases;
    let vocabulary_size = size_of::<VocabularyEntry>() * max_vocabulary;

    let header_offset = 0;
    let tenant_offset = align_up(header_offset + header_size, REGION_ALIGNMENT);
    let ilk_offset = align_up(tenant_offset + tenant_size, REGION_ALIGNMENT);
    let ich_offset = align_up(ilk_offset + ilk_size, REGION_ALIGNMENT);
    let ich_mapping_offset = align_up(ich_offset + ich_size, REGION_ALIGNMENT);
    let ilk_alias_offset = align_up(ich_mapping_offset + mapping_size, REGION_ALIGNMENT);
    let vocabulary_offset = align_up(ilk_alias_offset + alias_size, REGION_ALIGNMENT);
    let total_len = align_up(vocabulary_offset + vocabulary_size, REGION_ALIGNMENT);

    IdentityRegionLayout {
        header_offset,
        tenant_offset,
        ilk_offset,
        ich_offset,
        ich_mapping_offset,
        ilk_alias_offset,
        total_len,
        limits,
    }
}

fn align_up(value: usize, align: usize) -> usize {
    if align == 0 {
        value
    } else {
        (value + (align - 1)) & !(align - 1)
    }
}

fn header_ref<T>(mmap: &[u8], offset: usize) -> Option<&T> {
    let size = size_of::<T>();
    if offset.checked_add(size)? > mmap.len() {
        return None;
    }
    let ptr = mmap.as_ptr().wrapping_add(offset) as *const T;
    if !(ptr as usize).is_multiple_of(std::mem::align_of::<T>()) {
        return None;
    }
    Some(unsafe { &*ptr })
}

fn read_slice<T>(mmap: &[u8], offset: usize, len: usize) -> Option<&[T]> {
    let elem = size_of::<T>();
    let bytes = len.checked_mul(elem)?;
    if offset.checked_add(bytes)? > mmap.len() {
        return None;
    }
    let ptr = mmap.as_ptr().wrapping_add(offset) as *const T;
    if !(ptr as usize).is_multiple_of(std::mem::align_of::<T>()) {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

fn parse_prefixed_uuid(value: &str, prefix: &str) -> Result<Uuid, IdentityShmError> {
    let trimmed = value.trim();
    let expected = format!("{prefix}:");
    if !trimmed.starts_with(&expected) {
        return Err(IdentityShmError::InvalidChannelInput);
    }
    Uuid::parse_str(&trimmed[expected.len()..]).map_err(|_| IdentityShmError::InvalidChannelInput)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry held by `ilk`, disabled as identity makes every person's: it enables only an
    /// address an IO serves for an ED.
    fn ich(ich_id: &str, channel: &str, address: &str, scope: &str, ilk: &str) -> Value {
        serde_json::json!({
            "ich_id": ich_id, "channel_type": channel, "address": address, "scope": scope,
            "is_primary": false, "owner_l2_name": null, "enabled": false,
            "ilks": [{"ilk_id": ilk, "tenant_id": scope, "display_name": null, "handler_node": null,
                      "registration_status": "complete", "ilk_type": "human"}]
        })
    }

    fn parsed(entries: Vec<Value>) -> Vec<IdentityIchOption> {
        entries
            .into_iter()
            .map(|entry| serde_json::from_value(entry).expect("an ICH option"))
            .collect()
    }

    /// A person's channels, none of them enabled (FINDINGS A-114): the primary one in the channel
    /// and tenant, else the lowest `ich_id`.
    #[test]
    fn a_persons_address_is_the_primary_one_in_the_channel_and_tenant() {
        let mut primary = ich("ich:b", "email", "ana@acme.example", "tnt:1", "ilk:ana");
        primary["is_primary"] = serde_json::json!(true);
        let options = parsed(vec![
            ich(
                "ich:a",
                "email",
                "ana.other@acme.example",
                "tnt:1",
                "ilk:ana",
            ),
            primary,
            ich(
                "ich:1",
                "email",
                "ana@elsewhere.example",
                "tnt:2",
                "ilk:ana",
            ),
            ich("ich:2", "whatsapp", "+5491100000000", "tnt:1", "ilk:ana"),
            ich("ich:3", "email", "bob@acme.example", "tnt:1", "ilk:bob"),
        ]);
        let address = |person: &str| person_address(&options, "email", "tnt:1", person);
        assert_eq!(address("ilk:ana").as_deref(), Some("ana@acme.example"));
        assert_eq!(address("ilk:bob").as_deref(), Some("bob@acme.example"));
        assert_eq!(address("ilk:carla"), None);

        let no_primary: Vec<IdentityIchOption> = options
            .iter()
            .filter(|option| option.ich_id != "ich:b")
            .cloned()
            .collect();
        assert_eq!(
            person_address(&no_primary, "email", "tnt:1", "ilk:ana").as_deref(),
            Some("ana.other@acme.example"),
            "the lowest ich_id"
        );
    }

    /// SY.identity's order (docs/digital-executive-v1-writes-first.md §4): an ED's address in the
    /// root scope, the one its IO serves (enabled) first, then a Fluxbee Cloud login for mail, then
    /// the tenant's.
    #[test]
    fn an_eds_address_and_a_cloud_login_come_before_the_tenants() {
        const ROOT: &str = DEFAULT_ROOT_TENANT_ID;
        let mut ed = ich("ich:9", "email", "laura@ed.example", ROOT, "ilk:laura");
        ed["ilks"][0]["virtual"] = serde_json::json!(true);
        ed["enabled"] = serde_json::json!(true);
        let mut unserved = ich("ich:8", "email", "laura.old@ed.example", ROOT, "ilk:laura");
        unserved["ilks"][0]["virtual"] = serde_json::json!(true);
        let options = parsed(vec![
            ich("ich:1", "email", "laura@acme.example", "tnt:1", "ilk:laura"),
            ed,
            unserved,
            ich(
                "ich:2",
                "email",
                "juan.home@acme.example",
                "tnt:1",
                "ilk:juan",
            ),
            ich("ich:5", "cloud", "juan@acme.example", ROOT, "ilk:juan"),
            ich("ich:0", "email", "juan@root.example", ROOT, "ilk:juan"),
            ich("ich:6", "cloud", "pedro@acme.example", ROOT, "ilk:pedro"),
        ]);
        let address =
            |channel: &str, person: &str| person_address(&options, channel, "tnt:1", person);
        assert_eq!(
            address("email", "ilk:laura").as_deref(),
            Some("laura@ed.example"),
            "an ED's address, the one its IO serves"
        );
        assert_eq!(
            address("email", "ilk:juan").as_deref(),
            Some("juan@acme.example"),
            "a Fluxbee Cloud login; a root address that is no ED's is not one"
        );
        assert_eq!(
            address("email", "ilk:pedro").as_deref(),
            Some("pedro@acme.example")
        );
        assert_eq!(address("whatsapp", "ilk:pedro"), None, "a login is mail");
    }

    /// Shared with the Go SDK (go/fluxbee-go-sdk/testdata/system_ilk): a node that derives its own
    /// ILK in Go must get the one SY.identity seeds here, untrimmed.
    #[test]
    fn deterministic_system_ilk_id_matches_the_vectors_shared_with_go() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../go/fluxbee-go-sdk/testdata/system_ilk/vectors.json");
        let raw = std::fs::read_to_string(path).expect("read vectors");
        let fixture: serde_json::Value = serde_json::from_str(&raw).expect("decode vectors");
        let vectors = fixture["vectors"].as_array().expect("vectors");
        assert!(!vectors.is_empty());
        for vector in vectors {
            let name = vector["node_name"].as_str().expect("node_name");
            let ilk = vector["ilk"].as_str().expect("ilk");
            assert_eq!(deterministic_system_ilk_id(name), ilk, "{name:?}");
        }
    }

    #[test]
    fn permission_denied_lookup_is_treated_as_not_found() {
        let out =
            match Err::<Option<String>, _>(IdentityShmError::Nix(nix::errno::Errno::EACCES)) {
                Err(err) if is_permission_lookup_unavailable(&err) => Ok(None),
                Err(err) => Err(err),
                Ok(value) => Ok(value),
            }
            .expect("permission denied should degrade to lookup unavailable");
        assert_eq!(out, None);
    }

    /// The layout shared with `src/shm` and the Go SDK (go/fluxbee-go-sdk/testdata/identity_layout).
    #[test]
    fn the_ilk_entry_layout_matches_the_fixture_shared_with_src_shm_and_go() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json");
        let raw = std::fs::read_to_string(path).expect("read the layout");
        let fixture: serde_json::Value = serde_json::from_str(&raw).expect("decode the layout");
        assert_eq!(fixture["version"], serde_json::json!(IDENTITY_VERSION));
        assert_eq!(
            fixture["ilk_entry_size"],
            serde_json::json!(size_of::<IlkEntry>())
        );
        let offsets = [
            ("ilk_id", std::mem::offset_of!(IlkEntry, ilk_id)),
            ("ilk_type", std::mem::offset_of!(IlkEntry, ilk_type)),
            ("flags", std::mem::offset_of!(IlkEntry, flags)),
            ("tenant_id", std::mem::offset_of!(IlkEntry, tenant_id)),
            ("display_name", std::mem::offset_of!(IlkEntry, display_name)),
            ("handler_node", std::mem::offset_of!(IlkEntry, handler_node)),
            (
                "personality_hash",
                std::mem::offset_of!(IlkEntry, personality_hash),
            ),
            ("works_for", std::mem::offset_of!(IlkEntry, works_for)),
            ("work_role", std::mem::offset_of!(IlkEntry, work_role)),
            (
                "document_hash",
                std::mem::offset_of!(IlkEntry, document_hash),
            ),
        ];
        assert_eq!(
            fixture["offsets"].as_object().expect("offsets").len(),
            offsets.len()
        );
        for (field, offset) in offsets {
            assert_eq!(
                fixture["offsets"][field],
                serde_json::json!(offset),
                "{field}"
            );
        }
        let roles = fixture["work_roles"].as_object().expect("work_roles");
        assert_eq!(roles.len(), 6);
        for (name, code) in roles {
            let code = code.as_u64().expect("a code") as u8;
            let expected = (name != "none").then_some(name.as_str());
            assert_eq!(work_role_from_shm(code), expected, "{name}");
        }
        assert_eq!(work_role_from_shm(6), None);
    }

    #[test]
    fn whom_an_ilk_works_for_reads_from_its_entry_and_is_absent_when_nobody() {
        let entry = |works_for: [u8; 16], work_role: u8| IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440011")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_AGENT,
            registration_status: SHM_REG_STATUS_COMPLETE,
            flags: FLAG_ACTIVE,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("IO.wapp.ed4qm7k2xa@worker1"),
            handler_node: encode_fixed::<128>("IO.wapp.ed4qm7k2xa@worker1"),
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for,
            work_role,
            _pad1: [0; 7],
            document_hash: [0; 8],
        };
        let laura = Uuid::parse_str("5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a").unwrap();
        for (code, role) in [
            (SHM_WORK_ROLE_CONSCIOUS, "conscious"),
            (SHM_WORK_ROLE_CHANNEL, "channel"),
            (SHM_WORK_ROLE_AGENT, "agent"),
            (SHM_WORK_ROLE_CONNECTOR, "connector"),
            (SHM_WORK_ROLE_CAPABILITY, "capability"),
        ] {
            let part = identity_ilk_option_from_entry(&entry(laura.into_bytes(), code));
            assert_eq!(
                part.works_for.as_deref(),
                Some("ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a")
            );
            assert_eq!(part.work_role.as_deref(), Some(role));
            let json = serde_json::to_value(&part).unwrap();
            assert_eq!(
                json["works_for"],
                serde_json::json!("ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a")
            );
            assert_eq!(json["work_role"], serde_json::json!(role));
        }
        // Nobody: zeros and no role, absent on the wire, and so read back.
        let alone = identity_ilk_option_from_entry(&entry([0; 16], 0));
        assert_eq!(alone.works_for, None);
        assert_eq!(alone.work_role, None);
        let json = serde_json::to_value(&alone).unwrap();
        assert!(json.get("works_for").is_none());
        assert!(json.get("work_role").is_none());
        let back: IdentityIlkOption = serde_json::from_value(json).unwrap();
        assert_eq!(back, alone);
        // A capability of every ED of its tenant: a role, and nobody.
        let for_every_ed =
            identity_ilk_option_from_entry(&entry([0; 16], SHM_WORK_ROLE_CAPABILITY));
        assert_eq!(for_every_ed.works_for, None);
        assert_eq!(for_every_ed.work_role.as_deref(), Some("capability"));
        let json = serde_json::to_value(&for_every_ed).unwrap();
        assert!(json.get("works_for").is_none());
        assert_eq!(json["work_role"], serde_json::json!("capability"));
        // A byte no writer of this version writes reads as no role.
        let unknown = identity_ilk_option_from_entry(&entry(laura.into_bytes(), 9));
        assert_eq!(unknown.work_role, None);
    }

    /// A person's document's hash prefix (docs/digital-executive-v1-stage-2.md §1.2): its 8 bytes
    /// read as their 16 lowercase hex, which name the document's file; all zeros read as none,
    /// absent on the wire.
    #[test]
    fn a_persons_document_hash_reads_as_its_16_hex_and_zeros_as_none() {
        let entry = |document_hash: [u8; 8]| IlkEntry {
            ilk_id: Uuid::parse_str("5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: SHM_REG_STATUS_COMPLETE,
            flags: FLAG_ACTIVE | ILK_FLAG_VIRTUAL,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Laura Gómez"),
            handler_node: [0; 128],
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0; 16],
            work_role: 0,
            _pad1: [0; 7],
            document_hash,
        };

        let laura = identity_ilk_option_from_entry(&entry([
            0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f, 0x60, 0xff,
        ]));
        assert_eq!(laura.document_hash.as_deref(), Some("0a1b2c3d4e5f60ff"));
        let json = serde_json::to_value(&laura).unwrap();
        assert_eq!(json["document_hash"], serde_json::json!("0a1b2c3d4e5f60ff"));
        let back: IdentityIlkOption = serde_json::from_value(json).unwrap();
        assert_eq!(back, laura);
        // One byte is enough to name a document.
        let mut low = [0u8; 8];
        low[7] = 1;
        assert_eq!(
            identity_ilk_option_from_entry(&entry(low))
                .document_hash
                .as_deref(),
            Some("0000000000000001")
        );

        // None: zeros, absent on the wire, and so read back.
        let none = identity_ilk_option_from_entry(&entry([0; 8]));
        assert_eq!(none.document_hash, None);
        let json = serde_json::to_value(&none).unwrap();
        assert!(json.get("document_hash").is_none());
        let back: IdentityIlkOption = serde_json::from_value(json).unwrap();
        assert_eq!(back, none);
    }

    #[test]
    fn the_virtual_bit_reads_as_a_virtual_person_and_nothing_else() {
        let entry = |flags: u16| IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440009")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: SHM_REG_STATUS_COMPLETE,
            flags,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Laura"),
            handler_node: [0; 128],
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0; 8],
        };
        let person = identity_ilk_option_from_entry(&entry(FLAG_ACTIVE));
        let virtual_person = identity_ilk_option_from_entry(&entry(FLAG_ACTIVE | ILK_FLAG_VIRTUAL));
        assert!(!person.is_virtual);
        assert!(virtual_person.is_virtual);
        // Both stay people: the flag changes no type.
        assert_eq!(person.ilk_type, "human");
        assert_eq!(virtual_person.ilk_type, "human");
        // The field is `virtual` on the wire, and absent when false.
        let json = serde_json::to_value(&virtual_person).unwrap();
        assert_eq!(json["virtual"], serde_json::json!(true));
        assert!(serde_json::to_value(&person)
            .unwrap()
            .get("virtual")
            .is_none());
        // The bit is not one the node, route and hive tables use.
        assert_eq!(ILK_FLAG_VIRTUAL & 0x001f, 0);
    }

    #[test]
    fn build_ich_options_groups_candidates_by_ich_entry() {
        let ilk_a = IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: SHM_REG_STATUS_COMPLETE,
            flags: FLAG_ACTIVE,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Alice"),
            handler_node: encode_fixed::<128>("SY.frontdesk.gov@motherbee"),
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0; 8],
        };
        let mut skill_hashes = [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS];
        skill_hashes[0] = [0xcd; 32];
        let mut handbook_hashes = [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS];
        handbook_hashes[0] = [0xef; 32];
        let ilk_b = IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440001")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_AGENT,
            registration_status: SHM_REG_STATUS_PARTIAL,
            flags: FLAG_ACTIVE,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Support bot"),
            handler_node: encode_fixed::<128>("AI.helper@motherbee"),
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0xab; 32],
            skill_hashes,
            skill_count: 1,
            handbook_count: 1,
            handbook_hashes,
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0; 8],
        };
        let ich_primary = IchEntry {
            ich_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440010")
                .unwrap()
                .into_bytes(),
            ilk_id: ilk_a.ilk_id,
            tenant_id: [0; 16],
            channel_type: encode_fixed::<ICH_CHANNEL_TYPE_MAX_LEN>("whatsapp"),
            address: encode_fixed::<ICH_ADDRESS_MAX_LEN>("5491112345678"),
            flags: FLAG_ACTIVE,
            owner_l2_name: encode_fixed::<128>("IO.whatsapp@motherbee"),
            is_primary: 1,
            enabled: 1,
            _pad0: [0; 5],
            added_at: 0,
        };
        let ich_same = IchEntry {
            ich_id: ich_primary.ich_id,
            ilk_id: ilk_b.ilk_id,
            tenant_id: [0; 16],
            channel_type: encode_fixed::<ICH_CHANNEL_TYPE_MAX_LEN>("whatsapp"),
            address: encode_fixed::<ICH_ADDRESS_MAX_LEN>("5491112345678"),
            flags: FLAG_ACTIVE,
            owner_l2_name: encode_fixed::<128>("IO.whatsapp@motherbee"),
            is_primary: 0,
            enabled: 1,
            _pad0: [0; 5],
            added_at: 0,
        };

        let options = build_ich_options(&[ilk_a, ilk_b], &[ich_primary, ich_same]);
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].channel_type, "whatsapp");
        assert_eq!(options[0].address, "5491112345678");
        assert!(options[0].is_primary);
        assert_eq!(
            options[0].owner_l2_name.as_deref(),
            Some("IO.whatsapp@motherbee")
        );
        assert!(options[0].enabled);
        assert_eq!(options[0].ilks.len(), 2);
        assert_eq!(
            options[0].ilks[0].ilk_id,
            "ilk:550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(
            options[0].ilks[1].ilk_id,
            "ilk:550e8400-e29b-41d4-a716-446655440001"
        );
        let expected_role_hash = "ab".repeat(32);
        assert_eq!(
            options[0].ilks[1].role_hash.as_deref(),
            Some(expected_role_hash.as_str())
        );
        assert_eq!(options[0].ilks[1].skill_hashes, vec!["cd".repeat(32)]);
        assert_eq!(options[0].ilks[1].handbook_hashes, vec!["ef".repeat(32)]);
    }

    #[test]
    fn build_resolved_identity_option_returns_exact_match_metadata() {
        let ilk = IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440000")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: SHM_REG_STATUS_TEMPORARY,
            flags: FLAG_ACTIVE,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Alice"),
            handler_node: encode_fixed::<128>("SY.frontdesk.gov@motherbee"),
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0; 8],
        };
        let ich = IchEntry {
            ich_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440010")
                .unwrap()
                .into_bytes(),
            ilk_id: ilk.ilk_id,
            tenant_id: [0; 16],
            channel_type: encode_fixed::<ICH_CHANNEL_TYPE_MAX_LEN>("api"),
            address: encode_fixed::<ICH_ADDRESS_MAX_LEN>("crm:123"),
            flags: FLAG_ACTIVE,
            owner_l2_name: encode_fixed::<128>("IO.api@motherbee"),
            is_primary: 1,
            enabled: 1,
            _pad0: [0; 5],
            added_at: 0,
        };

        let resolved = build_resolved_identity_option(&[ilk], &[ich], ich.ich_id, ilk.ilk_id)
            .expect("resolved");

        assert_eq!(resolved.ich_id, "ich:550e8400-e29b-41d4-a716-446655440010");
        assert_eq!(resolved.channel_type, "api");
        assert_eq!(resolved.address, "crm:123");
        assert!(resolved.is_primary);
        assert!(resolved.enabled);
        assert_eq!(resolved.owner_l2_name.as_deref(), Some("IO.api@motherbee"));
        assert_eq!(
            resolved.ilk.ilk_id,
            "ilk:550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(resolved.ilk.registration_status, "temporary");
        assert_eq!(resolved.ilk.display_name.as_deref(), Some("Alice"));
    }

    #[test]
    fn read_tenant_exists_returns_true_for_active_tenant() {
        let header = IdentityHeader {
            magic: IDENTITY_MAGIC,
            version: IDENTITY_VERSION,
            seq: AtomicU64::new(0),
            tenant_count: 1,
            ilk_count: 0,
            ich_count: 0,
            ich_mapping_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 0,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 4,
            max_ich_mappings: 8,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
            updated_at: 0,
            heartbeat: 0,
            owner_uuid: [0; 16],
            owner_pid: 0,
            is_primary: 1,
            _pad0: [0; 3],
            hive_id: [0; 64],
            hive_id_len: 0,
            _reserved: [0; 6],
        };
        let tenant = TenantEntry {
            tenant_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440010")
                .unwrap()
                .into_bytes(),
            name: encode_fixed::<128>("ACME"),
            domain: [0; 128],
            status: 1,
            flags: FLAG_ACTIVE,
            _pad0: [0; 5],
            max_ilks: 10,
            sponsor_tenant_id: [0; 16],
            created_at: 0,
            updated_at: 0,
        };
        let layout = layout_identity(IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
        });
        let mut mmap = vec![0u8; layout.total_len];
        write_struct(&mut mmap, layout.header_offset, &header);
        write_struct(&mut mmap, layout.tenant_offset, &tenant);

        let status =
            read_tenant_status_from_region(&header, &mmap, &layout, tenant.tenant_id).unwrap();
        assert_eq!(
            status.map(tenant_status_from_shm),
            Some(tenant_status_from_shm(tenant.status))
        );
        assert_eq!(
            read_tenant_status_from_region(&header, &mmap, &layout, [9u8; 16]).unwrap(),
            None
        );
    }

    #[test]
    fn parse_prefixed_uuid_accepts_tnt_prefix_for_tenants() {
        let parsed = parse_prefixed_uuid("tnt:550e8400-e29b-41d4-a716-446655440010", "tnt")
            .expect("tenant uuid");
        assert_eq!(
            parsed,
            Uuid::parse_str("550e8400-e29b-41d4-a716-446655440010").unwrap()
        );
    }

    #[test]
    fn read_ilk_exists_returns_true_for_active_ilk() {
        let header = IdentityHeader {
            magic: IDENTITY_MAGIC,
            version: IDENTITY_VERSION,
            seq: AtomicU64::new(0),
            tenant_count: 0,
            ilk_count: 1,
            ich_count: 0,
            ich_mapping_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 0,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 4,
            max_ich_mappings: 8,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
            updated_at: 0,
            heartbeat: 0,
            owner_uuid: [0; 16],
            owner_pid: 0,
            is_primary: 1,
            _pad0: [0; 3],
            hive_id: [0; 64],
            hive_id_len: 0,
            _reserved: [0; 6],
        };
        let ilk = IlkEntry {
            ilk_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440020")
                .unwrap()
                .into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: SHM_REG_STATUS_COMPLETE,
            flags: FLAG_ACTIVE,
            tenant_id: [0; 16],
            display_name: encode_fixed::<128>("Alice"),
            handler_node: [0; 128],
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0; 2],
            role_hash: [0; 32],
            skill_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 0,
            updated_at: 0,
            personality_hash: [0; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0; 8],
        };
        let layout = layout_identity(IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
        });
        let mut mmap = vec![0u8; layout.total_len];
        write_struct(&mut mmap, layout.header_offset, &header);
        write_struct(&mut mmap, layout.ilk_offset, &ilk);

        let exists = read_ilk_exists_from_region(&header, &mmap, &layout, ilk.ilk_id).unwrap();
        assert!(exists);
    }

    /// The alias region read as SY.identity writes it: each active entry, its two ids as the ILKs'
    /// are given, an inactive slot passed over, nothing past the header's count (FINDINGS A-507).
    #[test]
    fn read_ilk_aliases_lists_the_active_entries() {
        let header = IdentityHeader {
            magic: IDENTITY_MAGIC,
            version: IDENTITY_VERSION,
            seq: AtomicU64::new(0),
            tenant_count: 0,
            ilk_count: 0,
            ich_count: 0,
            ich_mapping_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 2,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 4,
            max_ich_mappings: 8,
            max_vocabulary: 0,
            max_ilk_aliases: 3,
            updated_at: 0,
            heartbeat: 0,
            owner_uuid: [0; 16],
            owner_pid: 0,
            is_primary: 1,
            _pad0: [0; 3],
            hive_id: [0; 64],
            hive_id_len: 0,
            _reserved: [0; 6],
        };
        let uuid = |value: &str| Uuid::parse_str(value).unwrap().into_bytes();
        let merged = IlkAliasEntry {
            old_ilk_id: uuid("550e8400-e29b-41d4-a716-446655440031"),
            canonical_ilk_id: uuid("550e8400-e29b-41d4-a716-446655440030"),
            expires_at: 1_765_700_000_000,
            flags: FLAG_ACTIVE,
            _reserved: [0; 22],
        };
        let inactive = IlkAliasEntry {
            old_ilk_id: uuid("550e8400-e29b-41d4-a716-446655440032"),
            flags: 0,
            ..merged
        };
        let past_the_count = IlkAliasEntry {
            old_ilk_id: uuid("550e8400-e29b-41d4-a716-446655440033"),
            ..merged
        };
        let layout = layout_identity(IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 3,
        });
        let entry = size_of::<IlkAliasEntry>();
        let mut mmap = vec![0u8; layout.total_len];
        write_struct(&mut mmap, layout.header_offset, &header);
        write_struct(&mut mmap, layout.ilk_alias_offset, &merged);
        write_struct(&mut mmap, layout.ilk_alias_offset + entry, &inactive);
        write_struct(
            &mut mmap,
            layout.ilk_alias_offset + 2 * entry,
            &past_the_count,
        );

        let aliases = read_ilk_aliases_from_region(&header, &mmap, &layout).unwrap();
        assert_eq!(
            aliases,
            vec![IdentityIlkAlias {
                old_ilk_id: "ilk:550e8400-e29b-41d4-a716-446655440031".to_string(),
                canonical_ilk_id: "ilk:550e8400-e29b-41d4-a716-446655440030".to_string(),
                expires_at_ms: 1_765_700_000_000,
            }]
        );
    }

    fn encode_fixed<const N: usize>(value: &str) -> [u8; N] {
        let mut out = [0u8; N];
        let bytes = value.as_bytes();
        let len = bytes.len().min(N);
        out[..len].copy_from_slice(&bytes[..len]);
        out
    }

    fn write_struct<T>(buffer: &mut [u8], offset: usize, value: &T) {
        let size = size_of::<T>();
        let end = offset + size;
        let src = unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size) };
        buffer[offset..end].copy_from_slice(src);
    }
}
