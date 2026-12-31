use std::ffi::{CStr, CString};
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::sync::atomic::{self, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fluxbee_sdk::identity::{
    TENANT_AI_BLOCKED, TENANT_AI_KNOWN, TENANT_AI_LIMITED, TENANT_AI_MASK,
};
use fluxbee_sdk::protocol::MemoryPackage;
use fluxbee_sdk::usage_limit::UsageAccessSnapshot;
use memmap2::{Mmap, MmapMut, MmapOptions};
use nix::fcntl::OFlag;
use nix::sys::mman::{shm_open, shm_unlink};
use nix::sys::stat::fstat;
use nix::unistd::ftruncate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SHM_MAGIC: u32 = 0x4A535352; // "JSSR"
pub const SHM_VERSION: u32 = 2;

pub const CONFIG_MAGIC: u32 = 0x4A534343; // "JSCC"
/// CONFIG_VERSION = 2: bumped to add the `taps` section (TapEntry array)
/// for the router-level tap/mirror primitive (ROUTER-TAP-2). Readers that
/// see version=2 must not read past `tap_count` taps. Older binaries that
/// only know version=1 will fail the version check and refuse to attach.
pub const CONFIG_VERSION: u32 = 2;

pub const LSA_MAGIC: u32 = 0x4A534C41; // "JSLA"
pub const LSA_VERSION: u32 = 3;

pub const OPA_MAGIC: u32 = 0x4A534F50; // "JSOP"
pub const OPA_VERSION: u32 = 1;
pub const OPA_MAX_WASM_SIZE: usize = 4 * 1024 * 1024;

pub const IDENTITY_MAGIC: u32 = 0x4A534944; // "JSID"
/// IDENTITY_VERSION = 10: a channel has no switch (docs/ich-and-identifiers-v1.md §11.2.1). Its
/// entry (`IchEntry`) keeps its size, with the byte that held `enabled` reserved: a reader of
/// version 9 would take every channel for a disabled one. Version 9: an alias has no end (§11.2).
/// Its entry (`IlkAliasEntry`) holds when its ILK merged, where version 8's held when the alias
/// expired: a reader of that version would take every alias for an expired one. The rest is version 8's
/// (§11.1): a channel and a person's identifier are two tables. The channel table (`IchEntry`)
/// lists the channels the nodes connect, each without an address; the identifier table
/// (`IdentifierEntry`) is the lookup of a person by an identifier, and an ILK's entry reaches its
/// own rows in it (`IlkEntry::first_identifier`). A reader refuses another version and the writer
/// makes a region of another version again, so writer and readers change together.
pub const IDENTITY_VERSION: u32 = 10;
pub const IDENTITY_DEFINITION_MAX_SKILLS: usize = 16;
pub const IDENTITY_DEFINITION_MAX_HANDBOOKS: usize = 8;
pub const MEMORY_MAGIC: u32 = 0x4A534D4D; // "JSMM"
pub const MEMORY_VERSION: u32 = 1;
pub const MEMORY_MAX_DATA_SIZE: usize = 4 * 1024 * 1024;

pub const OPA_STATUS_OK: u8 = 0;
pub const OPA_STATUS_ERROR: u8 = 1;
pub const OPA_STATUS_LOADING: u8 = 2;

const SEQLOCK_READ_TIMEOUT_MS: u64 = 5;

pub const MAX_NODES: u32 = 1024;
pub const MAX_STATIC_ROUTES: u32 = 256;
pub const MAX_VPN_ASSIGNMENTS: u32 = 256;
/// Maximum number of router-level tap entries per hive. Each tap mirrors
/// matched traffic to one additional destination as a fire-and-forget
/// secondary delivery. 256 is generous for observability use cases without
/// inflating the SHM region appreciably (each TapEntry is ~820 bytes).
pub const MAX_TAP_ENTRIES: u32 = 256;
pub const MAX_REMOTE_HIVES: u32 = 16;
pub const MAX_REMOTE_NODES: u32 = 1024;
pub const MAX_REMOTE_ROUTES: u32 = 256;
pub const MAX_REMOTE_VPNS: u32 = 256;
pub const MAX_REMOTE_TAPS: u32 = 256;

pub const DEFAULT_IDENTITY_MAX_ILKS: u32 = 1_000_000;
pub const DEFAULT_IDENTITY_MAX_TENANTS: u32 = 10_000;
pub const DEFAULT_IDENTITY_MAX_VOCABULARY: u32 = 4_096;
pub const DEFAULT_IDENTITY_MAX_ILK_ALIASES: u32 = 1_000_000;
/// The longest type of a channel (`email`, `slack`, `cloud`...), in bytes.
pub const ICH_CHANNEL_TYPE_MAX_LEN: usize = 32;
/// The longest name of the node that operates a channel, in bytes.
pub const ICH_NODE_MAX_LEN: usize = 128;
/// The longest type of an identifier (`email`, `slack`, `phone`...), in bytes.
pub const IDENTIFIER_TYPE_MAX_LEN: usize = 32;
/// The longest identifier of a person (an address, a workspace and its user, a number), in bytes.
pub const IDENTIFIER_MAX_LEN: usize = 256;

pub const MATCH_EXACT: u8 = 0;
pub const MATCH_PREFIX: u8 = 1;
pub const MATCH_GLOB: u8 = 2;

pub const ACTION_FORWARD: u8 = 0;
pub const ACTION_DROP: u8 = 1;

pub const FLAG_ACTIVE: u16 = 0x0001;
pub const FLAG_DELETED: u16 = 0x0002;
pub const FLAG_STALE: u16 = 0x0004;
/// A frozen, system-owned route entry: published for observability (it is
/// FLAG_ACTIVE so config readers surface it) but skipped by the router FIB so it
/// never participates in forwarding. Used to make the hardcoded `SY.` origin
/// authority rules inspectable in SHM without affecting routing.
pub const FLAG_FROZEN: u16 = 0x0008;
pub const HIVE_FLAG_SELF: u16 = 0x0010;
/// An identity ILK entry that is a virtual person: a Digital Executive (docs/digital-executive-v1-design.md §3).
/// For ILK entries only, and apart from the generic `FLAG_*` bits the node, route and hive tables use.
/// The entry's layout and `IDENTITY_VERSION` do not change: every reader masks `FLAG_ACTIVE`, so a
/// reader that does not know this bit ignores it. Its copies: `crates/fluxbee_sdk/src/identity.rs`
/// and `go/fluxbee-go-sdk/identity_shm.go`.
pub const ILK_FLAG_VIRTUAL: u16 = 0x0100;
/// An identity ILK entry's `work_role`, what the ILK is to the person its `works_for` names
/// (docs/digital-executive-v1-stage-2.md §1.1, docs/digital-executive-v1-stage-3.md §2): none (the
/// ILK works for nobody), the person's conscious, one of its channels, one of its agents, one of
/// its connectors (an IO to an external system), or the entry WF of one of its capabilities. A
/// `capability` alone may work for nobody: its `works_for` all zeros, it is a capability of every
/// ED of its tenant. Its copies: `crates/fluxbee_sdk/src/identity.rs` and
/// `go/fluxbee-go-sdk/identity_shm.go`.
pub const ILK_WORK_ROLE_NONE: u8 = 0;
pub const ILK_WORK_ROLE_CONSCIOUS: u8 = 1;
pub const ILK_WORK_ROLE_CHANNEL: u8 = 2;
pub const ILK_WORK_ROLE_AGENT: u8 = 3;
pub const ILK_WORK_ROLE_CONNECTOR: u8 = 4;
pub const ILK_WORK_ROLE_CAPABILITY: u8 = 5;
/// An identifier slot's state: in use, or one whose identifier was taken out. A lookup goes past a
/// taken-out slot and stops at a free one (flags 0).
pub const IDENTIFIER_FLAG_OCCUPIED: u16 = 0x0001;
pub const IDENTIFIER_FLAG_TOMBSTONE: u16 = 0x0002;
/// Where an identifier names its ILK (`IdentifierEntry::scope`): the whole installation, its
/// `tenant_id` all zeros, or one tenant.
pub const IDENTIFIER_SCOPE_INSTALLATION: u8 = 0;
pub const IDENTIFIER_SCOPE_TENANT: u8 = 1;
/// Who wrote an identifier (`IdentifierEntry::source`): an IO that heard the person, an edit of
/// the person's data, or the person's registration.
pub const IDENTIFIER_SOURCE_IO: u8 = 0;
pub const IDENTIFIER_SOURCE_EDIT: u8 = 1;
pub const IDENTIFIER_SOURCE_REGISTRATION: u8 = 2;

pub const HEARTBEAT_STALE_MS: u64 = 30_000;

pub const SHM_NAME_MAX_LEN: usize = 64;
pub const SHM_NAME_LIMIT: usize = SHM_NAME_MAX_LEN;

const REGION_ALIGNMENT: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum ShmError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("nix error: {0}")]
    Nix(#[from] nix::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid header")]
    InvalidHeader,
    #[error("seqlock read timeout")]
    SeqLockTimeout,
    #[error("name too long")]
    NameTooLong,
    #[error("value too long: {len} > {max}")]
    ValueTooLong { len: usize, max: usize },
    #[error("shared memory slot full")]
    SlotFull,
    #[error("shared memory region not trusted: owner uid {uid}, mode {mode:o}")]
    Untrusted { uid: u32, mode: u32 },
    #[error("identity shm: the ILK is not in the region")]
    IlkNotFound,
}

#[repr(C)]
pub struct ShmHeader {
    pub magic: u32,
    pub version: u32,

    pub router_uuid: [u8; 16],
    pub owner_pid: u32,
    pub _pad0: u32,
    pub owner_start_time: u64,
    pub generation: u64,

    pub seq: AtomicU64,

    pub node_count: u32,
    pub node_max: u32,

    pub created_at: u64,
    pub updated_at: u64,
    pub heartbeat: u64,

    pub hive_id: [u8; 64],
    pub hive_id_len: u16,

    pub router_name: [u8; 64],
    pub router_name_len: u16,

    pub is_gateway: u8,
    pub _flags_reserved: [u8; 3],

    pub opa_policy_version: u64,
    pub opa_load_status: u8,
    pub _opa_pad: [u8; 7],

    pub _reserved: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NodeEntry {
    pub uuid: [u8; 16],
    pub name: [u8; 256],
    pub name_len: u16,
    pub vpn_id: u32,
    pub flags: u16,
    pub connected_at: u64,
    pub _reserved: [u8; 32],
}

#[repr(C)]
pub struct ConfigHeader {
    pub magic: u32,
    pub version: u32,

    pub owner_uuid: [u8; 16],
    pub owner_pid: u32,
    pub _pad0: u32,
    pub owner_start_time: u64,
    pub heartbeat: u64,

    pub seq: AtomicU64,

    pub static_route_count: u32,
    pub vpn_assignment_count: u32,
    pub config_version: u64,

    pub hive_id: [u8; 64],
    pub hive_id_len: u16,

    pub created_at: u64,
    pub updated_at: u64,

    /// ROUTER-TAP-2: number of installed tap entries in the taps section.
    pub tap_count: u32,
    pub _reserved: [u8; 34],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StaticRouteEntry {
    pub prefix: [u8; 256],
    pub prefix_len: u16,
    pub match_kind: u8,
    pub action: u8,

    pub next_hop_hive: [u8; 32],
    pub next_hop_hive_len: u8,
    pub _pad: [u8; 3],

    pub metric: u32,
    pub priority: u16,
    pub flags: u16,
    pub installed_at: u64,
    pub _reserved: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VpnAssignment {
    pub pattern: [u8; 256],
    pub pattern_len: u16,
    pub match_kind: u8,
    pub _pad0: u8,

    pub vpn_id: u32,
    pub priority: u16,
    pub flags: u16,

    pub _reserved: [u8; 20],
}

/// Router-level tap entry. When a unicast message matches `(match_src, match_dst)`,
/// the router enqueues a fire-and-forget secondary copy to `target`. The copy
/// carries `meta.via_tap = true` so it cannot itself trigger further taps
/// (single-hop tap semantics). Matching uses exact L2 names (no wildcards in v1).
///
/// `target` may live in another hive — the router resolves the copy through
/// normal cross-hive routing. VPN mismatch between matched traffic and target
/// causes the copy to be dropped with a warn log; the primary delivery is
/// never affected.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TapEntry {
    pub match_src: [u8; 256],
    pub match_src_len: u16,
    pub _pad0: [u8; 6],

    pub match_dst: [u8; 256],
    pub match_dst_len: u16,
    pub _pad1: [u8; 6],

    pub target: [u8; 256],
    pub target_len: u16,
    pub _pad2: [u8; 6],

    /// 0 = best_effort (only mode supported in v1).
    pub mode: u8,
    pub enabled: u8,
    pub flags: u16,
    pub installed_at: u64,

    pub _reserved: [u8; 32],
}

#[repr(C)]
pub struct LsaHeader {
    pub magic: u32,
    pub version: u32,

    pub gateway_uuid: [u8; 16],
    pub owner_pid: u32,
    pub _pad0: u32,
    pub owner_start_time: u64,
    pub heartbeat: u64,

    pub seq: AtomicU64,

    pub hive_count: u32,
    pub total_node_count: u32,
    pub total_route_count: u32,
    pub total_vpn_count: u32,
    pub total_tap_count: u32,

    pub created_at: u64,
    pub updated_at: u64,

    pub local_hive_id: [u8; 64],
    pub local_hive_id_len: u16,

    pub _reserved: [u8; 34],
}

#[repr(C)]
pub struct OpaHeader {
    pub magic: u32,
    pub version: u32,

    pub seq: AtomicU64,

    pub policy_version: u64,
    pub wasm_size: u32,
    pub _pad0: u32,
    pub wasm_hash: [u8; 32],

    pub updated_at: u64,
    pub heartbeat: u64,

    pub status: u8,
    pub _pad1: u8,

    pub entrypoint: [u8; 64],
    pub entrypoint_len: u16,

    pub owner_uuid: [u8; 16],
    pub owner_pid: u32,
    pub _pad2: u32,

    pub _reserved: [u8; 20],
}

#[repr(C)]
pub struct IdentityHeader {
    pub magic: u32,
    pub version: u32,
    pub seq: AtomicU64,

    pub tenant_count: u32,
    pub ilk_count: u32,
    pub ich_count: u32,
    pub identifier_count: u32,
    pub vocabulary_count: u32,
    pub ilk_alias_count: u32,

    pub max_ilks: u32,
    pub max_tenants: u32,
    pub max_ichs: u32,
    pub identifier_slots: u32,
    pub max_vocabulary: u32,
    pub max_ilk_aliases: u32,

    pub updated_at: u64,
    pub heartbeat: u64,

    pub owner_uuid: [u8; 16],
    pub owner_pid: u32,
    pub is_primary: u8,
    pub _pad0: [u8; 3],

    pub hive_id: [u8; 64],
    pub hive_id_len: u16,

    /// Storage's AI access snapshot, issued_at_ms in little endian. Zero until the
    /// first snapshot. These were reserved bytes in version 10, so offsets stay put.
    pub _reserved: [u8; 6],
}

#[repr(C)]
pub struct MemoryHeader {
    pub magic: u32,
    pub version: u32,
    pub seq: AtomicU64,

    pub data_size: u32,
    pub thread_count: u32,

    pub updated_at: u64,
    pub heartbeat: u64,

    pub owner_uuid: [u8; 16],
    pub owner_pid: u32,
    pub _pad0: u32,

    pub hive_id: [u8; 64],
    pub hive_id_len: u16,

