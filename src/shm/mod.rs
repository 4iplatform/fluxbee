use std::ffi::{CStr, CString};
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::sync::atomic::{self, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fluxbee_sdk::protocol::MemoryPackage;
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
/// IDENTITY_VERSION = 7: `IlkEntry` gained `works_for` and `work_role`, the person an ILK works
/// for and its role (docs/digital-executive-v1-stage-2.md §1.1), before its last 8 bytes, which
/// are `document_hash`, a person's document's hash prefix (§1.2), all zeros until release 2C writes
/// them. A reader refuses another version, so writer and readers change together.
pub const IDENTITY_VERSION: u32 = 7;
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
pub const ICH_CHANNEL_TYPE_MAX_LEN: usize = 32;
pub const ICH_ADDRESS_MAX_LEN: usize = 256;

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
pub const ICH_MAP_FLAG_OCCUPIED: u16 = 0x0001;
pub const ICH_MAP_FLAG_TOMBSTONE: u16 = 0x0002;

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
    pub ich_mapping_count: u32,
    pub vocabulary_count: u32,
    pub ilk_alias_count: u32,

    pub max_ilks: u32,
    pub max_tenants: u32,
    pub max_ichs: u32,
    pub max_ich_mappings: u32,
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
    pub ich_offset: u32,
    pub ich_count: u16,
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

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IchEntry {
    pub ich_id: [u8; 16],
    pub ilk_id: [u8; 16],
    pub tenant_id: [u8; 16],
    pub channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    pub address: [u8; ICH_ADDRESS_MAX_LEN],
    pub flags: u16,
    pub owner_l2_name: [u8; 128],
    pub is_primary: u8,
    pub enabled: u8,
    pub _pad0: [u8; 5],
    pub added_at: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IchMappingEntry {
    pub hash: u64,
    pub channel_type: [u8; ICH_CHANNEL_TYPE_MAX_LEN],
    pub address: [u8; ICH_ADDRESS_MAX_LEN],
    pub ich_id: [u8; 16],
    pub ilk_id: [u8; 16],
    pub tenant_id: [u8; 16],
    pub flags: u16,
    pub _reserved: [u8; 38],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct IlkAliasEntry {
    pub old_ilk_id: [u8; 16],
    pub canonical_ilk_id: [u8; 16],
    pub expires_at: u64,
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
    assert!(std::mem::size_of::<IchEntry>() == 488);
    assert!(std::mem::size_of::<IchMappingEntry>() == 384);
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
    pub fn max_ichs(self) -> u32 {
        self.max_ilks.saturating_mul(4)
    }

    pub fn max_ich_mappings(self) -> u32 {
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
    pub ichs: Vec<IchEntry>,
    pub ich_mappings: Vec<IchMappingEntry>,
    pub ilk_aliases: Vec<IlkAliasEntry>,
    pub vocabulary: Vec<VocabularyEntry>,
}

#[derive(Debug, Clone, Copy)]
pub struct IdentityHeaderSnapshot {
    pub tenant_count: u32,
    pub ilk_count: u32,
    pub ich_count: u32,
    pub ich_mapping_count: u32,
    pub vocabulary_count: u32,
    pub ilk_alias_count: u32,
    pub max_ilks: u32,
    pub max_tenants: u32,
    pub max_ichs: u32,
    pub max_ich_mappings: u32,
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
    pub ich_mapping_count: u32,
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
        Ok(Self { mmap, layout })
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
        let (header, tenants, ilks, ichs, mappings, aliases, vocabulary) =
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
        for entry in mappings.iter_mut() {
            *entry = empty_ich_mapping_entry();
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
        header.ich_mapping_count = 0;
        header.vocabulary_count = 0;
        header.ilk_alias_count = 0;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    /// Writes the region whole, its lookup mappings (`ich_mapping_entry`) included, in one write: a
    /// reader finds it as it was or as it is now, never half written. Only the slots in use are
    /// cleared, and they are found before the write: clearing every slot of a region sized for its
    /// limits kept the readers out for 16 ms, and for 0.2 s after a start, past the 5 ms they wait
    /// (FINDINGS A-467).
    pub fn write_snapshot_entries(
        &mut self,
        tenants_src: &[TenantEntry],
        ilks_src: &[IlkEntry],
        ichs_src: &[IchEntry],
        mappings_src: &[IchMappingEntry],
        aliases_src: &[IlkAliasEntry],
        vocabulary_src: &[VocabularyEntry],
    ) -> Result<(), ShmError> {
        let max_tenants = self.layout.limits.max_tenants as usize;
        let max_ilks = self.layout.limits.max_ilks as usize;
        let max_ichs = self.layout.limits.max_ichs() as usize;
        let max_ich_mappings = self.layout.limits.max_ich_mappings() as usize;
        let max_ilk_aliases = self.layout.limits.max_ilk_aliases as usize;
        let max_vocabulary = self.layout.limits.max_vocabulary as usize;

        if tenants_src.len() > max_tenants {
            return Err(ShmError::ValueTooLong {
                len: tenants_src.len(),
                max: max_tenants,
            });
        }
        if ilks_src.len() > max_ilks {
            return Err(ShmError::ValueTooLong {
                len: ilks_src.len(),
                max: max_ilks,
            });
        }
        if ichs_src.len() > max_ichs {
            return Err(ShmError::ValueTooLong {
                len: ichs_src.len(),
                max: max_ichs,
            });
        }
        if mappings_src.len() > max_ich_mappings {
            return Err(ShmError::ValueTooLong {
                len: mappings_src.len(),
                max: max_ich_mappings,
            });
        }
        if aliases_src.len() > max_ilk_aliases {
            return Err(ShmError::ValueTooLong {
                len: aliases_src.len(),
                max: max_ilk_aliases,
            });
        }
        if vocabulary_src.len() > max_vocabulary {
            return Err(ShmError::ValueTooLong {
                len: vocabulary_src.len(),
                max: max_vocabulary,
            });
        }

        let (header, tenants, ilks, ichs, mappings, aliases, vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;

        let old_tenants = used_slots(tenants, tenants_src.len(), |entry| entry.flags != 0);
        let old_ilks = used_slots(ilks, ilks_src.len(), |entry| entry.flags != 0);
        let old_ichs = used_slots(ichs, ichs_src.len(), |entry| entry.flags != 0);
        let old_mappings = used_slots(mappings, 0, |entry| entry.flags != 0);
        let old_aliases = used_slots(aliases, aliases_src.len(), |entry| entry.flags != 0);
        let old_vocabulary = used_slots(vocabulary, vocabulary_src.len(), |entry| entry.flags != 0);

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
        for slot in old_mappings {
            mappings[slot] = empty_ich_mapping_entry();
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
        for entry in mappings_src {
            // Each in the first free slot from its hash's, where a lookup probes for it.
            let start = entry.hash as usize % max_ich_mappings;
            let free = (start..max_ich_mappings)
                .chain(0..start)
                .find(|slot| mappings[*slot].flags == 0);
            if let Some(slot) = free {
                mappings[slot] = *entry;
            }
        }

        header.tenant_count = tenants_src.len() as u32;
        header.ilk_count = ilks_src.len() as u32;
        header.ich_count = ichs_src.len() as u32;
        header.ich_mapping_count = mappings_src.len() as u32;
        header.ilk_alias_count = aliases_src.len() as u32;
        header.vocabulary_count = vocabulary_src.len() as u32;
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn upsert_ich_mapping(
        &mut self,
        channel_type: &str,
        address: &str,
        ich_id: [u8; 16],
        ilk_id: [u8; 16],
        tenant_id: [u8; 16],
    ) -> Result<(), ShmError> {
        check_ich_key(channel_type, address)?;
        let (header, _tenants, _ilks, _ichs, mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let hash = compute_ich_hash(channel_type, address, tenant_id);
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let result = upsert_ich_mapping_entry(
            mappings,
            hash,
            channel_type,
            address,
            ich_id,
            ilk_id,
            tenant_id,
        );
        if let Ok(inserted) = result {
            if inserted {
                header.ich_mapping_count = header.ich_mapping_count.saturating_add(1);
            }
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        result.map(|_| ())
    }

    pub fn upsert_tenant_entry(&mut self, entry: TenantEntry) -> Result<(), ShmError> {
        let (header, tenants, _ilks, _ichs, _mappings, _aliases, _vocabulary) =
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

    pub fn upsert_ilk_entry(&mut self, entry: IlkEntry) -> Result<(), ShmError> {
        let (header, _tenants, ilks, _ichs, _mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        let max = self.layout.limits.max_ilks as usize;
        if used > max {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        if let Some(idx) = find_ilk_entry_index(&ilks[..used], entry.ilk_id) {
            let created_at = ilks[idx].created_at;
            ilks[idx] = entry;
            ilks[idx].created_at = created_at;
        } else if used < max {
            ilks[used] = entry;
            header.ilk_count = header.ilk_count.saturating_add(1);
        } else {
            return Err(ShmError::SlotFull);
        }
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn remove_ilk_entry(&mut self, ilk_id: [u8; 16]) -> Result<bool, ShmError> {
        let (header, _tenants, ilks, _ichs, _mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used = header.ilk_count as usize;
        if used > self.layout.limits.max_ilks as usize {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let removed = remove_compact_ilk_entry(header, ilks, ilk_id);
        if removed {
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(removed)
    }

    pub fn replace_ich_entries_for_ilk(
        &mut self,
        ilk_id: [u8; 16],
        entries: &[IchEntry],
    ) -> Result<(), ShmError> {
        let (header, _tenants, ilks, ichs, _mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let max_ichs = self.layout.limits.max_ichs() as usize;
        let mut used = header.ich_count as usize;
        if used > max_ichs {
            return Err(ShmError::InvalidHeader);
        }
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let mut idx = 0usize;
        while idx < used {
            if ichs[idx].flags & FLAG_ACTIVE != 0 && ichs[idx].ilk_id == ilk_id {
                used -= 1;
                if idx != used {
                    ichs[idx] = ichs[used];
                }
                ichs[used] = empty_ich_entry();
                continue;
            }
            idx += 1;
        }
        if used + entries.len() > max_ichs {
            return Err(ShmError::SlotFull);
        }
        for (offset, entry) in entries.iter().enumerate() {
            ichs[used + offset] = *entry;
        }
        used += entries.len();
        header.ich_count = used as u32;
        reindex_ilk_channel_layout(&mut ilks[..header.ilk_count as usize], &ichs[..used]);
        header.updated_at = now_epoch_ms();
        header.heartbeat = header.updated_at;
        Ok(())
    }

    pub fn provision_temporary_ilk(
        &mut self,
        mut ilk: IlkEntry,
        ich_entries: &[IchEntry],
    ) -> Result<(), ShmError> {
        let (header, _tenants, ilks, ichs, mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let used_ilks = header.ilk_count as usize;
        let used_ichs = header.ich_count as usize;
        let max_ilks = self.layout.limits.max_ilks as usize;
        let max_ichs = self.layout.limits.max_ichs() as usize;
        if used_ilks > max_ilks || used_ichs > max_ichs {
            return Err(ShmError::InvalidHeader);
        }
        if used_ilks >= max_ilks || used_ichs + ich_entries.len() > max_ichs {
            return Err(ShmError::SlotFull);
        }
        if find_ilk_entry_index(&ilks[..used_ilks], ilk.ilk_id).is_some() {
            return Err(ShmError::InvalidHeader);
        }

        let ilk_uuid = Uuid::from_bytes(ilk.ilk_id);
        let seq_before = header.seq.load(Ordering::Acquire);
        let write_started = Instant::now();
        let (seq_after_begin, mapping_result) = {
            let _write_guard = SeqlockWriteGuard::new(&header.seq);
            let seq_after_begin = header.seq.load(Ordering::Acquire);
            let ich_offset = used_ichs as u32;
            for (offset, entry) in ich_entries.iter().enumerate() {
                ichs[used_ichs + offset] = *entry;
            }
            header.ich_count = header.ich_count.saturating_add(ich_entries.len() as u32);

            ilk.ich_offset = ich_offset;
            ilk.ich_count = ich_entries.len().min(u16::MAX as usize) as u16;
            ilks[used_ilks] = ilk;
            header.ilk_count = header.ilk_count.saturating_add(1);

            let mapping_result = (|| -> Result<(), ShmError> {
                for entry in ich_entries {
                    let channel_type = fixed_str(&entry.channel_type);
                    let address = fixed_str(&entry.address);
                    if channel_type.is_empty() || address.is_empty() {
                        continue;
                    }
                    // Keyed by the channel's scope, which the channel entry carries; the ILK
                    // entry carries the tenant it is charged to (docs/ilk-tenant-model-v1.md).
                    let inserted = upsert_ich_mapping_entry(
                        mappings,
                        compute_ich_hash(&channel_type, &address, entry.tenant_id),
                        &channel_type,
                        &address,
                        entry.ich_id,
                        entry.ilk_id,
                        entry.tenant_id,
                    )?;
                    if inserted {
                        header.ich_mapping_count = header.ich_mapping_count.saturating_add(1);
                    }
                }
                Ok(())
            })();

            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
            (seq_after_begin, mapping_result)
        };
        let seq_after_end = header.seq.load(Ordering::Acquire);
        tracing::info!(
            ilk_id = %ilk_uuid,
            seq_before,
            seq_after_begin,
            seq_after_end,
            used_ilks,
            used_ichs,
            new_ilk_count = header.ilk_count,
            new_ich_count = header.ich_count,
            new_mapping_count = header.ich_mapping_count,
            elapsed_us = write_started.elapsed().as_micros() as u64,
            "identity shm provision_temporary_ilk completed"
        );
        if let Err(err) = mapping_result {
            tracing::warn!(
                ilk_id = %ilk_uuid,
                ich_count = ich_entries.len(),
                seq_after_end,
                elapsed_us = write_started.elapsed().as_micros() as u64,
                error = %err,
                "identity shm provision mapping update failed"
            );
            return Err(err);
        }
        Ok(())
    }

    /// Takes an ILK's lookups out of the mapping table. Its slots are found before the write, and each
    /// is left as a removed one, not as a free one: a lookup stops at a free slot, and would miss an
    /// entry placed past it (FINDINGS A-467).
    pub fn clear_ich_mappings_for_ilk(&mut self, ilk_id: [u8; 16]) -> Result<u32, ShmError> {
        let (header, _tenants, _ilks, _ichs, mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let slots = used_slots(mappings, 0, |entry| {
            entry.flags & ICH_MAP_FLAG_OCCUPIED != 0 && entry.ilk_id == ilk_id
        });
        let removed = slots.len() as u32;
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        for slot in slots {
            mappings[slot] = empty_ich_mapping_entry();
            mappings[slot].flags = ICH_MAP_FLAG_TOMBSTONE;
        }
        if removed > 0 {
            header.ich_mapping_count = header.ich_mapping_count.saturating_sub(removed);
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(removed)
    }

    pub fn upsert_ilk_alias_entry(&mut self, entry: IlkAliasEntry) -> Result<(), ShmError> {
        let (header, _tenants, _ilks, _ichs, _mappings, aliases, _vocabulary) =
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
        let (header, _tenants, _ilks, _ichs, _mappings, aliases, _vocabulary) =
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

    pub fn remove_ich_mapping(
        &mut self,
        channel_type: &str,
        address: &str,
        tenant_id: [u8; 16],
    ) -> Result<bool, ShmError> {
        let (header, _tenants, _ilks, _ichs, mappings, _aliases, _vocabulary) =
            identity_header_and_entries_mut(&mut self.mmap, &self.layout)
                .ok_or(ShmError::InvalidHeader)?;
        let hash = compute_ich_hash(channel_type, address, tenant_id);
        let _write_guard = SeqlockWriteGuard::new(&header.seq);
        let removed = remove_ich_mapping_entry(mappings, hash, channel_type, address, tenant_id);
        if removed {
            header.ich_mapping_count = header.ich_mapping_count.saturating_sub(1);
            header.updated_at = now_epoch_ms();
            header.heartbeat = header.updated_at;
        }
        Ok(removed)
    }

    pub fn resolve_ich_mapping(
        &self,
        channel_type: &str,
        address: &str,
        tenant_id: [u8; 16],
    ) -> Option<([u8; 16], [u8; 16])> {
        let header = self.header_ref()?;
        resolve_ich_mapping_from_region(
            header,
            self.mmap.as_ref(),
            &self.layout,
            channel_type,
            address,
            tenant_id,
        )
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

    pub fn resolve_ich_mapping(
        &self,
        channel_type: &str,
        address: &str,
        tenant_id: [u8; 16],
    ) -> Option<([u8; 16], [u8; 16])> {
        let header = self.header_ref()?;
        resolve_ich_mapping_from_region(
            header,
            self.mmap.as_ref(),
            &self.layout,
            channel_type,
            address,
            tenant_id,
        )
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

pub fn compute_ich_hash(channel_type: &str, address: &str, tenant_id: [u8; 16]) -> u64 {
    // FNV-1a 64-bit, deterministic across processes/hives.
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    for b in channel_type.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    // Delimiter to avoid ambiguous concatenations.
    hash ^= 0xff;
    hash = hash.wrapping_mul(FNV_PRIME);
    for b in address.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    // Second delimiter + tenant_id bytes.
    hash ^= 0xfe;
    hash = hash.wrapping_mul(FNV_PRIME);
    for b in tenant_id {
        hash ^= b as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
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

/// Whether `mmap` is an identity region whose header records `limits`, the ones its sections
/// were laid out with.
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
        && header.max_ich_mappings == limits.max_ich_mappings();
    consistent.then_some(limits)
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
        header.ich_mapping_count = 0;
        header.vocabulary_count = 0;
        header.ilk_alias_count = 0;

        header.max_ilks = limits.max_ilks;
        header.max_tenants = limits.max_tenants;
        header.max_ichs = limits.max_ichs();
        header.max_ich_mappings = limits.max_ich_mappings();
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
                ich_mapping_count = header.ich_mapping_count,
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
        let ich_mapping_count = header.ich_mapping_count as usize;
        let vocabulary_count = header.vocabulary_count as usize;
        let ilk_alias_count = header.ilk_alias_count as usize;

        let max_tenants = layout.limits.max_tenants as usize;
        let max_ilks = layout.limits.max_ilks as usize;
        let max_ichs = layout.limits.max_ichs() as usize;
        let max_ich_mappings = layout.limits.max_ich_mappings() as usize;
        let max_vocabulary = layout.limits.max_vocabulary as usize;
        let max_ilk_aliases = layout.limits.max_ilk_aliases as usize;

        if tenant_count > max_tenants
            || ilk_count > max_ilks
            || ich_count > max_ichs
            || ich_mapping_count > max_ich_mappings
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
        let ich_mappings =
            read_slice::<IchMappingEntry>(mmap, layout.ich_mapping_offset, max_ich_mappings)
                .ok_or(ShmError::InvalidHeader)?;
        let ilk_aliases =
            read_slice::<IlkAliasEntry>(mmap, layout.ilk_alias_offset, max_ilk_aliases)
                .ok_or(ShmError::InvalidHeader)?;
        let vocabulary =
            read_slice::<VocabularyEntry>(mmap, layout.vocabulary_offset, max_vocabulary)
                .ok_or(ShmError::InvalidHeader)?;

        let mut tenant_snapshot = Vec::with_capacity(tenant_count);
        for entry in tenants.iter().take(tenant_count) {
            tenant_snapshot.push(*entry);
        }
        let mut ilk_snapshot = Vec::with_capacity(ilk_count);
        for entry in ilks.iter().take(ilk_count) {
            ilk_snapshot.push(*entry);
        }
        let mut ich_snapshot = Vec::with_capacity(ich_count);
        for entry in ichs.iter().take(ich_count) {
            ich_snapshot.push(*entry);
        }
        let mut mapping_snapshot = Vec::with_capacity(ich_mapping_count);
        for entry in ich_mappings.iter().take(ich_mapping_count) {
            mapping_snapshot.push(*entry);
        }
        let mut alias_snapshot = Vec::with_capacity(ilk_alias_count);
        for entry in ilk_aliases.iter().take(ilk_alias_count) {
            alias_snapshot.push(*entry);
        }
        let mut vocabulary_snapshot = Vec::with_capacity(vocabulary_count);
        for entry in vocabulary.iter().take(vocabulary_count) {
            vocabulary_snapshot.push(*entry);
        }

        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return Ok(IdentitySnapshot {
                header: IdentityHeaderSnapshot {
                    tenant_count: header.tenant_count,
                    ilk_count: header.ilk_count,
                    ich_count: header.ich_count,
                    ich_mapping_count: header.ich_mapping_count,
                    vocabulary_count: header.vocabulary_count,
                    ilk_alias_count: header.ilk_alias_count,
                    max_ilks: header.max_ilks,
                    max_tenants: header.max_tenants,
                    max_ichs: header.max_ichs,
                    max_ich_mappings: header.max_ich_mappings,
                    max_vocabulary: header.max_vocabulary,
                    max_ilk_aliases: header.max_ilk_aliases,
                    heartbeat: header.heartbeat,
                    updated_at: header.updated_at,
                },
                tenants: tenant_snapshot,
                ilks: ilk_snapshot,
                ichs: ich_snapshot,
                ich_mappings: mapping_snapshot,
                ilk_aliases: alias_snapshot,
                vocabulary: vocabulary_snapshot,
            });
        }
        seq_retry_count = seq_retry_count.saturating_add(1);
        last_seq = s2;
    }
}

fn resolve_ich_mapping_from_region(
    header: &IdentityHeader,
    mmap: &[u8],
    layout: &IdentityRegionLayout,
    channel_type: &str,
    address: &str,
    tenant_id: [u8; 16],
) -> Option<([u8; 16], [u8; 16])> {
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
        let mappings = read_slice::<IchMappingEntry>(
            mmap,
            layout.ich_mapping_offset,
            layout.limits.max_ich_mappings() as usize,
        )?;
        let resolved = resolve_ich_mapping_from_entries(mappings, channel_type, address, tenant_id);
        atomic::fence(Ordering::Acquire);
        let s2 = header.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return resolved;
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
    &'a mut [IchMappingEntry],
    &'a mut [IlkAliasEntry],
    &'a mut [VocabularyEntry],
)> {
    let header_offset = layout.header_offset;
    let tenants_offset = layout.tenant_offset;
    let ilks_offset = layout.ilk_offset;
    let ichs_offset = layout.ich_offset;
    let mappings_offset = layout.ich_mapping_offset;
    let aliases_offset = layout.ilk_alias_offset;
    let vocabulary_offset = layout.vocabulary_offset;

    let max_tenants = layout.limits.max_tenants as usize;
    let max_ilks = layout.limits.max_ilks as usize;
    let max_ichs = layout.limits.max_ichs() as usize;
    let max_ich_mappings = layout.limits.max_ich_mappings() as usize;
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
        let mappings_ptr = base.add(mappings_offset) as *mut IchMappingEntry;
        let aliases_ptr = base.add(aliases_offset) as *mut IlkAliasEntry;
        let vocabulary_ptr = base.add(vocabulary_offset) as *mut VocabularyEntry;
        Some((
            &mut *header_ptr,
            std::slice::from_raw_parts_mut(tenants_ptr, max_tenants),
            std::slice::from_raw_parts_mut(ilks_ptr, max_ilks),
            std::slice::from_raw_parts_mut(ichs_ptr, max_ichs),
            std::slice::from_raw_parts_mut(mappings_ptr, max_ich_mappings),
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

fn reindex_ilk_channel_layout(ilks: &mut [IlkEntry], ichs: &[IchEntry]) {
    let mut per_ilk: std::collections::HashMap<[u8; 16], (u32, u16)> =
        std::collections::HashMap::new();
    for (idx, entry) in ichs.iter().enumerate() {
        if entry.flags & FLAG_ACTIVE == 0 {
            continue;
        }
        per_ilk
            .entry(entry.ilk_id)
            .and_modify(|(_, count)| *count = count.saturating_add(1))
            .or_insert((idx as u32, 1));
    }
    for ilk in ilks.iter_mut() {
        if ilk.flags & FLAG_ACTIVE == 0 {
            continue;
        }
        let (offset, count) = per_ilk.get(&ilk.ilk_id).copied().unwrap_or((0, 0));
        ilk.ich_offset = offset;
        ilk.ich_count = count;
    }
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

/// Refuses a channel whose type or address does not fit the mapping table's fields.
fn check_ich_key(channel_type: &str, address: &str) -> Result<(), ShmError> {
    for (value, max) in [
        (channel_type, ICH_CHANNEL_TYPE_MAX_LEN),
        (address, ICH_ADDRESS_MAX_LEN),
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

/// One entry of the mapping table, for `IdentityRegionWriter::write_snapshot_entries`: the lookup of
/// a channel by its type, its address and its scope (`tenant_id`).
pub fn ich_mapping_entry(
    channel_type: &str,
    address: &str,
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    tenant_id: [u8; 16],
) -> Result<IchMappingEntry, ShmError> {
    check_ich_key(channel_type, address)?;
    let mut entry = empty_ich_mapping_entry();
    write_ich_mapping_entry(
        &mut entry,
        compute_ich_hash(channel_type, address, tenant_id),
        channel_type,
        address,
        ich_id,
        ilk_id,
        tenant_id,
    );
    Ok(entry)
}

fn upsert_ich_mapping_entry(
    mappings: &mut [IchMappingEntry],
    hash: u64,
    channel_type: &str,
    address: &str,
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    tenant_id: [u8; 16],
) -> Result<bool, ShmError> {
    let table_len = mappings.len();
    if table_len == 0 {
        return Err(ShmError::SlotFull);
    }
    let start = (hash as usize) % table_len;
    let mut first_tombstone: Option<usize> = None;

    for probe in 0..table_len {
        let idx = (start + probe) % table_len;
        let flags = mappings[idx].flags;

        if flags == 0 {
            let target = first_tombstone.unwrap_or(idx);
            write_ich_mapping_entry(
                &mut mappings[target],
                hash,
                channel_type,
                address,
                ich_id,
                ilk_id,
                tenant_id,
            );
            return Ok(true);
        }
        if flags & ICH_MAP_FLAG_TOMBSTONE != 0 {
            if first_tombstone.is_none() {
                first_tombstone = Some(idx);
            }
            continue;
        }
        if flags & ICH_MAP_FLAG_OCCUPIED != 0
            && mappings[idx].hash == hash
            && mappings[idx].tenant_id == tenant_id
            && fixed_str_matches(&mappings[idx].channel_type, channel_type)
            && fixed_str_matches(&mappings[idx].address, address)
        {
            write_ich_mapping_entry(
                &mut mappings[idx],
                hash,
                channel_type,
                address,
                ich_id,
                ilk_id,
                tenant_id,
            );
            return Ok(false);
        }
    }

    if let Some(target) = first_tombstone {
        write_ich_mapping_entry(
            &mut mappings[target],
            hash,
            channel_type,
            address,
            ich_id,
            ilk_id,
            tenant_id,
        );
        return Ok(true);
    }

    Err(ShmError::SlotFull)
}

fn remove_ich_mapping_entry(
    mappings: &mut [IchMappingEntry],
    hash: u64,
    channel_type: &str,
    address: &str,
    tenant_id: [u8; 16],
) -> bool {
    let table_len = mappings.len();
    if table_len == 0 {
        return false;
    }
    let start = (hash as usize) % table_len;

    for probe in 0..table_len {
        let idx = (start + probe) % table_len;
        let flags = mappings[idx].flags;
        if flags == 0 {
            return false;
        }
        if flags & ICH_MAP_FLAG_TOMBSTONE != 0 {
            continue;
        }
        if flags & ICH_MAP_FLAG_OCCUPIED != 0
            && mappings[idx].hash == hash
            && fixed_str_matches(&mappings[idx].channel_type, channel_type)
            && fixed_str_matches(&mappings[idx].address, address)
            && mappings[idx].tenant_id == tenant_id
        {
            mappings[idx] = empty_ich_mapping_entry();
            mappings[idx].hash = hash;
            mappings[idx].flags = ICH_MAP_FLAG_TOMBSTONE;
            return true;
        }
    }

    false
}

fn resolve_ich_mapping_from_entries(
    mappings: &[IchMappingEntry],
    channel_type: &str,
    address: &str,
    tenant_id: [u8; 16],
) -> Option<([u8; 16], [u8; 16])> {
    let table_len = mappings.len();
    if table_len == 0 {
        return None;
    }
    let hash = compute_ich_hash(channel_type, address, tenant_id);
    let start = (hash as usize) % table_len;

    for probe in 0..table_len {
        let idx = (start + probe) % table_len;
        let entry = &mappings[idx];
        let flags = entry.flags;
        if flags == 0 {
            return None;
        }
        if flags & ICH_MAP_FLAG_TOMBSTONE != 0 {
            continue;
        }
        if flags & ICH_MAP_FLAG_OCCUPIED != 0
            && entry.hash == hash
            && fixed_str_matches(&entry.channel_type, channel_type)
            && fixed_str_matches(&entry.address, address)
            && entry.tenant_id == tenant_id
        {
            return Some((entry.ich_id, entry.ilk_id));
        }
    }

    None
}

fn write_ich_mapping_entry(
    entry: &mut IchMappingEntry,
    hash: u64,
    channel_type: &str,
    address: &str,
    ich_id: [u8; 16],
    ilk_id: [u8; 16],
    tenant_id: [u8; 16],
) {
    *entry = empty_ich_mapping_entry();
    entry.hash = hash;
    copy_bytes_with_len(&mut entry.channel_type, channel_type);
    copy_bytes_with_len(&mut entry.address, address);
    entry.ich_id = ich_id;
    entry.ilk_id = ilk_id;
    entry.tenant_id = tenant_id;
    entry.flags = ICH_MAP_FLAG_OCCUPIED;
}

fn fixed_str_matches(buf: &[u8], value: &str) -> bool {
    let used = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    &buf[..used] == value.as_bytes()
}

fn fixed_str(buf: &[u8]) -> String {
    let used = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..used]).trim().to_string()
}

fn identity_debug_state_from_header(header: &IdentityHeader) -> IdentityHeaderDebugState {
    IdentityHeaderDebugState {
        seq: header.seq.load(Ordering::Acquire),
        tenant_count: header.tenant_count,
        ilk_count: header.ilk_count,
        ich_count: header.ich_count,
        ich_mapping_count: header.ich_mapping_count,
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

fn empty_ilk_entry() -> IlkEntry {
    IlkEntry {
        ilk_id: [0u8; 16],
        ilk_type: 0,
        registration_status: 0,
        flags: 0,
        tenant_id: [0u8; 16],
        display_name: [0u8; 128],
        handler_node: [0u8; 128],
        ich_offset: 0,
        ich_count: 0,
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
        tenant_id: [0u8; 16],
        channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
        address: [0u8; ICH_ADDRESS_MAX_LEN],
        flags: 0,
        owner_l2_name: [0u8; 128],
        is_primary: 0,
        enabled: 0,
        _pad0: [0u8; 5],
        added_at: 0,
    }
}

fn empty_ich_mapping_entry() -> IchMappingEntry {
    IchMappingEntry {
        hash: 0,
        channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
        address: [0u8; ICH_ADDRESS_MAX_LEN],
        ich_id: [0u8; 16],
        ilk_id: [0u8; 16],
        tenant_id: [0u8; 16],
        flags: 0,
        _reserved: [0u8; 38],
    }
}

fn empty_ilk_alias_entry() -> IlkAliasEntry {
    IlkAliasEntry {
        old_ilk_id: [0u8; 16],
        canonical_ilk_id: [0u8; 16],
        expires_at: 0,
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

    #[test]
    fn identity_ich_mapping_upsert_update_remove() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsid-u-{}", &id[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");

        let channel = "whatsapp";
        let address = "+5491111111111";
        let ich_a = [1u8; 16];
        let ilk_a = [2u8; 16];
        let ich_b = [3u8; 16];
        let ilk_b = [4u8; 16];

        let tenant = [0u8; 16];
        writer
            .upsert_ich_mapping(channel, address, ich_a, ilk_a, tenant)
            .expect("insert mapping");
        let snap = writer.read_snapshot().expect("snapshot");
        assert_eq!(snap.header.ich_mapping_count, 1);
        assert_eq!(
            writer.resolve_ich_mapping(channel, address, tenant),
            Some((ich_a, ilk_a))
        );

        writer
            .upsert_ich_mapping(channel, address, ich_b, ilk_b, tenant)
            .expect("update mapping");
        let snap = writer.read_snapshot().expect("snapshot");
        assert_eq!(snap.header.ich_mapping_count, 1);
        assert_eq!(
            writer.resolve_ich_mapping(channel, address, tenant),
            Some((ich_b, ilk_b))
        );

        assert!(writer
            .remove_ich_mapping(channel, address, tenant)
            .expect("remove mapping"));
        let snap = writer.read_snapshot().expect("snapshot");
        assert_eq!(snap.header.ich_mapping_count, 0);
        assert_eq!(writer.resolve_ich_mapping(channel, address, tenant), None);
        assert!(!writer
            .remove_ich_mapping(channel, address, tenant)
            .expect("remove missing mapping"));

        cleanup_shm(&name);
    }

    #[test]
    fn identity_ich_mapping_reuses_tombstone_slot() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsid-t-{}", &id[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let table_len = limits.max_ich_mappings() as usize;
        let channel = "whatsapp";
        let first = "slot-a";
        let tenant = [0u8; 16];
        let bucket = (compute_ich_hash(channel, first, tenant) as usize) % table_len;

        let mut colliders = vec![first.to_string()];
        for i in 0..100_000u32 {
            let candidate = format!("slot-{i}");
            if (compute_ich_hash(channel, &candidate, tenant) as usize) % table_len == bucket {
                colliders.push(candidate);
                if colliders.len() > table_len {
                    break;
                }
            }
        }
        assert!(
            colliders.len() > table_len,
            "need enough colliders for test"
        );

        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");

        for (idx, address) in colliders.iter().take(table_len).enumerate() {
            writer
                .upsert_ich_mapping(
                    channel,
                    address,
                    [idx as u8; 16],
                    [200u8 + idx as u8; 16],
                    tenant,
                )
                .expect("fill table");
        }
        assert_eq!(
            writer
                .read_snapshot()
                .expect("snapshot")
                .header
                .ich_mapping_count as usize,
            table_len
        );

        let overflow = writer.upsert_ich_mapping(
            channel,
            &colliders[table_len],
            [250u8; 16],
            [251u8; 16],
            tenant,
        );
        assert!(matches!(overflow, Err(ShmError::SlotFull)));

        assert!(writer
            .remove_ich_mapping(channel, first, tenant)
            .expect("remove A"));
        writer
            .upsert_ich_mapping(
                channel,
                &colliders[table_len],
                [12u8; 16],
                [13u8; 16],
                tenant,
            )
            .expect("insert B");
        assert_eq!(
            writer
                .read_snapshot()
                .expect("snapshot")
                .header
                .ich_mapping_count as usize,
            table_len
        );
        assert_eq!(
            writer.resolve_ich_mapping(channel, &colliders[table_len], tenant),
            Some(([12u8; 16], [13u8; 16]))
        );

        cleanup_shm(&name);
    }

    #[test]
    fn identity_incremental_ilk_channel_and_alias_updates() {
        let id = Uuid::new_v4().simple().to_string();
        let name = format!("/jsid-i-{}", &id[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 2,
            max_vocabulary: 1,
            max_ilk_aliases: 4,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");

        let tenant_id = [9u8; 16];
        let ilk_id = [7u8; 16];
        let alias_old = [6u8; 16];
        let ich_id = [5u8; 16];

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

        let mut skill_hashes = [[0u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS];
        skill_hashes[0] = [8u8; 32];
        let mut handbook_hashes = [[0u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS];
        handbook_hashes[0] = [9u8; 32];
        let ilk = IlkEntry {
            ilk_id,
            ilk_type: 0,
            registration_status: 0,
            flags: FLAG_ACTIVE,
            tenant_id,
            display_name: [0u8; 128],
            handler_node: [0u8; 128],
            ich_offset: 0,
            ich_count: 0,
            _pad0: [0u8; 2],
            role_hash: [7u8; 32],
            skill_hashes,
            skill_count: 1,
            handbook_count: 1,
            handbook_hashes,
            created_at: 1,
            updated_at: 1,
            personality_hash: [0u8; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0u8; 8],
        };
        writer.upsert_ilk_entry(ilk).expect("ilk upsert");

        let mut ich = empty_ich_entry();
        ich.ich_id = ich_id;
        ich.ilk_id = ilk_id;
        ich.flags = FLAG_ACTIVE;
        ich.is_primary = 1;
        copy_bytes_with_len(&mut ich.channel_type, "io.test.demo");
        copy_bytes_with_len(&mut ich.address, "addr-1");
        writer
            .replace_ich_entries_for_ilk(ilk_id, &[ich])
            .expect("replace ich entries");
        writer
            .upsert_ich_mapping("io.test.demo", "addr-1", ich_id, ilk_id, tenant_id)
            .expect("upsert mapping");

        let alias = IlkAliasEntry {
            old_ilk_id: alias_old,
            canonical_ilk_id: ilk_id,
            expires_at: 123,
            flags: FLAG_ACTIVE,
            _reserved: [0u8; 22],
        };
        writer.upsert_ilk_alias_entry(alias).expect("alias upsert");

        let snap = writer.try_read_snapshot().expect("snapshot");
        assert_eq!(snap.header.tenant_count, 1);
        assert_eq!(snap.header.ilk_count, 1);
        assert_eq!(snap.header.ich_count, 1);
        assert_eq!(snap.header.ilk_alias_count, 1);
        assert_eq!(snap.header.ich_mapping_count, 1);
        assert_eq!(snap.ilks[0].role_hash, [7u8; 32]);
        assert_eq!(snap.ilks[0].skill_count, 1);
        assert_eq!(snap.ilks[0].skill_hashes[0], [8u8; 32]);
        assert_eq!(snap.ilks[0].handbook_count, 1);
        assert_eq!(snap.ilks[0].handbook_hashes[0], [9u8; 32]);
        assert_eq!(
            writer.resolve_ich_mapping("io.test.demo", "addr-1", tenant_id),
            Some((ich_id, ilk_id))
        );

        writer
            .clear_ich_mappings_for_ilk(ilk_id)
            .expect("clear mappings");
        writer
            .replace_ich_entries_for_ilk(ilk_id, &[])
            .expect("clear ichs");
        writer.remove_ilk_entry(ilk_id).expect("remove ilk");
        writer
            .remove_ilk_alias_entry(alias_old)
            .expect("remove alias");

        let snap = writer.try_read_snapshot().expect("snapshot after delete");
        assert_eq!(snap.header.ilk_count, 0);
        assert_eq!(snap.header.ich_count, 0);
        assert_eq!(snap.header.ilk_alias_count, 0);
        assert_eq!(snap.header.ich_mapping_count, 0);
        assert_eq!(
            writer.resolve_ich_mapping("io.test.demo", "addr-1", tenant_id),
            None
        );

        cleanup_shm(&name);
    }

    /// A channel whose slot another's took is in the next one: it is found there once the other's
    /// ILK is taken out.
    #[test]
    fn a_lookup_survives_the_removal_of_the_one_before_it() {
        let name = format!("/jsid-r-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 1,
            max_tenants: 1,
            max_vocabulary: 1,
            max_ilk_aliases: 1,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        let scope = [3u8; 16];
        let slot = |address: &str| {
            compute_ich_hash("email", address, scope) % u64::from(limits.max_ich_mappings())
        };
        let first = "0";
        let second = (1..1_000)
            .map(|number| number.to_string())
            .find(|address| slot(address) == slot(first))
            .expect("an address of the same slot");
        writer
            .upsert_ich_mapping("email", first, [4u8; 16], [5u8; 16], scope)
            .expect("the first one's");
        writer
            .upsert_ich_mapping("email", &second, [6u8; 16], [7u8; 16], scope)
            .expect("the second one's");

        writer
            .clear_ich_mappings_for_ilk([5u8; 16])
            .expect("take the first one out");
        assert_eq!(writer.resolve_ich_mapping("email", first, scope), None);
        assert_eq!(
            writer.resolve_ich_mapping("email", &second, scope),
            Some(([6u8; 16], [7u8; 16]))
        );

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

    #[test]
    fn identity_reader_auto_discovers_limits_from_header() {
        let name = format!("/jat{}", &Uuid::new_v4().simple().to_string()[..8]);
        let limits = IdentityRegionLimits {
            max_ilks: 2,
            max_tenants: 2,
            max_vocabulary: 8,
            max_ilk_aliases: 2,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        let tenant = [0u8; 16];
        writer
            .upsert_ich_mapping("whatsapp", "+549111111", [1u8; 16], [2u8; 16], tenant)
            .expect("upsert mapping");

        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open auto reader");
        assert_eq!(
            reader.resolve_ich_mapping("whatsapp", "+549111111", tenant),
            Some(([1u8; 16], [2u8; 16]))
        );

        cleanup_shm(&name);
    }

    #[test]
    fn identity_writer_with_lower_limits_creates_the_region_again() {
        let name = format!("/jsid-l-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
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
        let mut tenant = empty_tenant_entry();
        tenant.tenant_id = tenant_id;
        tenant.flags = FLAG_ACTIVE;
        let ilk_entry = |ilk_id: [u8; 16]| {
            let mut ilk = empty_ilk_entry();
            ilk.ilk_id = ilk_id;
            ilk.tenant_id = tenant_id;
            ilk.flags = FLAG_ACTIVE;
            ilk
        };

        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, higher)
                .expect("open identity region");
        writer
            .write_snapshot_entries(&[tenant], &[ilk_entry([4u8; 16])], &[], &[], &[], &[])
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
            .write_snapshot_entries(&[tenant], &[ilk_entry(ilk_id)], &[], &[], &[], &[])
            .expect("write with the lower limits");
        writer
            .upsert_ich_mapping("whatsapp", "+549111111", [6u8; 16], ilk_id, tenant_id)
            .expect("upsert mapping");

        // A reader lays the sections out from the header, so it finds them where the writer did.
        let reader = IdentityRegionReader::open_read_only_auto(&name).expect("open auto reader");
        let snapshot = reader.try_read_snapshot().expect("reader snapshot");
        assert_eq!(snapshot.header.max_ilks, lower.max_ilks);
        assert_eq!(snapshot.header.max_tenants, lower.max_tenants);
        assert_eq!(snapshot.header.max_ichs, lower.max_ichs());
        assert_eq!(snapshot.header.max_ich_mappings, lower.max_ich_mappings());
        assert_eq!(snapshot.header.max_vocabulary, lower.max_vocabulary);
        assert_eq!(snapshot.header.max_ilk_aliases, lower.max_ilk_aliases);
        assert_eq!(snapshot.ilks.len(), 1);
        assert_eq!(snapshot.ilks[0].ilk_id, ilk_id);
        assert_eq!(
            reader.resolve_ich_mapping("whatsapp", "+549111111", tenant_id),
            Some(([6u8; 16], ilk_id))
        );

        cleanup_shm(&name);
    }

    /// A whole write sets the counts and the lookups it brings, and leaves nothing of what the
    /// region held: no lookup, and no slot in use past its own.
    #[test]
    fn identity_write_snapshot_entries_replaces_what_the_region_held() {
        let name = format!("/jsid-s-{}", &Uuid::new_v4().simple().to_string()[..8]);
        cleanup_shm(&name);
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 4,
            max_vocabulary: 4,
            max_ilk_aliases: 4,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("open identity region");
        writer
            .upsert_ich_mapping("whatsapp", "+549111111", [1u8; 16], [2u8; 16], [0u8; 16])
            .expect("seed mapping");

        let tenant = TenantEntry {
            tenant_id: [3u8; 16],
            name: [0u8; 128],
            domain: [0u8; 128],
            status: 1,
            flags: FLAG_ACTIVE,
            _pad0: [0u8; 5],
            max_ilks: 100,
            sponsor_tenant_id: [0u8; 16],
            created_at: 1,
            updated_at: 1,
        };
        let ilk = IlkEntry {
            ilk_id: [4u8; 16],
            ilk_type: 1,
            registration_status: 2,
            flags: FLAG_ACTIVE,
            tenant_id: [3u8; 16],
            display_name: [0u8; 128],
            handler_node: [0u8; 128],
            ich_offset: 0,
            ich_count: 1,
            _pad0: [0u8; 2],
            role_hash: [0u8; 32],
            skill_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: 1,
            updated_at: 1,
            personality_hash: [0u8; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0u8; 8],
        };
        let ich = IchEntry {
            ich_id: [5u8; 16],
            ilk_id: [4u8; 16],
            tenant_id: [3u8; 16],
            channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
            address: [0u8; ICH_ADDRESS_MAX_LEN],
            flags: FLAG_ACTIVE,
            owner_l2_name: [0u8; 128],
            is_primary: 1,
            enabled: 0,
            _pad0: [0u8; 5],
            added_at: 1,
        };
        let alias = IlkAliasEntry {
            old_ilk_id: [6u8; 16],
            canonical_ilk_id: [4u8; 16],
            expires_at: 2,
            flags: FLAG_ACTIVE,
            _reserved: [0u8; 22],
        };

        let mapping = |address: &str| {
            ich_mapping_entry("email", address, [5u8; 16], [4u8; 16], [3u8; 16])
                .expect("a mapping entry")
        };
        let mappings = [mapping("ana@acme.example"), mapping("luis@acme.example")];
        writer
            .write_snapshot_entries(
                &[tenant, tenant],
                &[ilk, ilk],
                &[ich, ich],
                &mappings,
                &[alias, alias],
                &[],
            )
            .expect("write snapshot entries");
        assert_eq!(
            writer.resolve_ich_mapping("whatsapp", "+549111111", [0u8; 16]),
            None
        );
        for address in ["ana@acme.example", "luis@acme.example"] {
            assert_eq!(
                writer.resolve_ich_mapping("email", address, [3u8; 16]),
                Some(([5u8; 16], [4u8; 16]))
            );
        }

        writer
            .write_snapshot_entries(&[tenant], &[ilk], &[ich], &mappings[..1], &[alias], &[])
            .expect("write fewer entries");
        let snap = writer.read_snapshot().expect("snapshot");
        assert_eq!(snap.header.tenant_count, 1);
        assert_eq!(snap.header.ilk_count, 1);
        assert_eq!(snap.header.ich_count, 1);
        assert_eq!(snap.header.ilk_alias_count, 1);
        assert_eq!(snap.header.ich_mapping_count, 1);
        assert_eq!(
            writer.resolve_ich_mapping("email", "ana@acme.example", [3u8; 16]),
            Some(([5u8; 16], [4u8; 16]))
        );
        let (_, tenants, ilks, ichs, mappings, aliases, _) =
            identity_header_and_entries_mut(&mut writer.mmap, &writer.layout).expect("the region");
        assert_eq!(used_slots(tenants, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(ilks, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(ichs, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(aliases, 0, |entry| entry.flags != 0), [0]);
        assert_eq!(used_slots(mappings, 0, |entry| entry.flags != 0).len(), 1);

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
