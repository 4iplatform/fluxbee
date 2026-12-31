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

use crate::usage_limit::{access_is_fresh, AiAccess};
use crate::NodeError;

pub const MSG_ILK_PROVISION: &str = "ILK_PROVISION";
pub const MSG_ILK_PROVISION_RESPONSE: &str = "ILK_PROVISION_RESPONSE";
pub const MSG_ILK_REGISTER: &str = "ILK_REGISTER";
/// The frontdesk's alone (docs/registration-by-capability-v1.md §5.1): a person it begins to
/// register goes from `temporary` to `registering`, and one whose registration it gives up goes
/// back. Each takes `{"ilk_id"}`.
pub const MSG_ILK_BEGIN_REGISTRATION: &str = "ILK_BEGIN_REGISTRATION";
pub const MSG_ILK_CANCEL_REGISTRATION: &str = "ILK_CANCEL_REGISTRATION";
pub const MSG_ILK_ADD_CHANNEL: &str = "ILK_ADD_CHANNEL";
pub const MSG_ILK_SET_DEFINITION: &str = "ILK_SET_DEFINITION";
pub const MSG_TNT_CREATE: &str = "TNT_CREATE";
pub const MSG_TNT_UPDATE: &str = "TNT_UPDATE";
pub const MSG_TNT_SET_SPONSOR: &str = "TNT_SET_SPONSOR";
pub const MSG_IDENTITY_METRICS: &str = "IDENTITY_METRICS";
const IDENTITY_MAGIC: u32 = 0x4A534944; // "JSID"
/// `src/shm/mod.rs` `IDENTITY_VERSION`: 10 since a channel has no switch
/// (docs/ich-and-identifiers-v1.md §11.2.1); 9 since an alias has no end and its entry holds when
/// its ILK merged (§11.2).
const IDENTITY_VERSION: u32 = 10;
const IDENTITY_DEFINITION_MAX_SKILLS: usize = 16;
const IDENTITY_DEFINITION_MAX_HANDBOOKS: usize = 8;
const REGION_ALIGNMENT: usize = 64;
const ICH_CHANNEL_TYPE_MAX_LEN: usize = 32;
const ICH_NODE_MAX_LEN: usize = 128;
const IDENTIFIER_TYPE_MAX_LEN: usize = 32;
const IDENTIFIER_MAX_LEN: usize = 256;
/// A slot of the identifier table that holds one (`src/shm/mod.rs` `IDENTIFIER_FLAG_OCCUPIED`). A
/// slot with no flag is free; any other is one an identifier was taken out of.
const IDENTIFIER_FLAG_OCCUPIED: u16 = 0x0001;
/// An identifier's `scope` bytes (`src/shm/mod.rs` `IDENTIFIER_SCOPE_*`).
const SHM_IDENTIFIER_SCOPE_INSTALLATION: u8 = 0;
const SHM_IDENTIFIER_SCOPE_TENANT: u8 = 1;
/// An identifier's `source` bytes (`src/shm/mod.rs` `IDENTIFIER_SOURCE_*`).
const SHM_IDENTIFIER_SOURCE_IO: u8 = 0;
const SHM_IDENTIFIER_SOURCE_EDIT: u8 = 1;
const SHM_IDENTIFIER_SOURCE_REGISTRATION: u8 = 2;
const FLAG_ACTIVE: u16 = 0x0001;
/// TenantEntry flags shared with SY.identity. These bits do not change the tenant's status.
pub const TENANT_AI_KNOWN: u16 = 0x0100;
pub const TENANT_AI_LIMITED: u16 = 0x0200;
pub const TENANT_AI_BLOCKED: u16 = 0x0400;
pub const TENANT_AI_MASK: u16 = TENANT_AI_KNOWN | TENANT_AI_LIMITED | TENANT_AI_BLOCKED;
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
/// A person the frontdesk is registering (docs/registration-by-capability-v1.md §5.1).
const SHM_REG_STATUS_REGISTERING: u8 = 3;
/// The registration status of a person nobody registered yet, as an `IdentityIlkOption` names it.
pub const REGISTRATION_STATUS_TEMPORARY: &str = "temporary";
/// The registration status of a person the frontdesk is registering.
pub const REGISTRATION_STATUS_REGISTERING: &str = "registering";

/// The scope of an identifier the whole installation answers for: an ED's own, and the verified
/// email of a Fluxbee Cloud account (docs/ich-and-identifiers-v1.md §3.2). Any other scope is a
/// tenant's id (`tnt:<uuid>`).
pub const INSTALLATION_SCOPE: &str = "installation";
/// How an identifier came (`PersonIdentifier::source`): a person's registration, a Fluxbee Cloud
/// signup or an ED's birth.
pub const IDENTIFIER_SOURCE_REGISTRATION: &str = "registration";
/// How an identifier came: a later edit of the person's data.
pub const IDENTIFIER_SOURCE_EDIT: &str = "edit";
/// How an identifier came: an IO wrote it, for who wrote a message, or for an ED's own identifier
/// that its node's login proved.
pub const IDENTIFIER_SOURCE_IO: &str = "io";
/// The type of a phone's identifier, the one type with a rule of its own (`canonical_identifier`).
pub const PHONE_IDENTIFIER_TYPE: &str = "phone";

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

/// An ILK merged into another (a registration's merge, `update_person`'s): from then on its id
/// answers the ILK it merged into, with no end, and identity holds no record of its own for it
/// (docs/ich-and-identifiers-v1.md §8). Who kept the merged id compares through the alias
/// (`canonical_ilk_from_*`, `same_person_from_*`, `person_names_from_*`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityIlkAlias {
    /// The merged ILK, `ilk:<uuid>`.
    pub old_ilk_id: String,
    /// The ILK it merged into, the one that stays, `ilk:<uuid>`.
    pub canonical_ilk_id: String,
    /// When it merged, in Unix milliseconds.
    pub merged_at_ms: u64,
}

/// The ILKs merged into another, read at once: who is who among the ILKs somebody kept
/// (docs/ich-and-identifiers-v1.md §8.4). Each merged ILK's id with the id of the ILK that stays,
/// both `ilk:<uuid>` in lower case. The one comparison for who kept an ILK (a case's person, a
/// conversation's): nobody rewrites the ILK it kept, and an alias has no end. With none, an ILK is
/// itself alone.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct IlkAliases(std::collections::BTreeMap<String, String>);

impl IlkAliases {
    /// With `old` merged into `stays`.
    pub fn insert(&mut self, old: &str, stays: &str) {
        self.0.insert(
            old.trim().to_ascii_lowercase(),
            stays.trim().to_ascii_lowercase(),
        );
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The ILK an id answers: the one a merged ILK points to, else the id itself, in lower case as
    /// identity writes it. One step: SY.identity writes an alias again when the ILK it points to
    /// merges.
    pub fn canonical(&self, ilk_id: &str) -> String {
        let wanted = ilk_id.trim().to_ascii_lowercase();
        match self.0.get(&wanted) {
            Some(canonical) => canonical.clone(),
            None => wanted,
        }
    }

    /// Whether two ILK ids are one person: the same ILK, or one merged into the other, or both
    /// into a third.
    pub fn same_person(&self, ilk_id: &str, other: &str) -> bool {
        self.canonical(ilk_id) == self.canonical(other)
    }

    /// A person's names: the ILK that stays, then every ILK merged into it. For a query over what
    /// was kept under any of them.
    pub fn names_of(&self, ilk_id: &str) -> Vec<String> {
        let canonical = self.canonical(ilk_id);
        let merged: Vec<String> = self
            .0
            .iter()
            .filter(|(_, target)| **target == canonical)
            .map(|(old, _)| old.clone())
            .collect();
        let mut names = vec![canonical];
        names.extend(merged);
        names
    }
}

impl FromIterator<IdentityIlkAlias> for IlkAliases {
    fn from_iter<T: IntoIterator<Item = IdentityIlkAlias>>(aliases: T) -> Self {
        let mut held = Self::default();
        for alias in aliases {
            held.insert(&alias.old_ilk_id, &alias.canonical_ilk_id);
        }
        held
    }
}

/// A channel: what a node connects (a mailbox, a Slack app, Fluxbee Cloud's door), of the ILK that
/// speaks through it (docs/ich-and-identifiers-v1.md §5). It holds no address and no switch: it
/// exists while its node connects it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityChannel {
    pub ich_id: String,
    pub channel_type: String,
    /// The ILK that speaks through the channel: the ED its node works for, or the node itself.
    pub ilk_id: String,
    /// The node that operates the channel, by its full name (`IO.x@hive`).
    pub node: String,
}

/// An identifier of a person: how a medium names them (an address, a workspace and its user, a
/// number), in a scope (docs/ich-and-identifiers-v1.md §3).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct PersonIdentifier {
    /// The medium's type: `email`, `slack`, `phone`.
    #[serde(rename = "type")]
    pub id_type: String,
    /// The identifier as it was written. A lookup ignores its letters' case.
    pub identifier: String,
    /// `installation` (`INSTALLATION_SCOPE`), or a tenant's id (`tnt:<uuid>`).
    pub scope: String,
    /// `registration`, `edit` or `io` (`IDENTIFIER_SOURCE_*`).
    pub source: String,
    /// When it was written, in Unix milliseconds.
    pub written_at_ms: u64,
}

/// What identity's shared memory holds of people and channels, read at once: the ILKs, the channels
/// nodes connect, each ILK's identifiers, and the ILKs merged into another. For a reader that lists
/// them or looks several things up in one go; one lookup has its own function (`who_writes_from_*`,
/// `identifiers_of_from_*`, `same_person_from_*`).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct IdentityDirectory {
    #[serde(default)]
    pub ilks: Vec<IdentityIlkOption>,
    #[serde(default)]
    pub channels: Vec<IdentityChannel>,
    /// Each ILK's identifiers, under its id (`ilk:<uuid>`, in lower case), in identity's order.
    #[serde(default)]
    pub identifiers: std::collections::BTreeMap<String, Vec<PersonIdentifier>>,
    /// The ILKs merged into another (`IlkAliases`). An alias has no end
    /// (docs/ich-and-identifiers-v1.md §8).
    #[serde(default, skip_serializing_if = "IlkAliases::is_empty")]
    pub aliases: IlkAliases,
}

impl IdentityDirectory {
    /// The ILK an id answers (`IlkAliases::canonical`).
    pub fn canonical(&self, ilk_id: &str) -> String {
        self.aliases.canonical(ilk_id)
    }

    /// Whether two ILK ids are one person (`IlkAliases::same_person`).
    pub fn same_person(&self, ilk_id: &str, other: &str) -> bool {
        self.aliases.same_person(ilk_id, other)
    }

    /// A person's names (`IlkAliases::names_of`).
    pub fn names_of(&self, ilk_id: &str) -> Vec<String> {
        self.aliases.names_of(ilk_id)
    }

    /// One ILK, by its id or by the id of an ILK merged into it.
    pub fn ilk(&self, ilk_id: &str) -> Option<&IdentityIlkOption> {
        let wanted = self.canonical(ilk_id);
        self.ilks
            .iter()
            .find(|ilk| ilk.ilk_id.eq_ignore_ascii_case(&wanted))
    }