    pub _reserved: [u8; 30],
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryShmSnapshot {
    pub schema_version: u32,
    pub updated_at: u64,
    #[serde(default)]
    pub threads: Vec<MemoryShmThreadEntry>,
}

/// One communication's memory package (docs/router-stream-v1.md §6.2): the communication is
/// `(thread_id, agent_ilk)`; `agent_node` is where its router delivers, the key the router looks it
/// up by.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryShmThreadEntry {
    pub thread_id: String,
    pub agent_ilk: String,
    pub agent_node: String,
    pub package: MemoryPackage,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TenantEntry {
    pub tenant_id: [u8; 16],
    pub name: [u8; 128],
    pub domain: [u8; 128],
    pub status: u8,
    pub flags: u16,
    pub _pad0: [u8; 5],
    pub max_ilks: u32,
    pub sponsor_tenant_id: [u8; 16],
    pub created_at: u64,
    pub updated_at: u64,
}

/// The code of the status `registering` in an `IlkEntry`: a person the frontdesk is registering
/// (docs/registration-by-capability-v1.md §5.1). SY.identity writes it.
pub const ILK_REG_STATUS_REGISTERING: u8 = 3;

/// The name of an `IlkEntry`'s `registration_status`, as SY.identity writes its codes; `None` for
/// a code no version of it writes.
pub fn registration_status_name(code: u8) -> Option<&'static str> {
    match code {
        0 => Some("temporary"),
        1 => Some("partial"),
        2 => Some("complete"),
        ILK_REG_STATUS_REGISTERING => Some("registering"),
        _ => None,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IlkEntry {
    pub ilk_id: [u8; 16],
    pub ilk_type: u8,
    pub registration_status: u8,
    pub flags: u16,
    pub tenant_id: [u8; 16],
    pub display_name: [u8; 128],
    pub handler_node: [u8; 128],
    /// The first of this ILK's identifiers in the identifier table: its slot plus one, 0 for none.
    /// Each row names the next one (`IdentifierEntry::next`).
    pub first_identifier: u32,
    /// How many identifiers this ILK has.
    pub identifier_count: u16,
    pub _pad0: [u8; 2],
    pub role_hash: [u8; 32],
    pub skill_hashes: [[u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
    pub skill_count: u16,
    pub handbook_count: u16,
    pub handbook_hashes: [[u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
    pub created_at: u64,
    pub updated_at: u64,
    pub personality_hash: [u8; 32],
    /// The person this ILK works for: its ILK's 16 bytes, all zeros for nobody.
    pub works_for: [u8; 16],
    /// What this ILK is to that person (`ILK_WORK_ROLE_*`), `ILK_WORK_ROLE_NONE` for nobody; or
    /// `ILK_WORK_ROLE_CAPABILITY` with `works_for` all zeros, a capability of every ED of its
    /// tenant.
    pub work_role: u8,
    pub _pad1: [u8; 7],
    /// An ILK's document: a person's (docs/digital-executive-v1-stage-2.md §1.2), a capability's
    /// door's (docs/digital-executive-v1-layer-3.md §14, step 4) or a legal entity's structure
    /// (§14): the first 8 bytes of its SHA-256, its 16-hex prefix, which names its file in the
    /// people folder (`person-<uuid>_<hash16>.json`, `capability-<uuid>_<hash16>.json`,
    /// `legal-<uuid>_<hash16>.json`); all zeros for none. SY.identity writes it from release 2C;
    /// until then every entry holds zeros.
    pub document_hash: [u8; 8],
}

/// A channel: what a node connects (a mailbox, a Slack app, Cloud's door), of the ILK that speaks
/// through it (docs/ich-and-identifiers-v1.md §2, §5). It holds no address.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IchEntry {
    pub ich_id: [u8; 16],
    /// The ILK that speaks through the channel: the ED its node works for, or the node itself.
    pub ilk_id: [u8; 16],
    pub channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    /// The node that operates the channel, by its full name (`IO.x@hive`).
    pub node: [u8; ICH_NODE_MAX_LEN],
    pub flags: u16,
    /// Reserved: its first byte held `enabled` until version 9.
    pub _pad0: [u8; 6],
    pub added_at: u64,
}

/// An identifier of a person: how a medium names them (an address, a workspace and its user, a
/// number), in a scope (docs/ich-and-identifiers-v1.md §3). One slot of the lookup table, found
/// from its hash (`compute_identifier_hash`); the rows of one ILK are chained from its entry
/// (`IlkEntry::first_identifier`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IdentifierEntry {
    pub hash: u64,
    /// The identifier's type, in lower case.
    pub id_type: [u8; IDENTIFIER_TYPE_MAX_LEN],
    /// The identifier as it was written; a lookup ignores its case (ASCII).
    pub identifier: [u8; IDENTIFIER_MAX_LEN],
    /// The tenant of a tenant's scope; all zeros in the installation's.
    pub tenant_id: [u8; 16],
    pub ilk_id: [u8; 16],
    pub written_at: u64,
    /// `IDENTIFIER_FLAG_*`; 0 for a free slot.
    pub flags: u16,
    /// `IDENTIFIER_SCOPE_*`.
    pub scope: u8,
    /// `IDENTIFIER_SOURCE_*`.
    pub source: u8,
    /// The ILK's next identifier: its slot plus one, 0 for the last.
    pub next: u32,
}

impl IdentifierEntry {
    /// The scope the identifier names its ILK in.
    pub fn identifier_scope(&self) -> IdentifierScope {
        if self.scope == IDENTIFIER_SCOPE_TENANT {
            IdentifierScope::Tenant(self.tenant_id)
        } else {
            IdentifierScope::Installation
        }
    }
}

/// Where an identifier names its ILK: in the whole installation, or in one tenant
/// (docs/ich-and-identifiers-v1.md §3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdentifierScope {
    Installation,
    Tenant([u8; 16]),
}

impl IdentifierScope {
    /// The scope's byte in an entry (`IDENTIFIER_SCOPE_*`).
    pub fn kind(self) -> u8 {
        match self {
            Self::Installation => IDENTIFIER_SCOPE_INSTALLATION,
            Self::Tenant(_) => IDENTIFIER_SCOPE_TENANT,
        }
    }

    /// The scope's tenant in an entry: all zeros for the installation.
    pub fn tenant_id(self) -> [u8; 16] {
        match self {
            Self::Installation => [0u8; 16],
            Self::Tenant(tenant_id) => tenant_id,
        }
    }
}

/// One more name of a person: the id of an ILK that merged into another, and the ILK that stays
/// (docs/ich-and-identifiers-v1.md §8, §11.2). It has no end: it goes when the ILK it points to
/// is purged. The merged ILK has no entry of its own, and an alias points at an ILK that stays,
/// so it is followed in one step.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IlkAliasEntry {
    pub old_ilk_id: [u8; 16],
    pub canonical_ilk_id: [u8; 16],
    /// When the ILK merged, in epoch milliseconds.
    pub merged_at: u64,
    pub flags: u16,
    pub _reserved: [u8; 22],
}

// Go SDK (go/fluxbee-go-sdk/identity_shm.go) hardcodes these byte sizes to
// compute SHM offsets. If you change any identity struct above, update these
// const-asserts AND the matching Go SDK constants in lockstep, or Go will read
// from the wrong offsets and silently miss every ILK/tenant entry.
const _: () = {
    assert!(std::mem::size_of::<IdentityHeader>() == 176);
    assert!(std::mem::size_of::<TenantEntry>() == 320);
    assert!(std::mem::size_of::<IlkEntry>() == 1184);
    // The fields the Go SDK reads, and the ones version 7 added (go/fluxbee-go-sdk/testdata/
    // identity_layout/ilk_entry.json holds the same numbers for all three copies).
    assert!(std::mem::offset_of!(IlkEntry, flags) == 18);
    assert!(std::mem::offset_of!(IlkEntry, display_name) == 36);
    assert!(std::mem::offset_of!(IlkEntry, handler_node) == 164);
    assert!(std::mem::offset_of!(IlkEntry, personality_hash) == 1120);
    assert!(std::mem::offset_of!(IlkEntry, works_for) == 1152);
    assert!(std::mem::offset_of!(IlkEntry, work_role) == 1168);
    assert!(std::mem::offset_of!(IlkEntry, document_hash) == 1176);
    // The channel and identifier tables and the two fields an ILK reaches its identifiers by,
    // which the Rust SDK reads (go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json
    // holds their numbers for the two copies).
    assert!(std::mem::offset_of!(IlkEntry, first_identifier) == 292);
    assert!(std::mem::offset_of!(IlkEntry, identifier_count) == 296);
    assert!(std::mem::size_of::<IchEntry>() == 208);
    assert!(std::mem::size_of::<IdentifierEntry>() == 344);
    // The alias table, which the Go SDK and the Rust SDK read (go/fluxbee-go-sdk/testdata/
    // identity_layout/alias_entry.json holds its numbers for the three copies).
    assert!(std::mem::size_of::<IlkAliasEntry>() == 64);
    assert!(std::mem::offset_of!(IlkAliasEntry, canonical_ilk_id) == 16);
    assert!(std::mem::offset_of!(IlkAliasEntry, merged_at) == 32);
    assert!(std::mem::offset_of!(IlkAliasEntry, flags) == 40);
};

/// The `work_role` byte of a role's name (`conscious`, `channel`, `agent`, `connector`,
/// `capability`), as an ILK record holds it; `None` for any other name. An ILK that works for
/// nobody, but a capability of every ED of its tenant, has no role and is written
/// `ILK_WORK_ROLE_NONE`.
pub fn ilk_work_role_code(role: &str) -> Option<u8> {
    match role {
        "conscious" => Some(ILK_WORK_ROLE_CONSCIOUS),
        "channel" => Some(ILK_WORK_ROLE_CHANNEL),
        "agent" => Some(ILK_WORK_ROLE_AGENT),
        "connector" => Some(ILK_WORK_ROLE_CONNECTOR),
        "capability" => Some(ILK_WORK_ROLE_CAPABILITY),
        _ => None,
    }
}

/// The role's name of a `work_role` byte; `None` for `ILK_WORK_ROLE_NONE` and any unknown byte.
pub fn ilk_work_role_name(code: u8) -> Option<&'static str> {
    match code {
        ILK_WORK_ROLE_CONSCIOUS => Some("conscious"),
        ILK_WORK_ROLE_CHANNEL => Some("channel"),
        ILK_WORK_ROLE_AGENT => Some("agent"),
        ILK_WORK_ROLE_CONNECTOR => Some("connector"),
        ILK_WORK_ROLE_CAPABILITY => Some("capability"),
        _ => None,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VocabularyEntry {
    pub tag: [u8; 64],
    pub tag_len: u16,
    pub category: u8,
    pub flags: u8,
    pub description: [u8; 128],
    pub description_len: u16,
    pub _pad0: [u8; 6],
    pub created_at: u64,
    pub deprecated_at: u64,
    pub _reserved: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RemoteHiveEntry {
    pub hive_id: [u8; 64],
    pub hive_id_len: u16,
    pub router_uuid: [u8; 16],
    pub router_name: [u8; 64],
    pub router_name_len: u16,

    pub last_lsa_seq: u64,
    pub last_updated: u64,
    pub flags: u16,

    pub node_count: u32,
    pub route_count: u32,
    pub vpn_count: u32,
    pub tap_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RemoteNodeEntry {
    pub uuid: [u8; 16],
    pub name: [u8; 256],
    pub name_len: u16,

    pub vpn_id: u32,
    pub hive_index: u16,

    pub flags: u16,
    pub _reserved: [u8; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RemoteRouteEntry {
    pub prefix: [u8; 256],
    pub prefix_len: u16,
    pub match_kind: u8,
    pub action: u8,

    pub next_hop_hive: [u8; 32],
    pub next_hop_hive_len: u8,
    pub _pad: [u8; 3],

    pub metric: u32,
    pub priority: u16,
    pub flags: u16,
    pub hive_index: u16,
    pub _reserved: [u8; 14],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RemoteVpnEntry {
    pub pattern: [u8; 256],
    pub pattern_len: u16,
    pub match_kind: u8,
    pub _pad0: u8,

    pub vpn_id: u32,
    pub priority: u16,
    pub flags: u16,

    pub hive_index: u16,
    pub _reserved: [u8; 18],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RemoteTapEntry {
    pub match_src: [u8; 256],
    pub match_src_len: u16,
    pub _pad0: [u8; 6],

    pub match_dst: [u8; 256],
    pub match_dst_len: u16,
    pub _pad1: [u8; 6],

    pub target: [u8; 256],
    pub target_len: u16,
    pub _pad2: [u8; 6],

    pub mode: u8,
    pub enabled: u8,
    pub flags: u16,
    pub hive_index: u16,
    pub _reserved: [u8; 38],
}

#[derive(Clone, Copy, Debug)]
struct RegionLayout {
    header_offset: usize,
    node_offset: usize,
    static_offset: usize,
    vpn_offset: usize,
    /// ROUTER-TAP-2: byte offset of the taps section within the config
    /// region. Zero when the region doesn't host taps (e.g. router region).
    tap_offset: usize,
    hive_offset: usize,
    remote_node_offset: usize,
    remote_route_offset: usize,
    remote_vpn_offset: usize,
    remote_tap_offset: usize,
    total_len: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentityRegionLimits {
    pub max_ilks: u32,
    pub max_tenants: u32,
    pub max_vocabulary: u32,
    pub max_ilk_aliases: u32,
}

impl std::fmt::Display for IdentityRegionLimits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "max_ilks={} max_tenants={} max_vocabulary={} max_ilk_aliases={}",
            self.max_ilks, self.max_tenants, self.max_vocabulary, self.max_ilk_aliases
        )
    }
}

impl Default for IdentityRegionLimits {
    fn default() -> Self {
        Self {
            max_ilks: DEFAULT_IDENTITY_MAX_ILKS,
            max_tenants: DEFAULT_IDENTITY_MAX_TENANTS,
            max_vocabulary: DEFAULT_IDENTITY_MAX_VOCABULARY,
            max_ilk_aliases: DEFAULT_IDENTITY_MAX_ILK_ALIASES,
        }
    }
}

impl IdentityRegionLimits {
    /// The channels the region has room for: one for each ILK. A channel is a node's, and every
    /// node is an ILK.
    pub fn max_ichs(self) -> u32 {
        self.max_ilks
    }

    /// The identifiers the region is meant to hold: four for each ILK.
    pub fn max_identifiers(self) -> u32 {
        self.max_ilks.saturating_mul(4)
    }

    /// The slots of the identifier table: twice the identifiers it is meant to hold, so a lookup
    /// finds its slot in a few steps.
    pub fn identifier_slots(self) -> u32 {
        self.max_identifiers().saturating_mul(2)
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
    vocabulary_offset: usize,
    total_len: usize,
    limits: IdentityRegionLimits,
}

#[derive(Debug)]
pub struct ShmSnapshot {
    pub header: ShmHeaderSnapshot,
    pub nodes: Vec<NodeEntry>,
}

#[derive(Debug, Clone)]
pub struct ShmHeaderSnapshot {
    pub router_uuid: Uuid,
    pub router_name: String,
    pub hive_id: String,
    pub is_gateway: bool,
    pub node_count: u32,
    pub heartbeat: u64,
    pub generation: u64,
    pub opa_policy_version: u64,
    pub opa_load_status: u8,
}

#[derive(Debug)]
pub struct ConfigSnapshot {
    pub header: ConfigHeaderSnapshot,
    pub routes: Vec<StaticRouteEntry>,
    pub vpns: Vec<VpnAssignment>,
    /// ROUTER-TAP-2: installed tap entries read from the taps section.
    pub taps: Vec<TapEntry>,
}

#[derive(Debug, Clone, Copy)]
pub struct ConfigHeaderSnapshot {
    pub static_route_count: u32,
    pub vpn_assignment_count: u32,
    pub config_version: u64,
    pub heartbeat: u64,
    /// ROUTER-TAP-2: number of installed taps for observability/listing.
    pub tap_count: u32,
}

#[derive(Debug, Clone)]
pub struct LsaSnapshot {
    pub header: LsaHeaderSnapshot,
    pub hives: Vec<RemoteHiveEntry>,
    pub nodes: Vec<RemoteNodeEntry>,
    pub routes: Vec<RemoteRouteEntry>,
    pub vpns: Vec<RemoteVpnEntry>,
    pub taps: Vec<RemoteTapEntry>,
}

#[derive(Debug, Clone, Copy)]
pub struct LsaHeaderSnapshot {
    pub hive_count: u32,
    pub total_node_count: u32,
    pub total_route_count: u32,
    pub total_vpn_count: u32,
    pub total_tap_count: u32,
    pub heartbeat: u64,
}

#[derive(Debug, Clone)]
pub struct OpaSnapshot {
    pub header: OpaHeaderSnapshot,
    pub wasm: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct IdentitySnapshot {
    pub header: IdentityHeaderSnapshot,
    pub tenants: Vec<TenantEntry>,
    pub ilks: Vec<IlkEntry>,
    /// The channels the nodes connect. A person's identifiers are not in a snapshot: one is looked
    /// up by its key (`resolve_identifier`), an ILK's are read from its entry (`identifiers_of`).
    pub ichs: Vec<IchEntry>,
    pub ilk_aliases: Vec<IlkAliasEntry>,
    pub vocabulary: Vec<VocabularyEntry>,
}

#[derive(Debug, Clone, Copy)]
pub struct IdentityHeaderSnapshot {
    pub tenant_count: u32,
    pub ilk_count: u32,
    pub ich_count: u32,
    pub identifier_count: u32,
    pub vocabulary_count: u32,
    pub ilk_alias_count: u32,
    pub max_ilks: u32,
    pub max_tenants: u32,
    pub max_ichs: u32,
    pub identifier_slots: u32,
    pub max_vocabulary: u32,
    pub max_ilk_aliases: u32,
    pub heartbeat: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone)]
pub struct OpaHeaderSnapshot {
    pub policy_version: u64,
    pub wasm_size: u32,
    pub wasm_hash: [u8; 32],
    pub updated_at: u64,
    pub heartbeat: u64,
    pub status: u8,
    pub entrypoint: String,
    pub owner_uuid: Uuid,
    pub owner_pid: u32,
}

#[derive(Debug, Clone)]
pub struct MemoryHeaderSnapshot {
    pub data_size: u32,
    pub thread_count: u32,
    pub updated_at: u64,
    pub heartbeat: u64,
    pub owner_uuid: Uuid,
    pub owner_pid: u32,
}

pub struct RouterRegionWriter {
    mmap: MmapMut,
    layout: RegionLayout,
}

pub struct RouterRegionReader {
    mmap: Mmap,
    layout: RegionLayout,
}

pub struct ConfigRegionWriter {
    mmap: MmapMut,
    layout: RegionLayout,
}

pub struct ConfigRegionReader {
    mmap: Mmap,
    layout: RegionLayout,
}

pub struct LsaRegionWriter {
    mmap: MmapMut,
    layout: RegionLayout,
}

pub struct LsaRegionReader {
    mmap: Mmap,
    layout: RegionLayout,
}

pub struct OpaRegionReader {
    mmap: Mmap,
}

pub struct OpaRegionWriter {
    mmap: MmapMut,
}

pub struct IdentityRegionWriter {
    mmap: MmapMut,
    layout: IdentityRegionLayout,
    /// Which revision's flags this writer successfully installed in the tenant table.
    ai_revision: Option<u64>,
}

pub struct IdentityRegionReader {
    mmap: Mmap,
    layout: IdentityRegionLayout,
}

#[derive(Debug)]
pub struct MemoryRegionWriter {
    mmap: MmapMut,
    layout: RegionLayout,
}

#[derive(Debug)]
pub struct MemoryRegionReader {
    mmap: Mmap,
    layout: RegionLayout,
    /// The last snapshot read, with the seqlock sequence it was read at (`read_snapshot_cached`).
    cached: Option<(u64, Arc<MemoryShmSnapshot>)>,
}

trait SeqHeader {
    fn seq(&mut self) -> &mut AtomicU64;
}

impl SeqHeader for ShmHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

impl SeqHeader for ConfigHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

impl SeqHeader for LsaHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

impl SeqHeader for OpaHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

impl SeqHeader for IdentityHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

impl SeqHeader for MemoryHeader {
    fn seq(&mut self) -> &mut AtomicU64 {
        &mut self.seq
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IdentityHeaderDebugState {
    pub seq: u64,
    pub tenant_count: u32,
    pub ilk_count: u32,
    pub ich_count: u32,
    pub identifier_count: u32,
    pub ilk_alias_count: u32,
    pub updated_at: u64,
    pub heartbeat: u64,
}

impl RouterRegionWriter {
    pub fn open_or_create(
        name: &str,
        router_uuid: Uuid,
        hive_id: &str,
        router_name: &str,
        is_gateway: bool,
    ) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_router();
        let mut created = false;
        let mut mmap = open_or_create_region(name, layout.total_len, |mmap| {
            initialize_router_header(mmap, router_uuid, hive_id, router_name, is_gateway);
            created = true;
        })?;
        normalize_seq_header::<ShmHeader>(&mut mmap, layout.header_offset, "router shm")?;
        let mut writer = Self { mmap, layout };
        if !created {
            writer.take_over(router_uuid, hive_id, router_name, is_gateway)?;
        }
        Ok(writer)
    }

    /// A restarted router finds its region as the previous process left it (the name is fixed in
    /// identity.yaml). Its in-memory node table starts empty, so the region's does too: otherwise
    /// sibling routers and SY.orchestrator would go on seeing nodes that never reconnect.
    fn take_over(
        &mut self,
        router_uuid: Uuid,
        hive_id: &str,
        router_name: &str,
        is_gateway: bool,
    ) -> Result<(), ShmError> {
        let (header, nodes): (&mut ShmHeader, &mut [NodeEntry]) =
            router_header_and_nodes_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in nodes.iter_mut() {
            *entry = empty_node_entry();
        }
        header.node_count = 0;
        header.router_uuid = *router_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header.owner_start_time = now_epoch_ms();
        header.generation = header.generation.saturating_add(1);
        header.hive_id = [0; 64];
        header.hive_id_len = copy_bytes_with_len(&mut header.hive_id, hive_id) as u16;
        header.router_name = [0; 64];
        header.router_name_len = copy_bytes_with_len(&mut header.router_name, router_name) as u16;
        header.is_gateway = if is_gateway { 1 } else { 0 };
        header.updated_at = header.owner_start_time;
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn read_snapshot(&self) -> Option<ShmSnapshot> {
        let header = self.header_ref()?;
        read_router_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn update_opa_status(&mut self, policy_version: u64, load_status: u8) {
        let Some(header) = self.header_mut() else {
            return;
        };
        if header.opa_policy_version == policy_version && header.opa_load_status == load_status {
            return;
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        header.opa_policy_version = policy_version;
        header.opa_load_status = load_status;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
    }

    pub fn register_node(
        &mut self,
        node_uuid: Uuid,
        name: &str,
        vpn_id: u32,
        connected_at: u64,
    ) -> Result<(), ShmError> {
        if name.len() > 256 {
            return Err(ShmError::ValueTooLong {
                len: name.len(),
                max: 256,
            });
        }
        let (header, nodes): (&mut ShmHeader, &mut [NodeEntry]) =
            router_header_and_nodes_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        // A node registered again keeps its own slot; only a new one takes the first free slot.
        // Unregistering leaves holes, so a free slot can come before the node's own.
        let own_slot = nodes.iter().position(|entry| {
            entry.flags & FLAG_ACTIVE != 0 && entry.uuid == *node_uuid.as_bytes()
        });
        let slot = own_slot.or_else(|| {
            nodes
                .iter()
                .position(|entry| entry.flags & FLAG_ACTIVE == 0)
        });
        let Some(entry) = slot.map(|index| &mut nodes[index]) else {
            return Err(ShmError::SlotFull);
        };

        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        *entry = empty_node_entry();
        entry.uuid = *node_uuid.as_bytes();
        entry.name_len = copy_bytes_with_len(&mut entry.name, name) as u16;
        entry.vpn_id = vpn_id;
        entry.flags = FLAG_ACTIVE;
        entry.connected_at = connected_at;
        header.node_count = count_active_nodes(nodes);
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn unregister_node(&mut self, node_uuid: Uuid) -> Result<(), ShmError> {
        let (header, nodes): (&mut ShmHeader, &mut [NodeEntry]) =
            router_header_and_nodes_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let mut found = false;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in nodes.iter_mut() {
            if entry.flags & FLAG_ACTIVE == 0 {
                continue;
            }
            if entry.uuid == *node_uuid.as_bytes() {
                *entry = empty_node_entry();
                entry.flags = FLAG_DELETED;
                found = true;
                break;
            }
        }
        if found {
            header.node_count = count_active_nodes(nodes);
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(())
    }

    pub fn update_node_vpn(&mut self, node_uuid: Uuid, vpn_id: u32) -> Result<(), ShmError> {
        let (header, nodes): (&mut ShmHeader, &mut [NodeEntry]) =
            router_header_and_nodes_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let mut updated = false;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in nodes.iter_mut() {
            if entry.flags & FLAG_ACTIVE == 0 {
                continue;
            }
            if entry.uuid == *node_uuid.as_bytes() {
                entry.vpn_id = vpn_id;
                updated = true;
                break;
            }
        }
        if updated {
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(())
    }

    fn header_ref(&self) -> Option<&ShmHeader> {
        header_ref::<ShmHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }

    fn header_mut(&mut self) -> Option<&mut ShmHeader> {
        header_mut::<ShmHeader>(&mut self.mmap, self.layout.header_offset)
    }
}

impl RouterRegionReader {
    pub fn open_read_only(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_router();
        let mmap = open_read_only_region(name, layout.total_len)?;
        Ok(Self { mmap, layout })
    }

    /// `open_read_only` for another router's region, which only `owner_uid` may own and write:
    /// `ShmError::Untrusted` otherwise, checked on the open descriptor before anything is mapped.
    /// A region another user made could feed a router nodes (docs/control-path-hardening-v1.md §5).
    pub fn open_read_only_owned_by(name: &str, owner_uid: u32) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_router();
        let cstr = CString::new(name).map_err(|_| ShmError::NameTooLong)?;
        let fd = shm_open(
            cstr.as_c_str(),
            OFlag::O_RDONLY,
            nix::sys::stat::Mode::empty(),
        )?;
        let stat = fstat(fd.as_raw_fd())?;
        // `mode_t` is u16 on macOS but already u32 on Linux, where clippy calls this useless.
        #[allow(clippy::useless_conversion)]
        let mode = u32::from(stat.st_mode) & 0o777;
        if !region_owner_trusted(stat.st_uid, mode, owner_uid) {
            return Err(ShmError::Untrusted {
                uid: stat.st_uid,
                mode,
            });
        }
        let mmap = unsafe {
            MmapOptions::new()
                .len(layout.total_len)
                .map(fd.as_raw_fd())?
        };
        if !is_region_valid(mmap.as_ref()) {
            return Err(ShmError::InvalidHeader);
        }
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Option<ShmSnapshot> {
        let header = self.header_ref()?;
        read_router_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    fn header_ref(&self) -> Option<&ShmHeader> {
        header_ref::<ShmHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }
}

impl ConfigRegionWriter {
    pub fn open_or_create(name: &str, owner_uuid: Uuid, hive_id: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_config();
        let mut mmap = open_or_create_region(name, layout.total_len, |mmap| {
            initialize_config_header(mmap, owner_uuid, hive_id);
        })?;
        normalize_seq_header::<ConfigHeader>(&mut mmap, layout.header_offset, "config shm")?;
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Option<ConfigSnapshot> {
        let header = self.header_ref()?;
        read_config_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn write_static_routes(
        &mut self,
        routes: &[StaticRouteEntry],
        bump_version: bool,
    ) -> Result<(), ShmError> {
        if routes.len() > MAX_STATIC_ROUTES as usize {
            return Err(ShmError::ValueTooLong {
                len: routes.len(),
                max: MAX_STATIC_ROUTES as usize,
            });
        }
        let (header, entries): (&mut ConfigHeader, &mut [StaticRouteEntry]) =
            config_header_and_routes_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in entries.iter_mut() {
            *entry = empty_static_route();
        }
        for (idx, route) in routes.iter().enumerate() {
            entries[idx] = *route;
        }
        header.static_route_count = routes.len() as u32;
        if bump_version {
            header.config_version = header.config_version.saturating_add(1);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// ROUTER-TAP-2: replace the entire taps section with `taps`. Same
    /// write semantics as routes/vpns: seqlock-guarded, zeroed empty slots,
    /// optional config_version bump for change notification consumers.
    pub fn write_taps(&mut self, taps: &[TapEntry], bump_version: bool) -> Result<(), ShmError> {
        if taps.len() > MAX_TAP_ENTRIES as usize {
            return Err(ShmError::ValueTooLong {
                len: taps.len(),
                max: MAX_TAP_ENTRIES as usize,
            });
        }
        let (header, entries): (&mut ConfigHeader, &mut [TapEntry]) =
            config_header_and_taps_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in entries.iter_mut() {
            *entry = empty_tap_entry();
        }
        for (idx, tap) in taps.iter().enumerate() {
            entries[idx] = *tap;
        }
        header.tap_count = taps.len() as u32;
        if bump_version {
            header.config_version = header.config_version.saturating_add(1);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn write_vpn_assignments(
        &mut self,
        vpns: &[VpnAssignment],
        bump_version: bool,
    ) -> Result<(), ShmError> {
        if vpns.len() > MAX_VPN_ASSIGNMENTS as usize {
            return Err(ShmError::ValueTooLong {
                len: vpns.len(),
                max: MAX_VPN_ASSIGNMENTS as usize,
            });
        }
        let (header, entries): (&mut ConfigHeader, &mut [VpnAssignment]) =
            config_header_and_vpns_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in entries.iter_mut() {
            *entry = empty_vpn_assignment();
        }
        for (idx, vpn) in vpns.iter().enumerate() {
            entries[idx] = *vpn;
        }
        header.vpn_assignment_count = vpns.len() as u32;
        if bump_version {
            header.config_version = header.config_version.saturating_add(1);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    fn header_ref(&self) -> Option<&ConfigHeader> {
        header_ref::<ConfigHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }

    fn header_mut(&mut self) -> Option<&mut ConfigHeader> {
        header_mut::<ConfigHeader>(&mut self.mmap, self.layout.header_offset)
    }
}

impl ConfigRegionReader {
    pub fn open_read_only(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_config();
        let mmap = open_read_only_region(name, layout.total_len)?;
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Option<ConfigSnapshot> {
        let header = self.header_ref()?;
        read_config_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn read_header(&self) -> Option<ConfigHeaderSnapshot> {
        let header = self.header_ref()?;
        Some(ConfigHeaderSnapshot {
            static_route_count: header.static_route_count,
            vpn_assignment_count: header.vpn_assignment_count,
            config_version: header.config_version,
            heartbeat: header.heartbeat,
            tap_count: header.tap_count,
        })
    }

    fn header_ref(&self) -> Option<&ConfigHeader> {
        header_ref::<ConfigHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }
}

impl LsaRegionWriter {
    pub fn open_or_create(name: &str, gateway_uuid: Uuid, hive_id: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_lsa();
        let mut mmap = open_or_create_region(name, layout.total_len, |mmap| {
            initialize_lsa_header(mmap, gateway_uuid, hive_id);
        })?;
        normalize_seq_header::<LsaHeader>(&mut mmap, layout.header_offset, "lsa shm")?;
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Option<LsaSnapshot> {
        let header = self.header_ref()?;
        read_lsa_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn write_snapshot(
        &mut self,
        hives: &[RemoteHiveEntry],
        nodes: &[RemoteNodeEntry],
        routes: &[RemoteRouteEntry],
        vpns: &[RemoteVpnEntry],
        taps: &[RemoteTapEntry],
    ) -> Result<(), ShmError> {
        if hives.len() > MAX_REMOTE_HIVES as usize {
            return Err(ShmError::ValueTooLong {
                len: hives.len(),
                max: MAX_REMOTE_HIVES as usize,
            });
        }
        if nodes.len() > MAX_REMOTE_NODES as usize {
            return Err(ShmError::ValueTooLong {
                len: nodes.len(),
                max: MAX_REMOTE_NODES as usize,
            });
        }
        if routes.len() > MAX_REMOTE_ROUTES as usize {
            return Err(ShmError::ValueTooLong {
                len: routes.len(),
                max: MAX_REMOTE_ROUTES as usize,
            });
        }
        if vpns.len() > MAX_REMOTE_VPNS as usize {
            return Err(ShmError::ValueTooLong {
                len: vpns.len(),
                max: MAX_REMOTE_VPNS as usize,
            });
        }
        if taps.len() > MAX_REMOTE_TAPS as usize {
            return Err(ShmError::ValueTooLong {
                len: taps.len(),
                max: MAX_REMOTE_TAPS as usize,
            });
        }
        let (header, hive_entries, node_entries, route_entries, vpn_entries, tap_entries): (
            &mut LsaHeader,
            &mut [RemoteHiveEntry],
            &mut [RemoteNodeEntry],
            &mut [RemoteRouteEntry],
            &mut [RemoteVpnEntry],
            &mut [RemoteTapEntry],
        ) = lsa_header_and_entries_mut(&mut self.mmap, &self.layout)
            .ok_or(ShmError::InvalidHeader)?;

        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in hive_entries.iter_mut() {
            *entry = empty_remote_hive();
        }
        for entry in node_entries.iter_mut() {
            *entry = empty_remote_node();
        }
        for entry in route_entries.iter_mut() {
            *entry = empty_remote_route();
        }
        for entry in vpn_entries.iter_mut() {
            *entry = empty_remote_vpn();
        }
        for entry in tap_entries.iter_mut() {
            *entry = empty_remote_tap();
        }

        for (idx, hive) in hives.iter().enumerate() {
            hive_entries[idx] = *hive;
        }
        for (idx, node) in nodes.iter().enumerate() {
            node_entries[idx] = *node;
        }
        for (idx, route) in routes.iter().enumerate() {
            route_entries[idx] = *route;
        }
        for (idx, vpn) in vpns.iter().enumerate() {
            vpn_entries[idx] = *vpn;
        }
        for (idx, tap) in taps.iter().enumerate() {
            tap_entries[idx] = *tap;
        }

        header.hive_count = hives.len() as u32;
        header.total_node_count = nodes.len() as u32;
        header.total_route_count = routes.len() as u32;
        header.total_vpn_count = vpns.len() as u32;
        header.total_tap_count = taps.len() as u32;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    fn header_ref(&self) -> Option<&LsaHeader> {
        header_ref::<LsaHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }

    fn header_mut(&mut self) -> Option<&mut LsaHeader> {
        header_mut::<LsaHeader>(&mut self.mmap, self.layout.header_offset)
    }
}

impl LsaRegionReader {
    pub fn open_read_only(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_lsa();
        let mmap = open_read_only_region(name, layout.total_len)?;
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Option<LsaSnapshot> {
        let header = self.header_ref()?;
        read_lsa_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn read_header(&self) -> Option<LsaHeaderSnapshot> {
        let header = self.header_ref()?;
        read_lsa_header_snapshot(header)
    }

    fn header_ref(&self) -> Option<&LsaHeader> {
        header_ref::<LsaHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }
}

impl OpaRegionWriter {
    pub fn open_or_create(name: &str, owner_uuid: Uuid) -> Result<Self, ShmError> {
        validate_name(name)?;
        let mut mmap = open_or_create_region(name, opa_region_len(), |mmap| {
            initialize_opa_header(mmap, owner_uuid);
        })?;
        normalize_seq_header::<OpaHeader>(&mut mmap, 0, "opa shm")?;
        Ok(Self { mmap })
    }

    pub fn read_snapshot(&self) -> Option<OpaSnapshot> {
        let header = self.header_ref()?;
        read_opa_snapshot(header, self.mmap.as_ref())
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn write_snapshot(&mut self, snapshot: &OpaSnapshot) -> Result<(), ShmError> {
        if snapshot.wasm.len() > OPA_MAX_WASM_SIZE {
            return Err(ShmError::ValueTooLong {
                len: snapshot.wasm.len(),
                max: OPA_MAX_WASM_SIZE,
            });
        }
        if snapshot.header.entrypoint.len() > 64 {
            return Err(ShmError::ValueTooLong {
                len: snapshot.header.entrypoint.len(),
                max: 64,
            });
        }

        let header = self.header_mut().ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        header.policy_version = snapshot.header.policy_version;
        header.wasm_size = snapshot.wasm.len() as u32;
        header._pad0 = 0;
        header.wasm_hash = snapshot.header.wasm_hash;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        header.status = snapshot.header.status;
        header._pad1 = 0;
        header.entrypoint = [0; 64];
        header.entrypoint_len =
            copy_bytes_with_len(&mut header.entrypoint, &snapshot.header.entrypoint) as u16;

        let header_size = size_of::<OpaHeader>();
        let data = self
            .mmap
            .get_mut(header_size..header_size + OPA_MAX_WASM_SIZE)
            .ok_or(ShmError::InvalidHeader)?;
        data.fill(0);
        data[..snapshot.wasm.len()].copy_from_slice(&snapshot.wasm);
        Ok(())
    }

    fn header_ref(&self) -> Option<&OpaHeader> {
        header_ref::<OpaHeader>(self.mmap.as_ref(), 0)
    }

    fn header_mut(&mut self) -> Option<&mut OpaHeader> {
        header_mut::<OpaHeader>(&mut self.mmap, 0)
    }
}

impl OpaRegionReader {
    pub fn open_read_only(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let mmap = open_read_only_opa_region(name)?;
        Ok(Self { mmap })
    }

    pub fn read_snapshot(&self) -> Option<OpaSnapshot> {
        let header = self.header_ref()?;
        read_opa_snapshot(header, self.mmap.as_ref())
    }

    pub fn read_header(&self) -> Option<OpaHeaderSnapshot> {
        let header = self.header_ref()?;
        read_opa_header_snapshot(header)
    }

    fn header_ref(&self) -> Option<&OpaHeader> {
        header_ref::<OpaHeader>(self.mmap.as_ref(), 0)
    }
}

/// Bits in an active tenant entry, independent of the tenant's lifecycle status.
pub fn tenant_ai_flags(tenant_id: &str, access: Option<&UsageAccessSnapshot>) -> u16 {
    let Some(access) = access else {
        return 0;
    };
    match access.limited.get(tenant_id) {
        None => TENANT_AI_KNOWN,
        Some(false) => TENANT_AI_KNOWN | TENANT_AI_LIMITED,
        Some(true) => TENANT_AI_KNOWN | TENANT_AI_LIMITED | TENANT_AI_BLOCKED,
    }
}

fn access_stamp(access: Option<&UsageAccessSnapshot>) -> [u8; 6] {
    let mut stamp = [0u8; 6];
    if let Some(snapshot) = access {
        stamp.copy_from_slice(&snapshot.issued_at_ms.to_le_bytes()[..6]);
    }
    stamp
}

impl IdentityRegionWriter {
    pub fn open_or_create(
        name: &str,
        owner_uuid: Uuid,
        hive_id: &str,
        is_primary: bool,
        limits: IdentityRegionLimits,
    ) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_identity(limits);
        // A region of another version is created again, never read: its tables are laid out
        // otherwise. `open_or_create_region_if` does it, without a word; this says it.
        if let Some(version) =
            identity_region_version(name).filter(|version| *version != IDENTITY_VERSION)
        {
            tracing::warn!(
                shm = name,
                "identity shm region is of version {version}; creating it again, empty, for \
                 version {IDENTITY_VERSION}"
            );
        }
        // Readers lay the sections out from the header's limits, which only creation writes: a
        // region made for other limits (hive.yaml changed them) is created again, never reused.
        let reusable = |region: &[u8]| {
            let current = identity_region_limits(region);
            if current == Some(limits) {
                return true;
            }
            let current = current.map_or_else(|| "none".to_string(), |current| current.to_string());
            tracing::warn!(
                shm = name,
                "identity shm region was laid out for other limits ({current}); creating it again, \
                 empty, for {limits}"
            );
            false
        };
        let mut mmap = open_or_create_region_if(name, layout.total_len, reusable, |mmap| {
            initialize_identity_header(mmap, owner_uuid, hive_id, is_primary, limits)
        })?;
        normalize_seq_header::<IdentityHeader>(&mut mmap, layout.header_offset, "identity shm")?;
        // A writer that restarts may reuse the region, never the last writer's permission.
        let header = header_mut::<IdentityHeader>(&mut mmap, layout.header_offset)
            .ok_or(ShmError::InvalidHeader)?;
        if header._reserved != [0; 6] {
            let _guard = SeqlockWriteGuard::new(&header.seq);
            header._reserved = [0; 6];
        }
        Ok(Self {
            mmap,
            layout,
            ai_revision: None,
        })
    }

    pub fn read_snapshot(&self) -> Option<IdentitySnapshot> {
        self.try_read_snapshot().ok()
    }

    pub fn try_read_snapshot(&self) -> Result<IdentitySnapshot, ShmError> {
        let header = self.header_ref().ok_or(ShmError::InvalidHeader)?;
        read_identity_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn debug_state(&self) -> Option<IdentityHeaderDebugState> {
        let header = self.header_ref()?;
        Some(identity_debug_state_from_header(header))
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn clear(&mut self) -> Result<(), ShmError> {
        let (header, tenants, ilks, ichs, identifiers, aliases, vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for entry in tenants.iter_mut() {
            *entry = empty_tenant_entry();
        }
        for entry in ilks.iter_mut() {
            *entry = empty_ilk_entry();
        }
        for entry in ichs.iter_mut() {
            *entry = empty_ich_entry();
        }
        for entry in identifiers.iter_mut() {
            *entry = empty_identifier_entry();
        }
        for entry in aliases.iter_mut() {
            *entry = empty_ilk_alias_entry();
        }
        for entry in vocabulary.iter_mut() {
            *entry = empty_vocabulary_entry();
        }
        header.tenant_count = 0;
        header.ilk_count = 0;
        header.ich_count = 0;
        header.identifier_count = 0;
        header.vocabulary_count = 0;
        header.ilk_alias_count = 0;
        header._reserved = [0; 6];
        self.ai_revision = None;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// Writes the region whole, each ILK's identifiers included, in one write: a reader finds it as
    /// it was or as it is now, never half written. An identifier goes in the first free slot from
    /// its hash's, where a lookup probes for it, and its ILK's entry reaches it; an ILK's
    /// identifiers are reached in the order given. An entry's own `first_identifier`,
    /// `identifier_count` and `next` are not read. An identifier whose ILK is not among `ilks_src`,
    /// or whose key an earlier one of the list brought, is left out, and a log says how many were.
    ///
    /// Only the slots in use are cleared, and they are found before the write: clearing every slot
    /// of a region sized for its limits kept the readers out for 16 ms, and for 0.2 s after a
    /// start, past the 5 ms they wait (FINDINGS A-467).
    pub fn write_snapshot_entries(
        &mut self,
        tenants_src: &[TenantEntry],
        ilks_src: &[IlkEntry],
        ichs_src: &[IchEntry],
        identifiers_src: &[IdentifierEntry],
        aliases_src: &[IlkAliasEntry],
        vocabulary_src: &[VocabularyEntry],
    ) -> Result<(), ShmError> {
        self.write_snapshot_with_access(
            tenants_src,
            ilks_src,
            ichs_src,
            identifiers_src,
            aliases_src,
            vocabulary_src,
            None,
        )
    }

    /// A full rebuild publishes the tenant flags and their original issuance time
    /// together. The caller builds the tenant entries with `tenant_ai_flags`.
    pub fn write_snapshot_with_access(
        &mut self,
        tenants_src: &[TenantEntry],
        ilks_src: &[IlkEntry],
        ichs_src: &[IchEntry],
        identifiers_src: &[IdentifierEntry],
        aliases_src: &[IlkAliasEntry],
        vocabulary_src: &[VocabularyEntry],
        access: Option<&UsageAccessSnapshot>,
    ) -> Result<(), ShmError> {
        let limits = self.layout.limits;
        for (len, max) in [
            (tenants_src.len(), limits.max_tenants as usize),
            (ilks_src.len(), limits.max_ilks as usize),
            (ichs_src.len(), limits.max_ichs() as usize),
            (identifiers_src.len(), limits.max_identifiers() as usize),
            (aliases_src.len(), limits.max_ilk_aliases as usize),
            (vocabulary_src.len(), limits.max_vocabulary as usize),
        ] {
            if len > max {
                return Err(ShmError::ValueTooLong { len, max });
            }
        }
        // The slot each ILK's entry goes in, where its identifiers are linked, and the room for
        // the list of the ones placed: neither is made while the readers wait.
        let ilk_slots: std::collections::HashMap<[u8; 16], usize> = ilks_src
            .iter()
            .enumerate()
            .map(|(slot, entry)| (entry.ilk_id, slot))
            .collect();
        let mut placed: Vec<(usize, usize)> = Vec::with_capacity(identifiers_src.len());

        let (header, tenants, ilks, ichs, identifiers, aliases, vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;

        let old_tenants = used_slots(tenants, tenants_src.len(), |entry| entry.flags != 0);
        let old_ilks = used_slots(ilks, ilks_src.len(), |entry| entry.flags != 0);
        let old_ichs = used_slots(ichs, ichs_src.len(), |entry| entry.flags != 0);
        let old_identifiers = used_slots(identifiers, 0, |entry| entry.flags != 0);
        let old_aliases = used_slots(aliases, aliases_src.len(), |entry| entry.flags != 0);
        let old_vocabulary = used_slots(vocabulary, vocabulary_src.len(), |entry| entry.flags != 0);

        let left_out = {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            for slot in old_tenants {
                tenants[slot] = empty_tenant_entry();
            }
            for slot in old_ilks {
                ilks[slot] = empty_ilk_entry();
            }
            for slot in old_ichs {
                ichs[slot] = empty_ich_entry();
            }
            for slot in old_identifiers {
                identifiers[slot] = empty_identifier_entry();
            }
            for slot in old_aliases {
                aliases[slot] = empty_ilk_alias_entry();
            }
            for slot in old_vocabulary {
                vocabulary[slot] = empty_vocabulary_entry();
            }

            tenants[..tenants_src.len()].copy_from_slice(tenants_src);
            ilks[..ilks_src.len()].copy_from_slice(ilks_src);
            ichs[..ichs_src.len()].copy_from_slice(ichs_src);
            aliases[..aliases_src.len()].copy_from_slice(aliases_src);
            vocabulary[..vocabulary_src.len()].copy_from_slice(vocabulary_src);
            for ilk in ilks[..ilks_src.len()].iter_mut() {
                ilk.first_identifier = 0;
                ilk.identifier_count = 0;
            }
            // Each in its slot: the first of the list to bring a key holds it.
            for entry in identifiers_src {
                let Some(ilk_slot) = ilk_slots.get(&entry.ilk_id) else {
                    continue;
                };
                if let IdentifierSlot::Free(slot) = find_identifier_slot(identifiers, entry) {
                    identifiers[slot] = *entry;
                    identifiers[slot].flags = IDENTIFIER_FLAG_OCCUPIED;
                    placed.push((*ilk_slot, slot));
                }
            }
            // Then from the last to the first, each put at the head of its ILK's chain: the chain
            // is in the order given.
            for (ilk_slot, slot) in placed.iter().rev() {
                link_at_head(identifiers, *slot, &mut ilks[*ilk_slot]);
            }

            header.tenant_count = tenants_src.len() as u32;
            header.ilk_count = ilks_src.len() as u32;
            header.ich_count = ichs_src.len() as u32;
            header.identifier_count = placed.len() as u32;
            header.ilk_alias_count = aliases_src.len() as u32;
            header.vocabulary_count = vocabulary_src.len() as u32;
            header._reserved = access_stamp(access);
            self.ai_revision = access.map(|snapshot| snapshot.revision);
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
            identifiers_src.len() - placed.len()
        };
        if left_out > 0 {
            tracing::warn!(
                left_out,
                "identity shm: identifiers left out of the region; their ILK is not in it, or an \
                 earlier one holds their key"
            );
        }
        Ok(())
    }

    /// Publish one complete access decision under the seqlock. A refresh of the
    /// same revision only renews the stamp. Do the lookups before readers wait.
    pub fn write_ai_access(&mut self, snapshot: &UsageAccessSnapshot) -> Result<(), ShmError> {
        let (header, tenants, ..) = identity_header_and_entries_mut(&mut self.mmap, &self.layout)
            .ok_or(ShmError::InvalidHeader)?;
        let tenants = tenants
            .get_mut(..header.tenant_count as usize)
            .ok_or(ShmError::InvalidHeader)?;
        let mut changed = Vec::new();
        if self.ai_revision != Some(snapshot.revision) {
            for (index, entry) in tenants.iter().enumerate() {
                if entry.flags & FLAG_ACTIVE == 0 {
                    continue;
                }
                let id = format!("tnt:{}", Uuid::from_bytes(entry.tenant_id));
                let flags = (entry.flags & !TENANT_AI_MASK) | tenant_ai_flags(&id, Some(snapshot));
                if flags != entry.flags {
                    changed.push((index, flags));
                }
            }
        }
        let _guard = SeqlockWriteGuard::new(&header.seq);
        for (index, flags) in changed {
            tenants[index].flags = flags;
        }
        header._reserved = access_stamp(Some(snapshot));
        self.ai_revision = Some(snapshot.revision);
        Ok(())
    }

    pub fn upsert_tenant_entry(&mut self, entry: TenantEntry) -> Result<(), ShmError> {
        let (header, tenants, _ilks, _ichs, _identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.tenant_count as usize;
        let max = self.layout.limits.max_tenants as usize;
        if used > max {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        if let Some(idx) = find_tenant_entry_index(&tenants[..used], entry.tenant_id) {
            let created_at = tenants[idx].created_at;
            tenants[idx] = entry;
            tenants[idx].created_at = created_at;
        } else if used < max {
            tenants[used] = entry;
            header.tenant_count = header.tenant_count.saturating_add(1);
        } else {
            return Err(ShmError::SlotFull);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// Writes an ILK's entry. One already in the region keeps its `created_at` and its identifiers,
    /// which `replace_identifiers_for_ilk` alone changes; a new one has none.
    pub fn upsert_ilk_entry(&mut self, mut entry: IlkEntry) -> Result<(), ShmError> {
        let (header, _tenants, ilks, _ichs, _identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        let max = self.layout.limits.max_ilks as usize;
        if used > max {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        if let Some(idx) = find_ilk_entry_index(&ilks[..used], entry.ilk_id) {
            entry.created_at = ilks[idx].created_at;
            entry.first_identifier = ilks[idx].first_identifier;
            entry.identifier_count = ilks[idx].identifier_count;
            ilks[idx] = entry;
        } else if used < max {
            entry.first_identifier = 0;
            entry.identifier_count = 0;
            ilks[used] = entry;
            header.ilk_count = header.ilk_count.saturating_add(1);
        } else {
            return Err(ShmError::SlotFull);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// Takes an ILK out of the region whole: its entry, its identifiers and its channels. Whether
    /// it was in it.
    pub fn remove_ilk_entry(&mut self, ilk_id: [u8; 16]) -> Result<bool, ShmError> {
        let (header, _tenants, ilks, ichs, identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        let used_ichs = header.ich_count as usize;
        if used > self.layout.limits.max_ilks as usize
            || used_ichs > self.layout.limits.max_ichs() as usize
        {
            return Err(ShmError::InvalidHeader);
        }
        let Some(slot) = find_ilk_entry_index(&ilks[..used], ilk_id) else {
            return Ok(false);
        };
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let taken_out = take_identifiers_out(identifiers, &mut ilks[slot]);
        header.identifier_count = header.identifier_count.saturating_sub(taken_out);
        header.ich_count = remove_ich_entries_of(&mut ichs[..used_ichs], ilk_id) as u32;
        remove_compact_ilk_entry(header, ilks, ilk_id);
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(true)
    }

    /// Sets an ILK's channels: the ones the list holds for it are taken out and `entries` added,
    /// each as this ILK's.
    pub fn replace_ich_entries_for_ilk(
        &mut self,
        ilk_id: [u8; 16],
        entries: &[IchEntry],
    ) -> Result<(), ShmError> {
        let (header, _tenants, _ilks, ichs, _identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let max_ichs = self.layout.limits.max_ichs() as usize;
        let used = header.ich_count as usize;
        if used > max_ichs {
            return Err(ShmError::InvalidHeader);
        }
        let held = ichs[..used]
            .iter()
            .filter(|entry| entry.ilk_id == ilk_id)
            .count();
        if used - held + entries.len() > max_ichs {
            return Err(ShmError::SlotFull);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let mut used = remove_ich_entries_of(&mut ichs[..used], ilk_id);
        for entry in entries {
            ichs[used] = *entry;
            ichs[used].ilk_id = ilk_id;
            used += 1;
        }
        header.ich_count = used as u32;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// Sets an ILK's identifiers: the ones its entry reaches are taken out and `entries` put in,
    /// reached in their order, each as this ILK's. A key another ILK held passes to this one. The
    /// ILK's entry must be in the region (`ShmError::IlkNotFound`).
    pub fn replace_identifiers_for_ilk(
        &mut self,
        ilk_id: [u8; 16],
        entries: &[IdentifierEntry],
    ) -> Result<(), ShmError> {
        let (header, _tenants, ilks, _ichs, identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        if used > self.layout.limits.max_ilks as usize {
            return Err(ShmError::InvalidHeader);
        }
        let ilks = &mut ilks[..used];
        let ilk_slot = find_ilk_entry_index(ilks, ilk_id).ok_or(ShmError::IlkNotFound)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let taken_out = take_identifiers_out(identifiers, &mut ilks[ilk_slot]);
        header.identifier_count = header.identifier_count.saturating_sub(taken_out);
        let result = put_identifiers(header, identifiers, ilks, ilk_slot, entries);
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        result
    }

    /// Adds a new ILK with its identifiers in one write, the fast path of a first contact. The ILK
    /// must not be in the region yet.
    pub fn provision_temporary_ilk(
        &mut self,
        mut ilk: IlkEntry,
        entries: &[IdentifierEntry],
    ) -> Result<(), ShmError> {
        let (header, _tenants, ilks, _ichs, identifiers, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        let max_ilks = self.layout.limits.max_ilks as usize;
        if used > max_ilks {
            return Err(ShmError::InvalidHeader);
        }
        if used >= max_ilks {
            return Err(ShmError::SlotFull);
        }
        if find_ilk_entry_index(&ilks[..used], ilk.ilk_id).is_some() {
            return Err(ShmError::InvalidHeader);
        }

        let ilk_uuid = Uuid::from_bytes(ilk.ilk_id);
        let write_started = Instant::now();
        let result = {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            ilk.first_identifier = 0;
            ilk.identifier_count = 0;
            ilks[used] = ilk;
            header.ilk_count = header.ilk_count.saturating_add(1);
            let result = put_identifiers(header, identifiers, &mut ilks[..=used], used, entries);
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
            result
        };
        match &result {
            Ok(()) => tracing::info!(
                ilk_id = %ilk_uuid,
                identifiers = entries.len(),
                new_ilk_count = header.ilk_count,
                new_identifier_count = header.identifier_count,
                elapsed_us = write_started.elapsed().as_micros() as u64,
                "identity shm provision_temporary_ilk completed"
            ),
            Err(err) => tracing::warn!(
                ilk_id = %ilk_uuid,
                identifiers = entries.len(),
                elapsed_us = write_started.elapsed().as_micros() as u64,
                error = %err,
                "identity shm provision identifier update failed"
            ),
        }
        result
    }

    pub fn upsert_ilk_alias_entry(&mut self, entry: IlkAliasEntry) -> Result<(), ShmError> {
        let (header, _tenants, _ilks, _ichs, _identifiers, aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_alias_count as usize;
        let max = self.layout.limits.max_ilk_aliases as usize;
        if used > max {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        if let Some(idx) = find_alias_entry_index(&aliases[..used], entry.old_ilk_id) {
            aliases[idx] = entry;
        } else if used < max {
            aliases[used] = entry;
            header.ilk_alias_count = header.ilk_alias_count.saturating_add(1);
        } else {
            return Err(ShmError::SlotFull);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn remove_ilk_alias_entry(&mut self, old_ilk_id: [u8; 16]) -> Result<bool, ShmError> {
        let (header, _tenants, _ilks, _ichs, _identifiers, aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_alias_count as usize;
        if used > self.layout.limits.max_ilk_aliases as usize {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let removed = remove_compact_alias_entry(header, aliases, old_ilk_id);
        if removed {
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(removed)
    }

    /// The ILK an identifier names in a scope; `None` when nobody holds it there.
    pub fn resolve_identifier(
        &self,
        id_type: &str,
        identifier: &str,
        scope: IdentifierScope,
    ) -> Option<[u8; 16]> {
        let header = self.header_ref()?;
        let key = identifier_entry(id_type, identifier, scope, [0u8; 16], 0, 0).ok()?;
        resolve_identifier_from_region(header, self.mmap.as_ref(), &self.layout, &key)
    }

    /// An ILK's identifiers, in the order its entry reaches them; `None` when the region could not
    /// be read.
    pub fn identifiers_of(&self, ilk_id: [u8; 16]) -> Option<Vec<IdentifierEntry>> {
        let header = self.header_ref()?;
        identifiers_of_from_region(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    fn header_ref(&self) -> Option<&IdentityHeader> {
        header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }

    fn header_mut(&mut self) -> Option<&mut IdentityHeader> {
        header_mut::<IdentityHeader>(&mut self.mmap, self.layout.header_offset)
    }
}

impl IdentityRegionReader {
    /// Opens the identity region by discovering limits from the SHM header.
    /// Useful for IO readers that should not need static compile-time limits.
    pub fn open_read_only_auto(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let cstr = CString::new(name).map_err(|_| ShmError::NameTooLong)?;
        let fd = shm_open(
            cstr.as_c_str(),
            OFlag::O_RDONLY,
            nix::sys::stat::Mode::empty(),
        )?;
        let stat = fstat(fd.as_raw_fd())?;
        if stat.st_size <= 0 {
            return Err(ShmError::InvalidHeader);
        }
        let mmap = unsafe {
            MmapOptions::new()
                .len(stat.st_size as usize)
                .map(fd.as_raw_fd())?
        };
        if !is_region_valid(mmap.as_ref()) {
            return Err(ShmError::InvalidHeader);
        }
        let header =
            header_ref::<IdentityHeader>(mmap.as_ref(), 0).ok_or(ShmError::InvalidHeader)?;
        if header.version != IDENTITY_VERSION {
            return Err(ShmError::InvalidHeader);
        }
        let limits = IdentityRegionLimits {
            max_ilks: header.max_ilks,
            max_tenants: header.max_tenants,
            max_vocabulary: header.max_vocabulary,
            max_ilk_aliases: header.max_ilk_aliases,
        };
        let layout = layout_identity(limits);
        if layout.total_len > stat.st_size as usize {
            return Err(ShmError::InvalidHeader);
        }
        Ok(Self { mmap, layout })
    }

    /// The limits the region was laid out with.
    pub fn limits(&self) -> IdentityRegionLimits {
        self.layout.limits
    }

    pub fn read_snapshot(&self) -> Option<IdentitySnapshot> {
        self.try_read_snapshot().ok()
    }

    pub fn try_read_snapshot(&self) -> Result<IdentitySnapshot, ShmError> {
        let header = self.header_ref().ok_or(ShmError::InvalidHeader)?;
        read_identity_snapshot(header, self.mmap.as_ref(), &self.layout)
    }

    pub fn debug_state(&self) -> Option<IdentityHeaderDebugState> {
        let header = self.header_ref()?;
        Some(identity_debug_state_from_header(header))
    }

    /// The ILK an identifier names in a scope; `None` when nobody holds it there.
    pub fn resolve_identifier(
        &self,
        id_type: &str,
        identifier: &str,
        scope: IdentifierScope,
    ) -> Option<[u8; 16]> {
        let header = self.header_ref()?;
        let key = identifier_entry(id_type, identifier, scope, [0u8; 16], 0, 0).ok()?;
        resolve_identifier_from_region(header, self.mmap.as_ref(), &self.layout, &key)
    }

    /// An ILK's identifiers, in the order its entry reaches them; `None` when the region could not
    /// be read.
    pub fn identifiers_of(&self, ilk_id: [u8; 16]) -> Option<Vec<IdentifierEntry>> {
        let header = self.header_ref()?;
        identifiers_of_from_region(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    /// The registration status of the ILK `ilk_id` answers, its code as the region holds it
    /// (`registration_status_name`): an ILK merged into another is followed to the one that stays.
    /// `Some(None)` when the region holds no active entry for it, `None` when the region could not
    /// be read. A read of that one entry: nothing of the region is copied, which is what the
    /// router asks for a message a channel's node sends (docs/registration-by-capability-v1.md
    /// §5.2).
    pub fn registration_status_of(&self, ilk_id: [u8; 16]) -> Option<Option<u8>> {
        let header = self.header_ref()?;
        registration_status_from_region(header, self.mmap.as_ref(), &self.layout, ilk_id)
    }

    fn header_ref(&self) -> Option<&IdentityHeader> {
        header_ref::<IdentityHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }
}

impl MemoryRegionWriter {
    pub fn open_or_create(name: &str, owner_uuid: Uuid, hive_id: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_memory();
        let mut mmap = open_or_create_region(name, layout.total_len, |mmap| {
            initialize_memory_header(mmap, owner_uuid, hive_id);
        })?;
        normalize_seq_header::<MemoryHeader>(&mut mmap, layout.header_offset, "memory shm")?;
        Ok(Self { mmap, layout })
    }

    pub fn read_snapshot(&self) -> Result<MemoryShmSnapshot, ShmError> {
        let header = self.header_ref().ok_or(ShmError::InvalidHeader)?;
        read_memory_snapshot(header, self.mmap.as_ref(), &self.layout).map(|(_, snapshot)| snapshot)
    }

    pub fn update_heartbeat(&mut self) {
        if let Some(header) = self.header_mut() {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            header.heartbeat = now_epoch_ms();
        }
    }

    pub fn write_snapshot(&mut self, snapshot: &MemoryShmSnapshot) -> Result<(), ShmError> {
        let payload = serde_json::to_vec(snapshot)?;
        if payload.len() > MEMORY_MAX_DATA_SIZE {
            return Err(ShmError::ValueTooLong {
                len: payload.len(),
                max: MEMORY_MAX_DATA_SIZE,
            });
        }
        let data_offset = self.layout.node_offset;
        let data_end = data_offset + MEMORY_MAX_DATA_SIZE;
        let header = self.header_mut().ok_or(ShmError::InvalidHeader)?;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        header.data_size = payload.len() as u32;
        header.thread_count = snapshot.threads.len() as u32;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        let _ = header;
        self.mmap[data_offset..data_end].fill(0);
        self.mmap[data_offset..data_offset + payload.len()].copy_from_slice(&payload);
        Ok(())
    }

    fn header_ref(&self) -> Option<&MemoryHeader> {
        header_ref::<MemoryHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }

    fn header_mut(&mut self) -> Option<&mut MemoryHeader> {
        header_mut::<MemoryHeader>(&mut self.mmap, self.layout.header_offset)
    }
}

impl MemoryRegionReader {
    pub fn open_read_only(name: &str) -> Result<Self, ShmError> {
        validate_name(name)?;
        let layout = layout_memory();
        let mmap = open_read_only_region(name, layout.total_len)?;
        Ok(Self {
            mmap,
            layout,
            cached: None,
        })
    }

    pub fn read_snapshot(&self) -> Result<MemoryShmSnapshot, ShmError> {
        let header = self.header_ref().ok_or(ShmError::InvalidHeader)?;
        read_memory_snapshot(header, self.mmap.as_ref(), &self.layout).map(|(_, snapshot)| snapshot)
    }

    /// The snapshot, parsed again only when the region changed since the last read. Keyed by the
    /// seqlock's sequence, which every write moves, a heartbeat's too: a time such as `updated_at`
    /// can repeat for two writes in the same millisecond, and serve the older one.
    pub fn read_snapshot_cached(&mut self) -> Result<Arc<MemoryShmSnapshot>, ShmError> {
        let header = self.header_ref().ok_or(ShmError::InvalidHeader)?;
        let seq = header.seq.load(Ordering::Acquire);
        if let Some((cached_seq, snapshot)) = &self.cached {
            if *cached_seq == seq {
                return Ok(Arc::clone(snapshot));
            }
        }
        let (seq, snapshot) = read_memory_snapshot(header, self.mmap.as_ref(), &self.layout)?;
        let snapshot = Arc::new(snapshot);
        self.cached = Some((seq, Arc::clone(&snapshot)));
        Ok(snapshot)
    }

    pub fn read_header(&self) -> Option<MemoryHeaderSnapshot> {
        let header = self.header_ref()?;
        Some(MemoryHeaderSnapshot {
            data_size: header.data_size,
            thread_count: header.thread_count,
            updated_at: header.updated_at,
            heartbeat: header.heartbeat,
            owner_uuid: Uuid::from_bytes(header.owner_uuid),
            owner_pid: header.owner_pid,
        })
    }

    fn header_ref(&self) -> Option<&MemoryHeader> {
        header_ref::<MemoryHeader>(self.mmap.as_ref(), self.layout.header_offset)
    }
}

pub fn build_shm_name(prefix: &str, router_uuid: Uuid) -> String {
    let simple = router_uuid.simple().to_string();
    let name = format!("{}{}", prefix, simple);
    if name.len() <= SHM_NAME_LIMIT {
        return name;
    }
    format!("{}{}", prefix, &simple[..16])
}

pub fn memory_shm_name_for_hive(hive_id: &str) -> Result<String, ShmError> {
    let name = format!("/jsr-memory-{}", hive_id);
    validate_name(&name)?;
    Ok(name)
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn seqlock_begin_write(seq: &AtomicU64) {
    seq.fetch_add(1, Ordering::Relaxed);
}

pub fn seqlock_end_write(seq: &AtomicU64) {
    atomic::fence(Ordering::Release);
    seq.fetch_add(1, Ordering::Relaxed);
}

fn normalize_seq_header<T: SeqHeader>(
    mmap: &mut MmapMut,
    offset: usize,
    region_name: &str,
) -> Result<(), ShmError> {
    let header = header_mut::<T>(mmap, offset).ok_or(ShmError::InvalidHeader)?;
    let seq = header.seq().load(Ordering::Acquire);
    if seq & 1 != 0 {
        let recovered_seq = seq.saturating_add(1);
        header.seq().store(recovered_seq, Ordering::Release);
        tracing::warn!(
            region = region_name,
            stale_seq = seq,
            recovered_seq,
            "recovered stale odd seqlock state on open"
        );
    }
    Ok(())
}

#[must_use]
struct SeqlockWriteGuard {
    seq: *const AtomicU64,
}

impl SeqlockWriteGuard {
    fn new(seq: &AtomicU64) -> Self {
        seqlock_begin_write(seq);
        Self { seq }
    }
}

impl Drop for SeqlockWriteGuard {
    fn drop(&mut self) {
        unsafe {
            seqlock_end_write(&*self.seq);
        }
    }
}

pub fn copy_bytes_with_len(dst: &mut [u8], src: &str) -> usize {
    let bytes = src.as_bytes();
    let len = bytes.len().min(dst.len());
    dst[..len].copy_from_slice(&bytes[..len]);
    len
}

pub fn sha256_hex_to_bytes(raw: &str) -> Option<[u8; 32]> {
    let value = raw.trim();
    if value.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let bytes = value.as_bytes();
    for idx in 0..32 {
        let high = hex_nibble(bytes[idx * 2])?;
        let low = hex_nibble(bytes[idx * 2 + 1])?;
        out[idx] = (high << 4) | low;
    }
    Some(out)
}

pub fn sha256_bytes_to_hex(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn sha256_bytes_is_zero(bytes: &[u8; 32]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The hash an identifier is found by: its type, the identifier and its scope, the two texts in
/// lower case (ASCII), so a lookup ignores the case an identifier was written in. FNV-1a 64-bit,
/// the same in every process and hive. Its copy is the Rust SDK's
/// (crates/fluxbee_sdk/src/identity.rs); go/fluxbee-go-sdk/testdata/identity_layout/
/// identifier_entry.json holds values both must give.
pub fn compute_identifier_hash(id_type: &str, identifier: &str, scope: IdentifierScope) -> u64 {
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
    // A delimiter after each text, so no two keys run together into the same bytes.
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

fn layout_router() -> RegionLayout {
    let header_size = size_of::<ShmHeader>();
    let node_size = size_of::<NodeEntry>() * MAX_NODES as usize;

    let header_offset = 0;
    let node_offset = align_up(header_offset + header_size, REGION_ALIGNMENT);
    let total_len = align_up(node_offset + node_size, REGION_ALIGNMENT);

    RegionLayout {
        header_offset,
        node_offset,
        static_offset: 0,
        vpn_offset: 0,
        tap_offset: 0,
        hive_offset: 0,
        remote_node_offset: 0,
        remote_route_offset: 0,
        remote_vpn_offset: 0,
        remote_tap_offset: 0,
        total_len,
    }
}

fn layout_config() -> RegionLayout {
    let header_size = size_of::<ConfigHeader>();
    let routes_size = size_of::<StaticRouteEntry>() * MAX_STATIC_ROUTES as usize;
    let vpns_size = size_of::<VpnAssignment>() * MAX_VPN_ASSIGNMENTS as usize;
    let taps_size = size_of::<TapEntry>() * MAX_TAP_ENTRIES as usize;

    let header_offset = 0;
    let static_offset = align_up(header_offset + header_size, REGION_ALIGNMENT);
    let vpn_offset = align_up(static_offset + routes_size, REGION_ALIGNMENT);
    let tap_offset = align_up(vpn_offset + vpns_size, REGION_ALIGNMENT);
    let total_len = align_up(tap_offset + taps_size, REGION_ALIGNMENT);

    RegionLayout {
        header_offset,
        node_offset: 0,
        static_offset,
        vpn_offset,
        tap_offset,
        hive_offset: 0,
        remote_node_offset: 0,
        remote_route_offset: 0,
        remote_vpn_offset: 0,
        remote_tap_offset: 0,
        total_len,
    }
}

fn layout_lsa() -> RegionLayout {
    let header_size = size_of::<LsaHeader>();
    let hive_size = size_of::<RemoteHiveEntry>() * MAX_REMOTE_HIVES as usize;
    let node_size = size_of::<RemoteNodeEntry>() * MAX_REMOTE_NODES as usize;
    let route_size = size_of::<RemoteRouteEntry>() * MAX_REMOTE_ROUTES as usize;
    let vpn_size = size_of::<RemoteVpnEntry>() * MAX_REMOTE_VPNS as usize;
    let tap_size = size_of::<RemoteTapEntry>() * MAX_REMOTE_TAPS as usize;

    let header_offset = 0;
    let hive_offset = align_up(header_offset + header_size, REGION_ALIGNMENT);
    let remote_node_offset = align_up(hive_offset + hive_size, REGION_ALIGNMENT);
    let remote_route_offset = align_up(remote_node_offset + node_size, REGION_ALIGNMENT);
    let remote_vpn_offset = align_up(remote_route_offset + route_size, REGION_ALIGNMENT);
    let remote_tap_offset = align_up(remote_vpn_offset + vpn_size, REGION_ALIGNMENT);
    let total_len = align_up(remote_tap_offset + tap_size, REGION_ALIGNMENT);

    RegionLayout {
        header_offset,
        node_offset: 0,
        static_offset: 0,
        vpn_offset: 0,
        tap_offset: 0,
        hive_offset,
        remote_node_offset,
        remote_route_offset,
        remote_vpn_offset,
        remote_tap_offset,
        total_len,
    }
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
        vocabulary_offset,
        total_len,
        limits,
    }
}

fn opa_region_len() -> usize {
    size_of::<OpaHeader>() + OPA_MAX_WASM_SIZE
}

fn layout_memory() -> RegionLayout {
    let header_offset = 0;
    let data_offset = align_up(size_of::<MemoryHeader>(), REGION_ALIGNMENT);
    RegionLayout {
        header_offset,
        node_offset: data_offset,
        static_offset: 0,
        vpn_offset: 0,
        tap_offset: 0,
        hive_offset: 0,
        remote_node_offset: 0,
        remote_route_offset: 0,
        remote_vpn_offset: 0,
        remote_tap_offset: 0,
        total_len: data_offset + MEMORY_MAX_DATA_SIZE,
    }
}

fn initialize_memory_header(mmap: &mut MmapMut, owner_uuid: Uuid, hive_id: &str) {
    if let Some(header) = header_mut::<MemoryHeader>(mmap, 0) {
        header.magic = MEMORY_MAGIC;
        header.version = MEMORY_VERSION;
        header.seq = AtomicU64::new(0);
        header.data_size = 0;
        header.thread_count = 0;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        header.owner_uuid = *owner_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header._pad0 = 0;
        header.hive_id = [0; 64];
        header.hive_id_len = copy_bytes_with_len(&mut header.hive_id, hive_id) as u16;
        header._reserved = [0; 30];
    }
}

fn open_or_create_region<F>(name: &str, len: usize, init: F) -> Result<MmapMut, ShmError>
where
    F: FnOnce(&mut MmapMut),
{
    open_or_create_region_if(name, len, |_| true, init)
}

/// Like `open_or_create_region`, but a valid region is reused only when `reusable` accepts it;
/// otherwise it is unlinked and created again.
fn open_or_create_region_if<R, F>(
    name: &str,
    len: usize,
    reusable: R,
    init: F,
) -> Result<MmapMut, ShmError>
where
    R: Fn(&[u8]) -> bool,
    F: FnOnce(&mut MmapMut),
{
    let cstr = CString::new(name).map_err(|_| ShmError::NameTooLong)?;
    let name_cstr: &CStr = cstr.as_c_str();
    loop {
        match shm_open(name_cstr, OFlag::O_RDWR, nix::sys::stat::Mode::empty()) {
            Ok(fd) => {
                let stat = fstat(fd.as_raw_fd())?;
                if stat.st_size < len as i64 {
                    let _ = shm_unlink(name_cstr);
                } else {
                    let mmap = unsafe { MmapOptions::new().len(len).map_mut(fd.as_raw_fd())? };
                    if is_region_valid(mmap.as_ref()) && reusable(mmap.as_ref()) {
                        return Ok(mmap);
                    }
                    let _ = shm_unlink(name_cstr);
                }
            }
            Err(err) => {
                if err != nix::Error::ENOENT {
                    return Err(err.into());
                }
            }
        }

        match shm_open(
            name_cstr,
            OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_RDWR,
            nix::sys::stat::Mode::from_bits_truncate(0o600),
        ) {
            Ok(fd) => {
                ftruncate(&fd, len as i64)?;
                let mut mmap = unsafe { MmapOptions::new().len(len).map_mut(fd.as_raw_fd())? };
                for byte in mmap.iter_mut() {
                    *byte = 0;
                }
                init(&mut mmap);
                return Ok(mmap);
            }
            Err(err) => {
                if err == nix::Error::EEXIST {
                    continue;
                }
                return Err(err.into());
            }
        }
    }
}

/// Whether a region whose owner is `uid` and permission bits `mode` is `owner_uid`'s alone to
/// write: its owner, and no group or world write bit.
fn region_owner_trusted(uid: u32, mode: u32, owner_uid: u32) -> bool {
    uid == owner_uid && mode & 0o022 == 0
}

fn open_read_only_region(name: &str, len: usize) -> Result<Mmap, ShmError> {
    let cstr = CString::new(name).map_err(|_| ShmError::NameTooLong)?;
    let fd = shm_open(
        cstr.as_c_str(),
        OFlag::O_RDONLY,
        nix::sys::stat::Mode::empty(),
    )?;
    let mmap = unsafe { MmapOptions::new().len(len).map(fd.as_raw_fd())? };
    if !is_region_valid(mmap.as_ref()) {
        return Err(ShmError::InvalidHeader);
    }
    Ok(mmap)
}

fn open_read_only_opa_region(name: &str) -> Result<Mmap, ShmError> {
    let cstr = CString::new(name).map_err(|_| ShmError::NameTooLong)?;
    let fd = shm_open(
        cstr.as_c_str(),
        OFlag::O_RDONLY,
        nix::sys::stat::Mode::empty(),
    )?;
    let mmap = unsafe {
        MmapOptions::new()
            .len(opa_region_len())
            .map(fd.as_raw_fd())?
    };
    if !is_opa_region_valid(mmap.as_ref()) {
        return Err(ShmError::InvalidHeader);
    }
    Ok(mmap)
}

/// The region's snapshot, and the seqlock sequence it was read at. The payload is copied out
/// between two reads of the sequence, and copied again when a write moved it, then parsed: a
/// parse of the region itself could run into a rewrite, fail, and leave a delivery without its
/// package.
fn read_memory_snapshot(
    header: &MemoryHeader,
    mmap: &[u8],
    layout: &RegionLayout,
) -> Result<(u64, MemoryShmSnapshot), ShmError> {
    let start = Instant::now();
    let (seq, payload) = loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return Err(ShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let data_size = header.data_size as usize;
        if data_size > MEMORY_MAX_DATA_SIZE {
            // A size torn by a rewrite is read again; a steady one is a broken region.
            if header.seq.load(Ordering::Acquire) != s1 {
                continue;
            }
            return Err(ShmError::InvalidHeader);
        }
        let data_offset = layout.node_offset;
        let payload = mmap
            .get(data_offset..data_offset + data_size)
            .ok_or(ShmError::InvalidHeader)?
            .to_vec();
        atomic::fence(Ordering::Acquire);
        if header.seq.load(Ordering::Acquire) == s1 {
            break (s1, payload);
        }
    };
    if payload.is_empty() {
        return Ok((seq, MemoryShmSnapshot::default()));
    }
    let snapshot = serde_json::from_slice::<MemoryShmSnapshot>(&payload)
        .map_err(|_| ShmError::InvalidHeader)?;
    Ok((seq, snapshot))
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
        SHM_MAGIC => {
            header_ref::<ShmHeader>(mmap, 0).is_some_and(|header| header.version == SHM_VERSION)
        }
        CONFIG_MAGIC => header_ref::<ConfigHeader>(mmap, 0)
            .is_some_and(|header| header.version == CONFIG_VERSION),
        LSA_MAGIC => {
            header_ref::<LsaHeader>(mmap, 0).is_some_and(|header| header.version == LSA_VERSION)
        }
        MEMORY_MAGIC => header_ref::<MemoryHeader>(mmap, 0)
            .is_some_and(|header| header.version == MEMORY_VERSION),
        IDENTITY_MAGIC => header_ref::<IdentityHeader>(mmap, 0)
            .is_some_and(|header| header.version == IDENTITY_VERSION),
        _ => false,
    }
}

fn is_opa_region_valid(mmap: &[u8]) -> bool {
    if mmap.len() < size_of::<OpaHeader>() {
        return false;
    }
    let Some(magic_bytes) = mmap.get(0..4) else {
        return false;
    };
    let Ok(magic_bytes) = <[u8; 4]>::try_from(magic_bytes) else {
        return false;
    };
    let magic = u32::from_ne_bytes(magic_bytes);
    if magic != OPA_MAGIC {
        return false;
    }
    header_ref::<OpaHeader>(mmap, 0).is_some_and(|header| header.version == OPA_VERSION)
}

/// The limits an identity region's header records, the ones its sections were laid out with;
/// `None` when `mmap` is not an identity region or its header is inconsistent.
fn identity_region_limits(mmap: &[u8]) -> Option<IdentityRegionLimits> {
    let header = header_ref::<IdentityHeader>(mmap, 0)?;
    let limits = IdentityRegionLimits {
        max_ilks: header.max_ilks,
        max_tenants: header.max_tenants,
        max_vocabulary: header.max_vocabulary,
        max_ilk_aliases: header.max_ilk_aliases,
    };
    let consistent = header.magic == IDENTITY_MAGIC
        && header.max_ichs == limits.max_ichs()
        && header.identifier_slots == limits.identifier_slots();
    consistent.then_some(limits)
}

/// The version of the identity region `name`, if there is one: read before the region is opened
/// to write, to say that one of another version is created again.
fn identity_region_version(name: &str) -> Option<u32> {
    let cstr = CString::new(name).ok()?;
    let fd = shm_open(
        cstr.as_c_str(),
        OFlag::O_RDONLY,
        nix::sys::stat::Mode::empty(),
    )
    .ok()?;
    let stat = fstat(fd.as_raw_fd()).ok()?;
    let header_len = size_of::<IdentityHeader>();
    if stat.st_size < header_len as i64 {
        return None;
    }
    let mmap = unsafe {
        MmapOptions::new()
            .len(header_len)
            .map(fd.as_raw_fd())
            .ok()?
    };
    let header = header_ref::<IdentityHeader>(mmap.as_ref(), 0)?;
    (header.magic == IDENTITY_MAGIC).then_some(header.version)
}

fn initialize_router_header(
    mmap: &mut MmapMut,
    router_uuid: Uuid,
    hive_id: &str,
    router_name: &str,
    is_gateway: bool,
) {
    if let Some(header) = header_mut::<ShmHeader>(mmap, 0) {
        header.magic = SHM_MAGIC;
        header.version = SHM_VERSION;
        header.router_uuid = *router_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header.owner_start_time = now_epoch_ms();
        header.generation = 1;
        header.seq = AtomicU64::new(0);
        header.node_count = 0;
        header.node_max = MAX_NODES;
        header.created_at = now_epoch_ms();
        header.updated_at = header.created_at;
        header.heartbeat = header.created_at;
        header.hive_id_len = copy_bytes_with_len(&mut header.hive_id, hive_id) as u16;
        header.router_name_len = copy_bytes_with_len(&mut header.router_name, router_name) as u16;
        header.is_gateway = if is_gateway { 1 } else { 0 };
        header.opa_policy_version = 0;
        header.opa_load_status = 0;
    }
}

fn initialize_config_header(mmap: &mut MmapMut, owner_uuid: Uuid, hive_id: &str) {
    if let Some(header) = header_mut::<ConfigHeader>(mmap, 0) {
        header.magic = CONFIG_MAGIC;
        header.version = CONFIG_VERSION;
        header.owner_uuid = *owner_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header.owner_start_time = now_epoch_ms();
        header.heartbeat = now_epoch_ms();
        header.seq = AtomicU64::new(0);
        header.static_route_count = 0;
        header.vpn_assignment_count = 0;
        header.config_version = 1;
        header.hive_id_len = copy_bytes_with_len(&mut header.hive_id, hive_id) as u16;
        header.created_at = now_epoch_ms();
        header.updated_at = header.created_at;
    }
}

fn initialize_lsa_header(mmap: &mut MmapMut, gateway_uuid: Uuid, hive_id: &str) {
    if let Some(header) = header_mut::<LsaHeader>(mmap, 0) {
        header.magic = LSA_MAGIC;
        header.version = LSA_VERSION;
        header.gateway_uuid = *gateway_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header.owner_start_time = now_epoch_ms();
        header.heartbeat = now_epoch_ms();
        header.seq = AtomicU64::new(0);
        header.hive_count = 0;
        header.total_node_count = 0;
        header.total_route_count = 0;
        header.total_vpn_count = 0;
        header.total_tap_count = 0;
        header.local_hive_id_len = copy_bytes_with_len(&mut header.local_hive_id, hive_id) as u16;
        header.created_at = now_epoch_ms();
        header.updated_at = header.created_at;
    }
}

fn initialize_opa_header(mmap: &mut MmapMut, owner_uuid: Uuid) {
    if let Some(header) = header_mut::<OpaHeader>(mmap, 0) {
        header.magic = OPA_MAGIC;
        header.version = OPA_VERSION;
        header.seq = AtomicU64::new(0);
        header.policy_version = 0;
        header.wasm_size = 0;
        header._pad0 = 0;
        header.wasm_hash = [0; 32];
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        header.status = 0;
        header._pad1 = 0;
        header.entrypoint = [0; 64];
        header.entrypoint_len = 0;
        header.owner_uuid = *owner_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header._pad2 = 0;
        header._reserved = [0; 20];
    }
}

fn initialize_identity_header(
    mmap: &mut MmapMut,
    owner_uuid: Uuid,
    hive_id: &str,
    is_primary: bool,
    limits: IdentityRegionLimits,
) {
    if let Some(header) = header_mut::<IdentityHeader>(mmap, 0) {
        header.magic = IDENTITY_MAGIC;
        header.version = IDENTITY_VERSION;
        header.seq = AtomicU64::new(0);

        header.tenant_count = 0;
        header.ilk_count = 0;
        header.ich_count = 0;
        header.identifier_count = 0;
        header.vocabulary_count = 0;
        header.ilk_alias_count = 0;

        header.max_ilks = limits.max_ilks;
        header.max_tenants = limits.max_tenants;
        header.max_ichs = limits.max_ichs();
        header.identifier_slots = limits.identifier_slots();
        header.max_vocabulary = limits.max_vocabulary;
        header.max_ilk_aliases = limits.max_ilk_aliases;

        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;

        header.owner_uuid = *owner_uuid.as_bytes();
        header.owner_pid = std::process::id();
        header.is_primary = if is_primary { 1 } else { 0 };
        header.hive_id_len = copy_bytes_with_len(&mut header.hive_id, hive_id) as u16;
    }
}

fn read_router_snapshot(
    header: &ShmHeader,
    mmap: &[u8],
    layout: &RegionLayout,
) -> Option<ShmSnapshot> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let node_count = header.node_count as usize;
        let nodes = read_slice::<NodeEntry>(mmap, layout.node_offset, MAX_NODES as usize)?;
        // The active nodes, wherever their slots are: unregistering leaves holes, so the first
        // `node_count` slots can hold deleted entries and miss the last nodes.
        let mut snapshot = Vec::with_capacity(node_count);
        for node in nodes.iter() {
            if snapshot.len() >= node_count {
                break;
            }
            if node.flags & FLAG_ACTIVE != 0 {
                snapshot.push(*node);
            }
        }
        // Inside the window too: a router taking its region over rewrites these.
        let header_snapshot = ShmHeaderSnapshot {
            router_uuid: Uuid::from_bytes(header.router_uuid),
            router_name: read_string(&header.router_name, header.router_name_len as usize),
            hive_id: read_string(&header.hive_id, header.hive_id_len as usize),
            is_gateway: header.is_gateway != 0,
            node_count: node_count as u32,
            heartbeat: header.heartbeat,
            generation: header.generation,
            opa_policy_version: header.opa_policy_version,
            opa_load_status: header.opa_load_status,
        };
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(ShmSnapshot {
                header: header_snapshot,
                nodes: snapshot,
            });
        }
    }
}

fn read_string(buf: &[u8], len: usize) -> String {
    let len = len.min(buf.len());
    std::str::from_utf8(&buf[..len]).unwrap_or("").to_string()
}

fn read_config_snapshot(
    header: &ConfigHeader,
    mmap: &[u8],
    layout: &RegionLayout,
) -> Option<ConfigSnapshot> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let route_count = header.static_route_count as usize;
        let vpn_count = header.vpn_assignment_count as usize;
        let tap_count = header.tap_count as usize;
        let routes =
            read_slice::<StaticRouteEntry>(mmap, layout.static_offset, MAX_STATIC_ROUTES as usize)?;
        let vpns =
            read_slice::<VpnAssignment>(mmap, layout.vpn_offset, MAX_VPN_ASSIGNMENTS as usize)?;
        let taps = read_slice::<TapEntry>(mmap, layout.tap_offset, MAX_TAP_ENTRIES as usize)?;
        let mut route_snapshot = Vec::new();
        for route in routes.iter().take(route_count) {
            route_snapshot.push(*route);
        }
        let mut vpn_snapshot = Vec::new();
        for vpn in vpns.iter().take(vpn_count) {
            vpn_snapshot.push(*vpn);
        }
        let mut tap_snapshot = Vec::new();
        for tap in taps.iter().take(tap_count) {
            tap_snapshot.push(*tap);
        }
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(ConfigSnapshot {
                header: ConfigHeaderSnapshot {
                    static_route_count: header.static_route_count,
                    vpn_assignment_count: header.vpn_assignment_count,
                    config_version: header.config_version,
                    heartbeat: header.heartbeat,
                    tap_count: header.tap_count,
                },
                routes: route_snapshot,
                vpns: vpn_snapshot,
                taps: tap_snapshot,
            });
        }
    }
}

fn read_lsa_snapshot(
    header: &LsaHeader,
    mmap: &[u8],
    layout: &RegionLayout,
) -> Option<LsaSnapshot> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let hive_count = header.hive_count as usize;
        let total_nodes = header.total_node_count as usize;
        let total_routes = header.total_route_count as usize;
        let total_vpns = header.total_vpn_count as usize;
        let total_taps = header.total_tap_count as usize;

        let hives =
            read_slice::<RemoteHiveEntry>(mmap, layout.hive_offset, MAX_REMOTE_HIVES as usize)?;
        let nodes = read_slice::<RemoteNodeEntry>(
            mmap,
            layout.remote_node_offset,
            MAX_REMOTE_NODES as usize,
        )?;
        let routes = read_slice::<RemoteRouteEntry>(
            mmap,
            layout.remote_route_offset,
            MAX_REMOTE_ROUTES as usize,
        )?;
        let vpns =
            read_slice::<RemoteVpnEntry>(mmap, layout.remote_vpn_offset, MAX_REMOTE_VPNS as usize)?;
        let taps =
            read_slice::<RemoteTapEntry>(mmap, layout.remote_tap_offset, MAX_REMOTE_TAPS as usize)?;

        let mut hive_snapshot = Vec::new();
        for hive in hives.iter().take(hive_count) {
            hive_snapshot.push(*hive);
        }
        let mut node_snapshot = Vec::new();
        for node in nodes.iter().take(total_nodes) {
            node_snapshot.push(*node);
        }
        let mut route_snapshot = Vec::new();
        for route in routes.iter().take(total_routes) {
            route_snapshot.push(*route);
        }
        let mut vpn_snapshot = Vec::new();
        for vpn in vpns.iter().take(total_vpns) {
            vpn_snapshot.push(*vpn);
        }
        let mut tap_snapshot = Vec::new();
        for tap in taps.iter().take(total_taps) {
            tap_snapshot.push(*tap);
        }
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(LsaSnapshot {
                header: LsaHeaderSnapshot {
                    hive_count: header.hive_count,
                    total_node_count: header.total_node_count,
                    total_route_count: header.total_route_count,
                    total_vpn_count: header.total_vpn_count,
                    total_tap_count: header.total_tap_count,
                    heartbeat: header.heartbeat,
                },
                hives: hive_snapshot,
                nodes: node_snapshot,
                routes: route_snapshot,
                vpns: vpn_snapshot,
                taps: tap_snapshot,
            });
        }
    }
}

fn read_lsa_header_snapshot(header: &LsaHeader) -> Option<LsaHeaderSnapshot> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let snapshot = LsaHeaderSnapshot {
            hive_count: header.hive_count,
            total_node_count: header.total_node_count,
            total_route_count: header.total_route_count,
            total_vpn_count: header.total_vpn_count,
            total_tap_count: header.total_tap_count,
            heartbeat: header.heartbeat,
        };
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(snapshot);
        }
    }
}

fn read_identity_snapshot(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
) -> Result<IdentitySnapshot, ShmError> {
    let start = Instant::now();
    let mut odd_seq_spins = 0u64;
    let mut seq_retry_count = 0u64;
    let mut last_seq = 0u64;
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            tracing::warn!(
                elapsed_us = start.elapsed().as_micros() as u64,
                odd_seq_spins,
                seq_retry_count,
                last_seq,
                tenant_count = header.tenant_count,
                ilk_count = header.ilk_count,
                ich_count = header.ich_count,
                identifier_count = header.identifier_count,
                ilk_alias_count = header.ilk_alias_count,
                "identity shm read timed out under seqlock"
            );
            return Err(ShmError::SeqLockTimeout);
        }
        let s1 = header.seq.load(Ordering::Acquire);
        last_seq = s1;
        if s1 & 1 != 0 {
            odd_seq_spins = odd_seq_spins.saturating_add(1);
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);

        let tenant_count = header.tenant_count as usize;
        let ilk_count = header.ilk_count as usize;
        let ich_count = header.ich_count as usize;
        let identifier_count = header.identifier_count as usize;
        let vocabulary_count = header.vocabulary_count as usize;
        let ilk_alias_count = header.ilk_alias_count as usize;

        let max_tenants = layout.limits.max_tenants as usize;
        let max_ilks = layout.limits.max_ilks as usize;
        let max_ichs = layout.limits.max_ichs() as usize;
        let identifier_slots = layout.limits.identifier_slots() as usize;
        let max_vocabulary = layout.limits.max_vocabulary as usize;
        let max_ilk_aliases = layout.limits.max_ilk_aliases as usize;

        if tenant_count > max_tenants
            || ilk_count > max_ilks
            || ich_count > max_ichs
            || identifier_count > identifier_slots
            || vocabulary_count > max_vocabulary
            || ilk_alias_count > max_ilk_aliases
        {
            return Err(ShmError::InvalidHeader);
        }

        let tenants = read_slice::<TenantEntry>(mmap, layout.tenant_offset, max_tenants)
            .ok_or(ShmError::InvalidHeader)?;
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, max_ilks)
            .ok_or(ShmError::InvalidHeader)?;
        let ichs = read_slice::<IchEntry>(mmap, layout.ich_offset, max_ichs)
            .ok_or(ShmError::InvalidHeader)?;
        let ilk_aliases =
            read_slice::<IlkAliasEntry>(mmap, layout.ilk_alias_offset, max_ilk_aliases)
                .ok_or(ShmError::InvalidHeader)?;
        let vocabulary =
            read_slice::<VocabularyEntry>(mmap, layout.vocabulary_offset, max_vocabulary)
                .ok_or(ShmError::InvalidHeader)?;

        let tenant_snapshot = tenants[..tenant_count].to_vec();
        let ilk_snapshot = ilks[..ilk_count].to_vec();
        let ich_snapshot = ichs[..ich_count].to_vec();
        let alias_snapshot = ilk_aliases[..ilk_alias_count].to_vec();
        let vocabulary_snapshot = vocabulary[..vocabulary_count].to_vec();

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(IdentitySnapshot {
                header: IdentityHeaderSnapshot {
                    tenant_count: header.tenant_count,
                    ilk_count: header.ilk_count,
                    ich_count: header.ich_count,
                    identifier_count: header.identifier_count,
                    vocabulary_count: header.vocabulary_count,
                    ilk_alias_count: header.ilk_alias_count,
                    max_ilks: header.max_ilks,
                    max_tenants: header.max_tenants,
                    max_ichs: header.max_ichs,
                    identifier_slots: header.identifier_slots,
                    max_vocabulary: header.max_vocabulary,
                    max_ilk_aliases: header.max_ilk_aliases,
                    heartbeat: header.heartbeat,
                    updated_at: header.updated_at,
                },
                tenants: tenant_snapshot,
                ilks: ilk_snapshot,
                ichs: ich_snapshot,
                ilk_aliases: alias_snapshot,
                vocabulary: vocabulary_snapshot,
            });
        }
        seq_retry_count = seq_retry_count.saturating_add(1);
        last_seq = s2;
    }
}

/// The ILK that holds `key`'s identifier in its scope, read while no write is under way.
fn resolve_identifier_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    key: &IdentifierEntry,
) -> Option<[u8; 16]> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let identifiers = read_slice::<IdentifierEntry>(
            mmap,
            layout.identifier_offset,
            layout.limits.identifier_slots() as usize,
        )?;
        let resolved = match find_identifier_slot(identifiers, key) {
            IdentifierSlot::Held(slot) => Some(identifiers[slot].ilk_id),
            IdentifierSlot::Free(_) | IdentifierSlot::Full => None,
        };
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return resolved;
        }
    }
}

/// An ILK's identifiers, in the order its entry reaches them, read while no write is under way;
/// none for an ILK the region does not hold.
fn identifiers_of_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Option<Vec<IdentifierEntry>> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let max_ilks = layout.limits.max_ilks as usize;
        let ilk_count = (header.ilk_count as usize).min(max_ilks);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, max_ilks)?;
        let identifiers = read_slice::<IdentifierEntry>(
            mmap,
            layout.identifier_offset,
            layout.limits.identifier_slots() as usize,
        )?;
        let found = find_ilk_entry_index(&ilks[..ilk_count], ilk_id)
            .map(|slot| identifier_chain(identifiers, &ilks[slot]))
            .unwrap_or_default();
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(found);
        }
    }
}

/// `IdentityRegionReader::registration_status_of`: the alias of `ilk_id`, when it has one, then
/// the entry of the ILK that stays, read in place under the region's seqlock.
fn registration_status_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    ilk_id: [u8; 16],
) -> Option<Option<u8>> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let max_ilks = layout.limits.max_ilks as usize;
        let ilk_count = (header.ilk_count as usize).min(max_ilks);
        let ilks = read_slice::<IlkEntry>(mmap, layout.ilk_offset, max_ilks)?;
        let max_aliases = layout.limits.max_ilk_aliases as usize;
        let alias_count = (header.ilk_alias_count as usize).min(max_aliases);
        let aliases = read_slice::<IlkAliasEntry>(mmap, layout.ilk_alias_offset, max_aliases)?;
        let stays = find_alias_entry_index(&aliases[..alias_count], ilk_id)
            .map_or(ilk_id, |slot| aliases[slot].canonical_ilk_id);
        let found = find_ilk_entry_index(&ilks[..ilk_count], stays)
            .map(|slot| ilks[slot].registration_status);
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(found);
        }
    }
}

fn read_opa_header_snapshot(header: &OpaHeader) -> Option<OpaHeaderSnapshot> {
    let start = Instant::now();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let entrypoint = read_string(&header.entrypoint, header.entrypoint_len as usize);
        let snapshot = OpaHeaderSnapshot {
            policy_version: header.policy_version,
            wasm_size: header.wasm_size,
            wasm_hash: header.wasm_hash,
            updated_at: header.updated_at,
            heartbeat: header.heartbeat,
            status: header.status,
            entrypoint,
            owner_uuid: Uuid::from_bytes(header.owner_uuid),
            owner_pid: header.owner_pid,
        };
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(snapshot);
        }
    }
}

fn read_opa_snapshot(header: &OpaHeader, mmap: &[u8]) -> Option<OpaSnapshot> {
    let start = Instant::now();
    let header_size = size_of::<OpaHeader>();
    loop {
        if start.elapsed() > Duration::from_millis(SEQLOCK_READ_TIMEOUT_MS) {
            return None;
        }
        let s1 = header.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            std::hint::spin_loop();
            continue;
        }
        atomic::fence(Ordering::Acquire);
        let wasm_size = header.wasm_size as usize;
        if wasm_size > OPA_MAX_WASM_SIZE {
            return None;
        }
        let entrypoint = read_string(&header.entrypoint, header.entrypoint_len as usize);
        let header_snapshot = OpaHeaderSnapshot {
            policy_version: header.policy_version,
            wasm_size: header.wasm_size,
            wasm_hash: header.wasm_hash,
            updated_at: header.updated_at,
            heartbeat: header.heartbeat,
            status: header.status,
            entrypoint,
            owner_uuid: Uuid::from_bytes(header.owner_uuid),
            owner_pid: header.owner_pid,
        };
        let wasm = if wasm_size == 0 {
            Vec::new()
        } else {
            let data = mmap.get(header_size..header_size + wasm_size)?;
            data.to_vec()
        };
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Some(OpaSnapshot {
                header: header_snapshot,
                wasm,
            });
        }
    }
}

fn read_slice<T: Copy>(mmap: &[u8], offset: usize, len: usize) -> Option<&[T]> {
    let bytes = len.checked_mul(size_of::<T>())?;
    let ptr = mmap.as_ptr().wrapping_add(offset) as *const T;
    if offset + bytes > mmap.len() {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(ptr, len) })
}

fn header_ref<T>(mmap: &[u8], offset: usize) -> Option<&T> {
    if offset + size_of::<T>() > mmap.len() {
        return None;
    }
    let ptr = mmap.as_ptr().wrapping_add(offset) as *const T;
    Some(unsafe { &*ptr })
}

fn header_mut<T>(mmap: &mut MmapMut, offset: usize) -> Option<&mut T> {
    if offset + size_of::<T>() > mmap.len() {
        return None;
    }
    let ptr = mmap.as_mut_ptr().wrapping_add(offset) as *mut T;
    Some(unsafe { &mut *ptr })
}

fn router_header_and_nodes_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &RegionLayout,
) -> Option<(&'a mut ShmHeader, &'a mut [NodeEntry])> {
    let header_offset = layout.header_offset;
    let nodes_offset = layout.node_offset;
    let nodes_len = MAX_NODES as usize;
    header_and_slice_mut::<ShmHeader, NodeEntry>(mmap, header_offset, nodes_offset, nodes_len)
}

fn config_header_and_routes_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &RegionLayout,
) -> Option<(&'a mut ConfigHeader, &'a mut [StaticRouteEntry])> {
    let header_offset = layout.header_offset;
    let routes_offset = layout.static_offset;
    let routes_len = MAX_STATIC_ROUTES as usize;
    header_and_slice_mut::<ConfigHeader, StaticRouteEntry>(
        mmap,
        header_offset,
        routes_offset,
        routes_len,
    )
}

fn config_header_and_vpns_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &RegionLayout,
) -> Option<(&'a mut ConfigHeader, &'a mut [VpnAssignment])> {
    let header_offset = layout.header_offset;
    let vpns_offset = layout.vpn_offset;
    let vpns_len = MAX_VPN_ASSIGNMENTS as usize;
    header_and_slice_mut::<ConfigHeader, VpnAssignment>(mmap, header_offset, vpns_offset, vpns_len)
}

fn config_header_and_taps_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &RegionLayout,
) -> Option<(&'a mut ConfigHeader, &'a mut [TapEntry])> {
    let header_offset = layout.header_offset;
    let taps_offset = layout.tap_offset;
    let taps_len = MAX_TAP_ENTRIES as usize;
    header_and_slice_mut::<ConfigHeader, TapEntry>(mmap, header_offset, taps_offset, taps_len)
}

fn lsa_header_and_entries_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &RegionLayout,
) -> Option<(
    &'a mut LsaHeader,
    &'a mut [RemoteHiveEntry],
    &'a mut [RemoteNodeEntry],
    &'a mut [RemoteRouteEntry],
    &'a mut [RemoteVpnEntry],
    &'a mut [RemoteTapEntry],
)> {
    let header_offset = layout.header_offset;
    let hives_offset = layout.hive_offset;
    let nodes_offset = layout.remote_node_offset;
    let routes_offset = layout.remote_route_offset;
    let vpns_offset = layout.remote_vpn_offset;
    let taps_offset = layout.remote_tap_offset;
    let hives_len = MAX_REMOTE_HIVES as usize;
    let nodes_len = MAX_REMOTE_NODES as usize;
    let routes_len = MAX_REMOTE_ROUTES as usize;
    let vpns_len = MAX_REMOTE_VPNS as usize;
    let taps_len = MAX_REMOTE_TAPS as usize;
    let len = mmap.len();
    let base = mmap.as_mut_ptr();
    if header_offset + size_of::<LsaHeader>() > len {
        return None;
    }
    if vpns_offset + size_of::<RemoteVpnEntry>() * vpns_len > len {
        return None;
    }
    if taps_offset + size_of::<RemoteTapEntry>() * taps_len > len {
        return None;
    }
    unsafe {
        let header_ptr = base.add(header_offset) as *mut LsaHeader;
        let hives_ptr = base.add(hives_offset) as *mut RemoteHiveEntry;
        let nodes_ptr = base.add(nodes_offset) as *mut RemoteNodeEntry;
        let routes_ptr = base.add(routes_offset) as *mut RemoteRouteEntry;
        let vpns_ptr = base.add(vpns_offset) as *mut RemoteVpnEntry;
        let taps_ptr = base.add(taps_offset) as *mut RemoteTapEntry;
        Some((
            &mut *header_ptr,
            std::slice::from_raw_parts_mut(hives_ptr, hives_len),
            std::slice::from_raw_parts_mut(nodes_ptr, nodes_len),
            std::slice::from_raw_parts_mut(routes_ptr, routes_len),
            std::slice::from_raw_parts_mut(vpns_ptr, vpns_len),
            std::slice::from_raw_parts_mut(taps_ptr, taps_len),
        ))
    }
}

fn identity_header_and_entries_mut<'a>(
    mmap: &'a mut MmapMut,
    layout: &IdentityRegionLayout,
) -> Option<(
    &'a mut IdentityHeader,
    &'a mut [TenantEntry],
    &'a mut [IlkEntry],
    &'a mut [IchEntry],
    &'a mut [IdentifierEntry],
    &'a mut [IlkAliasEntry],
    &'a mut [VocabularyEntry],
)> {
    let header_offset = layout.header_offset;
    let tenants_offset = layout.tenant_offset;
    let ilks_offset = layout.ilk_offset;
    let ichs_offset = layout.ich_offset;
    let identifiers_offset = layout.identifier_offset;
    let aliases_offset = layout.ilk_alias_offset;
    let vocabulary_offset = layout.vocabulary_offset;

    let max_tenants = layout.limits.max_tenants as usize;
    let max_ilks = layout.limits.max_ilks as usize;
    let max_ichs = layout.limits.max_ichs() as usize;
    let identifier_slots = layout.limits.identifier_slots() as usize;
    let max_ilk_aliases = layout.limits.max_ilk_aliases as usize;
    let max_vocabulary = layout.limits.max_vocabulary as usize;

    let len = mmap.len();
    let base = mmap.as_mut_ptr();
    if header_offset + size_of::<IdentityHeader>() > len {
        return None;
    }
    if vocabulary_offset + size_of::<VocabularyEntry>() * max_vocabulary > len {
        return None;
    }
    unsafe {
        let header_ptr = base.add(header_offset) as *mut IdentityHeader;
        let tenants_ptr = base.add(tenants_offset) as *mut TenantEntry;
        let ilks_ptr = base.add(ilks_offset) as *mut IlkEntry;
        let ichs_ptr = base.add(ichs_offset) as *mut IchEntry;
        let identifiers_ptr = base.add(identifiers_offset) as *mut IdentifierEntry;
        let aliases_ptr = base.add(aliases_offset) as *mut IlkAliasEntry;
        let vocabulary_ptr = base.add(vocabulary_offset) as *mut VocabularyEntry;
        Some((
            &mut *header_ptr,
            std::slice::from_raw_parts_mut(tenants_ptr, max_tenants),
            std::slice::from_raw_parts_mut(ilks_ptr, max_ilks),
            std::slice::from_raw_parts_mut(ichs_ptr, max_ichs),
            std::slice::from_raw_parts_mut(identifiers_ptr, identifier_slots),
            std::slice::from_raw_parts_mut(aliases_ptr, max_ilk_aliases),
            std::slice::from_raw_parts_mut(vocabulary_ptr, max_vocabulary),
        ))
    }
}

fn header_and_slice_mut<T, U>(
    mmap: &mut MmapMut,
    header_offset: usize,
    slice_offset: usize,
    slice_len: usize,
) -> Option<(&mut T, &mut [U])> {
    let header_size = size_of::<T>();
    let slice_size = size_of::<U>().checked_mul(slice_len)?;
    if header_offset + header_size > mmap.len() {
        return None;
    }
    if slice_offset + slice_size > mmap.len() {
        return None;
    }
    let base = mmap.as_mut_ptr();
    unsafe {
        let header_ptr = base.add(header_offset) as *mut T;
        let slice_ptr = base.add(slice_offset) as *mut U;
        Some((
            &mut *header_ptr,
            std::slice::from_raw_parts_mut(slice_ptr, slice_len),
        ))
    }
}

fn find_tenant_entry_index(entries: &[TenantEntry], tenant_id: [u8; 16]) -> Option<usize> {
    entries
        .iter()
        .position(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.tenant_id == tenant_id)
}

fn find_ilk_entry_index(entries: &[IlkEntry], ilk_id: [u8; 16]) -> Option<usize> {
    entries
        .iter()
        .position(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.ilk_id == ilk_id)
}

fn find_alias_entry_index(entries: &[IlkAliasEntry], old_ilk_id: [u8; 16]) -> Option<usize> {
    entries
        .iter()
        .position(|entry| entry.flags & FLAG_ACTIVE != 0 && entry.old_ilk_id == old_ilk_id)
}

fn remove_compact_ilk_entry(
    header: &mut IdentityHeader,
    entries: &mut [IlkEntry],
    ilk_id: [u8; 16],
) -> bool {
    let used = header.ilk_count as usize;
    let Some(idx) = find_ilk_entry_index(&entries[..used], ilk_id) else {
        return false;
    };
    let last = used - 1;
    if idx != last {
        entries[idx] = entries[last];
    }
    entries[last] = empty_ilk_entry();
    header.ilk_count = header.ilk_count.saturating_sub(1);
    true
}

fn remove_compact_alias_entry(
    header: &mut IdentityHeader,
    entries: &mut [IlkAliasEntry],
    old_ilk_id: [u8; 16],
) -> bool {
    let used = header.ilk_alias_count as usize;
    let Some(idx) = find_alias_entry_index(&entries[..used], old_ilk_id) else {
        return false;
    };
    let last = used - 1;
    if idx != last {
        entries[idx] = entries[last];
    }
    entries[last] = empty_ilk_alias_entry();
    header.ilk_alias_count = header.ilk_alias_count.saturating_sub(1);
    true
}

fn align_up(value: usize, align: usize) -> usize {
    let mask = align - 1;
    (value + mask) & !mask
}

fn validate_name(name: &str) -> Result<(), ShmError> {
    if name.len() > SHM_NAME_LIMIT {
        return Err(ShmError::NameTooLong);
    }
    Ok(())
}

fn count_active_nodes(nodes: &[NodeEntry]) -> u32 {
    nodes
        .iter()
        .filter(|node| node.flags & FLAG_ACTIVE != 0)
        .count() as u32
}

/// The slots of `table` in use (`used`), from the slot `from` on.
fn used_slots<T>(table: &[T], from: usize, used: impl Fn(&T) -> bool) -> Vec<usize> {
    table
        .iter()
        .enumerate()
        .skip(from)
        .filter(|(_, entry)| used(entry))
        .map(|(slot, _)| slot)
        .collect()
}

/// Refuses an identifier whose type or text does not fit its fields.
fn check_identifier_key(id_type: &str, identifier: &str) -> Result<(), ShmError> {
    for (value, max) in [
        (id_type, IDENTIFIER_TYPE_MAX_LEN),
        (identifier, IDENTIFIER_MAX_LEN),
    ] {
        if value.len() > max {
            return Err(ShmError::ValueTooLong {
                len: value.len(),
                max,
            });
        }
    }
    Ok(())
}

/// One identifier, for the identifier table: `identifier` of the type `id_type` names `ilk_id` in
/// `scope`. The two texts are trimmed; the type is kept in lower case and the identifier as it
/// was written. `source` is one of `IDENTIFIER_SOURCE_*`.
pub fn identifier_entry(
    id_type: &str,
    identifier: &str,
    scope: IdentifierScope,
    ilk_id: [u8; 16],
    source: u8,
    written_at: u64,
) -> Result<IdentifierEntry, ShmError> {
    let id_type = id_type.trim().to_ascii_lowercase();
    let identifier = identifier.trim();
    check_identifier_key(&id_type, identifier)?;
    let mut entry = empty_identifier_entry();
    entry.hash = compute_identifier_hash(&id_type, identifier, scope);
    copy_bytes_with_len(&mut entry.id_type, &id_type);
    copy_bytes_with_len(&mut entry.identifier, identifier);
    entry.tenant_id = scope.tenant_id();
    entry.ilk_id = ilk_id;
    entry.written_at = written_at;
    entry.flags = IDENTIFIER_FLAG_OCCUPIED;
    entry.scope = scope.kind();
    entry.source = source;
    Ok(entry)
}

/// Whether two entries hold the same key: the type, the identifier whatever its case (ASCII), and
/// the scope.
fn same_identifier_key(one: &IdentifierEntry, other: &IdentifierEntry) -> bool {
    one.hash == other.hash
        && one.scope == other.scope
        && one.tenant_id == other.tenant_id
        && one.id_type == other.id_type
        && one.identifier.eq_ignore_ascii_case(&other.identifier)
}

/// Where a key is in the identifier table, or where it goes.
enum IdentifierSlot {
    /// The slot that holds the key.
    Held(usize),
    /// The key is not in the table: the slot it goes in, the first taken-out one a lookup passes
    /// on its way, else the free one the lookup stops at.
    Free(usize),
    /// The key is not in the table and no slot is left for it.
    Full,
}

/// Looks `key` up from its hash's slot on: past the slots other keys hold and the taken-out ones,
/// up to the first free one.
fn find_identifier_slot(table: &[IdentifierEntry], key: &IdentifierEntry) -> IdentifierSlot {
    let table_len = table.len();
    if table_len == 0 {
        return IdentifierSlot::Full;
    }
    let start = (key.hash as usize) % table_len;
    let mut taken_out: Option<usize> = None;
    for probe in 0..table_len {
        let slot = (start + probe) % table_len;
        let entry = &table[slot];
        if entry.flags == 0 {
            return IdentifierSlot::Free(taken_out.unwrap_or(slot));
        }
        if entry.flags & IDENTIFIER_FLAG_OCCUPIED == 0 {
            taken_out.get_or_insert(slot);
            continue;
        }
        if same_identifier_key(entry, key) {
            return IdentifierSlot::Held(slot);
        }
    }
    taken_out.map_or(IdentifierSlot::Full, IdentifierSlot::Free)
}

/// The slot a chain link names (`IlkEntry::first_identifier`, `IdentifierEntry::next`: the slot
/// plus one); `None` for the end of the chain or a link out of the table.
fn chain_slot(link: u32, table_len: usize) -> Option<usize> {
    (link as usize)
        .checked_sub(1)
        .filter(|slot| *slot < table_len)
}

/// Puts the identifier in `slot` at the head of `ilk`'s chain, as this ILK's.
fn link_at_head(table: &mut [IdentifierEntry], slot: usize, ilk: &mut IlkEntry) {
    table[slot].ilk_id = ilk.ilk_id;
    table[slot].next = ilk.first_identifier;
    ilk.first_identifier = slot as u32 + 1;
    ilk.identifier_count = ilk.identifier_count.saturating_add(1);
}

/// Writes `entry` in `slot` as an identifier of `ilk`, at the head of its chain.
fn link_identifier(
    table: &mut [IdentifierEntry],
    slot: usize,
    entry: &IdentifierEntry,
    ilk: &mut IlkEntry,
) {
    table[slot] = *entry;
    table[slot].flags = IDENTIFIER_FLAG_OCCUPIED;
    link_at_head(table, slot, ilk);
}

/// Takes the identifier in `slot` out of `ilk`'s chain, the slot left as it is. Whether the chain
/// reached it.
fn unlink_identifier(table: &mut [IdentifierEntry], slot: usize, ilk: &mut IlkEntry) -> bool {
    let link = slot as u32 + 1;
    let next = table[slot].next;
    if ilk.first_identifier == link {
        ilk.first_identifier = next;
        ilk.identifier_count = ilk.identifier_count.saturating_sub(1);
        return true;
    }
    let mut at = ilk.first_identifier;
    for _ in 0..table.len() {
        let Some(current) = chain_slot(at, table.len()) else {
            return false;
        };
        if table[current].next == link {
            table[current].next = next;
            ilk.identifier_count = ilk.identifier_count.saturating_sub(1);
            return true;
        }
        at = table[current].next;
    }
    false
}

/// Takes every identifier `ilk`'s chain reaches out of the table: each slot is left as a taken-out
/// one, not as a free one, since a lookup stops at a free slot and would miss a key placed past it
/// (FINDINGS A-467). How many were taken out.
fn take_identifiers_out(table: &mut [IdentifierEntry], ilk: &mut IlkEntry) -> u32 {
    let mut taken_out = 0u32;
    let mut at = ilk.first_identifier;
    for _ in 0..table.len() {
        let Some(slot) = chain_slot(at, table.len()) else {
            break;
        };
        at = table[slot].next;
        if table[slot].flags & IDENTIFIER_FLAG_OCCUPIED != 0 && table[slot].ilk_id == ilk.ilk_id {
            table[slot] = empty_identifier_entry();
            table[slot].flags = IDENTIFIER_FLAG_TOMBSTONE;
            taken_out += 1;
        }
    }
    ilk.first_identifier = 0;
    ilk.identifier_count = 0;
    taken_out
}

/// Puts `entries` in the table as identifiers of the ILK in `ilks[ilk_slot]`, reached in their
/// order before the ones it has. A key another ILK held passes to this one, out of the other's
/// chain; of two entries with the same key the first is kept. `ilks` is the list's part in use.
fn put_identifiers(
    header: &mut IdentityHeader,
    table: &mut [IdentifierEntry],
    ilks: &mut [IlkEntry],
    ilk_slot: usize,
    entries: &[IdentifierEntry],
) -> Result<(), ShmError> {
    // From the last to the first, each put at the head of the chain.
    for entry in entries.iter().rev() {
        match find_identifier_slot(table, entry) {
            IdentifierSlot::Free(slot) => {
                link_identifier(table, slot, entry, &mut ilks[ilk_slot]);
                header.identifier_count = header.identifier_count.saturating_add(1);
            }
            IdentifierSlot::Held(slot) => {
                if let Some(holder) = find_ilk_entry_index(ilks, table[slot].ilk_id) {
                    unlink_identifier(table, slot, &mut ilks[holder]);
                }
                link_identifier(table, slot, entry, &mut ilks[ilk_slot]);
            }
            IdentifierSlot::Full => return Err(ShmError::SlotFull),
        }
    }
    Ok(())
}

/// The identifiers an ILK's entry reaches, in the chain's order. The walk ends at the chain's end,
/// after as many steps as the entry counts, or at a slot that is not this ILK's: a read taken
/// while a write was under way is thrown away by its caller, and must end anyway.
fn identifier_chain(table: &[IdentifierEntry], ilk: &IlkEntry) -> Vec<IdentifierEntry> {
    // No room is set aside from the entry's count: a read taken while a write was under way may
    // count far more than it has.
    let mut found = Vec::new();
    let mut at = ilk.first_identifier;
    for _ in 0..ilk.identifier_count {
        let Some(slot) = chain_slot(at, table.len()) else {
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

/// Takes an ILK's channels out of the list, which stays without gaps: its new length.
fn remove_ich_entries_of(ichs: &mut [IchEntry], ilk_id: [u8; 16]) -> usize {
    let mut used = ichs.len();
    let mut idx = 0usize;
    while idx < used {
        if ichs[idx].ilk_id == ilk_id {
            used -= 1;
            ichs[idx] = ichs[used];
            ichs[used] = empty_ich_entry();
            continue;
        }
        idx += 1;
    }
    used
}

fn identity_debug_state_from_header(header: &IdentityHeader) -> IdentityHeaderDebugState {
    IdentityHeaderDebugState {
        seq: header.seq.load(Ordering::Acquire),
        tenant_count: header.tenant_count,
        ilk_count: header.ilk_count,
        ich_count: header.ich_count,
        identifier_count: header.identifier_count,
        ilk_alias_count: header.ilk_alias_count,
        updated_at: header.updated_at,
        heartbeat: header.heartbeat,
    }
}

fn empty_node_entry() -> NodeEntry {
    NodeEntry {
        uuid: [0u8; 16],
        name: [0u8; 256],
        name_len: 0,
        vpn_id: 0,
        flags: 0,
        connected_at: 0,
        _reserved: [0u8; 32],
    }
}

fn empty_static_route() -> StaticRouteEntry {
    StaticRouteEntry {
        prefix: [0u8; 256],
        prefix_len: 0,
        match_kind: 0,
        action: 0,
        next_hop_hive: [0u8; 32],
        next_hop_hive_len: 0,
        _pad: [0u8; 3],
        metric: 0,
        priority: 0,
        flags: 0,
        installed_at: 0,
        _reserved: [0u8; 8],
    }
}

fn empty_vpn_assignment() -> VpnAssignment {
    VpnAssignment {
        pattern: [0u8; 256],
        pattern_len: 0,
        match_kind: 0,
        _pad0: 0,
        vpn_id: 0,
        priority: 0,
        flags: 0,
        _reserved: [0u8; 20],
    }
}

fn empty_tap_entry() -> TapEntry {
    TapEntry {
        match_src: [0u8; 256],
        match_src_len: 0,
        _pad0: [0u8; 6],
        match_dst: [0u8; 256],
        match_dst_len: 0,
        _pad1: [0u8; 6],
        target: [0u8; 256],
        target_len: 0,
        _pad2: [0u8; 6],
        mode: 0,
        enabled: 0,
        flags: 0,
        installed_at: 0,
        _reserved: [0u8; 32],
    }
}

fn empty_remote_hive() -> RemoteHiveEntry {
    RemoteHiveEntry {
        hive_id: [0u8; 64],
        hive_id_len: 0,
        router_uuid: [0u8; 16],
        router_name: [0u8; 64],
        router_name_len: 0,
        last_lsa_seq: 0,
        last_updated: 0,
        flags: 0,
        node_count: 0,
        route_count: 0,
        vpn_count: 0,
        tap_count: 0,
    }
}

fn empty_remote_node() -> RemoteNodeEntry {
    RemoteNodeEntry {
        uuid: [0u8; 16],
        name: [0u8; 256],
        name_len: 0,
        vpn_id: 0,
        hive_index: 0,
        flags: 0,
        _reserved: [0u8; 6],
    }
}

fn empty_remote_route() -> RemoteRouteEntry {
    RemoteRouteEntry {
        prefix: [0u8; 256],
        prefix_len: 0,
        match_kind: 0,
        action: 0,
        next_hop_hive: [0u8; 32],
        next_hop_hive_len: 0,
        _pad: [0u8; 3],
        metric: 0,
        priority: 0,
        flags: 0,
        hive_index: 0,
        _reserved: [0u8; 14],
    }
}

fn empty_remote_vpn() -> RemoteVpnEntry {
    RemoteVpnEntry {
        pattern: [0u8; 256],
        pattern_len: 0,
        match_kind: 0,
        _pad0: 0,
        vpn_id: 0,
        priority: 0,
        flags: 0,
        hive_index: 0,
        _reserved: [0u8; 18],
    }
}

fn empty_remote_tap() -> RemoteTapEntry {
    RemoteTapEntry {
        match_src: [0u8; 256],
        match_src_len: 0,
        _pad0: [0u8; 6],
        match_dst: [0u8; 256],
        match_dst_len: 0,
        _pad1: [0u8; 6],
        target: [0u8; 256],
        target_len: 0,
        _pad2: [0u8; 6],
        mode: 0,
        enabled: 0,
        flags: 0,
        hive_index: 0,
        _reserved: [0u8; 38],
    }
}

fn empty_tenant_entry() -> TenantEntry {
    TenantEntry {
        tenant_id: [0u8; 16],
        name: [0u8; 128],
        domain: [0u8; 128],
        status: 0,
        flags: 0,
        _pad0: [0u8; 5],
        max_ilks: 0,
        sponsor_tenant_id: [0u8; 16],
        created_at: 0,
        updated_at: 0,
    }
}

pub(crate) fn empty_ilk_entry() -> IlkEntry {
    IlkEntry {
        ilk_id: [0u8; 16],
        ilk_type: 0,
        registration_status: 0,
        flags: 0,
        tenant_id: [0u8; 16],
        display_name: [0u8; 128],
        handler_node: [0u8; 128],
        first_identifier: 0,
        identifier_count: 0,
        _pad0: [0u8; 2],
        role_hash: [0u8; 32],
        skill_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
        skill_count: 0,
        handbook_count: 0,
        handbook_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
        created_at: 0,
        updated_at: 0,
        personality_hash: [0u8; 32],
        works_for: [0u8; 16],
        work_role: 0,
        _pad1: [0u8; 7],
        document_hash: [0u8; 8],
    }
}

fn empty_ich_entry() -> IchEntry {
    IchEntry {
        ich_id: [0u8; 16],
        ilk_id: [0u8; 16],
        channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
        node: [0u8; ICH_NODE_MAX_LEN],
        flags: 0,
        _pad0: [0u8; 6],
        added_at: 0,
    }
}

fn empty_identifier_entry() -> IdentifierEntry {
    IdentifierEntry {
        hash: 0,
        id_type: [0u8; IDENTIFIER_TYPE_MAX_LEN],
        identifier: [0u8; IDENTIFIER_MAX_LEN],
        tenant_id: [0u8; 16],
        ilk_id: [0u8; 16],
        written_at: 0,
        flags: 0,
        scope: 0,
        source: 0,
        next: 0,
    }
}

fn empty_ilk_alias_entry() -> IlkAliasEntry {
    IlkAliasEntry {
        old_ilk_id: [0u8; 16],
        canonical_ilk_id: [0u8; 16],
        merged_at: 0,
        flags: 0,
        _reserved: [0u8; 22],
    }
}

fn empty_vocabulary_entry() -> VocabularyEntry {
    VocabularyEntry {
        tag: [0u8; 64],
        tag_len: 0,
        category: 0,
        flags: 0,
        description: [0u8; 128],
        description_len: 0,
        _pad0: [0u8; 6],
        created_at: 0,
        deprecated_at: 0,
        _reserved: [0u8; 8],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluxbee_sdk::protocol::{
        FeelingSummary, MemoryContextSummary, MemoryPackage, MemoryPackageTruncated,
        MemoryReasonSummary, MemorySummary, MemoryTurnParty, NewsSummary,
    };
    use nix::sys::mman::shm_unlink;
    use std::ffi::CString;

    fn cleanup_shm(name: &str) {
        if let Ok(cstr) = CString::new(name) {
            let _ = shm_unlink(cstr.as_c_str());
        }
    }

    #[test]
    fn memory_region_roundtrip_snapshot() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsmem-{}", &id[..8]);
        cleanup_shm(&name);

        let mut writer =
            MemoryRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox").expect("writer");
        let snapshot = MemoryShmSnapshot {
            schema_version: 1,
            updated_at: 123,
            threads: vec![MemoryShmThreadEntry {
                thread_id: "thread:sha256:test".to_string(),
                agent_ilk: "ilk:agent".to_string(),
                agent_node: "AI.test@sandbox".to_string(),
                package: MemoryPackage {
                    package_version: 2,
                    thread_id: "thread:sha256:test".to_string(),
                    dominant_context: Some(MemoryContextSummary {
                        context_id: "context:test".to_string(),
                        label: "billing".to_string(),
                        weight: 4.2,
                    }),
                    dominant_reason: Some(MemoryReasonSummary {
                        reason_id: "reason:test".to_string(),
                        label: "resolve urgent issue".to_string(),
                        weight: 3.8,
                    }),
                    contexts: vec![MemoryContextSummary {
                        context_id: "context:test".to_string(),
                        label: "billing".to_string(),
                        weight: 4.2,
                    }],
                    reasons: vec![MemoryReasonSummary {
                        reason_id: "reason:test".to_string(),
                        label: "resolve urgent issue".to_string(),
                        weight: 3.8,
                    }],
                    memories: vec![MemorySummary {
                        memory_id: "memory:test".to_string(),
                        summary: "User has an unresolved billing problem".to_string(),
                        weight: 2.4,
                        dominant_context_id: Some("context:test".to_string()),
                        dominant_reason_id: Some("reason:test".to_string()),
                    }],
                    feelings: vec![FeelingSummary {
                        feeling_id: "feeling:test".to_string(),
                        owner: MemoryTurnParty {
                            ilk: Some("ilk:test".to_string()),
                            name: Some("Ana".to_string()),
                            kind: Some("person".to_string()),
                        },
                        affect: "urgency".to_string(),
                        context: "billing".to_string(),
                        title: "Urgent push on billing".to_string(),
                        level: "present".to_string(),
                        weight: 1.75,
                        last_felt_at: "2026-11-05T10:05:00+00:00".to_string(),
                        summary: "Ana needs the refund before Friday.".to_string(),
                    }],
                    news: vec![NewsSummary {
                        episode_id: "episode:test".to_string(),
                        lens: "friction".to_string(),
                        title: "Argument over the refund".to_string(),
                        summary: "Ana and Juan argued over the refund's delay; it is pending."
                            .to_string(),
                        state: "pending".to_string(),
                        people: vec![MemoryTurnParty {
                            ilk: Some("ilk:test".to_string()),
                            name: Some("Ana".to_string()),
                            kind: Some("person".to_string()),
                        }],
                        born_at: "2026-11-05T10:10:00+00:00".to_string(),
                        weight: 8.0,
                    }],
                    turns: Vec::new(),
                    pace: None,
                    truncated: Some(MemoryPackageTruncated {
                        applied: false,
                        dropped_contexts: 0,
                        dropped_reasons: 0,
                        dropped_memories: 0,
                        dropped_feelings: 0,
                        dropped_news: 0,
                    }),
                },
            }],
        };

        writer.write_snapshot(&snapshot).expect("write snapshot");

        let reader = MemoryRegionReader::open_read_only(&name).expect("reader");
        let roundtrip = reader.read_snapshot().expect("roundtrip snapshot");
        assert_eq!(roundtrip.schema_version, 1);
        assert_eq!(roundtrip.updated_at, 123);
        assert_eq!(roundtrip.threads.len(), 1);
        assert_eq!(roundtrip.threads[0].thread_id, "thread:sha256:test");
        assert_eq!(roundtrip.threads[0].package.package_version, 2);
        assert_eq!(roundtrip.threads[0].package.thread_id, "thread:sha256:test");
        assert_eq!(
            roundtrip.threads[0]
                .package
                .dominant_context
                .as_ref()
                .map(|value| value.label.as_str()),
            Some("billing")
        );
        assert_eq!(
            roundtrip.threads[0]
                .package
                .dominant_reason
                .as_ref()
                .map(|value| value.label.as_str()),
            Some("resolve urgent issue")
        );
        assert_eq!(roundtrip.threads[0].package.memories.len(), 1);
        assert_eq!(roundtrip.threads[0].package.feelings.len(), 1);
        assert_eq!(roundtrip.threads[0].package.news[0].state, "pending");

        cleanup_shm(&name);
    }

    /// A snapshot whose one package carries `fill` bytes of memory summary.
    fn snapshot_of(fill: usize, updated_at: u64) -> MemoryShmSnapshot {
        MemoryShmSnapshot {
            schema_version: 2,
            updated_at,
            threads: vec![MemoryShmThreadEntry {
                thread_id: "thread:t".to_string(),
                agent_ilk: "ilk:agent".to_string(),
                agent_node: "AI.test@sandbox".to_string(),
                package: MemoryPackage {
                    package_version: 3,
                    thread_id: "thread:t".to_string(),
                    dominant_context: None,
                    dominant_reason: None,
                    contexts: Vec::new(),
                    reasons: Vec::new(),
                    memories: vec![MemorySummary {
                        memory_id: "memory:t".to_string(),
                        summary: "x".repeat(fill),
                        weight: 1.0,
                        dominant_context_id: None,
                        dominant_reason_id: None,
                    }],
                    feelings: Vec::new(),
                    news: Vec::new(),
                    turns: Vec::new(),
                    pace: None,
                    truncated: None,
                },
            }],
        }
    }

    /// A read that overlaps a rewrite reads again instead of failing: the payload is copied out
    /// between two reads of the sequence, and parsed after. Parsed in place, a read could run into
    /// a rewrite, fail to parse, and leave a delivery without its package. A read may still give up
    /// on a region that is never still (a timeout), never on a torn payload.
    #[test]
    fn a_read_that_overlaps_a_rewrite_reads_again() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsmem-t-{}", &id[..8]);
        cleanup_shm(&name);
        let mut writer =
            MemoryRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox").expect("writer");
        writer
            .write_snapshot(&snapshot_of(2_000_000, 1))
            .expect("first snapshot");
        let reader = MemoryRegionReader::open_read_only(&name).expect("reader");

        // Reads run while the writer rewrites the region a dozen times, however long that takes.
        let written = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rewrites = {
            let (written, stop) = (Arc::clone(&written), Arc::clone(&stop));
            std::thread::spawn(move || {
                let snapshots = [snapshot_of(1_500_000, 2), snapshot_of(2_000_000, 3)];
                while !stop.load(Ordering::Relaxed) {
                    let next = written.load(Ordering::Relaxed) as usize % 2;
                    writer.write_snapshot(&snapshots[next]).expect("rewrite");
                    written.fetch_add(1, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(3));
                }
            })
        };
        let (mut read, mut torn) = (0usize, 0usize);
        let started = Instant::now();
        while written.load(Ordering::Relaxed) < 12 && started.elapsed() < Duration::from_secs(30) {
            match reader.read_snapshot() {
                Ok(snapshot) => {
                    assert_eq!(snapshot.threads.len(), 1);
                    read += 1;
                }
                Err(ShmError::SeqLockTimeout) => {}
                Err(_) => torn += 1,
            }
        }
        stop.store(true, Ordering::Relaxed);
        rewrites.join().expect("the writer");
        cleanup_shm(&name);
        assert!(
            written.load(Ordering::Relaxed) >= 12,
            "the region was rewritten while read"
        );
        assert_eq!(torn, 0, "{read} reads whole");
        assert!(read > 0);
    }

    /// The router's cached read parses the region again only after it changes: the same snapshot
    /// while nothing was written, the new one right after a write, even in the same millisecond.
    #[test]
    fn a_cached_read_holds_only_until_the_region_changes() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsmem-c-{}", &id[..8]);
        cleanup_shm(&name);
        let mut writer =
            MemoryRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox").expect("writer");
        writer
            .write_snapshot(&snapshot_of(10, 1))
            .expect("snapshot");
        let mut reader = MemoryRegionReader::open_read_only(&name).expect("reader");
        let first = reader.read_snapshot_cached().expect("read");
        let again = reader.read_snapshot_cached().expect("read");
        assert!(
            Arc::ptr_eq(&first, &again),
            "nothing changed: not parsed again"
        );

        writer
            .write_snapshot(&snapshot_of(20, 1))
            .expect("snapshot");
        let changed = reader.read_snapshot_cached().expect("read");
        assert_eq!(changed.threads[0].package.memories[0].summary.len(), 20);

        writer.update_heartbeat();
        let after_heartbeat = reader.read_snapshot_cached().expect("read");
        assert_eq!(
            after_heartbeat.threads[0].package.memories[0].summary.len(),
            20
        );
        cleanup_shm(&name);
    }

    /// An identity region of the tests, new and empty.
    fn identity_region_for_test(
        prefix: &str,
        limits: IdentityRegionLimits,
    ) -> (String, IdentityRegionWriter) {
        let name = format!("/{prefix}{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        (name, writer)
    }

    /// An ILK's entry with nothing but its id and its tenant.
    fn test_ilk_entry(ilk_id: [u8; 16], tenant_id: [u8; 16]) -> IlkEntry {
        let mut ilk = empty_ilk_entry();
        ilk.ilk_id = ilk_id;
        ilk.tenant_id = tenant_id;
        ilk.flags = FLAG_ACTIVE;
        ilk
    }

    /// An identifier an IO wrote.
    fn test_identifier(
        id_type: &str,
        identifier: &str,
        scope: IdentifierScope,
        ilk_id: [u8; 16],
    ) -> IdentifierEntry {
        identifier_entry(id_type, identifier, scope, ilk_id, IDENTIFIER_SOURCE_IO, 1)
            .expect("an identifier")
    }

    /// The text a fixed field holds, up to its first zero byte.
    fn fixed_text(field: &[u8]) -> String {
        let used = field
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(field.len());
        String::from_utf8_lossy(&field[..used]).into_owned()
    }

    fn identifier_count(writer: &IdentityRegionWriter) -> u32 {
        writer
            .read_snapshot()
            .expect("snapshot")
            .header
            .identifier_count
    }

    #[test]
    fn an_identifier_is_put_passed_to_another_ilk_and_taken_out() {
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let (name, mut writer) = identity_region_for_test("jsid-u-", limits);
        let tenant = [9u8; 16];
        let scope = IdentifierScope::Tenant(tenant);
        let ilk_a = [2u8; 16];
        let ilk_b = [4u8; 16];
        writer
            .upsert_ilk_entry(test_ilk_entry(ilk_a, tenant))
            .expect("the first ILK");
        writer
            .upsert_ilk_entry(test_ilk_entry(ilk_b, tenant))
            .expect("the second ILK");

        let number = "+5491111111111";
        let phone = test_identifier("phone", number, scope, ilk_a);
        writer
            .replace_identifiers_for_ilk(ilk_a, &[phone])
            .expect("put the identifier");
        assert_eq!(identifier_count(&writer), 1);
        assert_eq!(
            writer.resolve_identifier("phone", number, scope),
            Some(ilk_a)
        );
        // Not in another scope, nor as another type.
        assert_eq!(
            writer.resolve_identifier("phone", number, IdentifierScope::Installation),
            None
        );
        assert_eq!(writer.resolve_identifier("whatsapp", number, scope), None);

        // The same key put for another ILK passes to it: the first one no longer reaches it.
        writer
            .replace_identifiers_for_ilk(ilk_b, &[phone])
            .expect("pass the identifier");
        assert_eq!(identifier_count(&writer), 1);
        assert_eq!(
            writer.resolve_identifier("phone", number, scope),
            Some(ilk_b)
        );
        assert!(writer
            .identifiers_of(ilk_a)
            .expect("the first's")
            .is_empty());
        let passed = writer.identifiers_of(ilk_b).expect("the second's");
        assert_eq!(passed.len(), 1);
        assert_eq!(passed[0].ilk_id, ilk_b);

        writer
            .replace_identifiers_for_ilk(ilk_b, &[])
            .expect("take the identifier out");
        assert_eq!(identifier_count(&writer), 0);
        assert_eq!(writer.resolve_identifier("phone", number, scope), None);

        // An ILK the region does not hold has no identifiers to set.
        assert!(matches!(
            writer.replace_identifiers_for_ilk([7u8; 16], &[phone]),
            Err(ShmError::IlkNotFound)
        ));

        cleanup_shm(&name);
    }

    /// A reader says one ILK's registration status without a copy of the region: the code its
    /// entry holds, an ILK merged into another answered by the one that stays, nothing for an ILK
    /// the region does not hold or holds no longer.
    #[test]
    fn a_reader_says_one_ilk_s_registration_status() {
        let limits = IdentityRegionLimits {
            max_ilks: 3,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let (name, mut writer) = identity_region_for_test("jsid-r-", limits);
        let tenant = [9u8; 16];
        let (bruno, ana, wrote_as) = ([2u8; 16], [4u8; 16], [6u8; 16]);
        let entry = |ilk_id: [u8; 16], status: u8| {
            let mut entry = test_ilk_entry(ilk_id, tenant);
            entry.registration_status = status;
            entry
        };
        writer.upsert_ilk_entry(entry(bruno, 0)).expect("Bruno");
        writer.upsert_ilk_entry(entry(ana, 2)).expect("Ana");

        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open reader");
        assert_eq!(reader.registration_status_of(bruno), Some(Some(0)));
        assert_eq!(reader.registration_status_of(ana), Some(Some(2)));
        assert_eq!(reader.registration_status_of(wrote_as), Some(None));

        // The frontdesk takes Bruno: the same reader says so at its next read.
        writer
            .upsert_ilk_entry(entry(bruno, ILK_REG_STATUS_REGISTERING))
            .expect("Bruno, registering");
        assert_eq!(
            reader.registration_status_of(bruno),
            Some(Some(ILK_REG_STATUS_REGISTERING))
        );

        // An ILK that merged into Ana is answered by Ana's entry.
        writer
            .upsert_ilk_alias_entry(IlkAliasEntry {
                old_ilk_id: wrote_as,
                canonical_ilk_id: ana,
                merged_at: 1,
                flags: FLAG_ACTIVE,
                _reserved: [0u8; 22],
            })
            .expect("the alias");
        assert_eq!(reader.registration_status_of(wrote_as), Some(Some(2)));

        // An entry taken out is no one's.
        assert!(writer.remove_ilk_entry(bruno).expect("Bruno goes"));
        assert_eq!(reader.registration_status_of(bruno), Some(None));

        assert_eq!(registration_status_name(0), Some("temporary"));
        assert_eq!(registration_status_name(1), Some("partial"));
        assert_eq!(registration_status_name(2), Some("complete"));
        assert_eq!(
            registration_status_name(ILK_REG_STATUS_REGISTERING),
            Some("registering")
        );
        assert_eq!(registration_status_name(4), None);

        cleanup_shm(&name);
    }

    /// An identifier is kept as it was written and found whatever the case it is asked in; the
    /// same one written another way is the same key.
    #[test]
    fn a_lookup_ignores_the_case_an_identifier_was_written_in() {
        let limits = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let (name, mut writer) = identity_region_for_test("jsid-c-", limits);
        let scope = IdentifierScope::Installation;
        let ilk = [2u8; 16];
        writer
            .upsert_ilk_entry(test_ilk_entry(ilk, [9u8; 16]))
            .expect("the ILK");

        let mail = test_identifier("Email", " Ana.Lopez@Acme.Example ", scope, ilk);
        writer
            .replace_identifiers_for_ilk(ilk, &[mail])
            .expect("put the identifier");
        for (id_type, identifier) in [
            ("email", "ana.lopez@acme.example"),
            ("EMAIL", "ANA.LOPEZ@ACME.EXAMPLE"),
            ("email", "Ana.Lopez@Acme.Example"),
        ] {
            assert_eq!(
                writer.resolve_identifier(id_type, identifier, scope),
                Some(ilk),
                "{id_type} {identifier}"
            );
        }
        let kept = writer.identifiers_of(ilk).expect("its identifiers");
        assert_eq!(fixed_text(&kept[0].id_type), "email");
        assert_eq!(fixed_text(&kept[0].identifier), "Ana.Lopez@Acme.Example");
        assert_eq!(kept[0].identifier_scope(), scope);
        assert_eq!(kept[0].source, IDENTIFIER_SOURCE_IO);

        let again = test_identifier("email", "ANA.LOPEZ@acme.example", scope, ilk);
        writer
            .replace_identifiers_for_ilk(ilk, &[mail, again])
            .expect("put it twice");
        assert_eq!(identifier_count(&writer), 1);
        let kept = writer.identifiers_of(ilk).expect("its identifiers");
        assert_eq!(kept.len(), 1);
        assert_eq!(fixed_text(&kept[0].identifier), "Ana.Lopez@Acme.Example");

        cleanup_shm(&name);
    }

    /// The table holds as many identifiers as it has slots and refuses one more; the slots
    /// identifiers were taken out of are used again.
    #[test]
    fn the_identifier_table_reuses_the_slots_identifiers_were_taken_out_of() {
        let limits = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let table_len = limits.identifier_slots() as usize;
        let (name, mut writer) = identity_region_for_test("jsid-t-", limits);
        let scope = IdentifierScope::Installation;
        let ilk = [2u8; 16];
        writer
            .upsert_ilk_entry(test_ilk_entry(ilk, [9u8; 16]))
            .expect("the ILK");
        let identifiers: Vec<IdentifierEntry> = (0..=table_len)
            .map(|number| test_identifier("slack", &format!("T1/U{number}"), scope, ilk))
            .collect();

        writer
            .replace_identifiers_for_ilk(ilk, &identifiers[..table_len])
            .expect("fill the table");
        assert_eq!(identifier_count(&writer) as usize, table_len);

        assert!(matches!(
            writer.replace_identifiers_for_ilk(ilk, &identifiers),
            Err(ShmError::SlotFull)
        ));

        // Every slot was in use once: these go where the others were taken out.
        writer
            .replace_identifiers_for_ilk(ilk, &identifiers[1..])
            .expect("put them in the slots taken out");
        assert_eq!(identifier_count(&writer) as usize, table_len);
        assert_eq!(writer.resolve_identifier("slack", "T1/U0", scope), None);
        for number in 1..=table_len {
            assert_eq!(
                writer.resolve_identifier("slack", &format!("T1/U{number}"), scope),
                Some(ilk),
                "T1/U{number}"
            );
        }
        assert_eq!(
            writer.identifiers_of(ilk).expect("its identifiers").len(),
            table_len
        );

        cleanup_shm(&name);
    }

    /// An ILK's identifiers are reached in the order they were given, whatever slots they fell in,
    /// by the write of one ILK and by the whole write.
    #[test]
    fn an_ilks_identifiers_are_reached_in_the_order_given() {
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let (name, mut writer) = identity_region_for_test("jsid-o-", limits);
        let tenant = [9u8; 16];
        let ilk = [2u8; 16];
        let other = [4u8; 16];
        let given = [
            test_identifier(
                "email",
                "ana@acme.example",
                IdentifierScope::Installation,
                ilk,
            ),
            test_identifier(
                "phone",
                "+5491155550100",
                IdentifierScope::Tenant(tenant),
                ilk,
            ),
            test_identifier("slack", "T1/U1", IdentifierScope::Tenant(tenant), ilk),
        ];
        let reached = |writer: &IdentityRegionWriter| -> Vec<String> {
            writer
                .identifiers_of(ilk)
                .expect("its identifiers")
                .iter()
                .map(|entry| fixed_text(&entry.identifier))
                .collect()
        };
        let order = ["ana@acme.example", "+5491155550100", "T1/U1"];

        writer
            .upsert_ilk_entry(test_ilk_entry(ilk, tenant))
            .expect("the ILK");
        writer
            .replace_identifiers_for_ilk(ilk, &given)
            .expect("put its identifiers");
        assert_eq!(reached(&writer), order);

        let others = [test_identifier(
            "email",
            "luis@acme.example",
            IdentifierScope::Installation,
            other,
        )];
        let all: Vec<IdentifierEntry> = others.iter().chain(given.iter()).copied().collect();
        writer
            .write_snapshot_entries(
                &[],
                &[test_ilk_entry(other, tenant), test_ilk_entry(ilk, tenant)],
                &[],
                &all,
                &[],
                &[],
            )
            .expect("the whole write");
        assert_eq!(reached(&writer), order);
        assert_eq!(writer.identifiers_of(other).expect("the other's").len(), 1);

        // A new ILK with its identifiers, in one write.
        let (name_fast, mut fast) = identity_region_for_test("jsid-f-", limits);
        fast.provision_temporary_ilk(test_ilk_entry(ilk, tenant), &given)
            .expect("a new ILK");
        assert_eq!(reached(&fast), order);
        assert_eq!(identifier_count(&fast), 3);
        assert_eq!(
            fast.resolve_identifier("slack", "t1/u1", IdentifierScope::Tenant(tenant)),
            Some(ilk)
        );
        // The same ILK is not provisioned twice.
        assert!(fast
            .provision_temporary_ilk(test_ilk_entry(ilk, tenant), &given)
            .is_err());

        cleanup_shm(&name);
        cleanup_shm(&name_fast);
    }

    #[test]
    fn identity_incremental_ilk_channel_and_alias_updates() {
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 2,
            max_vocabulary: 1,
            max_ilk_aliases: 4,
        };
        let (name, mut writer) = identity_region_for_test("jsid-i-", limits);

        let tenant_id = [9u8; 16];
        let ilk_id = [7u8; 16];
        let alias_old = [6u8; 16];
        let ich_id = [5u8; 16];
        let scope = IdentifierScope::Tenant(tenant_id);

        let tenant = TenantEntry {
            tenant_id,
            name: [0u8; 128],
            domain: [0u8; 128],
            status: 1,
            flags: FLAG_ACTIVE,
            _pad0: [0u8; 5],
            max_ilks: 0,
            sponsor_tenant_id: [0u8; 16],
            created_at: 1,
            updated_at: 1,
        };
        writer.upsert_tenant_entry(tenant).expect("tenant upsert");

        let mut ilk = test_ilk_entry(ilk_id, tenant_id);
        ilk.role_hash = [7u8; 32];
        ilk.skill_hashes[0] = [8u8; 32];
        ilk.skill_count = 1;
        ilk.handbook_hashes[0] = [9u8; 32];
        ilk.handbook_count = 1;
        ilk.created_at = 1;
        ilk.updated_at = 1;
        writer.upsert_ilk_entry(ilk).expect("ilk upsert");

        let mut ich = empty_ich_entry();
        ich.ich_id = ich_id;
        ich.flags = FLAG_ACTIVE;
        copy_bytes_with_len(&mut ich.channel_type, "io.test.demo");
        copy_bytes_with_len(&mut ich.node, "IO.test.demo@sandbox");
        writer
            .replace_ich_entries_for_ilk(ilk_id, &[ich])
            .expect("replace ich entries");
        writer
            .replace_identifiers_for_ilk(
                ilk_id,
                &[test_identifier("io.test.demo", "addr-1", scope, ilk_id)],
            )
            .expect("put the identifier");

        let alias = IlkAliasEntry {
            old_ilk_id: alias_old,
            canonical_ilk_id: ilk_id,
            merged_at: 123,
            flags: FLAG_ACTIVE,
            _reserved: [0u8; 22],
        };
        writer.upsert_ilk_alias_entry(alias).expect("alias upsert");

        let snap = writer.try_read_snapshot().expect("snapshot");
        assert_eq!(snap.header.tenant_count, 1);
        assert_eq!(snap.header.ilk_count, 1);
        assert_eq!(snap.header.ich_count, 1);
        assert_eq!(snap.header.ilk_alias_count, 1);
        assert_eq!(snap.header.identifier_count, 1);
        assert_eq!(snap.ilks[0].role_hash, [7u8; 32]);
        assert_eq!(snap.ilks[0].skill_count, 1);
        assert_eq!(snap.ilks[0].skill_hashes[0], [8u8; 32]);
        assert_eq!(snap.ilks[0].handbook_count, 1);
        assert_eq!(snap.ilks[0].handbook_hashes[0], [9u8; 32]);
        // The channel is the ILK's, and holds its node and no address.
        assert_eq!(snap.ichs[0].ilk_id, ilk_id);
        assert_eq!(fixed_text(&snap.ichs[0].node), "IO.test.demo@sandbox");
        assert_eq!(
            writer.resolve_identifier("io.test.demo", "addr-1", scope),
            Some(ilk_id)
        );

        // An entry written again keeps its identifiers and its creation time.
        ilk.created_at = 99;
        ilk.first_identifier = 0;
        ilk.identifier_count = 0;
        writer.upsert_ilk_entry(ilk).expect("ilk upsert again");
        let snap = writer.try_read_snapshot().expect("snapshot");
        assert_eq!(snap.ilks[0].created_at, 1);
        assert_eq!(snap.ilks[0].identifier_count, 1);
        assert_eq!(
            writer
                .identifiers_of(ilk_id)
                .expect("its identifiers")
                .len(),
            1
        );

        // A channel list with no room for one more refuses it and keeps what it held.
        let more: Vec<IchEntry> = (0..=limits.max_ichs() as u8)
            .map(|number| {
                let mut entry = ich;
                entry.ich_id = [number; 16];
                entry
            })
            .collect();
        assert!(matches!(
            writer.replace_ich_entries_for_ilk(ilk_id, &more),
            Err(ShmError::SlotFull)
        ));
        let snap = writer.try_read_snapshot().expect("snapshot");
        assert_eq!(snap.header.ich_count, 1);
        assert_eq!(snap.ichs[0].ich_id, ich_id);

        assert!(writer.remove_ilk_entry(ilk_id).expect("remove ilk"));
        assert!(!writer.remove_ilk_entry(ilk_id).expect("remove it again"));
        writer
            .remove_ilk_alias_entry(alias_old)
            .expect("remove alias");

        let snap = writer.try_read_snapshot().expect("snapshot after delete");
        assert_eq!(snap.header.ilk_count, 0);
        assert_eq!(snap.header.ich_count, 0);
        assert_eq!(snap.header.ilk_alias_count, 0);
        assert_eq!(snap.header.identifier_count, 0);
        assert_eq!(
            writer.resolve_identifier("io.test.demo", "addr-1", scope),
            None
        );

        cleanup_shm(&name);
    }

    /// An identifier whose slot another's took is in the next one: it is found there once the
    /// other's ILK is taken out. The ILK that takes the removed one's place in the list still
    /// reaches its own.
    #[test]
    fn a_lookup_survives_the_removal_of_the_one_before_it() {
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let (name, mut writer) = identity_region_for_test("jsid-r-", limits);
        let tenant = [3u8; 16];
        let scope = IdentifierScope::Tenant(tenant);
        let slot = |identifier: &str| {
            compute_identifier_hash("email", identifier, scope)
                % u64::from(limits.identifier_slots())
        };
        let first = "0";
        let second = (1..1_000)
            .map(|number| number.to_string())
            .find(|identifier| slot(identifier) == slot(first))
            .expect("an identifier of the same slot");
        for ilk_id in [[5u8; 16], [7u8; 16]] {
            writer
                .upsert_ilk_entry(test_ilk_entry(ilk_id, tenant))
                .expect("an ILK");
        }
        writer
            .replace_identifiers_for_ilk(
                [5u8; 16],
                &[test_identifier("email", first, scope, [5u8; 16])],
            )
            .expect("the first one's");
        writer
            .replace_identifiers_for_ilk(
                [7u8; 16],
                &[test_identifier("email", &second, scope, [7u8; 16])],
            )
            .expect("the second one's");

        assert!(writer
            .remove_ilk_entry([5u8; 16])
            .expect("take the first one out"));
        assert_eq!(writer.resolve_identifier("email", first, scope), None);
        assert_eq!(
            writer.resolve_identifier("email", &second, scope),
            Some([7u8; 16])
        );
        let own = writer.identifiers_of([7u8; 16]).expect("its identifiers");
        assert_eq!(own.len(), 1);
        assert_eq!(fixed_text(&own[0].identifier), second);

        cleanup_shm(&name);
    }

    /// The layout shared with the Rust and Go SDKs (go/fluxbee-go-sdk/testdata/identity_layout).
    #[test]
    fn identity_ilk_entry_layout_matches_the_fixture_shared_with_the_sdks() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("go/fluxbee-go-sdk/testdata/identity_layout/ilk_entry.json");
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
            assert_eq!(registration_status_name(code), Some(name.as_str()));
        }
        let roles = fixture["work_roles"].as_object().expect("work_roles");
        assert_eq!(roles.len(), 6);
        assert_eq!(roles["none"], serde_json::json!(ILK_WORK_ROLE_NONE));
        for (name, code) in roles.iter().filter(|(name, _)| *name != "none") {
            let code = code.as_u64().expect("a code") as u8;
            assert_eq!(ilk_work_role_code(name), Some(code), "{name}");
            assert_eq!(ilk_work_role_name(code), Some(name.as_str()), "{name}");
        }
    }

    #[test]
    fn identity_work_role_names_and_codes() {
        assert_eq!(
            ilk_work_role_code("conscious"),
            Some(ILK_WORK_ROLE_CONSCIOUS)
        );
        assert_eq!(ilk_work_role_code("channel"), Some(ILK_WORK_ROLE_CHANNEL));
        assert_eq!(ilk_work_role_code("agent"), Some(ILK_WORK_ROLE_AGENT));
        assert_eq!(
            ilk_work_role_code("connector"),
            Some(ILK_WORK_ROLE_CONNECTOR)
        );
        assert_eq!(
            ilk_work_role_code("capability"),
            Some(ILK_WORK_ROLE_CAPABILITY)
        );
        for code in [
            ILK_WORK_ROLE_CONSCIOUS,
            ILK_WORK_ROLE_CHANNEL,
            ILK_WORK_ROLE_AGENT,
            ILK_WORK_ROLE_CONNECTOR,
            ILK_WORK_ROLE_CAPABILITY,
        ] {
            let name = ilk_work_role_name(code).expect("a role's name");
            assert_eq!(ilk_work_role_code(name), Some(code), "{name}");
        }
        // No other name has a code, not even a spelling of one.
        assert_eq!(ilk_work_role_code(""), None);
        assert_eq!(ilk_work_role_code("Conscious"), None);
        assert_eq!(ilk_work_role_code("Capability"), None);
        assert_eq!(ilk_work_role_code("none"), None);
        // No role, and a byte no writer of this version writes, read as none.
        assert_eq!(ilk_work_role_name(ILK_WORK_ROLE_NONE), None);
        assert_eq!(ilk_work_role_name(6), None);
        assert_eq!(ilk_work_role_name(u8::MAX), None);
    }

    /// Whom an ILK works for goes into the region as it was written and reads back from it; an ILK
    /// that works for nobody reads as zeros.
    #[test]
    fn identity_work_relation_round_trips_through_the_region() {
        let name = format!("/jsid-w-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 2,
            max_vocabulary: 1,
            max_ilk_aliases: 2,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        let laura = [0x11u8; 16];
        let mut channel = empty_ilk_entry();
        channel.ilk_id = [0x22u8; 16];
        channel.flags = FLAG_ACTIVE;
        channel.works_for = laura;
        channel.work_role = ILK_WORK_ROLE_CHANNEL;
        channel.document_hash = [0xee; 8];
        let mut alone = empty_ilk_entry();
        alone.ilk_id = [0x33u8; 16];
        alone.flags = FLAG_ACTIVE;
        // A capability of every ED of its tenant: a role and nobody.
        let mut for_every_ed = empty_ilk_entry();
        for_every_ed.ilk_id = [0x44u8; 16];
        for_every_ed.flags = FLAG_ACTIVE;
        for_every_ed.work_role = ILK_WORK_ROLE_CAPABILITY;
        writer.upsert_ilk_entry(channel).expect("channel upsert");
        writer.upsert_ilk_entry(alone).expect("alone upsert");
        writer
            .upsert_ilk_entry(for_every_ed)
            .expect("capability upsert");

        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open reader");
        let snap = reader.try_read_snapshot().expect("snapshot");
        let entry_of = |ilk_id: [u8; 16]| {
            *snap
                .ilks
                .iter()
                .find(|entry| entry.ilk_id == ilk_id)
                .expect("the entry")
        };
        let read = entry_of([0x22u8; 16]);
        assert_eq!(read.works_for, laura);
        assert_eq!(read.work_role, ILK_WORK_ROLE_CHANNEL);
        assert_eq!(ilk_work_role_name(read.work_role), Some("channel"));
        // The document's hash stays apart from the relation.
        assert_eq!(read.document_hash, [0xee; 8]);
        let read = entry_of([0x33u8; 16]);
        assert_eq!(read.works_for, [0u8; 16]);
        assert_eq!(read.work_role, ILK_WORK_ROLE_NONE);
        assert_eq!(ilk_work_role_name(read.work_role), None);
        let read = entry_of([0x44u8; 16]);
        assert_eq!(read.works_for, [0u8; 16]);
        assert_eq!(ilk_work_role_name(read.work_role), Some("capability"));

        cleanup_shm(&name);
    }

    #[test]
    fn identity_definition_hash_helpers_round_trip_and_reject_invalid() {
        let hash = "ab".repeat(32);
        let bytes = sha256_hex_to_bytes(&hash).expect("hash bytes");
        assert_eq!(bytes, [0xab; 32]);
        assert_eq!(sha256_bytes_to_hex(&bytes), hash);
        assert!(sha256_hex_to_bytes("not-a-hash").is_none());
        assert!(sha256_bytes_is_zero(&[0u8; 32]));
        assert!(!sha256_bytes_is_zero(&bytes));
    }

    /// The alias table as its three copies read it, and where a region's tables start
    /// (go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json).
    #[test]
    fn identity_alias_layout_matches_the_fixture_shared_with_the_sdks() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("go/fluxbee-go-sdk/testdata/identity_layout/alias_entry.json");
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

    /// The channel and identifier tables as the Rust SDK reads them
    /// (go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json).
    #[test]
    fn identity_channel_and_identifier_layout_matches_the_fixture_shared_with_the_sdk() {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("go/fluxbee-go-sdk/testdata/identity_layout/identifier_entry.json");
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
        check(
            &fixture["flags"],
            &[
                ("occupied", IDENTIFIER_FLAG_OCCUPIED as usize),
                ("tombstone", IDENTIFIER_FLAG_TOMBSTONE as usize),
            ],
        );
        check(
            &fixture["scopes"],
            &[
                ("installation", IDENTIFIER_SCOPE_INSTALLATION as usize),
                ("tenant", IDENTIFIER_SCOPE_TENANT as usize),
            ],
        );
        check(
            &fixture["sources"],
            &[
                ("io", IDENTIFIER_SOURCE_IO as usize),
                ("edit", IDENTIFIER_SOURCE_EDIT as usize),
                ("registration", IDENTIFIER_SOURCE_REGISTRATION as usize),
            ],
        );
        let one_ilk = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        check(
            &fixture["per_ilk"],
            &[
                ("channels", one_ilk.max_ichs() as usize),
                ("identifiers", one_ilk.max_identifiers() as usize),
                ("identifier_slots", one_ilk.identifier_slots() as usize),
            ],
        );
        let hashes = fixture["hashes"].as_array().expect("hashes");
        assert_eq!(hashes.len(), 5);
        for case in hashes {
            let scope = match case["tenant"].as_str() {
                Some(tenant) => {
                    IdentifierScope::Tenant(Uuid::parse_str(tenant).expect("a tenant").into_bytes())
                }
                None => IdentifierScope::Installation,
            };
            let id_type = case["type"].as_str().expect("a type");
            let identifier = case["identifier"].as_str().expect("an identifier");
            assert_eq!(
                format!(
                    "{:016x}",
                    compute_identifier_hash(id_type, identifier, scope)
                ),
                case["hash"].as_str().expect("a hash"),
                "{id_type} {identifier}"
            );
        }
    }

    #[test]
    fn identity_reader_auto_discovers_limits_from_header() {
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 2,
            max_vocabulary: 8,
            max_ilk_aliases: 2,
        };
        let (name, mut writer) = identity_region_for_test("jat", limits);
        let ilk_id = [2u8; 16];
        let scope = IdentifierScope::Installation;
        writer
            .upsert_ilk_entry(test_ilk_entry(ilk_id, [0u8; 16]))
            .expect("the ILK");
        writer
            .replace_identifiers_for_ilk(
                ilk_id,
                &[test_identifier("whatsapp", "+549111111", scope, ilk_id)],
            )
            .expect("put the identifier");

        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open auto reader");
        assert_eq!(reader.limits(), limits);
        assert_eq!(
            reader.resolve_identifier("whatsapp", "+549111111", scope),
            Some(ilk_id)
        );
        assert_eq!(
            reader
                .identifiers_of(ilk_id)
                .expect("its identifiers")
                .len(),
            1
        );
        // An ILK the region does not hold has none.
        assert!(reader
            .identifiers_of([8u8; 16])
            .expect("nobody's")
            .is_empty());

        cleanup_shm(&name);
    }

    /// A region of another version is created again, empty: its tables are laid out otherwise, and
    /// a reader refuses it until then.
    #[test]
    fn an_identity_region_of_another_version_is_created_again() {
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 2,
            max_vocabulary: 2,
            max_ilk_aliases: 2,
        };
        let (name, mut writer) = identity_region_for_test("jsid-v-", limits);
        writer
            .upsert_ilk_entry(test_ilk_entry([4u8; 16], [3u8; 16]))
            .expect("the ILK");
        assert_eq!(identity_region_version(&name), Some(IDENTITY_VERSION));
        writer.header_mut().expect("identity header").version = IDENTITY_VERSION - 1;
        drop(writer);
        assert_eq!(identity_region_version(&name), Some(IDENTITY_VERSION - 1));
        assert!(IdentityRegionReader::open_read_only_auto(&name).is_err());

        let writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("reopen identity region");
        assert_eq!(identity_region_version(&name), Some(IDENTITY_VERSION));
        assert_eq!(
            writer
                .try_read_snapshot()
                .expect("snapshot")
                .header
                .ilk_count,
            0
        );
        assert!(IdentityRegionReader::open_read_only_auto(&name).is_ok());

        cleanup_shm(&name);
        assert_eq!(identity_region_version(&name), None);
    }

    #[test]
    fn identity_writer_with_lower_limits_creates_the_region_again() {
        let higher = IdentityRegionLimits {
            max_ilks: 8,
            max_tenants: 8,
            max_vocabulary: 4,
            max_ilk_aliases: 8,
        };
        let lower = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 2,
            max_vocabulary: 2,
            max_ilk_aliases: 4,
        };
        let tenant_id = [3u8; 16];
        let scope = IdentifierScope::Tenant(tenant_id);
        let mut tenant = empty_tenant_entry();
        tenant.tenant_id = tenant_id;
        tenant.flags = FLAG_ACTIVE;

        let (name, mut writer) = identity_region_for_test("jsid-l-", higher);
        writer
            .write_snapshot_entries(
                &[tenant],
                &[test_ilk_entry([4u8; 16], tenant_id)],
                &[],
                &[],
                &[],
                &[],
            )
            .expect("write with the higher limits");
        drop(writer);

        // SY.identity starts again with lower limits: the region is created again, empty.
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, lower)
                .expect("reopen identity region");
        assert_eq!(
            writer
                .try_read_snapshot()
                .expect("snapshot")
                .header
                .ilk_count,
            0
        );
        let ilk_id = [5u8; 16];
        writer
            .write_snapshot_entries(
                &[tenant],
                &[test_ilk_entry(ilk_id, tenant_id)],
                &[],
                &[test_identifier("whatsapp", "+549111111", scope, ilk_id)],
                &[],
                &[],
            )
            .expect("write with the lower limits");

        // A reader lays the sections out from the header, so it finds them where the writer did.
        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open auto reader");
        let snapshot = reader.try_read_snapshot().expect("reader snapshot");
        assert_eq!(snapshot.header.max_ilks, lower.max_ilks);
        assert_eq!(snapshot.header.max_tenants, lower.max_tenants);
        assert_eq!(snapshot.header.max_ichs, lower.max_ichs());
        assert_eq!(snapshot.header.identifier_slots, lower.identifier_slots());
        assert_eq!(snapshot.header.max_vocabulary, lower.max_vocabulary);
        assert_eq!(snapshot.header.max_ilk_aliases, lower.max_ilk_aliases);
        assert_eq!(snapshot.ilks.len(), 1);
        assert_eq!(snapshot.ilks[0].ilk_id, ilk_id);
        assert_eq!(
            reader.resolve_identifier("whatsapp", "+549111111", scope),
            Some(ilk_id)
        );

        cleanup_shm(&name);
    }

    /// A whole write sets the counts and the identifiers it brings, and leaves nothing of what the
    /// region held: no identifier, and no slot in use past its own. An identifier whose ILK it does
    /// not bring, or whose key an earlier one holds, is left out.
    #[test]
    fn identity_write_snapshot_entries_replaces_what_the_region_held() {
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 4,
            max_vocabulary: 4,
            max_ilk_aliases: 4,
        };
        let (name, mut writer) = identity_region_for_test("jsid-s-", limits);
        let tenant_id = [3u8; 16];
        let scope = IdentifierScope::Tenant(tenant_id);
        let seeded = [2u8; 16];
        writer
            .upsert_ilk_entry(test_ilk_entry(seeded, tenant_id))
            .expect("seed the ILK");
        writer
            .replace_identifiers_for_ilk(
                seeded,
                &[test_identifier(
                    "whatsapp",
                    "+549111111",
                    IdentifierScope::Installation,
                    seeded,
                )],
            )
            .expect("seed the identifier");

        let mut tenant = empty_tenant_entry();
        tenant.tenant_id = tenant_id;
        tenant.status = 1;
        tenant.flags = FLAG_ACTIVE;
        let mut other_tenant = tenant;
        other_tenant.tenant_id = [0x30u8; 16];
        let ana = [4u8; 16];
        let luis = [8u8; 16];
        let mut ich = empty_ich_entry();
        ich.ich_id = [5u8; 16];
        ich.ilk_id = ana;
        ich.flags = FLAG_ACTIVE;
        ich.added_at = 1;
        let mut other_ich = ich;
        other_ich.ich_id = [0x50u8; 16];
        let alias = IlkAliasEntry {
            old_ilk_id: [6u8; 16],
            canonical_ilk_id: ana,
            merged_at: 2,
            flags: FLAG_ACTIVE,
            _reserved: [0u8; 22],
        };
        let mut other_alias = alias;
        other_alias.old_ilk_id = [0x60u8; 16];

        let identifiers = [
            test_identifier("email", "ana@acme.example", scope, ana),
            test_identifier("email", "luis@acme.example", scope, luis),
            // The same key again, for another ILK: the first one holds it.
            test_identifier("email", "ANA@acme.example", scope, luis),
            // Its ILK is not in the write.
            test_identifier("email", "nobody@acme.example", scope, [0x77u8; 16]),
        ];
        writer
            .write_snapshot_entries(
                &[tenant, other_tenant],
                &[
                    test_ilk_entry(ana, tenant_id),
                    test_ilk_entry(luis, tenant_id),
                ],
                &[ich, other_ich],
                &identifiers,
                &[alias, other_alias],
                &[],
            )
            .expect("write snapshot entries");
        assert_eq!(
            writer.resolve_identifier("whatsapp", "+549111111", IdentifierScope::Installation),
            None
        );
        assert_eq!(
            writer.resolve_identifier("email", "ana@acme.example", scope),
            Some(ana)
        );
        assert_eq!(
            writer.resolve_identifier("email", "luis@acme.example", scope),
            Some(luis)
        );
        assert_eq!(
            writer.resolve_identifier("email", "nobody@acme.example", scope),
            None
        );
        assert_eq!(identifier_count(&writer), 2);
        assert_eq!(writer.identifiers_of(luis).expect("luis's").len(), 1);

        writer
            .write_snapshot_entries(
                &[tenant],
                &[test_ilk_entry(ana, tenant_id)],
                &[ich],
                &identifiers[..1],
                &[alias],
                &[],
            )
            .expect("write fewer entries");
        let snap = writer.read_snapshot().expect("snapshot");
        assert_eq!(snap.header.tenant_count, 1);
        assert_eq!(snap.header.ilk_count, 1);
        assert_eq!(snap.header.ich_count, 1);
        assert_eq!(snap.header.ilk_alias_count, 1);
        assert_eq!(snap.header.identifier_count, 1);
        assert_eq!(
            writer.resolve_identifier("email", "ana@acme.example", scope),
            Some(ana)
        );
        assert_eq!(
            writer.resolve_identifier("email", "luis@acme.example", scope),
            None
        );
        let (_, tenants, ilks, ichs, identifiers, aliases, _) =
            identity_header_and_entries_mut(&mut writer.mmap, &writer.layout).expect("the region");
        assert_eq!(used_slots(tenants, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(ilks, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(ichs, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(aliases, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(
            used_slots(identifiers, 0, |entry| entry.flags != 0).len(),
            1
        );

        // More identifiers than the region is meant to hold are refused.
        let too_many: Vec<IdentifierEntry> = (0..=limits.max_identifiers())
            .map(|number| test_identifier("email", &format!("{number}@acme.example"), scope, ana))
            .collect();
        assert!(matches!(
            writer.write_snapshot_entries(
                &[tenant],
                &[test_ilk_entry(ana, tenant_id)],
                &[],
                &too_many,
                &[],
                &[]
            ),
            Err(ShmError::ValueTooLong { .. })
        ));

        cleanup_shm(&name);
    }

    fn router_region_for_test(prefix: &str) -> (String, RouterRegionWriter) {
        let name = format!("/{prefix}-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let writer = RouterRegionWriter::open_or_create(
            &name,
            Uuid::new_v4(),
            "sandbox",
            "RT.test@sandbox",
            true,
        )
        .expect("open router region");
        (name, writer)
    }

    fn router_node_names(writer: &RouterRegionWriter) -> Vec<String> {
        let snapshot = writer.read_snapshot().expect("router snapshot");
        assert_eq!(snapshot.header.node_count as usize, snapshot.nodes.len());
        snapshot
            .nodes
            .iter()
            .map(|node| read_string(&node.name, node.name_len as usize))
            .collect()
    }

    #[test]
    fn router_snapshot_lists_the_nodes_past_a_hole() {
        let (name, mut writer) = router_region_for_test("jsr-hole");
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        writer
            .register_node(a, "IO.a@sandbox", 0, 1)
            .expect("register a");
        writer
            .register_node(b, "IO.b@sandbox", 0, 2)
            .expect("register b");
        writer
            .register_node(c, "IO.c@sandbox", 0, 3)
            .expect("register c");
        // a's slot, the first one, is now a hole before b and c.
        writer.unregister_node(a).expect("unregister a");

        assert_eq!(router_node_names(&writer), ["IO.b@sandbox", "IO.c@sandbox"]);

        cleanup_shm(&name);
    }

    #[test]
    fn a_node_registered_again_keeps_its_one_slot() {
        let (name, mut writer) = router_region_for_test("jsr-again");
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        writer
            .register_node(a, "IO.a@sandbox", 0, 1)
            .expect("register a");
        writer
            .register_node(b, "IO.b@sandbox", 0, 2)
            .expect("register b");
        writer.unregister_node(a).expect("unregister a");
        // b reconnects: the free slot a left comes before b's own.
        writer
            .register_node(b, "IO.b@sandbox", 0, 3)
            .expect("register b again");

        assert_eq!(router_node_names(&writer), ["IO.b@sandbox"]);
        // When b leaves, no copy of it stays behind.
        writer.unregister_node(b).expect("unregister b");
        assert!(router_node_names(&writer).is_empty());

        cleanup_shm(&name);
    }

    #[test]
    fn a_reopened_router_region_has_no_nodes_and_names_its_new_owner() {
        let (name, mut writer) = router_region_for_test("jsr-reopen");
        writer
            .register_node(Uuid::new_v4(), "IO.a@sandbox", 0, 1)
            .expect("register a");
        writer
            .register_node(Uuid::new_v4(), "IO.b@sandbox", 0, 2)
            .expect("register b");
        // The process that held the region before.
        {
            let header = writer.header_mut().expect("router header");
            header.owner_pid = 1;
            header.owner_start_time = 1;
        }
        let generation = writer
            .read_snapshot()
            .expect("router snapshot")
            .header
            .generation;
        drop(writer);

        let router_uuid = Uuid::new_v4();
        let mut reopened = RouterRegionWriter::open_or_create(
            &name,
            router_uuid,
            "sandbox",
            "RT.switch@sandbox",
            false,
        )
        .expect("reopen router region");

        let reader = RouterRegionReader::open_read_only(&name).expect("open router reader");
        let snapshot = reader.read_snapshot().expect("router snapshot");
        assert!(snapshot.nodes.is_empty());
        assert_eq!(snapshot.header.node_count, 0);
        assert_eq!(snapshot.header.router_uuid, router_uuid);
        assert_eq!(snapshot.header.router_name, "RT.switch@sandbox");
        assert!(!snapshot.header.is_gateway);
        assert_eq!(snapshot.header.generation, generation + 1);
        {
            let header = reopened.header_ref().expect("router header");
            assert_eq!(header.owner_pid, std::process::id());
            assert!(header.owner_start_time > 1);
        }
        // The old nodes' slots are empty, not only left out of the count.
        reopened
            .register_node(Uuid::new_v4(), "IO.c@sandbox", 0, 3)
            .expect("register c");
        assert_eq!(router_node_names(&reopened), ["IO.c@sandbox"]);

        cleanup_shm(&name);
    }

    #[test]
    fn router_writer_recovers_stale_odd_seq_on_reopen() {
        let name = format!("/jsr-r-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);

        let mut writer = RouterRegionWriter::open_or_create(
            &name,
            Uuid::new_v4(),
            "sandbox",
            "RT.test@sandbox",
            true,
        )
        .expect("open router region");
        writer
            .header_mut()
            .expect("router header")
            .seq
            .store(11, Ordering::Release);
        drop(writer);

        let reopened = RouterRegionWriter::open_or_create(
            &name,
            Uuid::new_v4(),
            "sandbox",
            "RT.test@sandbox",
            true,
        )
        .expect("reopen router region");
        // 11 is recovered to 12, then taking the region over is one write.
        assert_eq!(
            reopened
                .header_ref()
                .expect("router header")
                .seq
                .load(Ordering::Acquire),
            14
        );
        assert!(reopened.read_snapshot().is_some());

        cleanup_shm(&name);
    }

    #[test]
    fn config_writer_recovers_stale_odd_seq_on_reopen() {
        let name = format!("/jsc-r-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);

        let mut writer = ConfigRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox")
            .expect("open config region");
        writer
            .header_mut()
            .expect("config header")
            .seq
            .store(13, Ordering::Release);
        drop(writer);

        let reopened = ConfigRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox")
            .expect("reopen config region");
        assert_eq!(
            reopened
                .header_ref()
                .expect("config header")
                .seq
                .load(Ordering::Acquire),
            14
        );
        assert!(reopened.read_snapshot().is_some());

        cleanup_shm(&name);
    }

    #[test]
    fn lsa_writer_recovers_stale_odd_seq_on_reopen() {
        let name = format!("/jsl-r-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);

        let mut writer = LsaRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox")
            .expect("open lsa region");
        writer
            .header_mut()
            .expect("lsa header")
            .seq
            .store(21, Ordering::Release);
        drop(writer);

        let reopened = LsaRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox")
            .expect("reopen lsa region");
        assert_eq!(
            reopened
                .header_ref()
                .expect("lsa header")
                .seq
                .load(Ordering::Acquire),
            22
        );
        assert!(reopened.read_snapshot().is_some());

        cleanup_shm(&name);
    }

    #[test]
    fn identity_writer_recovers_stale_odd_seq_on_reopen() {
        let name = format!("/jsid-r-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 2,
            max_vocabulary: 2,
            max_ilk_aliases: 2,
        };

        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        writer
            .header_mut()
            .expect("identity header")
            .seq
            .store(31, Ordering::Release);
        drop(writer);

        let reopened =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("reopen identity region");
        assert_eq!(
            reopened.debug_state().expect("identity debug state").seq,
            32
        );
        assert!(reopened.read_snapshot().is_some());

        cleanup_shm(&name);
    }

    /// Another router's region is read only when the router's own user owns it and nobody else may
    /// write it (docs/control-path-hardening-v1.md §5).
    #[test]
    fn a_router_region_is_read_only_when_the_routers_user_alone_may_write_it() {
        let (name, _writer) = router_region_for_test("jsr-owner");
        // SAFETY: geteuid has no preconditions and cannot fail.
        let own_uid = unsafe { nix::libc::geteuid() };
        assert!(RouterRegionReader::open_read_only_owned_by(&name, own_uid).is_ok());
        let other = RouterRegionReader::open_read_only_owned_by(&name, own_uid.wrapping_add(1));
        assert!(
            matches!(other, Err(ShmError::Untrusted { uid, .. }) if uid == own_uid),
            "a region of another user is refused"
        );
        cleanup_shm(&name);

        for (uid, mode, trusted) in [
            (0, 0o600, true),
            (0, 0o644, true),
            (0, 0o400, true),
            (0, 0o620, false),
            (0, 0o602, false),
            (0, 0o666, false),
            (1000, 0o600, false),
        ] {
            assert_eq!(
                region_owner_trusted(uid, mode, 0),
                trusted,
                "owner {uid}, mode {mode:o}"
            );
        }
    }
}