    /// An ILK's identifiers, in identity's order; none for an ILK that has none. A merged ILK's id
    /// gives the ones of the ILK that stays, which took its own.
    pub fn identifiers_of(&self, ilk_id: &str) -> &[PersonIdentifier] {
        self.identifiers
            .get(&self.canonical(ilk_id))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The ILK that holds an identifier in one scope: `installation` or a tenant's id. The
    /// identifier is taken by its type's rule (`canonical_identifier`), its letters' case ignored.
    pub fn holder(
        &self,
        id_type: &str,
        identifier: &str,
        scope: &str,
    ) -> Option<&IdentityIlkOption> {
        let id_type = id_type.trim();
        let identifier = canonical_identifier(id_type, identifier)?;
        let scope = scope.trim();
        let (ilk_id, _) = self.identifiers.iter().find(|(_, held)| {
            held.iter().any(|held| {
                held.id_type.eq_ignore_ascii_case(id_type)
                    && held.identifier.eq_ignore_ascii_case(&identifier)
                    && held.scope.eq_ignore_ascii_case(scope)
            })
        })?;
        self.ilk(ilk_id)
    }

    /// Who writes from an identifier, for an IO of `tenant_id` (docs/ich-and-identifiers-v1.md
    /// §3.2): the ILK the installation answers for, else the ILK the tenant knows it as.
    pub fn who_writes(
        &self,
        id_type: &str,
        identifier: &str,
        tenant_id: &str,
    ) -> Option<&IdentityIlkOption> {
        self.holder(id_type, identifier, INSTALLATION_SCOPE)
            .or_else(|| self.holder(id_type, identifier, tenant_id))
    }

    /// The identifier of one medium an IO of `tenant_id` writes to a person at
    /// (`identifier_to_write_to`).
    pub fn identifier_of(&self, ilk_id: &str, id_type: &str, tenant_id: &str) -> Option<&str> {
        identifier_to_write_to(self.identifiers_of(ilk_id), id_type, tenant_id)
            .map(|held| held.identifier.as_str())
    }

    /// The channels an ILK speaks through.
    pub fn channels_of<'a>(
        &'a self,
        ilk_id: &'a str,
    ) -> impl Iterator<Item = &'a IdentityChannel> + 'a {
        let wanted = ilk_id.trim();
        self.channels
            .iter()
            .filter(move |channel| channel.ilk_id.eq_ignore_ascii_case(wanted))
    }

    /// One channel, by its id (`ich:<uuid>`).
    pub fn channel(&self, ich_id: &str) -> Option<&IdentityChannel> {
        let wanted = ich_id.trim();
        self.channels
            .iter()
            .find(|channel| channel.ich_id.eq_ignore_ascii_case(wanted))
    }
}

/// Which of a person's identifiers of one medium an IO of `tenant_id` writes to
/// (docs/ich-and-identifiers-v1.md §3.5), among the ones that tenant sees, the installation's and
/// its own: the installation's; then the one the person declared at a registration; then one a
/// later edit added; then one an IO wrote; in each, the oldest. It is for writing to someone first:
/// an answer goes out by its conversation.
pub fn identifier_to_write_to<'a>(
    identifiers: &'a [PersonIdentifier],
    id_type: &str,
    tenant_id: &str,
) -> Option<&'a PersonIdentifier> {
    let id_type = id_type.trim();
    let tenant_id = tenant_id.trim();
    identifiers
        .iter()
        .filter(|held| held.id_type.eq_ignore_ascii_case(id_type))
        .filter_map(|held| {
            let scope = if held.scope.eq_ignore_ascii_case(INSTALLATION_SCOPE) {
                0u8
            } else if held.scope.eq_ignore_ascii_case(tenant_id) {
                1
            } else {
                return None;
            };
            let source = match held.source.as_str() {
                IDENTIFIER_SOURCE_REGISTRATION => 0u8,
                IDENTIFIER_SOURCE_EDIT => 1,
                IDENTIFIER_SOURCE_IO => 2,
                _ => 3,
            };
            Some((
                (scope, source, held.written_at_ms, held.identifier.as_str()),
                held,
            ))
        })
        .min_by(|one, other| one.0.cmp(&other.0))
        .map(|(_, held)| held)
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
    #[error("invalid lookup input: a type, an identifier or an id is empty or malformed")]
    InvalidLookupInput,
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
    /// One channel for each ILK (`src/shm/mod.rs` `IdentityRegionLimits::max_ichs`).
    fn max_ichs(self) -> u32 {
        self.max_ilks
    }

    /// The slots of the identifier table: twice the four identifiers for each ILK the region is
    /// meant to hold (`src/shm/mod.rs` `IdentityRegionLimits::identifier_slots`).
    fn identifier_slots(self) -> u32 {
        self.max_ilks.saturating_mul(4).saturating_mul(2)
    }
}

#[derive(Clone, Copy)]
struct IdentityRegionLayout {
    header_offset: usize,
    tenant_offset: usize,
    ilk_offset: usize,
    ich_offset: usize,
    identifier_offset: usize,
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
    identifier_count: u32,
    vocabulary_count: u32,
    ilk_alias_count: u32,
    max_ilks: u32,
    max_tenants: u32,
    max_ichs: u32,
    identifier_slots: u32,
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
    first_identifier: u32,
    identifier_count: u16,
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
    assert!(std::mem::offset_of!(IlkEntry, first_identifier) == 292);
    assert!(std::mem::offset_of!(IlkEntry, identifier_count) == 296);
    assert!(std::mem::offset_of!(IlkEntry, personality_hash) == 1120);
    assert!(std::mem::offset_of!(IlkEntry, works_for) == 1152);
    assert!(std::mem::offset_of!(IlkEntry, work_role) == 1168);
    assert!(std::mem::offset_of!(IlkEntry, document_hash) == 1176);
};

/// `src/shm/mod.rs` `IchEntry`: a channel a node connects, of the ILK that speaks through it.
#[repr(C)]
#[derive(Clone, Copy)]
struct IchEntry {
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    node: [u8; ICH_NODE_MAX_LEN],
    flags: u16,
    _pad0: [u8; 6],
    added_at: u64,
}

/// `src/shm/mod.rs` `IdentifierEntry`: one slot of the identifier table, found from its key's hash;
/// the rows of one ILK are chained from its entry (`IlkEntry::first_identifier`, `next`: a slot
/// plus one, 0 for the end).
#[repr(C)]
#[derive(Clone, Copy)]
struct IdentifierEntry {
    hash: u64,
    id_type: [u8; IDENTIFIER_TYPE_MAX_LEN],
    identifier: [u8; IDENTIFIER_MAX_LEN],
    tenant_id: [u8; 16],
    ilk_id: [u8; 16],
    written_at: u64,
    flags: u16,
    scope: u8,
    source: u8,
    next: u32,
}

// The layout of `src/shm/mod.rs`'s two entries, which asserts the same numbers
// (go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json holds them for both copies).
const _: () = {
    assert!(std::mem::size_of::<IchEntry>() == 208);
    assert!(std::mem::size_of::<IdentifierEntry>() == 344);
    assert!(std::mem::size_of::<IlkAliasEntry>() == 64);
    assert!(std::mem::offset_of!(IdentifierEntry, tenant_id) == 296);
    assert!(std::mem::offset_of!(IdentifierEntry, next) == 340);
};

/// Where an identifier names its ILK: in the whole installation, or in one tenant
/// (`src/shm/mod.rs` `IdentifierScope`).
#[derive(Clone, Copy)]
enum IdentifierScope {
    Installation,
    Tenant([u8; 16]),
}

impl IdentifierScope {
    /// The scope's byte in an entry.
    fn kind(self) -> u8 {
        match self {
            Self::Installation => SHM_IDENTIFIER_SCOPE_INSTALLATION,
            Self::Tenant(_) => SHM_IDENTIFIER_SCOPE_TENANT,
        }
    }

    /// The scope's tenant in an entry: all zeros for the installation.
    fn tenant_id(self) -> [u8; 16] {
        match self {
            Self::Installation => [0u8; 16],
            Self::Tenant(tenant_id) => tenant_id,
        }
    }
}

/// An identifier's key as its table holds it: the type in lower case, the identifier, the scope.
struct IdentifierKey {
    hash: u64,
    id_type: [u8; IDENTIFIER_TYPE_MAX_LEN],
    identifier: [u8; IDENTIFIER_MAX_LEN],
    scope: IdentifierScope,
}

impl IdentifierKey {
    /// The key of `identifier`, of the type `id_type` (in lower case), in `scope`. `None` for a
    /// text that does not fit its field: the table holds none such.
    fn new(id_type: &str, identifier: &str, scope: IdentifierScope) -> Option<Self> {
        if id_type.len() > IDENTIFIER_TYPE_MAX_LEN || identifier.len() > IDENTIFIER_MAX_LEN {
            return None;
        }
        let mut key = Self {
            hash: compute_identifier_hash(id_type, identifier, scope),
            id_type: [0u8; IDENTIFIER_TYPE_MAX_LEN],
            identifier: [0u8; IDENTIFIER_MAX_LEN],
            scope,
        };
        key.id_type[..id_type.len()].copy_from_slice(id_type.as_bytes());
        key.identifier[..identifier.len()].copy_from_slice(identifier.as_bytes());
        Some(key)
    }

    /// Whether a slot holds this key: the type, the identifier whatever its letters' case, and the
    /// scope (`src/shm/mod.rs` `same_identifier_key`).
    fn is_held_by(&self, entry: &IdentifierEntry) -> bool {
        entry.hash == self.hash
            && entry.scope == self.scope.kind()
            && entry.tenant_id == self.scope.tenant_id()
            && entry.id_type == self.id_type
            && entry.identifier.eq_ignore_ascii_case(&self.identifier)
    }
}

/// An ILK merged into another, as `src/shm/mod.rs` `IlkAliasEntry` writes it
/// (go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json holds it for the three copies).
#[repr(C)]
#[derive(Clone, Copy)]
struct IlkAliasEntry {
    old_ilk_id: [u8; 16],
    canonical_ilk_id: [u8; 16],
    /// When it merged, in Unix milliseconds.
    merged_at: u64,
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

/// A channel's id, the same for whoever computes it: from its type and what names the channel
/// outside (a mailbox's address, a Slack workspace and its bot user, `door` for SY.cloud's), both
/// trimmed and in lower case (docs/ich-and-identifiers-v1.md §5). So one physical channel keeps its
/// ICH when its node is made again, and SY.identity refuses a second node that is given the same
/// channel.
pub fn stable_ich_id(channel_type: &str, outside_name: &str) -> Result<String, IdentityError> {
    let channel_type = channel_type.trim().to_ascii_lowercase();
    let outside_name = outside_name.trim().to_ascii_lowercase();
    if channel_type.is_empty() || outside_name.is_empty() {
        return Err(IdentityError::InvalidRequest(
            "a channel's type and its outside name must be non-empty".to_string(),
        ));
    }
    let key = format!("{channel_type}:{outside_name}");
    let uuid = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes());
    Ok(format!("ich:{uuid}"))
}

/// An identifier as it is written and looked up, by its type's rule, written here once
/// (docs/ich-and-identifiers-v1.md §3.1): a `phone` by `phone_key`, any other type trimmed. Its
/// letters' case is kept, and a lookup ignores it. `None` for an empty one, one its type refuses,
/// or one longer than identity's shared memory holds (256 bytes). SY.identity writes an identifier
/// with it, and every lookup here reads with it.
pub fn canonical_identifier(id_type: &str, raw: &str) -> Option<String> {
    let identifier = if id_type.trim().eq_ignore_ascii_case(PHONE_IDENTIFIER_TYPE) {
        phone_key(raw)?
    } else {
        raw.trim().to_string()
    };
    (!identifier.is_empty() && identifier.len() <= IDENTIFIER_MAX_LEN).then_some(identifier)
}

/// A phone as its `phone` identifier is written and looked up (docs/digital-executive-v1-layer-3.md
/// §14, step 2's contract, point 1): its digits, with the `+` when it starts with one; spaces, dots, hyphens and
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

/// Who writes from an identifier, for an IO of `tenant_id` (docs/ich-and-identifiers-v1.md §3.2):
/// the ILK the installation answers for (an ED's own identifier, the verified email of a Fluxbee
/// Cloud account), else the ILK that tenant knows it as. `None` when nobody holds it: the IO then
/// asks SY.identity for a temporary ILK (`ILK_PROVISION`), which follows the same rule. The
/// identifier is taken by its type's rule (`canonical_identifier`), its letters' case ignored.
///
/// LENIENT permission semantics (F-09): a present-but-unreadable SHM (EACCES/EPERM misinstall)
/// degrades to `Ok(None)`. It is for an IO's inbound path, where a miss falls through to the
/// provision. An authoritative read must not answer "nobody" for a permission fault:
/// `identifier_holder_from_*` gives it as an `Err`.
pub fn who_writes_from_shm_name(
    identity_shm_name: &str,
    id_type: &str,
    identifier: &str,
    tenant_id: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let tenant = parse_prefixed_uuid(tenant_id, "tnt")?.into_bytes();
    let keys = identifier_keys(
        id_type,
        identifier,
        &[
            IdentifierScope::Installation,
            IdentifierScope::Tenant(tenant),
        ],
    )?;
    let reader = match open_identity_shm_reader(identity_shm_name) {
        Ok(reader) => reader,
        Err(err) if is_permission_lookup_unavailable(&err) => return Ok(None),
        Err(err) => return Err(err),
    };
    reader.identifier_holder(&keys)
}

/// Who writes from an identifier, in one hive's identity SHM (`who_writes_from_shm_name`).
pub fn who_writes_from_hive_id(
    hive_id: &str,
    id_type: &str,
    identifier: &str,
    tenant_id: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    who_writes_from_shm_name(&shm_name, id_type, identifier, tenant_id)
}

/// The ILK that holds an identifier in one scope: `installation` (`INSTALLATION_SCOPE`) or a
/// tenant's id (`tnt:<uuid>`). The identifier is taken by its type's rule (`canonical_identifier`),
/// its letters' case ignored. STRICT permission semantics: an unreadable SHM is an `Err`, never
/// "nobody". For an authoritative read (SY.cloud's `get_ilk` by email), where `Ok(None)` means
/// that nobody holds it.
pub fn identifier_holder_from_shm_name(
    identity_shm_name: &str,
    id_type: &str,
    identifier: &str,
    scope: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let keys = identifier_keys(id_type, identifier, &[parse_identifier_scope(scope)?])?;
    open_identity_shm_reader(identity_shm_name)?.identifier_holder(&keys)
}

/// The ILK that holds an identifier in one scope, in one hive's identity SHM
/// (`identifier_holder_from_shm_name`).
pub fn identifier_holder_from_hive_id(
    hive_id: &str,
    id_type: &str,
    identifier: &str,
    scope: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    identifier_holder_from_shm_name(&shm_name, id_type, identifier, scope)
}

/// An ILK's identifiers, in identity's order: where an IO writes to someone
/// (`identifier_to_write_to` picks one). A merged ILK's id gives the ones of the ILK that stays. An
/// empty list for an ILK the SHM does not hold, or one with none.
pub fn identifiers_of_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<Vec<PersonIdentifier>, IdentityShmError> {
    let ilk = parse_prefixed_uuid(ilk_id, "ilk")?.into_bytes();
    open_identity_shm_reader(identity_shm_name)?.identifiers_of(ilk)
}

/// An ILK's identifiers, in one hive's identity SHM (`identifiers_of_from_shm_name`).
pub fn identifiers_of_from_hive_id(
    hive_id: &str,
    ilk_id: &str,
) -> Result<Vec<PersonIdentifier>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    identifiers_of_from_shm_name(&shm_name, ilk_id)
}

/// The keys of one identifier in each of `scopes`, the type in lower case and the identifier by
/// its type's rule.
fn identifier_keys(
    id_type: &str,
    identifier: &str,
    scopes: &[IdentifierScope],
) -> Result<Vec<IdentifierKey>, IdentityShmError> {
    let id_type = id_type.trim().to_ascii_lowercase();
    if id_type.is_empty() || id_type.len() > IDENTIFIER_TYPE_MAX_LEN {
        return Err(IdentityShmError::InvalidLookupInput);
    }
    let identifier =
        canonical_identifier(&id_type, identifier).ok_or(IdentityShmError::InvalidLookupInput)?;
    Ok(scopes
        .iter()
        .filter_map(|scope| IdentifierKey::new(&id_type, &identifier, *scope))
        .collect())
}

/// A scope from its text: `installation`, or a tenant's id (`tnt:<uuid>`).
fn parse_identifier_scope(scope: &str) -> Result<IdentifierScope, IdentityShmError> {
    let scope = scope.trim();
    if scope.eq_ignore_ascii_case(INSTALLATION_SCOPE) {
        return Ok(IdentifierScope::Installation);
    }
    Ok(IdentifierScope::Tenant(
        parse_prefixed_uuid(scope, "tnt")?.into_bytes(),
    ))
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

/// Permission to start a model call. A missing tenant is None. An older writer or an
/// expired copy gives Unavailable, even for a tenant last seen without a limit.
pub fn tenant_ai_access_in_hive_id(
    hive_id: &str,
    tenant_id: &str,
) -> Result<Option<AiAccess>, IdentityShmError> {
    read_ai_access(hive_id, tenant_id, None)
}

/// Validate who is asking and read the permission in one SHM snapshot. For a
/// node's own work the handler must also match. For work on behalf of a person
/// or an agent only the subject's ILK and tenant are relevant.
pub fn ai_access_for_ilk_in_hive_id(
    hive_id: &str,
    tenant_id: &str,
    ilk_id: &str,
    handler_node: Option<&str>,
) -> Result<AiAccess, IdentityShmError> {
    let id = parse_prefixed_uuid(ilk_id, "ilk")?.into_bytes();
    Ok(
        read_ai_access(hive_id, tenant_id, Some((id, handler_node)))?
            .unwrap_or(AiAccess::Unavailable),
    )
}

fn read_ai_access(
    hive_id: &str,
    tenant_id: &str,
    subject: Option<([u8; 16], Option<&str>)>,
) -> Result<Option<AiAccess>, IdentityShmError> {
    let name = identity_shm_name_for_hive(hive_id)?;
    let tenant = parse_prefixed_uuid(tenant_id, "tnt")?.into_bytes();
    let reader = open_identity_shm_reader(&name)?;
    let (mmap, layout) = (&reader.mmap, &reader.layout);
    let header = header_ref::<IdentityHeader>(mmap, layout.header_offset)
        .ok_or(IdentityShmError::InvalidShmHeader)?;
    let access = read_unchanged(header, "AI access", || {
        if let Some((id, handler)) = subject {
            let id = canonical_in(used_aliases(header, mmap, layout)?, id);
            let matches = used_ilks(header, mmap, layout)?.iter().any(|entry| {
                entry.flags & FLAG_ACTIVE != 0
                    && entry.ilk_id == id
                    && entry.tenant_id == tenant
                    && handler.is_none_or(|node| fixed_str_to_string(&entry.handler_node) == node)
            });
            if !matches {
                return Ok(None);
            }
        }
        Ok(
            tenant_entry(header, mmap, layout, tenant)?
                .map(|entry| (entry.flags, header._reserved)),
        )
    })?;
    Ok(access.map(|(flags, issued)| {
        tenant_ai_access(
            flags,
            issued,
            chrono::Utc::now().timestamp_millis().max(0) as u64,
        )
    }))
}

fn tenant_ai_access(flags: u16, issued: [u8; 6], now_ms: u64) -> AiAccess {
    // The low six bytes of Storage's issuance time in epoch milliseconds, little endian.
    // Neither the local writer's heartbeat nor a replica applying an old delta renews it.
    let mut bytes = [0u8; 8];
    bytes[..6].copy_from_slice(&issued);
    if !access_is_fresh(u64::from_le_bytes(bytes), now_ms) {
        return AiAccess::Unavailable;
    }
    const LIMITED: u16 = TENANT_AI_KNOWN | TENANT_AI_LIMITED;
    match flags & TENANT_AI_MASK {
        TENANT_AI_KNOWN => AiAccess::Unlimited,
        LIMITED => AiAccess::Allowed,
        TENANT_AI_MASK => AiAccess::Blocked,
        _ => AiAccess::Unavailable,
    }
}

/// A tenant's status using `hive.yaml` from config dir (see `tenant_status_in_shm_name`).
pub fn tenant_status_in_hive_config(
    config_dir: &Path,
    tenant_id: &str,
) -> Result<Option<String>, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    tenant_status_in_hive_id(&hive_id, tenant_id)
}

/// Check whether an ILK exists in identity SHM by its id (`ilk:<uuid>`), or by the id of an ILK
/// merged into it.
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

/// The ILKs, the channels, every ILK's identifiers and the merged ILKs of identity SHM, in one read
/// (`IdentityDirectory`).
pub fn read_identity_directory_from_shm_name(
    identity_shm_name: &str,
) -> Result<IdentityDirectory, IdentityShmError> {
    open_identity_shm_reader(identity_shm_name)?.directory()
}

/// The ILKs, the channels and every ILK's identifiers of one hive's identity SHM.
pub fn read_identity_directory_from_hive_id(
    hive_id: &str,
) -> Result<IdentityDirectory, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    read_identity_directory_from_shm_name(&shm_name)
}

/// The ILKs, the channels and every ILK's identifiers, using `hive.yaml` from config dir.
pub fn read_identity_directory_from_hive_config(
    config_dir: &Path,
) -> Result<IdentityDirectory, IdentityShmError> {
    let hive_id = load_hive_id(config_dir)?;
    read_identity_directory_from_hive_id(&hive_id)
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

/// The ILKs merged into another, from identity SHM: every alias, each with the ILK that stays and
/// when it merged. An alias has no end; it goes only when the ILK it points to is purged.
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

/// Who is who among the ILKs somebody kept, in one read of identity SHM (`IlkAliases`): for a
/// reader that compares several ILKs in one go, as an ED's cases do. One comparison has its own
/// function (`same_person_from_*`).
pub fn read_ilk_aliases_from_shm_name(
    identity_shm_name: &str,
) -> Result<IlkAliases, IdentityShmError> {
    Ok(list_ilk_aliases_from_shm_name(identity_shm_name)?
        .into_iter()
        .collect())
}

/// Who is who among the ILKs somebody kept, in one hive's identity SHM
/// (`read_ilk_aliases_from_shm_name`).
pub fn read_ilk_aliases_from_hive_id(hive_id: &str) -> Result<IlkAliases, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    read_ilk_aliases_from_shm_name(&shm_name)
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

/// The ILK a person's id answers (docs/ich-and-identifiers-v1.md §8.4): the one a merged ILK
/// points to, else the id itself, `ilk:<uuid>` in lower case. It does not say that the ILK exists.
/// For who kept an ILK and writes to it later: the message goes to the ILK that stays.
pub fn canonical_ilk_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<String, IdentityShmError> {
    let ilk = parse_prefixed_uuid(ilk_id, "ilk")?.into_bytes();
    let canonical = open_identity_shm_reader(identity_shm_name)?.canonical_ilk(ilk)?;
    Ok(prefixed_uuid_from_bytes("ilk", canonical))
}

/// The ILK a person's id answers, in one hive's identity SHM (`canonical_ilk_from_shm_name`).
pub fn canonical_ilk_from_hive_id(hive_id: &str, ilk_id: &str) -> Result<String, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    canonical_ilk_from_shm_name(&shm_name, ilk_id)
}

/// Whether two ILK ids are one person (docs/ich-and-identifiers-v1.md §8.4): the same ILK, or one
/// merged into the other, or both into a third. The one comparison for who kept an ILK: a case's
/// person, a conversation's, the person a workflow waits for. Two equal ids are one person without
/// reading the SHM.
pub fn same_person_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
    other: &str,
) -> Result<bool, IdentityShmError> {
    let ilk = parse_prefixed_uuid(ilk_id, "ilk")?.into_bytes();
    let other = parse_prefixed_uuid(other, "ilk")?.into_bytes();
    if ilk == other {
        return Ok(true);
    }
    let reader = open_identity_shm_reader(identity_shm_name)?;
    let (ilk, other) = reader.canonical_ilks(ilk, other)?;
    Ok(ilk == other)
}

/// Whether two ILK ids are one person, in one hive's identity SHM (`same_person_from_shm_name`).
pub fn same_person_from_hive_id(
    hive_id: &str,
    ilk_id: &str,
    other: &str,
) -> Result<bool, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    same_person_from_shm_name(&shm_name, ilk_id, other)
}

/// A person's names (docs/ich-and-identifiers-v1.md §8.4): the ILK that stays, then every ILK
/// merged into it, each `ilk:<uuid>` in lower case. For a query over what was kept under any of
/// them, since nobody rewrites the ILK it kept. An ILK nothing merged into gives itself alone.
pub fn person_names_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<Vec<String>, IdentityShmError> {
    let ilk = parse_prefixed_uuid(ilk_id, "ilk")?.into_bytes();
    let names = open_identity_shm_reader(identity_shm_name)?.person_names(ilk)?;
    Ok(names
        .into_iter()
        .map(|name| prefixed_uuid_from_bytes("ilk", name))
        .collect())
}

/// A person's names, in one hive's identity SHM (`person_names_from_shm_name`).
pub fn person_names_from_hive_id(
    hive_id: &str,
    ilk_id: &str,
) -> Result<Vec<String>, IdentityShmError> {
    let shm_name = identity_shm_name_for_hive(hive_id)?;
    person_names_from_shm_name(&shm_name, ilk_id)
}

/// Resolve one active ILK by its id (`ilk:<uuid>`), or by the id of an ILK merged into it: its type
/// and display name among the rest. `None` for a text that is no ILK id.
pub fn find_ilk_by_id_from_shm_name(
    identity_shm_name: &str,
    ilk_id: &str,
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let Ok(wanted) = parse_prefixed_uuid(ilk_id, "ilk") else {
        return Ok(None);
    };
    open_identity_shm_reader(identity_shm_name)?.ilk_by_id(wanted.into_bytes())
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

    fn canonical_ilk(&self, ilk_id: [u8; 16]) -> Result<[u8; 16], IdentityShmError> {
        Ok(self.canonical_ilks(ilk_id, ilk_id)?.0)
    }

    fn canonical_ilks(
        &self,
        ilk_id: [u8; 16],
        other: [u8; 16],
    ) -> Result<([u8; 16], [u8; 16]), IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_canonical_ilks(header, self.mmap.as_ref(), &self.layout, ilk_id, other)
    }

    fn person_names(&self, ilk_id: [u8; 16]) -> Result<Vec<[u8; 16]>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_person_names(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    fn ilk_by_id(&self, ilk_id: [u8; 16]) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_ilk_by_id(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    fn identifier_holder(
        &self,
        keys: &[IdentifierKey],
    ) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_identifier_holder(header, self.mmap.as_ref(), &self.layout, keys)
    }

    fn identifiers_of(&self, ilk_id: [u8; 16]) -> Result<Vec<PersonIdentifier>, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_identifiers_of(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    fn directory(&self) -> Result<IdentityDirectory, IdentityShmError> {
        let header = header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
            .ok_or(IdentityShmError::InvalidShmHeader)?;
        read_directory(header, self.mmap.as_ref(), &self.layout)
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

/// Reads the region while no write is under way: `read` runs on it, and its result is given once
/// the region's sequence did not change across it. It gives up loudly after
/// `SEQLOCK_READ_TIMEOUT_MS`: these reads back an IO's inbound path and SY.cloud's lookups, where a
/// silent timeout reads as an outage nobody can place, while identity writes a lot.
fn read_unchanged<T>(
    header: &IdentityHeader,
    what: &'static str,
    mut read: impl FnMut() -> Result<T, IdentityShmError>,
) -> Result<T, IdentityShmError> {
    let start = StdInstant::now();
    let mut odd_seq_spins = 0u64;
    let mut seq_retry_count = 0u64;
    loop {
        if start.elapsed() > StdDuration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            tracing::warn!(
                what,
                elapsed_us = start.elapsed().as_micros() as u64,
                odd_seq_spins,
                seq_retry_count,
                tenant_count = header.tenant_count,
                ilk_count = header.ilk_count,
                ich_count = header.ich_count,
                identifier_count = header.identifier_count,
                ilk_alias_count = header.ilk_alias_count,
                "sdk identity shm read timed out under seqlock"
            );
            return Err(IdentityShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            odd_seq_spins = odd_seq_spins.saturating_add(1);
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let value = read()?;
        atomic::fence(Ordering::Acquire);
        if header.seq.load(Ordering::Acquire) == s1 {
            return Ok(value);
        }
        seq_retry_count = seq_retry_count.saturating_add(1);
    }
}

/// The ILK entries the region uses.
fn used_ilks<'a>(
    header: &IdentityHeader,
    mmap: &'a [u8],
    layout: &IdentityRegionLayout,
) -> Result<&'a [IlkEntry], IdentityShmError> {
    let max_ilks = layout.limits.max_ilks as usize;
    let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, max_ilks)
        .ok_or(IdentityShmError::InvalidShmHeader)?;
    Ok(&ilks[..usize::min(header.ilk_count as usize, max_ilks)])
}

/// The channel entries the region uses.
fn used_ichs<'a>(
    header: &IdentityHeader,
    mmap: &'a [u8],
    layout: &IdentityRegionLayout,
) -> Result<&'a [IchEntry], IdentityShmError> {
    let max_ichs = layout.limits.max_ichs() as usize;
    let ichs = read_slice::<IchEntry>(mmap, layout.ich_offset, max_ichs)
        .ok_or(IdentityShmError::InvalidShmHeader)?;
    Ok(&ichs[..usize::min(header.ich_count as usize, max_ichs)])
}

/// The identifier table, every slot of it.
fn identifier_table<'a>(
    mmap: &'a [u8],
    layout: &IdentityRegionLayout,
) -> Result<&'a [IdentifierEntry], IdentityShmError> {
    read_slice::<IdentifierEntry>(
        mmap,
        layout.identifier_offset,
        layout.limits.identifier_slots() as usize,
    )
    .ok_or(IdentityShmError::InvalidShmHeader)
}

/// The alias entries the region uses.
fn used_aliases<'a>(
    header: &IdentityHeader,
    mmap: &'a [u8],
    layout: &IdentityRegionLayout,
) -> Result<&'a [IlkAliasEntry], IdentityShmError> {
    let max_aliases = layout.limits.max_ilk_aliases as usize;
    let aliases = read_slice::<IlkAliasEntry>(mmap, layout.ilk_alias_offset, max_aliases)
        .ok_or(IdentityShmError::InvalidShmHeader)?;
    Ok(&aliases[..usize::min(header.ilk_alias_count as usize, max_aliases)])
}

/// The ILK an id answers among `aliases`: the one its alias points to, else the id itself. One
/// step: SY.identity writes an alias again when the ILK it points to merges.
fn canonical_in(aliases: &[IlkAliasEntry], ilk_id: [u8; 16]) -> [u8; 16] {
    aliases
        .iter()
        .find(|alias| alias.flags & FLAG_ACTIVE != 0 && alias.old_ilk_id == ilk_id)
        .map(|alias| alias.canonical_ilk_id)
        .unwrap_or(ilk_id)
}

/// The ILKs two ids answer, in one read.
fn read_canonical_ilks(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
    other: [u8; 16],
) -> Result<([u8; 16], [u8; 16]), IdentityShmError> {
    read_unchanged(header, "an ILK's alias", || {
        let aliases = used_aliases(header, mmap, layout)?;
        Ok((canonical_in(aliases, ilk_id), canonical_in(aliases, other)))
    })
}

/// A person's names: the ILK that stays, then every ILK merged into it, in the table's order.
fn read_person_names(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Result<Vec<[u8; 16]>, IdentityShmError> {
    read_unchanged(header, "a person's names", || {
        let aliases = used_aliases(header, mmap, layout)?;
        let canonical = canonical_in(aliases, ilk_id);
        let mut names = vec![canonical];
        names.extend(
            aliases
                .iter()
                .filter(|alias| {
                    alias.flags & FLAG_ACTIVE != 0 && alias.canonical_ilk_id == canonical
                })
                .map(|alias| alias.old_ilk_id),
        );
        Ok(names)
    })
}

/// One active ILK, by its id or by the id of an ILK merged into it.
fn read_ilk_by_id(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    let found = read_unchanged(header, "an ILK", || {
        let ilk_id = canonical_in(used_aliases(header, mmap, layout)?, ilk_id);
        Ok(used_ilks(header, mmap, layout)?
            .iter()
            .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id)
            .copied())
    })?;
    Ok(found.as_ref().map(identity_ilk_option_from_entry))
}

/// The active ILK that holds one of `keys`: the first of them the table holds.
fn read_identifier_holder(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    keys: &[IdentifierKey],
) -> Result<Option<IdentityIlkOption>, IdentityShmError> {
    read_unchanged(header, "an identifier's holder", || {
        let table = identifier_table(mmap, layout)?;
        let Some(ilk_id) = keys
            .iter()
            .find_map(|key| find_identifier(table, key))
            .map(|held| held.ilk_id)
        else {
            return Ok(None);
        };
        Ok(used_ilks(header, mmap, layout)?
            .iter()
            .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id)
            .map(identity_ilk_option_from_entry))
    })
}

/// An active ILK's identifiers, in the order its entry reaches them. A merged ILK's id gives the
/// ones of the ILK that stays.
fn read_identifiers_of(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Result<Vec<PersonIdentifier>, IdentityShmError> {
    let held = read_unchanged(header, "an ILK's identifiers", || {
        let ilk_id = canonical_in(used_aliases(header, mmap, layout)?, ilk_id);
        let table = identifier_table(mmap, layout)?;
        Ok(used_ilks(header, mmap, layout)?
            .iter()
            .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id)
            .map(|ilk| identifier_chain(table, ilk))
            .unwrap_or_default())
    })?;
    Ok(held.iter().map(person_identifier_from_entry).collect())
}

/// The active ILKs, the active channels, each of those ILKs' identifiers and the merged ILKs.
fn read_directory(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
) -> Result<IdentityDirectory, IdentityShmError> {
    let (ilks, ichs, identifiers, aliases) = read_unchanged(header, "the directory", || {
        let table = identifier_table(mmap, layout)?;
        let ilks: Vec<IlkEntry> = used_ilks(header, mmap, layout)?
            .iter()
            .filter(|entry| entry.flags & FLAG_ACTIVE != 0)
            .copied()
            .collect();
        let ichs: Vec<IchEntry> = used_ichs(header, mmap, layout)?
            .iter()
            .filter(|entry| entry.flags & FLAG_ACTIVE != 0)
            .copied()
            .collect();
        let identifiers: Vec<Vec<IdentifierEntry>> = ilks
            .iter()
            .map(|ilk| identifier_chain(table, ilk))
            .collect();
        let aliases: Vec<IlkAliasEntry> = used_aliases(header, mmap, layout)?
            .iter()
            .filter(|entry| entry.flags & FLAG_ACTIVE != 0)
            .copied()
            .collect();
        Ok((ilks, ichs, identifiers, aliases))
    })?;
    Ok(build_directory(&ilks, &ichs, &identifiers, &aliases))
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

        let snapshot = used_aliases(header, mmap, layout)?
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
                    merged_at_ms: entry.merged_at,
                })
                .collect());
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
    read_unchanged(header, "tenant", || {
        Ok(tenant_entry(header, mmap, layout, tenant_id)?.map(|entry| entry.status))
    })
}

/// Call inside read_unchanged so accompanying ILK and header fields stay consistent.
fn tenant_entry<'a>(
    header: &IdentityHeader,
    mmap: &'a [u8],
    layout: &IdentityRegionLayout,
    tenant_id: [u8; 16],
) -> Result<Option<&'a TenantEntry>, IdentityShmError> {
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
    Ok(tenants[..max_tenants]
        .iter()
        .find(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.tenant_id == tenant_id))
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

        let wanted = canonical_in(used_aliases(header, mmap, layout)?, ilk_id);
        let exists = used_ilks(header, mmap, layout)?
            .iter()
            .any(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == wanted);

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

/// The slot that holds `key`, looked up from its hash's slot on: past the slots other keys hold and
/// the ones an identifier was taken out of, up to the first free one (`src/shm/mod.rs`
/// `find_identifier_slot`).
fn find_identifier<'a>(
    table: &'a [IdentifierEntry],
    key: &IdentifierKey,
) -> Option<&'a IdentifierEntry> {
    let table_len = table.len();
    if table_len == 0 {
        return None;
    }
    let start = (key.hash as usize) % table_len;
    for probe in 0..table_len {
        let entry = &table[(start + probe) % table_len];
        if entry.flags == 0 {
            return None;
        }
        if entry.flags & IDENTIFIER_FLAG_OCCUPIED != 0 && key.is_held_by(entry) {
            return Some(entry);
        }
    }
    None
}

/// The identifiers an ILK's entry reaches, in the chain's order (`src/shm/mod.rs`
/// `identifier_chain`). The walk ends at the chain's end, after as many steps as the entry counts,
/// or at a slot that is not this ILK's: a read taken while a write was under way is thrown away by
/// its caller, and must end anyway.
fn identifier_chain(table: &[IdentifierEntry], ilk: &IlkEntry) -> Vec<IdentifierEntry> {
    let mut found = Vec::new();
    let mut at = ilk.first_identifier;
    for _ in 0..ilk.identifier_count {
        let Some(slot) = (at as usize)
            .checked_sub(1)
            .filter(|slot| *slot < table.len())
        else {
            break;
        };
        let entry = &table[slot];
        if entry.flags & IDENTIFIER_FLAG_OCCUPIED == 0 || entry.ilk_id != ilk.ilk_id {
            break;
        }
        found.push(*entry);
        at = entry.next;
    }
    found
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
        SHM_REG_STATUS_TEMPORARY => REGISTRATION_STATUS_TEMPORARY,
        SHM_REG_STATUS_PARTIAL => "partial",
        SHM_REG_STATUS_COMPLETE => "complete",
        SHM_REG_STATUS_REGISTERING => REGISTRATION_STATUS_REGISTERING,
        _ => "unknown",
    }
    .to_string()
}

fn person_identifier_from_entry(entry: &IdentifierEntry) -> PersonIdentifier {
    PersonIdentifier {
        id_type: fixed_str_to_string(&entry.id_type),
        identifier: fixed_str_to_string(&entry.identifier),
        scope: if entry.scope == SHM_IDENTIFIER_SCOPE_TENANT {
            prefixed_uuid_from_bytes("tnt", entry.tenant_id)
        } else {
            INSTALLATION_SCOPE.to_string()
        },
        source: match entry.source {
            SHM_IDENTIFIER_SOURCE_IO => IDENTIFIER_SOURCE_IO,
            SHM_IDENTIFIER_SOURCE_EDIT => IDENTIFIER_SOURCE_EDIT,
            SHM_IDENTIFIER_SOURCE_REGISTRATION => IDENTIFIER_SOURCE_REGISTRATION,
            _ => "unknown",
        }
        .to_string(),
        written_at_ms: entry.written_at,
    }
}

fn identity_channel_from_entry(entry: &IchEntry) -> IdentityChannel {
    IdentityChannel {
        ich_id: prefixed_uuid_from_bytes("ich", entry.ich_id),
        channel_type: fixed_str_to_string(&entry.channel_type),
        ilk_id: prefixed_uuid_from_bytes("ilk", entry.ilk_id),
        node: fixed_str_to_string(&entry.node),
    }
}

/// The directory of a read: `identifiers` holds each of `ilks`' rows, in the same order. The
/// channels are listed by type, then by id.
fn build_directory(
    ilks: &[IlkEntry],
    ichs: &[IchEntry],
    identifiers: &[Vec<IdentifierEntry>],
    aliases: &[IlkAliasEntry],
) -> IdentityDirectory {
    let mut directory = IdentityDirectory::default();
    for alias in aliases {
        directory.aliases.insert(
            &prefixed_uuid_from_bytes("ilk", alias.old_ilk_id),
            &prefixed_uuid_from_bytes("ilk", alias.canonical_ilk_id),
        );
    }
    for (ilk, held) in ilks.iter().zip(identifiers) {
        let ilk = identity_ilk_option_from_entry(ilk);
        if !held.is_empty() {
            directory.identifiers.insert(
                ilk.ilk_id.clone(),
                held.iter().map(person_identifier_from_entry).collect(),
            );
        }
        directory.ilks.push(ilk);
    }
    directory.channels = ichs.iter().map(identity_channel_from_entry).collect();
    directory.channels.sort_by(|a, b| {
        a.channel_type
            .cmp(&b.channel_type)
            .then_with(|| a.ich_id.cmp(&b.ich_id))
    });
    directory
}

/// The hash an identifier is found by (`src/shm/mod.rs` `compute_identifier_hash`): its type, the
/// identifier and its scope, the two texts in lower case (ASCII). FNV-1a 64-bit;
/// go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json holds values both copies must
/// give.
fn compute_identifier_hash(id_type: &str, identifier: &str, scope: IdentifierScope) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    let mut feed = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    };
    for byte in id_type.bytes() {
        feed(byte.to_ascii_lowercase());
    }
    feed(0xff);
    for byte in identifier.bytes() {
        feed(byte.to_ascii_lowercase());
    }
    feed(0xfe);
    feed(scope.kind());
    for byte in scope.tenant_id() {
        feed(byte);
    }
    hash
}

fn layout_identity(limits: IdentityRegionLimits) -> IdentityRegionLayout {
    let max_tenants = limits.max_tenants as usize;
    let max_ilks = limits.max_ilks as usize;
    let max_ichs = limits.max_ichs() as usize;
    let identifier_slots = limits.identifier_slots() as usize;
    let max_ilk_aliases = limits.max_ilk_aliases as usize;
    let max_vocabulary = limits.max_vocabulary as usize;

    let header_size = size_of::<IdentityHeader>();
    let tenant_size = size_of::<TenantEntry>() * max_tenants;
    let ilk_size = size_of::<IlkEntry>() * max_ilks;
    let ich_size = size_of::<IchEntry>() * max_ichs;
    let identifier_size = size_of::<IdentifierEntry>() * identifier_slots;
    let alias_size = size_of::<IlkAliasEntry>() * max_ilk_aliases;
    let vocabulary_size = size_of::<VocabularyEntry>() * max_vocabulary;

    let header_offset = 0;
    let tenant_offset = align_up(header_offset + header_size, REGION_ALIGNMENT);
    let ilk_offset = align_up(tenant_offset + tenant_size, REGION_ALIGNMENT);
    let ich_offset = align_up(ilk_offset + ilk_size, REGION_ALIGNMENT);
    let identifier_offset = align_up(ich_offset + ich_size, REGION_ALIGNMENT);
    let ilk_alias_offset = align_up(identifier_offset + identifier_size, REGION_ALIGNMENT);
    let vocabulary_offset = align_up(ilk_alias_offset + alias_size, REGION_ALIGNMENT);
    let total_len = align_up(vocabulary_offset + vocabulary_size, REGION_ALIGNMENT);

    IdentityRegionLayout {
        header_offset,
        tenant_offset,
        ilk_offset,
        ich_offset,
        identifier_offset,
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
        return Err(IdentityShmError::InvalidLookupInput);
    }
    Uuid::parse_str(&trimmed[expected.len()..]).map_err(|_| IdentityShmError::InvalidLookupInput)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT_A: &str = "tnt:0f0e0d0c-0b0a-4908-8706-050403020100";
    const TENANT_B: &str = "tnt:11111111-1111-4111-8111-111111111111";
    const LAURA: &str = "ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a";
    const PEDRO_IN_A: &str = "ilk:550e8400-e29b-41d4-a716-446655440001";
    const PEDRO_IN_B: &str = "ilk:550e8400-e29b-41d4-a716-446655440002";

    fn identifier(
        id_type: &str,
        identifier: &str,
        scope: &str,
        source: &str,
        written_at_ms: u64,
    ) -> PersonIdentifier {
        PersonIdentifier {
            id_type: id_type.to_string(),
            identifier: identifier.to_string(),
            scope: scope.to_string(),
            source: source.to_string(),
            written_at_ms,
        }
    }

    fn person(ilk_id: &str, tenant: &str, name: &str) -> IdentityIlkOption {
        serde_json::from_value(serde_json::json!({
            "ilk_id": ilk_id, "tenant_id": tenant, "display_name": name, "handler_node": null,
            "registration_status": "complete", "ilk_type": "human",
        }))
        .expect("an ILK")
    }

    /// docs/ich-and-identifiers-v1.md §3.5: the installation's; then the one declared at a
    /// registration; then one a later edit added; then the oldest an IO wrote. Another tenant's is
    /// not seen, and the rows' order changes nothing.
    #[test]
    fn an_io_writes_to_the_installations_identifier_then_the_declared_then_the_oldest() {
        let io_new = identifier("email", "ana.other@acme.example", TENANT_A, "io", 20);
        let io_old = identifier("email", "ana.home@acme.example", TENANT_A, "io", 10);
        let edit = identifier("email", "ana.second@acme.example", TENANT_A, "edit", 30);
        let declared = identifier("email", "ana@acme.example", TENANT_A, "registration", 40);
        let installation = identifier(
            "email",
            "ana@cloud.example",
            INSTALLATION_SCOPE,
            "registration",
            50,
        );
        let elsewhere = identifier(
            "email",
            "ana@elsewhere.example",
            TENANT_B,
            "registration",
            1,
        );
        let phone = identifier("phone", "+5491155550100", TENANT_A, "registration", 2);
        let pick = |held: &[PersonIdentifier], id_type: &str| {
            identifier_to_write_to(held, id_type, TENANT_A).map(|held| held.identifier.clone())
        };

        let all = vec![
            io_new.clone(),
            io_old.clone(),
            edit.clone(),
            declared.clone(),
            installation,
            elsewhere.clone(),
            phone,
        ];
        assert_eq!(pick(&all, "email").as_deref(), Some("ana@cloud.example"));
        let mut reversed = all.clone();
        reversed.reverse();
        assert_eq!(
            pick(&reversed, "email").as_deref(),
            Some("ana@cloud.example")
        );
        assert_eq!(
            pick(
                &[
                    io_new.clone(),
                    io_old.clone(),
                    edit.clone(),
                    declared,
                    elsewhere.clone()
                ],
                "email"
            )
            .as_deref(),
            Some("ana@acme.example"),
            "declared at the registration"
        );
        assert_eq!(
            pick(
                &[io_new.clone(), io_old.clone(), edit, elsewhere.clone()],
                "email"
            )
            .as_deref(),
            Some("ana.second@acme.example"),
            "a later edit"
        );
        assert_eq!(
            pick(&[io_new, io_old, elsewhere.clone()], "email").as_deref(),
            Some("ana.home@acme.example"),
            "the oldest an IO wrote"
        );
        assert_eq!(
            pick(&[elsewhere], "email"),
            None,
            "another tenant's is not seen"
        );
        assert_eq!(pick(&all, " Phone ").as_deref(), Some("+5491155550100"));
        assert_eq!(pick(&all, "slack"), None);
    }

    /// docs/ich-and-identifiers-v1.md §3.2, on a directory: the ILK the installation answers for,
    /// whatever tenant asks; else the ILK the asking tenant knows the identifier as.
    #[test]
    fn a_directory_finds_who_writes_in_the_installation_then_in_the_tenant() {
        let mut directory = IdentityDirectory {
            ilks: vec![
                person(LAURA, TENANT_A, "Laura"),
                person(PEDRO_IN_A, TENANT_A, "Pedro"),
                person(PEDRO_IN_B, TENANT_B, "Pedro"),
            ],
            channels: vec![IdentityChannel {
                ich_id: "ich:550e8400-e29b-41d4-a716-446655440010".to_string(),
                channel_type: "email".to_string(),
                ilk_id: LAURA.to_string(),
                node: "IO.mail.ed4qm7k2xa@worker1".to_string(),
            }],
            ..IdentityDirectory::default()
        };
        directory.identifiers.insert(
            LAURA.to_string(),
            vec![
                identifier(
                    "email",
                    "Laura@ed.example",
                    INSTALLATION_SCOPE,
                    "registration",
                    1,
                ),
                identifier("phone", "+5491155550100", TENANT_A, "registration", 2),
            ],
        );
        directory.identifiers.insert(
            PEDRO_IN_A.to_string(),
            vec![identifier(
                "slack",
                "T0123ABCD/U0456EFGH",
                TENANT_A,
                "io",
                3,
            )],
        );
        directory.identifiers.insert(
            PEDRO_IN_B.to_string(),
            vec![identifier(
                "slack",
                "T0123ABCD/U0456EFGH",
                TENANT_B,
                "io",
                4,
            )],
        );
        let who = |id_type: &str, identifier: &str, tenant: &str| {
            directory
                .who_writes(id_type, identifier, tenant)
                .map(|ilk| ilk.ilk_id.as_str())
        };

        assert_eq!(who("email", " laura@ED.example ", TENANT_A), Some(LAURA));
        assert_eq!(who("Email", "laura@ed.example", TENANT_B), Some(LAURA));
        assert_eq!(
            who("slack", "t0123abcd/u0456efgh", TENANT_A),
            Some(PEDRO_IN_A)
        );
        assert_eq!(
            who("slack", "T0123ABCD/U0456EFGH", TENANT_B),
            Some(PEDRO_IN_B)
        );
        assert_eq!(who("slack", "T0123ABCD/U0000NONE", TENANT_A), None);
        assert_eq!(who("email", "T0123ABCD/U0456EFGH", TENANT_A), None);
        // A phone is looked up by its key, however it is written; one the rule refuses is nobody's.
        assert_eq!(
            who("phone", " +54 9 (11) 5555-0100 ", TENANT_A),
            Some(LAURA)
        );
        assert_eq!(who("phone", "not a phone", TENANT_A), None);
        // One scope alone.
        assert!(directory
            .holder("email", "laura@ed.example", TENANT_A)
            .is_none());
        assert_eq!(
            directory
                .holder("slack", "T0123ABCD/U0456EFGH", TENANT_B)
                .map(|ilk| ilk.ilk_id.as_str()),
            Some(PEDRO_IN_B)
        );

        assert_eq!(
            directory.identifier_of(LAURA, "email", TENANT_B),
            Some("Laura@ed.example"),
            "as it was written"
        );
        assert_eq!(directory.identifier_of(LAURA, "phone", TENANT_B), None);
        assert_eq!(directory.identifiers_of(&LAURA.to_uppercase()).len(), 2);
        assert!(directory
            .identifiers_of("ilk:00000000-0000-4000-8000-000000000000")
            .is_empty());
        assert_eq!(directory.channels_of(LAURA).count(), 1);
        assert_eq!(directory.channels_of(PEDRO_IN_A).count(), 0);
        assert_eq!(
            directory
                .channel("ich:550e8400-e29b-41d4-a716-446655440010")
                .map(|channel| channel.node.as_str()),
            Some("IO.mail.ed4qm7k2xa@worker1")
        );
        let back: IdentityDirectory =
            serde_json::from_value(serde_json::to_value(&directory).unwrap()).unwrap();
        assert_eq!(back, directory);
        assert_eq!(
            serde_json::to_value(&directory).unwrap()["identifiers"][LAURA][0]["type"],
            serde_json::json!("email")
        );
    }

    /// A channel's id comes from its type and its outside name alone, whatever their case.
    #[test]
    fn a_channels_id_comes_from_its_type_and_its_outside_name() {
        let door = stable_ich_id("cloud", "door").unwrap();
        assert!(door.starts_with("ich:"));
        assert_eq!(stable_ich_id(" Cloud ", " DOOR ").unwrap(), door);
        assert_ne!(stable_ich_id("email", "door").unwrap(), door);
        assert_ne!(
            stable_ich_id("email", "laura@ed.example").unwrap(),
            stable_ich_id("email", "ana@ed.example").unwrap()
        );
        assert!(stable_ich_id("email", " ").is_err());
        assert!(stable_ich_id("", "door").is_err());
    }

    /// Each type's rule (docs/ich-and-identifiers-v1.md §3.1): a phone by `phone_key`; any other
    /// trimmed, its letters' case kept.
    #[test]
    fn an_identifier_is_taken_by_its_types_rule() {
        assert_eq!(
            canonical_identifier("phone", " +54 9 (11) 5555-0100 ").as_deref(),
            Some("+5491155550100")
        );
        assert_eq!(canonical_identifier("Phone", "not a phone"), None);
        assert_eq!(
            canonical_identifier("email", "  Ana@Acme.Example ").as_deref(),
            Some("Ana@Acme.Example")
        );
        assert_eq!(
            canonical_identifier("slack", "T0123ABCD/U0456EFGH").as_deref(),
            Some("T0123ABCD/U0456EFGH")
        );
        assert_eq!(canonical_identifier("email", "   "), None);
        assert_eq!(
            canonical_identifier("email", &"a".repeat(IDENTIFIER_MAX_LEN + 1)),
            None
        );
        assert!(canonical_identifier("email", &"a".repeat(IDENTIFIER_MAX_LEN)).is_some());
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
            (
                "registration_status",
                std::mem::offset_of!(IlkEntry, registration_status),
            ),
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
        let statuses = fixture["registration_statuses"]
            .as_object()
            .expect("registration_statuses");
        assert_eq!(statuses.len(), 4);
        for (name, code) in statuses {
            let code = u8::try_from(code.as_u64().expect("a status code")).expect("a byte");
            assert_eq!(&registration_status_from_shm(code), name);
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
            first_identifier: 0,
            identifier_count: 0,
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
            first_identifier: 0,
            identifier_count: 0,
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
            first_identifier: 0,
            identifier_count: 0,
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

    /// The alias table as its three copies read it, and where a region's tables start
    /// (go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json).
    #[test]
    fn the_alias_layout_matches_the_fixture_shared_with_src_shm_and_go() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json");
        let raw = std::fs::read_to_string(path).expect("read the layout");
        let fixture: serde_json::Value = serde_json::from_str(&raw).expect("decode the layout");
        let check = |section: &serde_json::Value, offsets: &[(&str, usize)]| {
            assert_eq!(
                section.as_object().expect("offsets").len(),
                offsets.len(),
                "{section}"
            );
            for (field, offset) in offsets {
                assert_eq!(section[*field], serde_json::json!(offset), "{field}");
            }
        };
        assert_eq!(fixture["version"], serde_json::json!(IDENTITY_VERSION));
        assert_eq!(
            fixture["alias_entry"]["size"],
            serde_json::json!(size_of::<IlkAliasEntry>())
        );
        check(
            &fixture["alias_entry"]["offsets"],
            &[
                (
                    "old_ilk_id",
                    std::mem::offset_of!(IlkAliasEntry, old_ilk_id),
                ),
                (
                    "canonical_ilk_id",
                    std::mem::offset_of!(IlkAliasEntry, canonical_ilk_id),
                ),
                ("merged_at", std::mem::offset_of!(IlkAliasEntry, merged_at)),
                ("flags", std::mem::offset_of!(IlkAliasEntry, flags)),
            ],
        );
        check(
            &fixture["header"],
            &[
                (
                    "ilk_alias_count",
                    std::mem::offset_of!(IdentityHeader, ilk_alias_count),
                ),
                (
                    "max_ilk_aliases",
                    std::mem::offset_of!(IdentityHeader, max_ilk_aliases),
                ),
            ],
        );
        let limit = |name: &str| fixture["layout"][name].as_u64().expect("a limit") as usize;
        let layout = layout_identity(IdentityRegionLimits {
            max_ilks: limit("max_ilks") as u32,
            max_tenants: limit("max_tenants") as u32,
            max_vocabulary: 0,
            max_ilk_aliases: limit("max_ilk_aliases") as u32,
        });
        check(
            &fixture["layout"],
            &[
                ("max_tenants", limit("max_tenants")),
                ("max_ilks", limit("max_ilks")),
                ("max_ilk_aliases", limit("max_ilk_aliases")),
                ("ilk_offset", layout.ilk_offset),
                ("ich_offset", layout.ich_offset),
                ("identifier_offset", layout.identifier_offset),
                ("ilk_alias_offset", layout.ilk_alias_offset),
            ],
        );
    }

    /// The layout shared with `src/shm` (go/fluxbee-go-sdk/testdata/identity_layout): the channels'
    /// table, the identifiers' table, their codes, how many of each an ILK has room for, and the
    /// hash an identifier is found by.
    #[test]
    fn the_channel_and_identifier_layout_matches_the_fixture_shared_with_src_shm() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json");
        let raw = std::fs::read_to_string(path).expect("read the layout");
        let fixture: serde_json::Value = serde_json::from_str(&raw).expect("decode the layout");
        let check = |section: &serde_json::Value, offsets: &[(&str, usize)]| {
            assert_eq!(
                section.as_object().expect("offsets").len(),
                offsets.len(),
                "{section}"
            );
            for (field, offset) in offsets {
                assert_eq!(section[*field], serde_json::json!(offset), "{field}");
            }
        };
        assert_eq!(fixture["version"], serde_json::json!(IDENTITY_VERSION));
        check(
            &fixture["ilk_entry"],
            &[
                (
                    "first_identifier",
                    std::mem::offset_of!(IlkEntry, first_identifier),
                ),
                (
                    "identifier_count",
                    std::mem::offset_of!(IlkEntry, identifier_count),
                ),
            ],
        );
        assert_eq!(
            fixture["ich_entry"]["size"],
            serde_json::json!(size_of::<IchEntry>())
        );
        check(
            &fixture["ich_entry"]["offsets"],
            &[
                ("ich_id", std::mem::offset_of!(IchEntry, ich_id)),
                ("ilk_id", std::mem::offset_of!(IchEntry, ilk_id)),
                ("channel_type", std::mem::offset_of!(IchEntry, channel_type)),
                ("node", std::mem::offset_of!(IchEntry, node)),
                ("flags", std::mem::offset_of!(IchEntry, flags)),
                ("added_at", std::mem::offset_of!(IchEntry, added_at)),
            ],
        );
        assert_eq!(
            fixture["identifier_entry"]["size"],
            serde_json::json!(size_of::<IdentifierEntry>())
        );
        check(
            &fixture["identifier_entry"]["offsets"],
            &[
                ("hash", std::mem::offset_of!(IdentifierEntry, hash)),
                ("id_type", std::mem::offset_of!(IdentifierEntry, id_type)),
                (
                    "identifier",
                    std::mem::offset_of!(IdentifierEntry, identifier),
                ),
                (
                    "tenant_id",
                    std::mem::offset_of!(IdentifierEntry, tenant_id),
                ),
                ("ilk_id", std::mem::offset_of!(IdentifierEntry, ilk_id)),
                (
                    "written_at",
                    std::mem::offset_of!(IdentifierEntry, written_at),
                ),
                ("flags", std::mem::offset_of!(IdentifierEntry, flags)),
                ("scope", std::mem::offset_of!(IdentifierEntry, scope)),
                ("source", std::mem::offset_of!(IdentifierEntry, source)),
                ("next", std::mem::offset_of!(IdentifierEntry, next)),
            ],
        );
        assert_eq!(
            fixture["flags"]["occupied"],
            serde_json::json!(IDENTIFIER_FLAG_OCCUPIED)
        );
        check(
            &fixture["scopes"],
            &[
                ("installation", SHM_IDENTIFIER_SCOPE_INSTALLATION as usize),
                ("tenant", SHM_IDENTIFIER_SCOPE_TENANT as usize),
            ],
        );
        check(
            &fixture["sources"],
            &[
                ("io", SHM_IDENTIFIER_SOURCE_IO as usize),
                ("edit", SHM_IDENTIFIER_SOURCE_EDIT as usize),
                ("registration", SHM_IDENTIFIER_SOURCE_REGISTRATION as usize),
            ],
        );
        let one_ilk = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
        };
        assert_eq!(
            fixture["per_ilk"]["channels"],
            serde_json::json!(one_ilk.max_ichs())
        );
        assert_eq!(
            fixture["per_ilk"]["identifier_slots"],
            serde_json::json!(one_ilk.identifier_slots())
        );
        let hashes = fixture["hashes"].as_array().expect("hashes");
        assert!(!hashes.is_empty());
        for case in hashes {
            let scope = match case["tenant"].as_str() {
                Some(tenant) => {
                    IdentifierScope::Tenant(Uuid::parse_str(tenant).expect("a tenant").into_bytes())
                }
                None => IdentifierScope::Installation,
            };
            let hash = compute_identifier_hash(
                case["type"].as_str().expect("type"),
                case["identifier"].as_str().expect("identifier"),
                scope,
            );
            assert_eq!(
                format!("{hash:016x}"),
                case["hash"].as_str().expect("hash"),
                "{case}"
            );
        }
    }

    fn free_slot() -> IdentifierEntry {
        IdentifierEntry {
            hash: 0,
            id_type: [0; IDENTIFIER_TYPE_MAX_LEN],
            identifier: [0; IDENTIFIER_MAX_LEN],
            tenant_id: [0; 16],
            ilk_id: [0; 16],
            written_at: 0,
            flags: 0,
            scope: 0,
            source: 0,
            next: 0,
        }
    }

    /// The slot `key` fills, as `src/shm/mod.rs` writes one.
    fn slot_of(
        key: &IdentifierKey,
        ilk_id: [u8; 16],
        source: u8,
        written_at: u64,
    ) -> IdentifierEntry {
        IdentifierEntry {
            hash: key.hash,
            id_type: key.id_type,
            identifier: key.identifier,
            tenant_id: key.scope.tenant_id(),
            ilk_id,
            written_at,
            flags: IDENTIFIER_FLAG_OCCUPIED,
            scope: key.scope.kind(),
            source,
            next: 0,
        }
    }

    /// Puts an identifier in the table as `src/shm/mod.rs` does: in the first free slot from its
    /// hash's on, at the head of its ILK's chain.
    fn put_identifier(
        table: &mut [IdentifierEntry],
        ilk: &mut IlkEntry,
        id_type: &str,
        identifier: &str,
        scope: IdentifierScope,
        source: u8,
        written_at: u64,
    ) {
        let key = IdentifierKey::new(id_type, identifier, scope).expect("a key");
        let start = (key.hash as usize) % table.len();
        let slot = (0..table.len())
            .map(|probe| (start + probe) % table.len())
            .find(|slot| table[*slot].flags == 0)
            .expect("a free slot");
        table[slot] = slot_of(&key, ilk.ilk_id, source, written_at);
        table[slot].next = ilk.first_identifier;
        ilk.first_identifier = slot as u32 + 1;
        ilk.identifier_count += 1;
    }

    fn ilk_entry(ilk_id: &str, tenant_id: &str, name: &str, flags: u16, status: u8) -> IlkEntry {
        IlkEntry {
            ilk_id: parse_prefixed_uuid(ilk_id, "ilk").unwrap().into_bytes(),
            ilk_type: SHM_ILK_TYPE_HUMAN,
            registration_status: status,
            flags,
            tenant_id: parse_prefixed_uuid(tenant_id, "tnt").unwrap().into_bytes(),
            display_name: encode_fixed::<128>(name),
            handler_node: [0; 128],
            first_identifier: 0,
            identifier_count: 0,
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
            document_hash: [0; 8],
        }
    }

    fn region_header(
        limits: IdentityRegionLimits,
        ilk_count: u32,
        ich_count: u32,
        identifier_count: u32,
    ) -> IdentityHeader {
        IdentityHeader {
            magic: IDENTITY_MAGIC,
            version: IDENTITY_VERSION,
            seq: AtomicU64::new(0),
            tenant_count: 0,
            ilk_count,
            ich_count,
            identifier_count,
            vocabulary_count: 0,
            ilk_alias_count: 0,
            max_ilks: limits.max_ilks,
            max_tenants: limits.max_tenants,
            max_ichs: limits.max_ichs(),
            identifier_slots: limits.identifier_slots(),
            max_vocabulary: limits.max_vocabulary,
            max_ilk_aliases: limits.max_ilk_aliases,
            updated_at: 0,
            heartbeat: 0,
            owner_uuid: [0; 16],
            owner_pid: 0,
            is_primary: 1,
            _pad0: [0; 3],
            hive_id: [0; 64],
            hive_id_len: 0,
            _reserved: [0; 6],
        }
    }

    /// A region as SY.identity writes it, read the three ways: who holds an identifier (the
    /// installation's first, then the asking tenant's), an ILK's identifiers in its chain's order,
    /// and the directory. A marked ILK holds nothing for a reader.
    #[test]
    fn a_region_is_read_by_identifier_by_ilk_and_as_a_directory() {
        let limits = IdentityRegionLimits {
            max_ilks: 3,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 0,
        };
        let layout = layout_identity(limits);
        let tenant_a = parse_prefixed_uuid(TENANT_A, "tnt").unwrap().into_bytes();
        let tenant_b = parse_prefixed_uuid(TENANT_B, "tnt").unwrap().into_bytes();
        let mut table = vec![free_slot(); limits.identifier_slots() as usize];
        let mut laura = ilk_entry(
            LAURA,
            TENANT_A,
            "Laura",
            FLAG_ACTIVE | ILK_FLAG_VIRTUAL,
            SHM_REG_STATUS_COMPLETE,
        );
        let mut pedro = ilk_entry(
            PEDRO_IN_A,
            TENANT_A,
            "Pedro",
            FLAG_ACTIVE,
            SHM_REG_STATUS_TEMPORARY,
        );
        // Marked deleted: its entry stays in the region, without the active flag.
        let mut gone = ilk_entry(PEDRO_IN_B, TENANT_B, "Gone", 0, SHM_REG_STATUS_COMPLETE);
        put_identifier(
            &mut table,
            &mut laura,
            "slack",
            "T0123ABCD/U0BOT0001",
            IdentifierScope::Installation,
            SHM_IDENTIFIER_SOURCE_IO,
            20,
        );
        put_identifier(
            &mut table,
            &mut laura,
            "email",
            "Laura@ed.example",
            IdentifierScope::Installation,
            SHM_IDENTIFIER_SOURCE_REGISTRATION,
            10,
        );
        put_identifier(
            &mut table,
            &mut pedro,
            "slack",
            "T0123ABCD/U0456EFGH",
            IdentifierScope::Tenant(tenant_a),
            SHM_IDENTIFIER_SOURCE_IO,
            30,
        );
        put_identifier(
            &mut table,
            &mut gone,
            "email",
            "gone@acme.example",
            IdentifierScope::Tenant(tenant_b),
            SHM_IDENTIFIER_SOURCE_EDIT,
            40,
        );
        let mailbox = IchEntry {
            ich_id: Uuid::parse_str("550e8400-e29b-41d4-a716-446655440010")
                .unwrap()
                .into_bytes(),
            ilk_id: laura.ilk_id,
            channel_type: encode_fixed::<ICH_CHANNEL_TYPE_MAX_LEN>("email"),
            node: encode_fixed::<ICH_NODE_MAX_LEN>("IO.mail.ed4qm7k2xa@worker1"),
            flags: FLAG_ACTIVE,
            _pad0: [0; 6],
            added_at: 0,
        };
        let header = region_header(limits, 3, 1, 4);
        let mut mmap = vec![0u8; layout.total_len];
        write_struct(&mut mmap, layout.header_offset, &header);
        for (index, ilk) in [laura, pedro, gone].iter().enumerate() {
            write_struct(
                &mut mmap,
                layout.ilk_offset + index * size_of::<IlkEntry>(),
                ilk,
            );
        }
        write_struct(&mut mmap, layout.ich_offset, &mailbox);
        for (slot, entry) in table.iter().enumerate() {
            write_struct(
                &mut mmap,
                layout.identifier_offset + slot * size_of::<IdentifierEntry>(),
                entry,
            );
        }

        let holder = |id_type: &str, identifier: &str, scopes: &[IdentifierScope]| {
            let keys = identifier_keys(id_type, identifier, scopes).expect("keys");
            read_identifier_holder(&header, &mmap, &layout, &keys)
                .expect("a read")
                .map(|ilk| ilk.ilk_id)
        };
        let asked_by = |tenant: [u8; 16]| {
            [
                IdentifierScope::Installation,
                IdentifierScope::Tenant(tenant),
            ]
        };
        // The installation answers for Laura, whatever tenant asks and however it is written.
        for tenant in [tenant_a, tenant_b] {
            assert_eq!(
                holder("Email", " LAURA@ed.example ", &asked_by(tenant)).as_deref(),
                Some(LAURA)
            );
        }
        assert_eq!(
            holder("slack", "t0123abcd/u0bot0001", &asked_by(tenant_b)).as_deref(),
            Some(LAURA)
        );
        // Pedro is known in tenant A alone.
        assert_eq!(
            holder("slack", "T0123ABCD/U0456EFGH", &asked_by(tenant_a)).as_deref(),
            Some(PEDRO_IN_A)
        );
        assert_eq!(
            holder("slack", "T0123ABCD/U0456EFGH", &asked_by(tenant_b)),
            None
        );
        assert_eq!(
            holder(
                "slack",
                "T0123ABCD/U0456EFGH",
                &[IdentifierScope::Installation]
            ),
            None
        );
        // A marked ILK's identifier stays in the table and names nobody.
        assert_eq!(
            holder("email", "gone@acme.example", &asked_by(tenant_b)),
            None
        );
        assert!(identifier_keys("email", "  ", &asked_by(tenant_a)).is_err());
        assert!(identifier_keys(" ", "ana@acme.example", &asked_by(tenant_a)).is_err());

        // An ILK's identifiers, the last one put first, as the chain holds them.
        let lauras = read_identifiers_of(&header, &mmap, &layout, laura.ilk_id).expect("a read");
        assert_eq!(
            lauras,
            vec![
                identifier(
                    "email",
                    "Laura@ed.example",
                    INSTALLATION_SCOPE,
                    "registration",
                    10
                ),
                identifier("slack", "T0123ABCD/U0BOT0001", INSTALLATION_SCOPE, "io", 20),
            ]
        );
        assert_eq!(
            read_identifiers_of(&header, &mmap, &layout, pedro.ilk_id).expect("a read"),
            vec![identifier(
                "slack",
                "T0123ABCD/U0456EFGH",
                TENANT_A,
                "io",
                30
            )]
        );
        assert!(read_identifiers_of(&header, &mmap, &layout, gone.ilk_id)
            .expect("a read")
            .is_empty());
        assert!(read_identifiers_of(&header, &mmap, &layout, [7u8; 16])
            .expect("a read")
            .is_empty());

        let directory = read_directory(&header, &mmap, &layout).expect("a read");
        assert_eq!(
            directory
                .ilks
                .iter()
                .map(|ilk| ilk.ilk_id.as_str())
                .collect::<Vec<_>>(),
            vec![LAURA, PEDRO_IN_A]
        );
        assert_eq!(directory.identifiers_of(LAURA), lauras.as_slice());
        assert_eq!(directory.identifiers.len(), 2);
        assert_eq!(
            directory.channels,
            vec![IdentityChannel {
                ich_id: "ich:550e8400-e29b-41d4-a716-446655440010".to_string(),
                channel_type: "email".to_string(),
                ilk_id: LAURA.to_string(),
                node: "IO.mail.ed4qm7k2xa@worker1".to_string(),
            }]
        );
        assert_eq!(
            directory
                .who_writes("slack", "T0123ABCD/U0456EFGH", TENANT_A)
                .map(|ilk| ilk.registration_status.as_str()),
            Some("temporary")
        );
        assert!(directory.ilk(LAURA).is_some_and(|ilk| ilk.is_virtual));

        // Each code SY.identity writes has its name; any other is unknown, never a status.
        assert_eq!(registration_status_from_shm(0), "temporary");
        assert_eq!(registration_status_from_shm(1), "partial");
        assert_eq!(registration_status_from_shm(2), "complete");
        assert_eq!(registration_status_from_shm(3), "registering");
        assert_eq!(registration_status_from_shm(4), "unknown");
    }

    /// A lookup goes on past the slots other keys hold and the ones an identifier was taken out
    /// of, and stops at a free one, as `src/shm/mod.rs` writes the table (FINDINGS A-467's rule: a
    /// removal never hides the keys put after it).
    #[test]
    fn a_lookup_passes_taken_out_slots_and_stops_at_a_free_one() {
        const SLOTS: usize = 4;
        let keys: Vec<IdentifierKey> = (0..=SLOTS)
            .map(|n| {
                IdentifierKey::new("slack", &format!("T1/U{n}"), IdentifierScope::Installation)
                    .expect("a key")
            })
            .collect();
        // Two keys that start at the same slot: there are more keys than slots.
        let (first, second) = keys
            .iter()
            .enumerate()
            .find_map(|(index, one)| {
                keys[index + 1..]
                    .iter()
                    .find(|other| other.hash as usize % SLOTS == one.hash as usize % SLOTS)
                    .map(|other| (one, other))
            })
            .expect("two keys of one slot");
        let start = first.hash as usize % SLOTS;
        let next = (start + 1) % SLOTS;
        let mut table = vec![free_slot(); SLOTS];
        table[start] = slot_of(first, [1; 16], SHM_IDENTIFIER_SOURCE_IO, 1);
        table[next] = slot_of(second, [2; 16], SHM_IDENTIFIER_SOURCE_IO, 2);
        let holder = |table: &[IdentifierEntry], key: &IdentifierKey| {
            find_identifier(table, key).map(|held| held.ilk_id)
        };

        assert_eq!(holder(&table, first), Some([1; 16]));
        assert_eq!(holder(&table, second), Some([2; 16]), "past another key");
        // The first is taken out: its slot is no longer occupied, and not free either.
        table[start].flags = 0x0002;
        assert_eq!(holder(&table, first), None);
        assert_eq!(
            holder(&table, second),
            Some([2; 16]),
            "past a taken-out slot"
        );
        // A free slot ends the lookup.
        table[start] = free_slot();
        assert_eq!(holder(&table, second), None);
        assert_eq!(holder(&[], first), None);
    }

    #[test]
    fn tenant_ai_permission_expires_even_without_a_limit() {
        use crate::usage_limit::ACCESS_MAX_AGE_MS;

        let now = 1_800_000_000_000u64;
        let mut stamp = [0u8; 6];
        stamp.copy_from_slice(&now.to_le_bytes()[..6]);
        for (flags, access) in [
            (0, AiAccess::Unavailable),
            (TENANT_AI_KNOWN, AiAccess::Unlimited),
            (TENANT_AI_KNOWN | TENANT_AI_LIMITED, AiAccess::Allowed),
            (TENANT_AI_MASK, AiAccess::Blocked),
            (TENANT_AI_KNOWN | TENANT_AI_BLOCKED, AiAccess::Unavailable),
            (TENANT_AI_LIMITED | TENANT_AI_BLOCKED, AiAccess::Unavailable),
        ] {
            let flags = flags | FLAG_ACTIVE;
            assert_eq!(tenant_ai_access(flags, stamp, now), access);
            assert_eq!(tenant_ai_access(flags, [0; 6], now), AiAccess::Unavailable);
            assert_eq!(
                tenant_ai_access(flags, stamp, now + ACCESS_MAX_AGE_MS),
                AiAccess::Unavailable
            );
        }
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
            identifier_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 0,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 1,
            identifier_slots: 8,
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
            identifier_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 0,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 1,
            identifier_slots: 8,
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
            first_identifier: 0,
            identifier_count: 0,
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
            identifier_count: 0,
            vocabulary_count: 0,
            ilk_alias_count: 2,
            max_ilks: 1,
            max_tenants: 1,
            max_ichs: 1,
            identifier_slots: 8,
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
            merged_at: 1_765_700_000_000,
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
                merged_at_ms: 1_765_700_000_000,
            }]
        );

        // The comparison reads the same entries: a merged id answers the ILK that stays, and an
        // inactive slot or one past the count is no alias.
        let stays = uuid("550e8400-e29b-41d4-a716-446655440030");
        let stranger = uuid("550e8400-e29b-41d4-a716-446655440099");
        assert_eq!(
            read_canonical_ilks(&header, &mmap, &layout, merged.old_ilk_id, stays).unwrap(),
            (stays, stays)
        );
        assert_eq!(
            read_canonical_ilks(
                &header,
                &mmap,
                &layout,
                inactive.old_ilk_id,
                past_the_count.old_ilk_id
            )
            .unwrap(),
            (inactive.old_ilk_id, past_the_count.old_ilk_id)
        );
        // A person's names, from either of them; an ILK nothing merged into is itself alone.
        for name in [stays, merged.old_ilk_id] {
            assert_eq!(
                read_person_names(&header, &mmap, &layout, name).unwrap(),
                vec![stays, merged.old_ilk_id]
            );
        }
        assert_eq!(
            read_person_names(&header, &mmap, &layout, stranger).unwrap(),
            vec![stranger]
        );
    }

    /// A merged ILK's id reads as the ILK that stays: by id, its identifiers, whether it exists,
    /// and in the directory (docs/ich-and-identifiers-v1.md §8.4, §11.2 points 9 and 10).
    #[test]
    fn a_merged_ilks_id_reads_as_the_ilk_that_stays() {
        const WROTE_FIRST: &str = "ilk:550e8400-e29b-41d4-a716-446655440041";
        const WROTE_LATER: &str = "ilk:550e8400-e29b-41d4-a716-446655440042";
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 1,
            max_vocabulary: 0,
            max_ilk_aliases: 2,
        };
        let layout = layout_identity(limits);
        let tenant_a = parse_prefixed_uuid(TENANT_A, "tnt").unwrap().into_bytes();
        let bytes = |ilk: &str| parse_prefixed_uuid(ilk, "ilk").unwrap().into_bytes();
        let mut table = vec![free_slot(); limits.identifier_slots() as usize];
        let mut pedro = ilk_entry(
            PEDRO_IN_A,
            TENANT_A,
            "Pedro",
            FLAG_ACTIVE,
            SHM_REG_STATUS_COMPLETE,
        );
        put_identifier(
            &mut table,
            &mut pedro,
            "email",
            "pedro@acme.example",
            IdentifierScope::Tenant(tenant_a),
            SHM_IDENTIFIER_SOURCE_IO,
            30,
        );
        let alias = |old: &str| IlkAliasEntry {
            old_ilk_id: bytes(old),
            canonical_ilk_id: pedro.ilk_id,
            merged_at: 1_765_700_000_000,
            flags: FLAG_ACTIVE,
            _reserved: [0; 22],
        };
        let mut header = region_header(limits, 1, 0, 1);
        header.ilk_alias_count = 2;
        let mut mmap = vec![0u8; layout.total_len];
        write_struct(&mut mmap, layout.header_offset, &header);
        write_struct(&mut mmap, layout.ilk_offset, &pedro);
        for (slot, entry) in table.iter().enumerate() {
            write_struct(
                &mut mmap,
                layout.identifier_offset + slot * size_of::<IdentifierEntry>(),
                entry,
            );
        }
        for (index, old) in [WROTE_FIRST, WROTE_LATER].iter().enumerate() {
            write_struct(
                &mut mmap,
                layout.ilk_alias_offset + index * size_of::<IlkAliasEntry>(),
                &alias(old),
            );
        }

        let pedros = vec![identifier(
            "email",
            "pedro@acme.example",
            TENANT_A,
            "io",
            30,
        )];
        for name in [PEDRO_IN_A, WROTE_FIRST, WROTE_LATER] {
            let found = read_ilk_by_id(&header, &mmap, &layout, bytes(name)).expect("a read");
            assert_eq!(
                found.map(|ilk| ilk.ilk_id).as_deref(),
                Some(PEDRO_IN_A),
                "{name}"
            );
            assert_eq!(
                read_identifiers_of(&header, &mmap, &layout, bytes(name)).expect("a read"),
                pedros,
                "{name}"
            );
            assert!(read_ilk_exists_from_region(&header, &mmap, &layout, bytes(name)).unwrap());
        }
        assert!(read_ilk_by_id(&header, &mmap, &layout, bytes(LAURA))
            .expect("a read")
            .is_none());
        assert!(!read_ilk_exists_from_region(&header, &mmap, &layout, bytes(LAURA)).unwrap());

        let directory = read_directory(&header, &mmap, &layout).expect("a read");
        assert_eq!(directory.ilks.len(), 1);
        assert_eq!(directory.aliases.len(), 2);
        assert_eq!(
            directory.canonical(&WROTE_FIRST.to_ascii_uppercase()),
            PEDRO_IN_A
        );
        assert_eq!(directory.canonical(LAURA), LAURA);
        assert!(directory.same_person(WROTE_FIRST, WROTE_LATER));
        assert!(directory.same_person(PEDRO_IN_A, WROTE_LATER));
        assert!(!directory.same_person(LAURA, WROTE_LATER));
        for name in [PEDRO_IN_A, WROTE_FIRST, WROTE_LATER] {
            assert_eq!(
                directory.names_of(name),
                vec![PEDRO_IN_A, WROTE_FIRST, WROTE_LATER],
                "{name}"
            );
            assert_eq!(
                directory.ilk(name).map(|ilk| ilk.ilk_id.as_str()),
                Some(PEDRO_IN_A),
                "{name}"
            );
            assert_eq!(directory.identifiers_of(name), pedros.as_slice(), "{name}");
            assert_eq!(
                directory.identifier_of(name, "email", TENANT_A),
                Some("pedro@acme.example"),
                "{name}"
            );
        }
        assert_eq!(directory.names_of(LAURA), vec![LAURA]);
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
