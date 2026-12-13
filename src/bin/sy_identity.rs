use std::collections::{HashMap, HashSet};
use std::fs;
use std::fs::OpenOptions;
use std::future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, watch, Semaphore};
use tokio::time;
use tokio_postgres::{error::SqlState, Config as PgConfig, NoTls};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

use fluxbee_sdk::mesh::HiveRegistry;
use fluxbee_sdk::protocol::{
    is_system_kind, Destination, Message, Meta, Routing, VaultSecretChangedPayload,
    VaultSecretInterest, MSG_VAULT_SECRET_CHANGED, SYSTEM_KIND,
};
use fluxbee_sdk::{
    build_node_config_response_message, managed_node_config_path, phone_key,
    try_handle_default_node_status, NodeConfig, NodeSender, OperationalRouteProfile, RouteMatch,
    RouteTarget, RouterDispatcher, VaultCallerOwned, VaultClient, NODE_CONFIG_APPLY_MODE_REPLACE,
    PHONE_RULE,
};
// The zone an ED's clock runs in, as its conscious reads it: a person's document names one the same
// way (`check_person_document`).
use fluxbee_ai_sdk::EdZone;
use json_router::mesh_reply::{self, PageAsk};
use json_router::release_settings::{self, HiveRole};
use json_router::shm::{
    copy_bytes_with_len, ich_mapping_entry, ilk_work_role_code, now_epoch_ms, sha256_hex_to_bytes,
    IchEntry, IdentityRegionLimits, IdentityRegionReader, IdentityRegionWriter, IlkAliasEntry,
    IlkEntry, TenantEntry, VocabularyEntry, FLAG_ACTIVE, ICH_ADDRESS_MAX_LEN,
    ICH_CHANNEL_TYPE_MAX_LEN, IDENTITY_DEFINITION_MAX_HANDBOOKS, IDENTITY_DEFINITION_MAX_SKILLS,
    ILK_FLAG_VIRTUAL, ILK_WORK_ROLE_CAPABILITY, ILK_WORK_ROLE_NONE,
};

type IdentityError = Box<dyn std::error::Error + Send + Sync>;
use json_router::router::system_policy::PRIMARY_HIVE_ID;

const DEFAULT_DEFAULT_TENANT_NAME: &str = "fluxbee";
const DEFAULT_ROOT_TENANT_ID: &str = "tnt:00000000-0000-0000-0000-000000000001";
const DEFAULT_MERGE_ALIAS_TTL_SECS: u64 = 3600;
const ALIAS_GC_INTERVAL_SECS: u64 = 30;
const DEFAULT_IDENTITY_SYNC_PORT: u16 = 9100;
const IDENTITY_DB_NAME: &str = "fluxbee_identity";
const IDENTITY_NODE_BASE_NAME: &str = "SY.identity";
const IDENTITY_NODE_VERSION: &str = "2.0";
const IDENTITY_CONFIG_SCHEMA_VERSION: u32 = 1;
const IDENTITY_FULL_SYNC_CHUNK_ITEMS: usize = 256;
/// The most bytes of ILK records one full-sync chunk carries, past its first: a person's document
/// is up to 64 KiB and a legal entity's up to 1 MiB, so 256 records could pass the line's bound
/// (`MAX_SYNC_LINE_BYTES`); a chunk closes at this many, or at its items, whichever comes first.
const IDENTITY_FULL_SYNC_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const IDENTITY_SYNC_VERSION: u32 = 1;
const SYNC_OP_FULL_SYNC_REQUEST: &str = "IDENTITY_FULL_SYNC_REQUEST";
const SYNC_OP_FULL_SYNC: &str = "full_sync";
const SYNC_OP_DELTA_SUBSCRIBE: &str = "IDENTITY_DELTA_SUBSCRIBE";
const SYNC_OP_DELTA_SUBSCRIBED: &str = "IDENTITY_DELTA_SUBSCRIBED";
const SYNC_OP_DELTA: &str = "IDENTITY_DELTA";
const SYNC_OP_DELTA_ACK: &str = "IDENTITY_DELTA_ACK";
const SYNC_OP_HEARTBEAT: &str = "IDENTITY_SYNC_HEARTBEAT";
// Upstream push (replica → primary, FINDINGS A-385): a replica publishes its hive's SY nodes'
// system ILKs, the only ILKs it writes, on a stream it opens with `IDENTITY_DELTA_PUBLISH`. The
// stream's name is older than what it carries, and stays: a primary of 0.1.170 takes such a stream
// and ends it at its first frame, which is none it knows, having applied nothing; with a stream
// name of its own, that primary would refuse every connection and the replica would dial again
// every second.
const SYNC_OP_PUBLISH: &str = "IDENTITY_DELTA_PUBLISH";
const SYNC_OP_PUBLISH_OK: &str = "IDENTITY_DELTA_PUBLISH_OK";
// The publish stream's one frame. A primary ends a stream at any other, so at each frame of a
// replica of 0.1.170: `IDENTITY_PUBLISH_SNAPSHOT`, every ILK of its hive, to which that primary
// reconciled the hive, and `IDENTITY_DELTA`.
const SYNC_OP_PUBLISH_SYSTEM_ILKS: &str = "IDENTITY_PUBLISH_SYSTEM_ILKS";
const IDENTITY_DELTA_ACK_TIMEOUT_MS: u64 = 2_000;
const IDENTITY_DELTA_MAX_RETRIES: u32 = 3;
// How often a replica publishes its hive's system ILKs. The primary takes what changed, so a frame
// lost on a reconnect gap is made good by the next one.
const IDENTITY_PUBLISH_SYSTEM_ILKS_SECS: u64 = 30;
// Bound on the primary's ingest queue: a flooding/buggy replica applies
// backpressure to its own publish connection instead of growing primary memory.
const IDENTITY_INGEST_CHANNEL_CAP: usize = 4096;
// Hard cap on a single :9100 sync frame (one JSON line). A peer that streams
// bytes without a newline would otherwise grow the read buffer without bound and
// OOM the process (G-4). 16 MiB is far above any legitimate full-sync chunk
// (IDENTITY_FULL_SYNC_CHUNK_ITEMS records) or delta frame.
const MAX_SYNC_LINE_BYTES: usize = 16 * 1024 * 1024;
// Idle read timeout for post-handshake sync frames: a peer that stops sending
// mid-stream is dropped rather than pinning a reader task forever (G-4). Sized
// generously for large full-syncs over a slow WAN link (per-frame, not total).
// A replica reads its delta subscription with it too (P7-1).
const IDENTITY_SYNC_READ_IDLE_SECS: u64 = 60;
// The primary writes a heartbeat on a delta subscription after this long without
// a frame, so a quiet mesh still sends on it. A replica that hears nothing for
// IDENTITY_SYNC_READ_IDLE_SECS (three heartbeats) resubscribes from a full
// snapshot. Before this, a subscription that a stateful firewall stopped tracking
// (a table loaded after it opened, or 5 quiet days) lost every later delta and
// the FIN, and the replica waited on it forever (P7-1).
const IDENTITY_SYNC_HEARTBEAT_SECS: u64 = 20;
const _: () = assert!(IDENTITY_SYNC_HEARTBEAT_SECS * 3 <= IDENTITY_SYNC_READ_IDLE_SECS);
// Upper bound on the advertised full-sync chunk count, checked before allocating
// the reassembly buffer, so a crafted/corrupted total_chunks (u32, up to ~4.3e9)
// cannot drive a multi-hundred-GB allocation that aborts a booting replica
// (G-7). 65_536 chunks * 256 items/chunk = ~16.7M records, far above any real
// store; the reassembly Vec is then at most ~a few MB.
const MAX_FULL_SYNC_CHUNKS: usize = 65_536;
// Cap on concurrently-registered delta subscribers on the primary. Auth already
// gates who may subscribe (F-01); this bounds fan-out fd/memory even so (G-5).
const MAX_DELTA_SUBSCRIBERS: usize = 256;
// Per-subscriber outbound delta queue depth. A bounded channel means a slow/
// stuck subscriber is dropped (recovers via full-sync on reconnect) instead of
// letting healthy mesh activity grow primary memory without bound (G-5).
const IDENTITY_SUBSCRIBER_CHANNEL_CAP: usize = 1024;
// Cap on concurrently-handled :9100 sync connections. Each accepted connection
// is handled in its own task (F-02); this bounds the fan-out so a connect storm
// cannot exhaust fds/memory. Excess connections are dropped and the peer retries.
const MAX_CONCURRENT_SYNC_CONNS: usize = 64;
// Write deadline for a single sync frame. A peer that stops reading mid-stream
// (e.g. during full-sync) is dropped rather than pinning its handler task
// forever (F-02). Generous for large frames over a slow WAN link.
const IDENTITY_SYNC_WRITE_TIMEOUT_SECS: u64 = 30;
// How often the primary checks that the hive of an open delta subscription or publish stream is
// still in the motherbee's registry (FINDINGS A-277, `SyncAdmission`): a hive removed while its
// session is up is cut off within one check, as the router cuts its WAN link
// (`HIVE_REGISTRY_RECHECK`, the same 10 s).
const IDENTITY_REGISTRY_RECHECK_SECS: u64 = 10;
const DEFAULT_IDENTITY_SHM_MAX_ILKS: u32 = 8_192;
const DEFAULT_IDENTITY_SHM_MAX_TENANTS: u32 = 1_024;
const DEFAULT_IDENTITY_SHM_MAX_VOCABULARY: u32 = 4_096;
const AGENT_DEFINITION_MAX_SKILLS: usize = IDENTITY_DEFINITION_MAX_SKILLS;
const AGENT_DEFINITION_MAX_HANDBOOKS: usize = IDENTITY_DEFINITION_MAX_HANDBOOKS;
const SHM_ILK_TYPE_HUMAN: u8 = 0;
const SHM_ILK_TYPE_AGENT: u8 = 1;
const SHM_ILK_TYPE_SYSTEM: u8 = 2;
/// A tenant's legal entity (docs/digital-executive-v1-layer-3.md §3).
const SHM_ILK_TYPE_LEGAL_ENTITY: u8 = 3;
const SHM_REG_STATUS_TEMPORARY: u8 = 0;
const SHM_REG_STATUS_PARTIAL: u8 = 1;
const SHM_REG_STATUS_COMPLETE: u8 = 2;
const SHM_TENANT_STATUS_PENDING: u8 = 0;
const SHM_TENANT_STATUS_ACTIVE: u8 = 1;
const SHM_TENANT_STATUS_SUSPENDED: u8 = 2;

const MSG_ILK_PROVISION: &str = "ILK_PROVISION";
const MSG_ILK_PROVISION_RESPONSE: &str = "ILK_PROVISION_RESPONSE";
const MSG_ILK_LIST: &str = "ILK_LIST";
const MSG_ILK_LIST_RESPONSE: &str = "ILK_LIST_RESPONSE";
const MSG_ILK_GET: &str = "ILK_GET";
const MSG_ILK_GET_RESPONSE: &str = "ILK_GET_RESPONSE";
const MSG_ILK_REGISTER: &str = "ILK_REGISTER";
const MSG_ILK_REGISTER_RESPONSE: &str = "ILK_REGISTER_RESPONSE";
const MSG_ILK_ADD_CHANNEL: &str = "ILK_ADD_CHANNEL";
const MSG_ILK_ADD_CHANNEL_RESPONSE: &str = "ILK_ADD_CHANNEL_RESPONSE";
const MSG_ILK_UPDATE: &str = "ILK_UPDATE";
const MSG_ILK_UPDATE_RESPONSE: &str = "ILK_UPDATE_RESPONSE";
const MSG_ILK_SET_DEFINITION: &str = "ILK_SET_DEFINITION";
const MSG_ILK_SET_DEFINITION_RESPONSE: &str = "ILK_SET_DEFINITION_RESPONSE";
const MSG_ILK_DELETE: &str = "ILK_DELETE";
const MSG_ILK_DELETE_RESPONSE: &str = "ILK_DELETE_RESPONSE";
const MSG_ICH_SET_ENABLED: &str = "ICH_SET_ENABLED";
const MSG_ICH_SET_ENABLED_RESPONSE: &str = "ICH_SET_ENABLED_RESPONSE";
const MSG_TNT_CREATE: &str = "TNT_CREATE";
const MSG_TNT_CREATE_RESPONSE: &str = "TNT_CREATE_RESPONSE";
const MSG_TNT_LIST: &str = "TNT_LIST";
const MSG_TNT_LIST_RESPONSE: &str = "TNT_LIST_RESPONSE";
const MSG_TNT_GET: &str = "TNT_GET";
const MSG_TNT_GET_RESPONSE: &str = "TNT_GET_RESPONSE";
const MSG_TNT_UPDATE: &str = "TNT_UPDATE";
const MSG_TNT_UPDATE_RESPONSE: &str = "TNT_UPDATE_RESPONSE";
const MSG_TNT_SET_SPONSOR: &str = "TNT_SET_SPONSOR";
const MSG_TNT_SET_SPONSOR_RESPONSE: &str = "TNT_SET_SPONSOR_RESPONSE";
// Lifecycle (2026-09-28): ILK_DELETE / TNT_DELETE only MARK; restore undoes the mark; purge is
// the physical, final removal and requires the mark first.
const MSG_ILK_RESTORE: &str = "ILK_RESTORE";
const MSG_ILK_RESTORE_RESPONSE: &str = "ILK_RESTORE_RESPONSE";
const MSG_ILK_PURGE: &str = "ILK_PURGE";
const MSG_ILK_PURGE_RESPONSE: &str = "ILK_PURGE_RESPONSE";
const MSG_ILK_SET_TENANT: &str = "ILK_SET_TENANT";
const MSG_ILK_SET_TENANT_RESPONSE: &str = "ILK_SET_TENANT_RESPONSE";
const MSG_TNT_DELETE: &str = "TNT_DELETE";
const MSG_TNT_DELETE_RESPONSE: &str = "TNT_DELETE_RESPONSE";
const MSG_TNT_RESTORE: &str = "TNT_RESTORE";
const MSG_TNT_RESTORE_RESPONSE: &str = "TNT_RESTORE_RESPONSE";
const MSG_TNT_PURGE: &str = "TNT_PURGE";
const MSG_TNT_PURGE_RESPONSE: &str = "TNT_PURGE_RESPONSE";
// FINDINGS A-191: the system ILKs of a hive SY.admin removed are marked retired, never purged on
// their own (`retire_hive_system_ilks`). SY.admin's `retire_hive_ilks` sends it, and remove_hive
// once the hive is gone.
const MSG_ILK_RETIRE_HIVE: &str = "ILK_RETIRE_HIVE";
const MSG_ILK_RETIRE_HIVE_RESPONSE: &str = "ILK_RETIRE_HIVE_RESPONSE";
// The Digital Executive's stage 1 (docs/digital-executive-v1-stage-1.md §1.2): a virtual person is
// born only this way, on the operator's SY.admin's word.
const MSG_ILK_CREATE_VIRTUAL: &str = "ILK_CREATE_VIRTUAL";
const MSG_ILK_CREATE_VIRTUAL_RESPONSE: &str = "ILK_CREATE_VIRTUAL_RESPONSE";
// The Digital Executive's stage 2 (docs/digital-executive-v1-stage-2.md §1.1, §1.2): whom a node's
// ILK works for, and a person's document, each set on the operator's SY.admin's word alone.
const MSG_ILK_SET_WORKS_FOR: &str = "ILK_SET_WORKS_FOR";
const MSG_ILK_SET_WORKS_FOR_RESPONSE: &str = "ILK_SET_WORKS_FOR_RESPONSE";
const MSG_ILK_SET_DOCUMENT: &str = "ILK_SET_DOCUMENT";
const MSG_ILK_SET_DOCUMENT_RESPONSE: &str = "ILK_SET_DOCUMENT_RESPONSE";
/// A tenant's legal entity and its structure (docs/digital-executive-v1-layer-3.md §9, §14 step 1):
/// its name, one position written or removed at a time, read in pages; and a registered person's
/// informative data.
const MSG_LEGAL_ENTITY_SET: &str = "LEGAL_ENTITY_SET";
const MSG_LEGAL_ENTITY_SET_RESPONSE: &str = "LEGAL_ENTITY_SET_RESPONSE";
const MSG_LEGAL_ENTITY_SET_POSITION: &str = "LEGAL_ENTITY_SET_POSITION";
const MSG_LEGAL_ENTITY_SET_POSITION_RESPONSE: &str = "LEGAL_ENTITY_SET_POSITION_RESPONSE";
const MSG_LEGAL_ENTITY_REMOVE_POSITION: &str = "LEGAL_ENTITY_REMOVE_POSITION";
const MSG_LEGAL_ENTITY_REMOVE_POSITION_RESPONSE: &str = "LEGAL_ENTITY_REMOVE_POSITION_RESPONSE";
const MSG_LEGAL_ENTITY_GET: &str = "LEGAL_ENTITY_GET";
const MSG_LEGAL_ENTITY_GET_RESPONSE: &str = "LEGAL_ENTITY_GET_RESPONSE";
const MSG_ILK_UPDATE_PERSON: &str = "ILK_UPDATE_PERSON";
const MSG_ILK_UPDATE_PERSON_RESPONSE: &str = "ILK_UPDATE_PERSON_RESPONSE";
/// What a virtual person refuses (docs/digital-executive-v1-design.md §3.1): a merge, in or out,
/// and a channel through ILK_UPDATE, a node's own (docs/digital-executive-v1-stage-4.md §1.2). The
/// detail names the action refused (`virtual_refusal`).
const ILK_VIRTUAL: &str = "ILK_VIRTUAL";
/// ILK_CREATE_VIRTUAL with an `ilk_id` another ILK holds, or an alias names, or a virtual person of
/// another tenant, with other names or another email (docs/digital-executive-v1-stage-2.md §1.3,
/// stage-4 §1.1).
const ILK_ID_TAKEN: &str = "ILK_ID_TAKEN";
/// An ED's address that another ILK holds in one of the forms an address takes: an ED's address,
/// a Fluxbee Cloud login, a vouched email, a person's channel (`check_address_free`,
/// docs/digital-executive-v1-stage-4.md §1.1), at its birth, its IO's add or its restore; and an
/// ED's email that a Fluxbee Cloud signup or a person's registration asks for
/// (`check_email_not_an_eds`).
const ADDRESS_TAKEN: &str = "ADDRESS_TAKEN";
/// ILK_ADD_CHANNEL to a virtual person from a caller that does not work for it as its channel
/// (docs/digital-executive-v1-stage-4.md §1.2): an ED takes no channel in a tenant's scope.
const NOT_ITS_CHANNEL: &str = "NOT_ITS_CHANNEL";
/// The channel type of an email address.
const EMAIL_CHANNEL: &str = "email";
/// The role of an IO that carries a person's channel (`works_for`, stage-2 §1.1).
const WORK_ROLE_CHANNEL: &str = "channel";
/// ILK_SET_WORKS_FOR naming a person that is not there, or is marked.
const PERSON_NOT_FOUND: &str = "PERSON_NOT_FOUND";
/// ILK_SET_WORKS_FOR naming a person of another tenant than the ILK's.
const TENANT_MISMATCH: &str = "TENANT_MISMATCH";
/// The one role an ILK may hold toward nobody: a capability's entry WF for every ED of its tenant
/// (docs/digital-executive-v1-stage-3.md §2).
const WORK_ROLE_CAPABILITY: &str = "capability";
/// A person's document failed to reach the people folder: nothing changed.
const DOCUMENT_WRITE_FAILED: &str = "DOCUMENT_WRITE_FAILED";
/// A tenant's legal entity (docs/digital-executive-v1-layer-3.md §3): an ILK of its own type, one
/// per tenant, its id fixed by the tenant (`fluxbee_sdk::legal_entity_ilk_id`), its document the
/// structure (§4), at most 1 MiB in its canonical bytes and written one position at a time.
const ILK_TYPE_LEGAL_ENTITY: &str = "legal_entity";
const LEGAL_ENTITY_DOCUMENT_SCHEMA: u64 = 1;
const LEGAL_ENTITY_DOCUMENT_MAX_BYTES: usize = 1024 * 1024;
/// A legal entity's name and a position's: the identity SHM's display name, 128 bytes.
const STRUCTURE_NAME_MAX_BYTES: usize = 128;
/// A position's id and a responsibility's: Cloud's own, lower case letters, digits and hyphens.
const STRUCTURE_ID_MAX_BYTES: usize = 64;
const RESPONSIBILITY_TEXT_MAX_BYTES: usize = 2048;
const RESPONSIBILITY_LIMITS_MAX_BYTES: usize = 2048;
/// The holder's channels a position may give to a contact.
const CONTACT_CHANNELS: [&str; 2] = ["email", "phone"];
/// A person's phones (layer 3's §14, step 2's contract, point 1): channels of type `phone`, in the
/// scope of their tenant, beside their email, so every node reads them in the identity SHM. One
/// number is one key, written as its digits, with the `+` when it starts with one
/// (`phone_key`); ILK_UPDATE_PERSON takes the whole list, at most `PERSON_PHONES_MAX`.
const PHONE_CHANNEL: &str = "phone";
const PERSON_PHONES_MAX: usize = 5;
/// The refusals of the legal entity's writes and of ILK_UPDATE_PERSON (layer 3's §14, step 1's
/// contract), each with what failed.
const LEGAL_ENTITY_NOT_FOUND: &str = "LEGAL_ENTITY_NOT_FOUND";
const INVALID_POSITION: &str = "INVALID_POSITION";
const REPORTS_TO_UNKNOWN: &str = "REPORTS_TO_UNKNOWN";
const REPORTS_IN_A_CYCLE: &str = "REPORTS_IN_A_CYCLE";
const HOLDER_NOT_A_MEMBER: &str = "HOLDER_NOT_A_MEMBER";
const ED_WITHOUT_BOSS: &str = "ED_WITHOUT_BOSS";
const RESPONSIBILITY_ID_TAKEN: &str = "RESPONSIBILITY_ID_TAKEN";
const APPROVER_UNKNOWN: &str = "APPROVER_UNKNOWN";
const POSITION_NOT_FOUND: &str = "POSITION_NOT_FOUND";
const POSITION_HAS_REPORTS: &str = "POSITION_HAS_REPORTS";
const LEGAL_ENTITY_TOO_LARGE: &str = "LEGAL_ENTITY_TOO_LARGE";
const PERSON_IS_AN_ED: &str = "PERSON_IS_AN_ED";
/// The prefix of an ILK's document file in the people folder: a person's, or a legal entity's.
const PERSON_FILE_PREFIX: &str = "person";
const LEGAL_ENTITY_FILE_PREFIX: &str = "legal";
/// A person's document (docs/digital-executive-v1-stage-2.md §1.2): its schema, its size once
/// serialized canonically, and the top-level keys it may hold. Layer 2 (`display_name` through
/// `personality`), the profile's room (`position`, `reports_to`, `responsibilities`) and layer 1's
/// (`public`). A person's channels are identity's, never its document's.
const PERSON_DOCUMENT_SCHEMA: u64 = 1;
const PERSON_DOCUMENT_MAX_BYTES: usize = 64 * 1024;
const PERSON_DOCUMENT_KEYS: [&str; 9] = [
    "schema",
    "display_name",
    "company_name",
    "short_id",
    "personality",
    "position",
    "reports_to",
    "responsibilities",
    "public",
];
/// One of a person's settings (`PERSON_SETTINGS`): text of at most `max_bytes`, the plain ED's
/// blank's limit. `removable` is one the blank may leave out: `null` removes it.
struct PersonSetting {
    field: &'static str,
    max_bytes: usize,
    removable: bool,
}

/// What ILK_SET_DOCUMENT's settings mode changes (docs/digital-executive-v1-cloud-asks.md §1.2):
/// the fields of a person's `personality` the system uses, never who the person is.
const PERSON_SETTINGS: [PersonSetting; 5] = [
    PersonSetting {
        field: "timezone",
        max_bytes: 64,
        removable: false,
    },
    PersonSetting {
        field: "country_code",
        max_bytes: 64,
        removable: false,
    },
    PersonSetting {
        field: "region_code",
        max_bytes: 64,
        removable: true,
    },
    PersonSetting {
        field: "primary_language",
        max_bytes: 64,
        removable: false,
    },
    PersonSetting {
        field: "deals_with",
        max_bytes: 1024,
        removable: true,
    },
];
/// The people folder (`fluxbee-dist-people`): `<blob_root>/people`, the agent-assets folder's
/// sibling, which the motherbee's SY.identity writes and Syncthing sends to the workers. Each
/// person keeps its newest three files there.
const PEOPLE_DIR_NAME: &str = "people";
const PERSON_DOCUMENT_VERSIONS_KEPT: usize = 3;
/// The blob root when `hive.yaml` names no `blob.path`: the orchestrator's and SY.admin's default.
const DEFAULT_BLOB_ROOT: &str = "/var/lib/fluxbee/blob";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdentityDbSecretSource {
    /// A `postgres_url_ref` is persisted locally and was resolvable through
    /// SY.vault at the last `resolve_database_url` attempt. Note: the variant
    /// name keeps "LocalFile" for backward compatibility with state files
    /// already on disk, but the meaning is now "vault ref persisted locally".
    LocalFile,
    Missing,
}

impl IdentityDbSecretSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::LocalFile => "vault",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone)]
struct IdentityControlState {
    schema_version: u32,
    config_version: u64,
    secret_source: IdentityDbSecretSource,
    db_ready: bool,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityConfigStateFile {
    schema_version: u32,
    config_version: u64,
    node_name: String,
    config: Value,
    updated_at: String,
}

/// `/etc/fluxbee/hive.yaml`, what SY.identity reads of it. The SY nodes it seeds system ILKs for are
/// the release's (`release_settings`); a `system_nodes` key there is ignored.
#[derive(Debug, Deserialize)]
struct HiveFile {
    hive_id: String,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    government: Option<GovernmentSection>,
    #[serde(default)]
    identity: Option<IdentitySection>,
    /// The blob root (`blob.path`), under which the primary writes the people folder.
    #[serde(default)]
    blob: Option<BlobSection>,
}

#[derive(Debug, Deserialize)]
struct BlobSection {
    #[serde(default)]
    path: Option<String>,
}

/// The blob root as SY.orchestrator and SY.admin read it: `hive.yaml`'s `blob.path`, else
/// `/var/lib/fluxbee/blob`. The orchestrator lays its Syncthing folders out under the same root, so
/// the people folder SY.identity writes is the one it shares.
fn configured_blob_root(hive: &HiveFile) -> PathBuf {
    hive.blob
        .as_ref()
        .and_then(|blob| blob.path.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BLOB_ROOT))
}

#[derive(Debug, Deserialize)]
struct GovernmentSection {
    #[serde(default)]
    identity_frontdesk: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IdentitySection {
    #[serde(default)]
    merge_alias_ttl_secs: Option<u64>,
    #[serde(default)]
    max_ilks: Option<u32>,
    #[serde(default)]
    max_tenants: Option<u32>,
    #[serde(default)]
    max_vocabulary: Option<u32>,
    #[serde(default)]
    max_ilk_aliases: Option<u32>,
    #[serde(default)]
    sync: Option<IdentitySyncSection>,
}

#[derive(Debug, Deserialize)]
struct IdentitySyncSection {
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    upstream: Option<String>,
    /// Per-hive HMAC peer-auth on the :9100 channel: "required" (the default, also when
    /// absent, empty or unknown: mutual challenge-response handshake at connect; peers without
    /// the hive's key are rejected) | "disabled" (also "off", "none"; logged as insecure,
    /// isolated networks only).
    #[serde(default)]
    auth: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkProvisionRequest {
    ich_id: String,
    channel_type: String,
    address: String,
    #[serde(default)]
    tenant_id: Option<String>,
    /// Optional ilk type — only the originating IO node knows whether its
    /// external counterpart is a human or an agent. Allowed values: `"human"`
    /// or `"agent"`. Defaults to `"human"` when absent. `"system"` is reserved
    /// for SY-internal creation paths and is rejected here.
    #[serde(default)]
    ilk_type: Option<String>,
    /// The namespace the channel's address lives in (docs/ilk-tenant-model-v1.md §2.1). Absent:
    /// the request's tenant. Only SY.cloud may name the installation-wide scope, for its `cloud`
    /// channel: a Fluxbee Cloud account's email.
    #[serde(default)]
    scope: Option<String>,
    /// A Fluxbee Cloud registration's phone (SY.cloud's `register_human`): checked, never written
    /// here. One another person of the tenant holds refuses the account with ADDRESS_TAKEN before
    /// anything is created (FINDINGS A-495); the registration writes it as a channel.
    #[serde(default)]
    phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkGetRequest {
    ilk_id: String,
    /// Optional scope: when present, an ILK charged to another tenant answers NOT_FOUND, like a
    /// missing one. Reads by id are not tenant-scoped (a tenant is a cost center,
    /// docs/ilk-tenant-model-v1.md §2.1): Fluxbee Cloud's get_ilk carries only ilk_id, so Cloud
    /// can read any ILK it names.
    #[serde(default)]
    tenant_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkRegisterRequest {
    ilk_id: String,
    ilk_type: String,
    tenant_id: String,
    /// Free JSON. Two keys identify: a node's `node_name`, and `email`, an email the channel
    /// vouches for, unique within the tenant, where a registered one merges (`merge_registration`).
    /// `claimed_email`, an email the person only typed, is stored and returned with the ILK but is
    /// never indexed, looked up or merged on (docs/control-path-hardening-v1.md §7).
    identification: Value,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct ChannelInput {
    ich_id: String,
    #[serde(rename = "type")]
    channel_type: String,
    address: String,
    /// As in ILK_PROVISION. Absent: the target ILK's current tenant.
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct IlkAddChannelRequest {
    ilk_id: String,
    channel: ChannelInput,
    #[serde(default)]
    merge_from_ilk_id: Option<String>,
    #[serde(default)]
    change_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IchSetEnabledRequest {
    ich_id: String,
    enabled: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkUpdateRequest {
    ilk_id: String,
    #[serde(default)]
    add_channels: Vec<ChannelInput>,
    #[serde(default)]
    change_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkSetDefinitionRequest {
    ilk_id: String,
    definition: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkDeleteRequest {
    ilk_id: String,
    /// Optional scope for ILK_DELETE / ILK_RESTORE / ILK_PURGE: when present the ilk must be
    /// charged to this tenant (ILK_TENANT_MISMATCH otherwise). The operator may use it; Fluxbee
    /// Cloud no longer sends it: deleting an account is not tenant-scoped.
    #[serde(default)]
    tenant_id: Option<String>,
    /// Optional guard: when present the ilk must be of this type (ILK_TYPE_MISMATCH otherwise).
    /// SY.admin always sends `human` for Fluxbee Cloud: Cloud deletes and restores people only;
    /// node identities are the orchestrator's (operator decision 2026-10-14, D4).
    #[serde(default)]
    ilk_type: Option<String>,
    /// ILK_DELETE only: why the ILK is marked. Absent: `direct`, as every delete before it.
    /// `node_retired` (`DELETED_REASON_NODE_RETIRED`) marks the ILK of a node the orchestrator's
    /// retire mode took down (docs/digital-executive-v1-stage-2.md §9); only a `SY.orchestrator@`
    /// sends it (`authorize_delete_reason`), and no other value is taken. ILK_RESTORE and ILK_PURGE
    /// take none.
    #[serde(default)]
    reason: Option<String>,
}

/// ILK_SET_TENANT: charge an ILK to another tenant, its cost center (docs/ilk-tenant-model-v1.md).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkSetTenantRequest {
    ilk_id: String,
    tenant_id: String,
    /// Who the change is for, as SY.admin relays it: `operator`, or the Cloud relay's name.
    #[serde(default)]
    on_behalf_of: Option<String>,
}

/// TNT_DELETE / TNT_RESTORE / TNT_PURGE.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TntLifecycleRequest {
    tenant_id: String,
}

/// ILK_RETIRE_HIVE: the hive SY.admin removed (FINDINGS A-191).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkRetireHiveRequest {
    hive_id: String,
}

/// ILK_CREATE_VIRTUAL: a Digital Executive's ILK, a person with the `virtual` flag, charged to
/// `tenant_id` (docs/digital-executive-v1-stage-1.md §1.2). Born with its company, and with no
/// channel but the email that identifies it, when the request names one
/// (docs/digital-executive-v1-stage-4.md §1.1). With `ilk_id` (`ilk:<uuid>`, canonical) it is born
/// with that id, and a call repeated with the same values answers the same person
/// (docs/digital-executive-v1-stage-2.md §1.3).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkCreateVirtualRequest {
    tenant_id: String,
    display_name: String,
    #[serde(default)]
    company_name: Option<String>,
    #[serde(default)]
    ilk_id: Option<String>,
    /// The email that identifies the ED, unique in the installation: kept as its
    /// `identification.email` and as its `email` channel in the installation's scope.
    #[serde(default)]
    email: Option<String>,
}

/// ILK_SET_WORKS_FOR: whom a node's ILK works for, and its role (docs/digital-executive-v1-stage-2.md
/// §1.1). `works_for` and `work_role` are both always named: a person and a role set it, two nulls
/// clear it, so a request that forgets one of them never clears a relation by omission.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkSetWorksForRequest {
    ilk_id: String,
    #[serde(deserialize_with = "present_or_null")]
    works_for: Option<String>,
    #[serde(deserialize_with = "present_or_null")]
    work_role: Option<String>,
    /// Why, for the log: SY.deploy's step, or the operator's word.
    #[serde(default)]
    change_reason: Option<String>,
}

/// ILK_SET_DOCUMENT: a person's document (docs/digital-executive-v1-stage-2.md §1.2), whole
/// (`document`), or only its settings (`settings`, docs/digital-executive-v1-cloud-asks.md §1.4):
/// exactly one of the two, a `null` one read as absent.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkSetDocumentRequest {
    ilk_id: String,
    #[serde(default)]
    document: Option<Value>,
    #[serde(default)]
    settings: Option<Value>,
}

/// What an ILK_SET_DOCUMENT writes: a whole document, or only a person's settings.
enum DocumentChange {
    Whole(Value),
    Settings(Value),
}

impl IlkSetDocumentRequest {
    /// The mode it asks for, for the log.
    fn mode(&self) -> &'static str {
        if self.settings.is_some() {
            "settings"
        } else {
            "document"
        }
    }

    /// Its person and its one change, or why not: exactly one of `document` and `settings`.
    fn change(self) -> Result<(String, DocumentChange), String> {
        match (self.document, self.settings) {
            (Some(document), None) => Ok((self.ilk_id, DocumentChange::Whole(document))),
            (None, Some(settings)) => Ok((self.ilk_id, DocumentChange::Settings(settings))),
            _ => Err(lifecycle_error(
                "INVALID_REQUEST",
                "ILK_SET_DOCUMENT takes exactly one of document and settings",
            )),
        }
    }
}

/// A key that must be there, with a string or `null`: with `deserialize_with` and no `default`,
/// serde refuses the request when the key is missing, where a plain `Option` would read it as null.
fn present_or_null<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}

/// `present_or_null` for any value: a key that must be there, with a value or `null`.
fn required_or_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// LEGAL_ENTITY_SET (docs/digital-executive-v1-layer-3.md §14, step 1's contract): the tenant's
/// legal entity, created by its first call and renamed by any other. The tenant is the one
/// Fluxbee Cloud claims, which SY.admin stamps.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegalEntitySetRequest {
    tenant_id: String,
    name: String,
}

/// LEGAL_ENTITY_SET_POSITION: one position, whole, created or replaced. `position` is read apart
/// (`Position`), so that its refusal says what in it is wrong.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegalEntitySetPositionRequest {
    tenant_id: String,
    position: Value,
}

/// LEGAL_ENTITY_REMOVE_POSITION: one position, by its id.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegalEntityRemovePositionRequest {
    tenant_id: String,
    id: String,
}

/// LEGAL_ENTITY_GET: the legal entity in force, its positions in pages (`limit`, `cursor`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegalEntityGetRequest {
    tenant_id: String,
    #[serde(default)]
    limit: Option<Value>,
    #[serde(default)]
    cursor: Option<Value>,
}

/// ILK_UPDATE_PERSON: a registered person's informative data, either or both: the name, and the
/// phone (`null` removes it). Never the email, the key of the person's account, and never an ED's
/// data, born once (docs/digital-executive-v1-layer-3.md §9).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IlkUpdatePersonRequest {
    tenant_id: String,
    ilk_id: String,
    #[serde(default)]
    display_name: Option<String>,
    /// The person's phones, the whole list: each a channel `phone` of theirs (step 2's contract,
    /// point 1); `[]` removes them all.
    #[serde(default)]
    phones: Option<Vec<String>>,
}

/// A legal entity's document (docs/digital-executive-v1-layer-3.md §4): its name and its
/// positions, sorted by their ids. The canonical bytes of its JSON are its file's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegalEntityDocument {
    schema: u64,
    name: String,
    positions: Vec<Position>,
}

/// A position of the structure (§4): the company's need, filled or not. `reports_to` and `holder`
/// are always named, a value or `null`, so a write that forgets one never empties it by omission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    id: String,
    name: String,
    #[serde(deserialize_with = "required_or_null")]
    reports_to: Option<String>,
    #[serde(deserialize_with = "required_or_null")]
    holder: Option<PositionHolder>,
    responsibilities: Vec<Responsibility>,
}

/// Who fills a position: one registered person, and which of their channels may be given to a
/// contact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PositionHolder {
    ilk: String,
    #[serde(default)]
    contact_channels: Vec<String>,
}

/// A general responsibility of a position (§4): what it handles, its limits, and who approves
/// beyond them, a position, or `null` for the position above.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Responsibility {
    id: String,
    text: String,
    #[serde(default, deserialize_with = "null_as_empty")]
    limits: String,
    #[serde(default)]
    approver: Option<String>,
}

/// A text that may be `null`, read as empty: a responsibility with no limits stated.
fn null_as_empty<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// Why an ilk is marked deleted (persisted in identity_ilks.deleted_reason, 16 characters at most).
/// A person's or a node's own delete is `direct`: deleting a tenant marks no ILK
/// (docs/ilk-tenant-model-v1.md §2.3).
const DELETED_REASON_DIRECT: &str = "direct";
/// A system ILK is never deleted: it is retired (FINDINGS A-191), marked with a reason that starts
/// with this prefix, by a release that runs its node no more on its hive (`RETIRED_REASON_NODE`) or
/// by its hive's removal (`RETIRED_REASON_HIVE`). Only a retired one can be purged, and only by the
/// operator (`check_ilk_purgeable`).
const RETIRED_REASON_PREFIX: &str = "retired: ";
const RETIRED_REASON_NODE: &str = "retired: node";
const RETIRED_REASON_HIVE: &str = "retired: hive";
/// A node's ILK marked by the orchestrator's retire mode (docs/digital-executive-v1-stage-2.md §9):
/// the node is gone and its ILK stays, marked, holding its node's name, to be restored with it. A
/// mark like `direct`, never a purge; it does not start with `RETIRED_REASON_PREFIX`, which is a
/// system ILK's.
const DELETED_REASON_NODE_RETIRED: &str = "node_retired";
/// identity_ilks.deleted_reason is a VARCHAR(16) (migration v2).
const DELETED_REASON_MAX_LEN: usize = 16;
const _: () = assert!(
    RETIRED_REASON_NODE.len() <= DELETED_REASON_MAX_LEN
        && RETIRED_REASON_HIVE.len() <= DELETED_REASON_MAX_LEN
        && DELETED_REASON_NODE_RETIRED.len() <= DELETED_REASON_MAX_LEN
);

/// Everything a lifecycle op (mark / restore / purge, ilk or tenant) changed, so the handler
/// persists it in ONE transaction and emits the matching deltas.
#[derive(Debug, Default)]
struct LifecycleChanges {
    /// marked or restored (full records -> TenantUpsert / IlkUpsert)
    tenants: Vec<TenantRecord>,
    ilks: Vec<IlkRecord>,
    /// channels a restore moved to the installation-wide scope (ich ids; their ILK is in `ilks`)
    rescoped_ichs: Vec<String>,
    /// ILKs charged elsewhere that lost the channels a purged tenant's scope held (full records ->
    /// IlkUpsert; their rows go with the tenant's)
    trimmed_ilks: Vec<IlkRecord>,
    /// physically removed
    purged_ilks: Vec<String>,
    purged_aliases: Vec<String>,
    purged_tenants: Vec<String>,
}

/// Error code + human detail in one String (`CODE|detail`); the handler splits it so the caller
/// sees WHAT blocked the op (e.g. which node identities are still in the tenant).
/// The longest display name or company a virtual person takes: the identity SHM's display name.
const VIRTUAL_PERSON_NAME_MAX_BYTES: usize = 128;

fn lifecycle_error(code: &str, detail: &str) -> String {
    format!("{code}|{detail}")
}

/// A virtual person's refusal of `action` (docs/digital-executive-v1-stage-1.md §2): ILK_VIRTUAL,
/// with the action named in its detail so the caller sees which of its steps was refused.
fn virtual_refusal(action: &str, why: &str) -> String {
    lifecycle_error(ILK_VIRTUAL, &format!("{action}: {why}"))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TntCreateRequest {
    name: String,
    #[serde(default)]
    domain: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    settings: Option<Value>,
    #[serde(default)]
    sponsor_tenant_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TntGetRequest {
    tenant_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TntUpdateRequest {
    tenant_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    domain: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    settings: Option<Value>,
    #[serde(default)]
    sponsor_tenant_id: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TntSetSponsorRequest {
    tenant_id: String,
    sponsor_tenant_id: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TenantRecord {
    tenant_id: String,
    name: String,
    domain: Option<String>,
    status: String,
    settings: Value,
    sponsor_tenant_id: Option<String>,
    /// Marked deleted (reversible, hidden, its name/domain stay reserved) until purged.
    #[serde(default)]
    deleted_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ChannelRecord {
    ich_id: String,
    channel_type: String,
    address: String,
    owner_l2_name: Option<String>,
    enabled: bool,
    /// The namespace the address lives in, fixed when the channel is created: the tenant of the
    /// node that saw it, or the installation-wide scope for a Fluxbee Cloud account's email. Every
    /// lookup key uses it, never the ILK's current tenant, so charging an ILK to another tenant
    /// moves no key (docs/ilk-tenant-model-v1.md §2.1). Every record carries it: one that arrives
    /// without it is refused.
    scope: String,
}

/// A change of the tenant an ILK is charged to, for the history table.
#[derive(Debug, Clone, PartialEq)]
struct TenantChange {
    ilk_id: String,
    from_tenant_id: String,
    to_tenant_id: String,
    changed_by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct IlkRecord {
    ilk_id: String,
    ilk_type: String,
    registration_status: String,
    tenant_id: String,
    identification: Value,
    definition: Value,
    channels: Vec<ChannelRecord>,
    deleted_at_ms: Option<u64>,
    /// Why it is marked: `direct`, its own delete, or for a system ILK `retired: node` or
    /// `retired: hive` (`RETIRED_REASON_PREFIX`).
    #[serde(default)]
    deleted_reason: Option<String>,
    /// A virtual person: a Digital Executive, a `human` ILK born only by ILK_CREATE_VIRTUAL
    /// (docs/digital-executive-v1-design.md §3). It takes no merge (§3.1), and its channels only
    /// from the IOs that work for it, in the installation's scope
    /// (docs/digital-executive-v1-stage-4.md §1.2). `virtual` on the wire, and only when true, so a
    /// record or a delta from a binary that predates it reads as a person.
    #[serde(
        default,
        rename = "virtual",
        skip_serializing_if = "std::ops::Not::not"
    )]
    is_virtual: bool,
    /// The person this ILK works for, its ILK (`ilk:<uuid>`), and the ILK's role to that person:
    /// `conscious`, `channel`, `agent`, `connector` or `capability`
    /// (docs/digital-executive-v1-stage-2.md §1.1; a `capability` with no person is one of every
    /// ED of its tenant, docs/digital-executive-v1-stage-3.md §2). Replicated
    /// from the primary like any field, and projected into the identity SHM (version 7). `None` for
    /// an ILK that works for nobody, until `ILK_SET_WORKS_FOR` sets them on the primary. Absent on
    /// the wire when `None`, so a record or a delta from a binary that predates them reads as
    /// working for nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    works_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    work_role: Option<String>,
    /// A person's document (docs/digital-executive-v1-stage-2.md §1.2): a JSON object of
    /// `"schema": 1`, set by `ILK_SET_DOCUMENT` on the primary, and `document_hash`, the SHA-256
    /// (64 lowercase hex) of its canonical bytes (`check_person_document`), which are the bytes of
    /// its file in the people folder (`document_file_name`). The identity SHM carries the
    /// hash's first 8 bytes. `None` for an ILK without one; absent on the wire when `None`, so a
    /// record or a delta from a binary that predates them reads as having none. Replicated from the
    /// primary like any field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    document_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AliasRecord {
    canonical_ilk_id: String,
    expires_at_ms: u64,
}

#[derive(Debug, Default, Clone)]
struct IdentityStore {
    tenants: HashMap<String, TenantRecord>,
    ilks: HashMap<String, IlkRecord>,
    // (channel_type_lower, address_lower, tenant_id_lower) -> ilk_id
    ich_lookup: HashMap<(String, String, String), String>,
    aliases: HashMap<String, AliasRecord>,
    /// Fluxbee Cloud account emails the scope migration could not move to the installation-wide
    /// scope because several people hold them (lowercased). Provisioning one answers
    /// ACCOUNT_AMBIGUOUS until the operator resolves it (docs/ilk-tenant-model-v1.md §2.1).
    ambiguous_account_emails: HashSet<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct IdentitySyncRequest {
    operation: String,
    /// Set on the publish stream's request (`SYNC_OP_PUBLISH`): the publishing replica's hive, the
    /// one it authenticated as, whose system ILKs alone its frames may carry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hive_id: Option<String>,
}

/// The publish stream's frame (`SYNC_OP_PUBLISH_SYSTEM_ILKS`), every
/// `IDENTITY_PUBLISH_SYSTEM_ILKS_SECS`: the replica's hive's SY nodes' system ILKs, active and
/// retired, as its seed writes them (`IdentityStore::seeded_system_ilks`, FINDINGS A-385). The
/// primary takes what changed and removes nothing because of one (`replica_system_ilks_to_take`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityPublishSystemIlks {
    operation: String,
    seq: u64,
    ilks: Vec<IlkRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct IdentityDeltaAck {
    operation: String,
    seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AliasSnapshotRecord {
    old_ilk_id: String,
    canonical_ilk_id: String,
    expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityFullSyncChunk {
    version: u32,
    operation: String,
    chunk: u32,
    total_chunks: u32,
    tenants: Vec<TenantRecord>,
    ilks: Vec<IlkRecord>,
    aliases: Vec<AliasSnapshotRecord>,
}

#[derive(Debug, Serialize, Deserialize)]
struct IdentitySyncError {
    status: String,
    error_code: String,
    message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IdentityDelta {
    TenantUpsert {
        tenant: TenantRecord,
    },
    /// Purge of a tenant (its ilks go as IlkDelete first). Primary-only.
    TenantDelete {
        tenant_id: String,
    },
    IlkUpsert {
        ilk: IlkRecord,
    },
    IlkDelete {
        ilk_id: String,
    },
    AliasUpsert {
        alias: AliasSnapshotRecord,
    },
    AliasDelete {
        old_ilk_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityDeltaEnvelope {
    version: u32,
    operation: String,
    seq: u64,
    delta: IdentityDelta,
}

impl IdentityStore {
    fn tenant_child_count(&self, tenant_id: &str) -> usize {
        self.tenants
            .values()
            .filter(|entry| entry.sponsor_tenant_id.as_deref() == Some(tenant_id))
            .count()
    }

    fn tenant_ilk_count(&self, tenant_id: &str) -> usize {
        self.ilks
            .values()
            .filter(|ilk| ilk.deleted_at_ms.is_none() && ilk.tenant_id == tenant_id)
            .count()
    }

    fn tenant_summary_value(&self, tenant: &TenantRecord) -> Value {
        let child_count = self.tenant_child_count(&tenant.tenant_id);
        let ilk_count = self.tenant_ilk_count(&tenant.tenant_id);
        // What is charged to it: people (not marked) and node identities (docs/ilk-tenant-model-v1.md
        // §2.4, what Fluxbee Cloud reads).
        let people_count = self.tenant_people(&tenant.tenant_id).len();
        let node_count = self.tenant_node_ilks(&tenant.tenant_id).len();
        let is_root = tenant.sponsor_tenant_id.is_none();
        let is_sponsor = child_count > 0;
        json!({
            "tenant_id": tenant.tenant_id,
            "name": tenant.name,
            "domain": tenant.domain,
            "status": tenant.status,
            "settings": tenant.settings,
            "sponsor_tenant_id": tenant.sponsor_tenant_id,
            "child_count": child_count,
            "ilk_count": ilk_count,
            "people_count": people_count,
            "node_count": node_count,
            "is_root": is_root,
            "is_sponsor": is_sponsor,
            "deleted_at_ms": tenant.deleted_at_ms,
        })
    }

    fn find_tenant_by_hint(
        &self,
        name: &str,
        domain: Option<&str>,
    ) -> Option<(TenantRecord, &'static str)> {
        let normalized_domain = normalize_tenant_domain(domain);
        if let Some(expected_domain) = normalized_domain.as_deref() {
            let mut tenant_ids: Vec<&String> = self.tenants.keys().collect();
            tenant_ids.sort_unstable();
            for tenant_id in tenant_ids {
                let Some(tenant) = self.tenants.get(tenant_id) else {
                    continue;
                };
                if normalize_tenant_domain(tenant.domain.as_deref()).as_deref()
                    == Some(expected_domain)
                {
                    return Some((tenant.clone(), "domain"));
                }
            }
        }

        let normalized_name = normalize_tenant_name(name);
        let mut tenant_ids: Vec<&String> = self.tenants.keys().collect();
        tenant_ids.sort_unstable();
        for tenant_id in tenant_ids {
            let Some(tenant) = self.tenants.get(tenant_id) else {
                continue;
            };
            if normalize_tenant_name(&tenant.name) == normalized_name {
                return Some((tenant.clone(), "name"));
            }
        }

        None
    }

    fn get_ilk_payload(
        &self,
        requested_ilk_id: &str,
        tenant_scope: Option<&str>,
    ) -> Result<Value, String> {
        let requested_ilk_id = requested_ilk_id.trim();
        if requested_ilk_id.is_empty() {
            return Err("INVALID_REQUEST".to_string());
        }
        let _ = parse_prefixed_uuid(requested_ilk_id, "ilk")?;

        let alias = self.aliases.get(requested_ilk_id).cloned();
        let canonical_ilk_id = alias
            .as_ref()
            .map(|entry| entry.canonical_ilk_id.clone())
            .unwrap_or_else(|| requested_ilk_id.to_string());

        let Some(mut ilk) = self.ilks.get(&canonical_ilk_id).cloned() else {
            return Err("NOT_FOUND".to_string());
        };
        // A legal entity's document, its structure, may pass a frame (1 MiB): ILK_GET names its
        // hash, and LEGAL_ENTITY_GET reads it in pages (docs/digital-executive-v1-layer-3.md §14).
        if ilk.ilk_type == ILK_TYPE_LEGAL_ENTITY {
            ilk.document = None;
        }
        if let Some(scope) = tenant_scope.map(str::trim).filter(|v| !v.is_empty()) {
            if ilk.tenant_id != scope {
                return Err("NOT_FOUND".to_string());
            }
        }

        let tenant = self.tenants.get(&ilk.tenant_id).cloned();
        let merged_aliases: Vec<Value> = self
            .aliases
            .iter()
            .filter(|&(_old_ilk_id, entry)| entry.canonical_ilk_id == canonical_ilk_id)
            .map(|(old_ilk_id, entry)| {
                json!({
                    "old_ilk_id": old_ilk_id,
                    "canonical_ilk_id": entry.canonical_ilk_id,
                    "expires_at_ms": entry.expires_at_ms,
                })
            })
            .collect();

        Ok(json!({
            "status": "ok",
            "ilk_id": canonical_ilk_id,
            "queried_ilk_id": requested_ilk_id,
            "canonical_ilk_id": canonical_ilk_id,
            "alias_resolved": requested_ilk_id != ilk.ilk_id,
            "queried_alias": alias.as_ref().map(|entry| json!({
                "old_ilk_id": requested_ilk_id,
                "canonical_ilk_id": entry.canonical_ilk_id,
                "expires_at_ms": entry.expires_at_ms,
            })),
            "merged_aliases": merged_aliases,
            "pending_signup": ilk.deleted_at_ms.is_none() && is_pending_signup(&ilk),
            "ilk": ilk,
            "tenant": tenant,
        }))
    }

    /// Every ILK, or only the pending signups (`pending_only`): a temporary person holding a Fluxbee
    /// Cloud account's key, wherever it is charged, deleted tenants included (docs/ilk-tenant-model-v1.md
    /// D11). In the order of their ids, and asked for a page (`limit`, `cursor`), one page of them
    /// within half a frame, with `next_cursor` while ILKs follow and `total` (FINDINGS A-198).
    /// Each page builds every row in memory and skips to its cursor, so a listing read in pages
    /// costs its rows once per page: cheap for the identities one hive holds, and simpler than a
    /// sorted index kept beside the store.
    fn list_ilks_payload(
        &self,
        include_deleted: bool,
        pending_only: bool,
        page: &PageAsk,
    ) -> Value {
        let mut ilk_ids: Vec<&String> = self.ilks.keys().collect();
        ilk_ids.sort_unstable();

        let ilks: Vec<(String, Value)> = ilk_ids
            .into_iter()
            .filter_map(|ilk_id| {
                let ilk = self.ilks.get(ilk_id)?;
                if ilk.deleted_at_ms.is_some() && !include_deleted {
                    return None;
                }
                let pending_signup = ilk.deleted_at_ms.is_none() && is_pending_signup(ilk);
                if pending_only && !pending_signup {
                    return None;
                }
                let tenant = self.tenants.get(&ilk.tenant_id);
                let display_name =
                    identification_str(&ilk.identification, "display_name").map(str::to_string);
                let node_name =
                    identification_str(&ilk.identification, "node_name").map(str::to_string);
                Some(json!({
                    "ilk_id": ilk.ilk_id,
                    "ilk_type": ilk.ilk_type,
                    "registration_status": ilk.registration_status,
                    "tenant_id": ilk.tenant_id,
                    "tenant_name": tenant.map(|entry| entry.name.clone()),
                    "display_name": display_name,
                    "node_name": node_name,
                    "definition_present": agent_definition_present(&ilk.definition),
                    "pending_signup": pending_signup,
                    "channel_count": ilk.channels.len(),
                    "channels": ilk.channels.iter().map(|channel| json!({
                        "ich_id": channel.ich_id,
                        "channel_type": channel.channel_type,
                        "address": channel.address,
                        "scope": channel_scope(channel),
                        "owner_l2_name": channel.owner_l2_name,
                        "enabled": channel.enabled,
                    })).collect::<Vec<_>>(),
                    "deleted_at_ms": ilk.deleted_at_ms,
                    "deleted_reason": ilk.deleted_reason,
                }))
                // `virtual` only on a virtual person's row, whom it works for only on the row of an
                // ILK that works for someone, and a person's document's hash only on the row of a
                // person who has one, as its record carries them. The document itself is ILK_GET's.
                .map(|mut row| {
                    if ilk.is_virtual {
                        row["virtual"] = Value::Bool(true);
                    }
                    if let Some(works_for) = &ilk.works_for {
                        row["works_for"] = json!(works_for);
                    }
                    if let Some(work_role) = &ilk.work_role {
                        row["work_role"] = json!(work_role);
                    }
                    if let Some(document_hash) = &ilk.document_hash {
                        row["document_hash"] = json!(document_hash);
                    }
                    row
                })
                .map(|row| (ilk_id.to_string(), row))
            })
            .collect();

        let page =
            mesh_reply::list_page(ilks, page, mesh_reply::LIST_PAGE_MAX_BYTES, |id, cursor| {
                id > cursor
            });
        let count = page.rows.len();
        page.into_answer("ilks", json!({ "status": "ok", "count": count }))
    }

    fn get_tenant_payload(&self, tenant_id: &str) -> Result<Value, String> {
        let tenant_id = tenant_id.trim();
        if tenant_id.is_empty() {
            return Err("INVALID_REQUEST".to_string());
        }
        let _ = parse_prefixed_uuid(tenant_id, "tnt")?;
        let Some(tenant) = self.tenants.get(tenant_id).cloned() else {
            return Err("TENANT_NOT_FOUND".to_string());
        };

        let sponsor = tenant
            .sponsor_tenant_id
            .as_ref()
            .and_then(|sponsor_id| self.tenants.get(sponsor_id).cloned());
        let child_count = self.tenant_child_count(tenant_id);
        let ilk_count = self.tenant_ilk_count(tenant_id);
        let people_count = self.tenant_people(tenant_id).len();
        let node_count = self.tenant_node_ilks(tenant_id).len();
        let is_root = tenant.sponsor_tenant_id.is_none();
        let is_sponsor = child_count > 0;
        let mut child_tenants: Vec<TenantRecord> = self
            .tenants
            .values()
            .filter(|entry| entry.sponsor_tenant_id.as_deref() == Some(tenant_id))
            .cloned()
            .collect();
        child_tenants.sort_by(|a, b| a.tenant_id.cmp(&b.tenant_id));
        let children: Vec<Value> = child_tenants
            .iter()
            .map(|entry| self.tenant_summary_value(entry))
            .collect();

        Ok(json!({
            "status": "ok",
            "tenant_id": tenant_id,
            "tenant": tenant,
            "sponsor": sponsor,
            "child_count": child_count,
            "ilk_count": ilk_count,
            "people_count": people_count,
            "node_count": node_count,
            "is_root": is_root,
            "is_sponsor": is_sponsor,
            "children": children,
        }))
    }

    /// `exclude_root` leaves the genesis tenant out: Fluxbee Cloud manages every tenant but that one
    /// (docs/ilk-tenant-model-v1.md §2.4). In the order of their ids, and asked for a page, one page
    /// of them as `list_ilks_payload` gives (FINDINGS A-198).
    fn list_tenants_payload(
        &self,
        include_deleted: bool,
        exclude_root: bool,
        page: &PageAsk,
    ) -> Value {
        let mut tenant_ids: Vec<&String> = self.tenants.keys().collect();
        tenant_ids.sort_unstable();

        let tenants: Vec<(String, Value)> = tenant_ids
            .into_iter()
            .filter_map(|tenant_id| {
                let tenant = self.tenants.get(tenant_id)?;
                if tenant.deleted_at_ms.is_some() && !include_deleted {
                    return None;
                }
                if exclude_root && tenant.tenant_id == DEFAULT_ROOT_TENANT_ID {
                    return None;
                }
                Some((tenant.tenant_id.clone(), self.tenant_summary_value(tenant)))
            })
            .collect();

        let page = mesh_reply::list_page(
            tenants,
            page,
            mesh_reply::LIST_PAGE_MAX_BYTES,
            |id, cursor| id > cursor,
        );
        let count = page.rows.len();
        page.into_answer("tenants", json!({ "status": "ok", "count": count }))
    }

    fn find_active_ilk_by_identification_key(&self, key: &str, expected: &str) -> Option<String> {
        let expected = expected.trim();
        if expected.is_empty() {
            return None;
        }
        self.ilks.iter().find_map(|(ilk_id, ilk)| {
            if ilk.deleted_at_ms.is_some() {
                return None;
            }
            let value = ilk
                .identification
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            if value == Some(expected) {
                Some(ilk_id.clone())
            } else {
                None
            }
        })
    }

    /// The ilk of `tenant_id` that holds `email`, which is unique within a tenant (the scope of
    /// its DB index): the active one, or with `deleted` a marked one that keeps it reserved. Only
    /// `identification.email`, the vouched one, holds an email: a `claimed_email` holds nothing.
    fn ilk_holding_email(&self, tenant_id: &str, email: &str, deleted: bool) -> Option<String> {
        let email = email.trim();
        if email.is_empty() {
            return None;
        }
        self.ilks
            .values()
            .find(|ilk| {
                ilk.deleted_at_ms.is_some() == deleted
                    && ilk.tenant_id == tenant_id
                    && identification_str(&ilk.identification, "email") == Some(email)
            })
            .map(|ilk| ilk.ilk_id.clone())
    }

    /// Whether `address`, of `channel_type`, is free for the ED `except` (or for a new one, with
    /// `None`) in every form an address takes in the installation
    /// (docs/digital-executive-v1-stage-4.md §1.1): a channel of that type with that address, in
    /// any scope (an ED's address in the installation's, a person's in a tenant's); and for an
    /// email, a Fluxbee Cloud login (the `cloud` channel in the installation's scope) and a vouched
    /// email (`identification.email`) in any tenant. Letter case never counts. A marked holder
    /// keeps it reserved until it is purged (`ILK_DELETED`, as `check_channel_free` answers first);
    /// an active one answers `ADDRESS_TAKEN`, whose detail names the form, never the address
    /// (FINDINGS A-232).
    fn check_address_free(
        &self,
        channel_type: &str,
        address: &str,
        except: Option<&str>,
    ) -> Result<(), String> {
        self.check_address_free_of(channel_type, address, except, |_| true)
    }

    /// An ED's email is held by that ED alone (docs/digital-executive-v1-stage-4.md §1.1). Its
    /// inbox is read by its conscious, an LLM: a proof code sent there can be asked back from it
    /// (docs/digital-executive-v1-design.md §3.1). So no one else takes it: neither a Fluxbee
    /// Cloud signup (FINDINGS A-378), whose proof code would go there, nor a person's registration
    /// in any tenant, the ED's own included (FINDINGS A-376), which no merge into the ED follows
    /// either. `check_address_free` against the EDs alone: an ED that holds `email` as its email
    /// channel or as its vouched email, in any letter case, answers `ADDRESS_TAKEN`, a marked one
    /// `ILK_DELETED`. Who else holds it is the caller's rule: a person's vouched email is unique
    /// within its tenant only, and a Cloud login is one account.
    fn check_email_not_an_eds(&self, email: &str) -> Result<(), String> {
        self.check_address_free_of(EMAIL_CHANNEL, email, None, |ilk| ilk.is_virtual)
    }

    /// `check_address_free` against the holders `counts` takes, and no other.
    fn check_address_free_of(
        &self,
        channel_type: &str,
        address: &str,
        except: Option<&str>,
        counts: impl Fn(&IlkRecord) -> bool,
    ) -> Result<(), String> {
        let channel_type = channel_type.trim().to_ascii_lowercase();
        let address = address.trim().to_ascii_lowercase();
        let email = channel_type == EMAIL_CHANNEL;
        let form_held = |ilk: &IlkRecord| -> Option<&'static str> {
            for channel in &ilk.channels {
                let (held_type, held_address, held_scope) = channel_key(channel);
                if held_address != address {
                    continue;
                }
                let installation = held_scope == INSTALLATION_SCOPE;
                if held_type == channel_type {
                    return Some(if installation {
                        "another ILK holds the address in the installation's scope: an ED's address"
                    } else {
                        "another ILK holds the address as a channel of a tenant's scope"
                    });
                }
                if email && installation && is_cloud_account_channel(&held_type) {
                    return Some("the address is a Fluxbee Cloud login");
                }
            }
            (email
                && identification_str(&ilk.identification, "email")
                    .is_some_and(|vouched| vouched.eq_ignore_ascii_case(&address)))
            .then_some("the address is a person's vouched email")
        };
        let holders = || {
            self.ilks
                .values()
                .filter(|ilk| except != Some(ilk.ilk_id.as_str()) && counts(ilk))
                .filter_map(|ilk| form_held(ilk).map(|form| (ilk, form)))
        };
        if holders().any(|(ilk, _)| ilk.deleted_at_ms.is_some()) {
            return Err(lifecycle_error(
                "ILK_DELETED",
                "a marked ILK keeps the address reserved until it is purged",
            ));
        }
        match holders().map(|(_, form)| form).next() {
            Some(form) => Err(lifecycle_error(ADDRESS_TAKEN, form)),
            None => Ok(()),
        }
    }

    /// ILK_PROVISION's first two steps (docs/digital-executive-v1-stage-4.md §1.3): the ILK an
    /// address names in the installation's scope. First an ED's address, of any type: the key
    /// (type, address, installation scope) that a virtual person holds; then, for an email, a
    /// Fluxbee Cloud login: the `cloud` key with that address that a person holds. A marked holder
    /// of either keeps it reserved (`ILK_DELETED`). Any other holder of such a key is neither (a
    /// temporary that an IO of the root tenant, whose scope it is, provisioned; a node's own
    /// `cloud` channel) and is passed over, so the lookup goes on in the request's own scope.
    fn installation_holder_of(
        &self,
        channel_type: &str,
        address: &str,
    ) -> Result<Option<String>, String> {
        let ed_key = canonical_ich_key(channel_type, address, INSTALLATION_SCOPE);
        if let Some(ed) = self.installation_key_holder(&ed_key, |ilk| ilk.is_virtual)? {
            return Ok(Some(ed));
        }
        if !is_email_channel(channel_type) {
            return Ok(None);
        }
        let login_key = canonical_ich_key(CLOUD_ACCOUNT_CHANNEL, address, INSTALLATION_SCOPE);
        self.installation_key_holder(&login_key, |ilk| ilk.ilk_type.trim() == "human")
    }

    /// The active ILK of the kind `is_kind` that holds `key`, or `ILK_DELETED` when a marked one of
    /// that kind keeps it reserved.
    fn installation_key_holder(
        &self,
        key: &(String, String, String),
        is_kind: impl Fn(&IlkRecord) -> bool,
    ) -> Result<Option<String>, String> {
        if let Some(holder) = self.ich_lookup.get(key) {
            if self
                .ilks
                .get(holder)
                .is_some_and(|ilk| ilk.deleted_at_ms.is_none() && is_kind(ilk))
            {
                return Ok(Some(holder.clone()));
            }
        }
        let reserved = self.ilks.values().any(|ilk| {
            ilk.deleted_at_ms.is_some()
                && is_kind(ilk)
                && ilk
                    .channels
                    .iter()
                    .any(|channel| channel_key(channel) == *key)
        });
        if reserved {
            return Err("ILK_DELETED".to_string());
        }
        Ok(None)
    }

    /// ILK_PROVISION's fourth step (docs/digital-executive-v1-stage-4.md §1.3): the active person
    /// of `tenant_id` whose vouched email (`identification.email`) is `address`, in any letter
    /// case. An email is unique within a tenant in one spelling, so two spellings may each have
    /// one: the lowest id answers, never the map's order.
    fn vouched_email_holder(&self, tenant_id: &str, address: &str) -> Option<String> {
        let address = address.trim();
        if address.is_empty() {
            return None;
        }
        self.ilks
            .values()
            .filter(|ilk| {
                ilk.deleted_at_ms.is_none()
                    && ilk.ilk_type.trim() == "human"
                    && ilk.tenant_id == tenant_id
                    && identification_str(&ilk.identification, "email")
                        .is_some_and(|email| email.eq_ignore_ascii_case(address))
            })
            .map(|ilk| ilk.ilk_id.clone())
            .min()
    }

    /// ILK_PROVISION's answer for an ILK it found, as it is: its status and its tenant, nothing
    /// created.
    fn provision_answer(&self, ilk_id: &str) -> Value {
        let ilk = self.ilks.get(ilk_id);
        json!({
            "status": "ok",
            "ilk_id": ilk_id,
            "registration_status": ilk.map(|ilk| ilk.registration_status.as_str()),
            "tenant_id": ilk.map(|ilk| ilk.tenant_id.as_str()),
            "created": false,
        })
    }

    fn with_default_tenant() -> Self {
        let mut out = Self::default();
        out.ensure_default_root_tenant();
        out
    }

    fn ensure_default_root_tenant(&mut self) -> bool {
        match self.tenants.get_mut(DEFAULT_ROOT_TENANT_ID) {
            Some(tenant) => {
                let mut changed = false;
                if tenant.name != DEFAULT_DEFAULT_TENANT_NAME {
                    tenant.name = DEFAULT_DEFAULT_TENANT_NAME.to_string();
                    changed = true;
                }
                if tenant.status != "active" {
                    tenant.status = "active".to_string();
                    changed = true;
                }
                if tenant.domain.is_some() {
                    tenant.domain = None;
                    changed = true;
                }
                if tenant.settings != json!({}) {
                    tenant.settings = json!({});
                    changed = true;
                }
                if tenant.sponsor_tenant_id.is_some() {
                    tenant.sponsor_tenant_id = None;
                    changed = true;
                }
                changed
            }
            None => {
                self.tenants.insert(
                    DEFAULT_ROOT_TENANT_ID.to_string(),
                    TenantRecord {
                        deleted_at_ms: None,
                        tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                        name: DEFAULT_DEFAULT_TENANT_NAME.to_string(),
                        domain: None,
                        status: "active".to_string(),
                        settings: json!({}),
                        sponsor_tenant_id: None,
                    },
                );
                true
            }
        }
    }

    fn default_tenant_id(&self) -> Option<String> {
        if self.tenants.contains_key(DEFAULT_ROOT_TENANT_ID) {
            return Some(DEFAULT_ROOT_TENANT_ID.to_string());
        }
        None
    }

    /// Seeds the deterministic system ILK of each SY node this release runs on the hive
    /// (`system_nodes_for_hive`, `seeded_system_ilk`), the root tenant first: a marked one comes
    /// back unmarked, so a release that runs a node again un-marks its ILK. Then retires the ILKs of
    /// this hive's nodes the release no longer runs there (`retire_dropped_system_ilks`, FINDINGS
    /// A-191). The records it changed, which the primary persists; a replica publishes its hive's
    /// system ILKs to the primary on its own beat (`seeded_system_ilks`).
    fn ensure_system_ilks_from_hive(&mut self, hive: &HiveFile) -> Vec<IlkRecord> {
        self.ensure_default_root_tenant();
        let nodes = system_nodes_for_hive(hive);
        let mut changed = Vec::new();
        for base_name in &nodes {
            let next = seeded_system_ilk(base_name, &hive.hive_id);
            let needs_upsert = self
                .ilks
                .get(&next.ilk_id)
                .map(|existing| {
                    existing.ilk_type != next.ilk_type
                        || existing.registration_status != next.registration_status
                        || existing.tenant_id != next.tenant_id
                        || existing.identification != next.identification
                        || existing.deleted_at_ms.is_some()
                })
                .unwrap_or(true);
            if needs_upsert {
                self.ilks.insert(next.ilk_id.clone(), next.clone());
                changed.push(next);
            }
        }
        changed.extend(self.retire_dropped_system_ilks(&hive.hive_id, &nodes, now_epoch_ms()));
        changed
    }

    /// Marks retired (FINDINGS A-191) each system ILK seeded for `hive_id` (`seeded_system_node`)
    /// whose node `runs`, the release's SY nodes for that hive, no longer names: a node a release
    /// dropped, as 0.1.79 dropped SY.policy. The mark is the delete model's: the ILK leaves every
    /// lookup and the identity SHM, its rows stay, and nothing purges it but the operator. Only
    /// `hive_id`'s ILKs, never another hive's; and none when `runs` is empty or lacks SY.identity,
    /// which is no list of this release for a hive SY.identity runs on. The records it marked.
    fn retire_dropped_system_ilks(
        &mut self,
        hive_id: &str,
        runs: &[String],
        now_ms: u64,
    ) -> Vec<IlkRecord> {
        if !runs.iter().any(|node| node == IDENTITY_NODE_BASE_NAME) {
            tracing::warn!(
                hive_id,
                nodes = ?runs,
                "the release's SY nodes for this hive are empty or lack SY.identity: no system ILK is retired"
            );
            return Vec::new();
        }
        let mut dropped: Vec<(String, String)> = self
            .ilks
            .values()
            .filter(|ilk| ilk.deleted_at_ms.is_none())
            .filter_map(|ilk| {
                let node = seeded_system_node(ilk, hive_id)?;
                (!runs.iter().any(|run| run == node))
                    .then(|| (ilk.ilk_id.clone(), node.to_string()))
            })
            .collect();
        dropped.sort_unstable();
        let marked: Vec<IlkRecord> = dropped
            .iter()
            .filter_map(|(ilk_id, _)| self.mark_ilk_unchecked(ilk_id, RETIRED_REASON_NODE, now_ms))
            .collect();
        if !marked.is_empty() {
            let nodes: Vec<&str> = dropped.iter().map(|(_, node)| node.as_str()).collect();
            tracing::info!(
                hive_id,
                nodes = ?nodes,
                "retired the system ILKs of the SY nodes this release no longer runs on this hive"
            );
        }
        marked
    }

    /// ILK_PROVISION: find the ILK that holds (channel, address, scope), or mint a temporary one
    /// charged to the request's tenant. Answers `{ilk_id, registration_status, tenant_id,
    /// created}`. A temporary that a shared scope finds charged to another tenant (an abandoned
    /// Cloud signup) is charged to the requesting tenant instead, and the change is returned for
    /// the history table, so an abandoned signup never locks an email out.
    ///
    /// Every provision but the Cloud relay's of an account (the `cloud` channel in the
    /// installation's scope) looks the sender up in order first (docs/digital-executive-v1-stage-4.md
    /// §1.3): an ED's address of any type, then for an email a Fluxbee Cloud login
    /// (`installation_holder_of`); the key in the request's scope, as before; then for an email the
    /// person of the request's tenant whose vouched email it is (`vouched_email_holder`). A holder
    /// found by the other steps is answered as it is: no move between tenants, nothing written.
    /// The relay's account provision of an ED's email is refused before anything else of its path
    /// (`check_email_not_an_eds`: `ADDRESS_TAKEN`, or `ILK_DELETED` for a marked ED).
    fn provision_temporary_ilk(
        &mut self,
        req: IlkProvisionRequest,
        caller: Option<&str>,
        cloud_relay: &str,
    ) -> Result<(Value, Option<TenantChange>), String> {
        let _ = parse_prefixed_uuid(&req.ich_id, "ich")?;
        validate_non_empty("channel_type", &req.channel_type)?;
        validate_non_empty("address", &req.address)?;
        validate_max_len("channel_type", &req.channel_type, ICH_CHANNEL_TYPE_MAX_LEN)?;
        validate_max_len("address", &req.address, ICH_ADDRESS_MAX_LEN)?;

        let ilk_type = match req.ilk_type.as_deref().map(str::trim) {
            Some(value) if !value.is_empty() => {
                validate_provision_ilk_type(value)?;
                value.to_string()
            }
            _ => "human".to_string(),
        };

        let tenant_id = req
            .tenant_id
            .clone()
            .or_else(|| self.default_tenant_id())
            .ok_or_else(|| "missing default tenant".to_string())?;
        let _ = parse_prefixed_uuid(&tenant_id, "tnt")?;
        if self.tenant_is_deleted(&tenant_id) {
            return Err("TENANT_DELETED".to_string());
        }
        let scope = resolve_channel_scope(
            &req.channel_type,
            req.scope.as_deref(),
            &tenant_id,
            caller,
            cloud_relay,
        )?;
        let key = canonical_ich_key(&req.channel_type, &req.address, &scope);
        // A Fluxbee Cloud account's key: the `cloud` channel in the installation-wide scope.
        let account_key =
            scope == INSTALLATION_SCOPE && is_cloud_account_channel(&req.channel_type);
        if account_key {
            // No signup takes an ED's email (FINDINGS A-378), whether a signup holds the key
            // already or not.
            self.check_email_not_an_eds(&req.address)?;
        } else if let Some(holder) = self.installation_holder_of(&req.channel_type, &req.address)? {
            return Ok((self.provision_answer(&holder), None));
        }
        if account_key
            && self
                .ambiguous_account_emails
                .contains(&req.address.trim().to_ascii_lowercase())
        {
            return Err("ACCOUNT_AMBIGUOUS".to_string());
        }
        if let Some(raw) = req.phone.as_deref() {
            self.check_provision_phone(raw, account_key, &key, &tenant_id, &req.address)?;
        }
        if let Some(existing) = self.ich_lookup.get(&key).cloned() {
            let mut change = None;
            if let Some(ilk) = self.ilks.get_mut(&existing) {
                // A node's own `cloud` channel answers no signup of a person.
                if account_key && ilk_type == "human" && ilk.ilk_type.trim() != "human" {
                    return Err("CLOUD_CHANNEL_RESERVED".to_string());
                }
                // The installation-wide scope is the only one shared across tenants: a temporary
                // there is an abandoned signup, and the relay's next signup of that email charges
                // it to the tenant asking. A complete account keeps its tenant (reassigning it is
                // ILK_SET_TENANT).
                if account_key
                    && caller.map(str::trim) == Some(cloud_relay)
                    && ilk.tenant_id != tenant_id
                    && ilk.registration_status == "temporary"
                    && ilk.ilk_type.trim() == "human"
                {
                    change = Some(TenantChange {
                        ilk_id: existing.clone(),
                        from_tenant_id: ilk.tenant_id.clone(),
                        to_tenant_id: tenant_id.clone(),
                        changed_by: caller.unwrap_or("SY.identity").to_string(),
                    });
                    ilk.tenant_id = tenant_id.clone();
                }
            }
            let (status, charged_to) = self
                .ilks
                .get(&existing)
                .map(|ilk| (ilk.registration_status.clone(), ilk.tenant_id.clone()))
                .unwrap_or_else(|| ("temporary".to_string(), tenant_id.clone()));
            return Ok((
                json!({
                    "status": "ok",
                    "ilk_id": existing,
                    "registration_status": status,
                    "tenant_id": charged_to,
                    "created": false,
                }),
                change,
            ));
        }
        if !account_key && is_email_channel(&req.channel_type) {
            if let Some(holder) = self.vouched_email_holder(&tenant_id, &req.address) {
                return Ok((self.provision_answer(&holder), None));
            }
        }

        if self
            .deleted_ilk_holding_channel(&req.channel_type, &req.address, &scope)
            .is_some()
        {
            return Err("ILK_DELETED".to_string());
        }
        self.check_ich_id_free(&req.ich_id, &[])?;
        let ilk_id = format!("ilk:{}", Uuid::new_v4());

        let ilk = IlkRecord {
            ilk_id: ilk_id.clone(),
            ilk_type,
            registration_status: "temporary".to_string(),
            tenant_id: tenant_id.clone(),
            identification: json!({}),
            definition: json!({}),
            channels: vec![ChannelRecord {
                ich_id: req.ich_id,
                channel_type: req.channel_type,
                address: req.address,
                owner_l2_name: None,
                enabled: false,
                scope,
            }],
            deleted_at_ms: None,
            deleted_reason: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document: None,
            document_hash: None,
        };
        self.ich_lookup.insert(key, ilk_id.clone());
        self.ilks.insert(ilk_id.clone(), ilk);

        Ok((
            json!({
                "status": "ok",
                "ilk_id": ilk_id,
                "registration_status": "temporary",
                "tenant_id": tenant_id,
                "created": true,
            }),
            None,
        ))
    }

    /// Nobody registers into the root tenant (operator decision 2026-10-02): it holds the system
    /// and its nodes, never a person. A registration is a person's when it says `human` or when
    /// the ilk it registers is a human one, such as the temporary a root-tenant IO node
    /// provisioned for someone who wrote in: provisioning there still works, and that person
    /// stays temporary. Node ilks (`agent`) still register in the root tenant.
    fn registers_a_person_into_the_root_tenant(&self, req: &IlkRegisterRequest) -> bool {
        req.tenant_id == DEFAULT_ROOT_TENANT_ID
            && (req.ilk_type.trim() == "human"
                || self
                    .ilks
                    .get(&req.ilk_id)
                    .is_some_and(|ilk| ilk.ilk_type.trim() == "human"))
    }

    /// ILK_CREATE_VIRTUAL: a Digital Executive's ILK (docs/digital-executive-v1-stage-1.md §1.2). A
    /// person (`human`, `complete`) with the `virtual` flag, charged to `tenant_id`, born with its
    /// name and company and no channel but its email. The tenant must take registrations, as
    /// ILK_REGISTER's does, and is never the root one, which holds no person. Answers `{ilk_id,
    /// tenant_id, virtual, email?}`, and whether it created the person.
    ///
    /// With `email` (docs/digital-executive-v1-stage-4.md §1.1), the email that identifies it,
    /// trimmed and lowercased (`identifying_email`): no other ILK may hold it in any form an address
    /// takes (`check_address_free`, `ADDRESS_TAKEN`, or `ILK_DELETED` while a marked one keeps it).
    /// It is kept twice: as its `identification.email`, the vouched email the registration rules
    /// guard, and as its `email` channel in the installation's scope, enabled and owned by no IO
    /// until the IO that works for it takes it over (`add_virtual_channel`). The channel's id is
    /// the one an IO derives for it, `stable_ich_id("email", email, INSTALLATION_SCOPE)`.
    ///
    /// With `ilk_id` the person is born with that id, and the call is idempotent
    /// (docs/digital-executive-v1-stage-2.md §1.3): an active virtual person with that id, of the same
    /// tenant and with the same names and email (none being the same as none), answers the same,
    /// created nothing; any other holder of the id (another tenant's person, other names or another
    /// email, a person who is not virtual, a node, a marked ILK, an alias of a merge) answers
    /// `ILK_ID_TAKEN`, and the request's values are not repeated. Everything is checked before
    /// anything changes.
    fn create_virtual_person(
        &mut self,
        req: IlkCreateVirtualRequest,
    ) -> Result<(Value, bool), String> {
        let tenant_id = req.tenant_id.trim().to_string();
        let _ = parse_prefixed_uuid(&tenant_id, "tnt")?;
        let display_name = req.display_name.trim();
        if display_name.is_empty() {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "display_name must not be empty",
            ));
        }
        // The SHM keeps a display name in 128 bytes and would cut a longer one, maybe inside a
        // character: refuse it instead, and the company with the same bound.
        if display_name.len() > VIRTUAL_PERSON_NAME_MAX_BYTES {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "display_name must be at most 128 bytes",
            ));
        }
        let company_name = req
            .company_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if company_name.is_some_and(|value| value.len() > VIRTUAL_PERSON_NAME_MAX_BYTES) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "company_name must be at most 128 bytes",
            ));
        }
        let requested_ilk_id = req.ilk_id.as_deref().map(str::trim);
        if requested_ilk_id.is_some_and(|ilk_id| !is_canonical_id(ilk_id, "ilk")) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "ilk_id must be ilk:<uuid>, the uuid lowercase and hyphenated",
            ));
        }
        let email = req.email.as_deref().map(identifying_email).transpose()?;
        let Some(tenant) = self.tenants.get(&tenant_id) else {
            return Err("INVALID_TENANT".to_string());
        };
        if tenant.deleted_at_ms.is_some() {
            return Err("TENANT_DELETED".to_string());
        }
        if tenant.status.eq_ignore_ascii_case("pending") {
            return Err("TENANT_PENDING".to_string());
        }
        if tenant.status.eq_ignore_ascii_case("suspended") {
            return Err("TENANT_SUSPENDED".to_string());
        }
        if tenant_id == DEFAULT_ROOT_TENANT_ID {
            return Err("TENANT_ROOT_NOT_REGISTRABLE".to_string());
        }
        let answer = |ilk_id: &str| {
            let mut answer = json!({
                "status": "ok",
                "ilk_id": ilk_id,
                "tenant_id": tenant_id,
                "virtual": true,
            });
            if let Some(email) = &email {
                answer["email"] = json!(email);
            }
            answer
        };
        let ilk_id = match requested_ilk_id {
            Some(ilk_id) => {
                if let Some(holder) = self.ilks.get(ilk_id) {
                    let same_person = holder.is_virtual
                        && holder.deleted_at_ms.is_none()
                        && holder.ilk_type == "human"
                        && holder.tenant_id == tenant_id
                        && identification_str(&holder.identification, "display_name")
                            == Some(display_name)
                        && identification_str(&holder.identification, "company_name")
                            == company_name
                        && identification_str(&holder.identification, "email") == email.as_deref();
                    if same_person {
                        return Ok((answer(ilk_id), false));
                    }
                    return Err(lifecycle_error(
                        ILK_ID_TAKEN,
                        "another ILK holds the ilk_id, or a virtual person of another tenant, with other names or another email",
                    ));
                }
                if self.aliases.contains_key(ilk_id) {
                    return Err(lifecycle_error(
                        ILK_ID_TAKEN,
                        "the ilk_id is a merged ILK's, which an alias still names",
                    ));
                }
                ilk_id.to_string()
            }
            None => format!("ilk:{}", Uuid::new_v4()),
        };
        let mut identification = Map::new();
        identification.insert("display_name".to_string(), json!(display_name));
        if let Some(company_name) = company_name {
            identification.insert("company_name".to_string(), json!(company_name));
        }
        let mut channels = Vec::new();
        if let Some(email) = &email {
            self.check_address_free(EMAIL_CHANNEL, email, None)?;
            // The id an IO derives for the address (`register_own_address` in io-common), so the
            // IO's ILK_ADD_CHANNEL names this same channel when it takes it over.
            let ich_id = fluxbee_sdk::stable_ich_id(EMAIL_CHANNEL, email, INSTALLATION_SCOPE)
                .map_err(|_| {
                    lifecycle_error("INVALID_REQUEST", "email must be one non-empty address")
                })?;
            self.check_ich_id_free(&ich_id, &[])?;
            identification.insert("email".to_string(), json!(email));
            channels.push(ChannelRecord {
                ich_id,
                channel_type: EMAIL_CHANNEL.to_string(),
                address: email.clone(),
                owner_l2_name: None,
                enabled: true,
                scope: INSTALLATION_SCOPE.to_string(),
            });
        }
        for channel in &channels {
            self.ich_lookup.insert(channel_key(channel), ilk_id.clone());
        }
        self.ilks.insert(
            ilk_id.clone(),
            IlkRecord {
                ilk_id: ilk_id.clone(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: tenant_id.clone(),
                identification: Value::Object(identification),
                definition: json!({}),
                channels,
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: true,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        Ok((answer(&ilk_id), true))
    }

    fn register_ilk(
        &mut self,
        mut req: IlkRegisterRequest,
        merge_alias_ttl_secs: u64,
    ) -> Result<Value, String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        let _ = parse_prefixed_uuid(&req.tenant_id, "tnt")?;
        validate_ilk_type(&req.ilk_type)?;
        // A person's phone is a channel of theirs, never their identification (layer 3's §14, step
        // 2's contract, point 1): taken out here, and added to whoever the registration lands on.
        let phone = take_registration_phone(&mut req.identification, &req.ilk_type)?;
        // A registration of the ILK itself replaces its identification whole, and a virtual
        // person's is SY.admin's to give (ILK_CREATE_VIRTUAL), never a frontdesk's or a node's.
        if self.ilks.get(&req.ilk_id).is_some_and(|ilk| ilk.is_virtual) {
            return Err(virtual_refusal(
                MSG_ILK_REGISTER,
                "a virtual person is never registered again",
            ));
        }
        let Some(target_tenant) = self.tenants.get(&req.tenant_id) else {
            return Err("INVALID_TENANT".to_string());
        };
        if target_tenant.deleted_at_ms.is_some() {
            return Err("TENANT_DELETED".to_string());
        }
        // Only an active tenant takes registrations.
        if target_tenant.status.eq_ignore_ascii_case("pending") {
            return Err("TENANT_PENDING".to_string());
        }
        if target_tenant.status.eq_ignore_ascii_case("suspended") {
            return Err("TENANT_SUSPENDED".to_string());
        }
        if self.registers_a_person_into_the_root_tenant(&req) {
            return Err("TENANT_ROOT_NOT_REGISTRABLE".to_string());
        }
        // Only a person has an email. A node registered with one would hold that address in its
        // tenant, and the answers would tell which addresses are taken.
        if req.ilk_type.trim() != "human"
            && ["email", "claimed_email"].iter().any(|key| {
                req.identification
                    .get(*key)
                    .is_some_and(|value| !identification_value_is_empty(value))
            })
        {
            return Err(lifecycle_error(
                "INVALID_IDENTIFICATION",
                "only a person's registration carries an email",
            ));
        }
        // The seed's source is the seeded system ILKs' alone (FINDINGS A-386): a record that names
        // it reads as one (`is_well_known_system_ilk`), which a delete, a restore, a purge and its
        // tenant's purge then refuse. Refused before the registration changes anything, a merge's
        // included, which would fill it into the holder's identification.
        if identification_str(&req.identification, "source") == Some(SYSTEM_ILK_SOURCE) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "identification.source names the seeded system ILKs: only SY.identity's seed writes it",
            ));
        }
        // Keys of a marked ilk stay reserved until purge, in the scope of their unique index:
        // node_name across the mesh, email within its tenant.
        if let Some(node_name) = identification_str(&req.identification, "node_name") {
            if self
                .find_active_ilk_by_identification_key("node_name", node_name)
                .is_none()
                && self
                    .deleted_ilk_holding_identification("node_name", node_name)
                    .is_some()
            {
                return Err("ILK_DELETED".to_string());
            }
        }
        // Only a vouched email is a key. A `claimed_email` registers as plain data: it neither
        // merges nor collides, so the person completes whether or not someone holds it.
        if let Some(email) = identification_str(&req.identification, "email").map(str::to_string) {
            // An ED's, in any tenant, vouches nobody else, nor merges anyone into the ED (FINDINGS
            // A-376); `check_merge_source` is the net under every merge.
            self.check_email_not_an_eds(&email)?;
            match self.ilk_holding_email(&req.tenant_id, &email, false) {
                // The email is already registered in this tenant: the person is known.
                Some(holder) if holder != req.ilk_id => {
                    return self.merge_registration(req, holder, phone, merge_alias_ttl_secs);
                }
                Some(_) => {}
                None => {
                    if self
                        .ilk_holding_email(&req.tenant_id, &email, true)
                        .is_some()
                    {
                        return Err("ILK_DELETED".to_string());
                    }
                }
            }
        }

        let requested_ilk_id = req.ilk_id.clone();
        let node_name = req
            .identification
            .get("node_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string());
        let canonical_ilk_id = node_name
            .as_deref()
            .and_then(|name| self.find_active_ilk_by_identification_key("node_name", name))
            .unwrap_or_else(|| requested_ilk_id.clone());
        if let Some(phone) = &phone {
            self.check_phone_free(&req.tenant_id, phone, &[canonical_ilk_id.as_str()])?;
        }

        match self.ilks.get_mut(&canonical_ilk_id) {
            Some(existing) => {
                if existing.deleted_at_ms.is_some() {
                    return Err("ILK_NOT_FOUND".to_string());
                }
                // Never let ILK_REGISTER mutate/downgrade a system ilk (minted
                // only by ensure_system_ilks_from_hive). Closes the node_name-match
                // hijack where a register could overwrite e.g. SY.vault@hive —
                // breaking that service's root-pool access/routing. (F-08)
                if existing.ilk_type.trim() == "system" {
                    return Err("SYSTEM_ILK_PROTECTED".to_string());
                }
                // Nor the ILK a node name lands on, if it were a virtual person's.
                if existing.is_virtual {
                    return Err(virtual_refusal(
                        MSG_ILK_REGISTER,
                        "a virtual person is never registered again",
                    ));
                }
                // An ILK's tenant changes only through ILK_SET_TENANT, which records it and takes
                // people only: a node is born and dies in its tenant (D6), its temporary included.
                if existing.tenant_id != req.tenant_id {
                    return Err("INVALID_TENANT_TRANSITION".to_string());
                }
                existing.ilk_type = req.ilk_type;
                existing.tenant_id = req.tenant_id.clone();
                existing.registration_status = "complete".to_string();
                // A registration of the ilk itself is an update: its identification is replaced
                // whole (last write wins).
                existing.identification = req.identification;
            }
            None => {
                self.ilks.insert(
                    canonical_ilk_id.clone(),
                    IlkRecord {
                        ilk_id: canonical_ilk_id.clone(),
                        ilk_type: req.ilk_type,
                        registration_status: "complete".to_string(),
                        tenant_id: req.tenant_id.clone(),
                        identification: req.identification,
                        definition: json!({}),
                        channels: Vec::new(),
                        deleted_at_ms: None,
                        deleted_reason: None,
                        is_virtual: false,
                        works_for: None,
                        work_role: None,
                        document: None,
                        document_hash: None,
                    },
                );
            }
        }
        if let Some(phone) = phone {
            self.put_person_phones(&canonical_ilk_id, &[phone], true)?;
        }

        Ok(json!({
            "status": "ok",
            "ilk_id": canonical_ilk_id,
            "tenant_id": req.tenant_id,
            "registration_status": "complete",
            "merged": false,
        }))
    }

    /// ILK_REGISTER with an email that `holder_id` already has in the same tenant: the person is
    /// already registered. Their temporary ilk merges into `holder_id` (the same merge as
    /// ILK_ADD_CHANNEL `merge_from_ilk_id`), and the registration only fills the identification
    /// fields `holder_id` has empty: a value already there is kept. Validates before it mutates.
    /// The holder is never a virtual person: `register_ilk` refuses an ED's email first
    /// (`check_email_not_an_eds`).
    fn merge_registration(
        &mut self,
        req: IlkRegisterRequest,
        holder_id: String,
        phone: Option<String>,
        merge_alias_ttl_secs: u64,
    ) -> Result<Value, String> {
        let Some(source) = self.ilks.get(&req.ilk_id) else {
            // A new ilk cannot take an email someone in the tenant already has.
            return Err("DUPLICATE_EMAIL".to_string());
        };
        if source.deleted_at_ms.is_some() {
            return Err("ILK_NOT_FOUND".to_string());
        }
        if source.ilk_type.trim() == "system" {
            return Err("SYSTEM_ILK_PROTECTED".to_string());
        }
        // Only a temporary human of this same tenant merges: a complete ilk keeps its channels,
        // and a merge never moves a channel to another tenant.
        let holder_is_human = self
            .ilks
            .get(&holder_id)
            .is_some_and(|holder| holder.ilk_type == "human");
        if req.ilk_type.trim() != "human"
            || !holder_is_human
            || source.registration_status != "temporary"
            || source.tenant_id != req.tenant_id
        {
            return Err("DUPLICATE_EMAIL".to_string());
        }
        if let Some(phone) = &phone {
            self.check_phone_free(
                &req.tenant_id,
                phone,
                &[holder_id.as_str(), req.ilk_id.as_str()],
            )?;
        }
        self.merge_temporary_ilk(&req.ilk_id, &holder_id, merge_alias_ttl_secs)?;
        if let Some(phone) = phone {
            self.put_person_phones(&holder_id, &[phone], true)?;
        }
        let holder = self
            .ilks
            .get_mut(&holder_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        fill_missing_identification(&mut holder.identification, &req.identification);
        Ok(json!({
            "status": "ok",
            "ilk_id": holder_id,
            "tenant_id": holder.tenant_id,
            "registration_status": holder.registration_status,
            "merged": true,
            "merged_from_ilk_id": req.ilk_id,
        }))
    }

    /// Can the temporary `old_ilk_id` merge into `canonical_ilk_id`?
    fn check_merge_source(&self, old_ilk_id: &str, canonical_ilk_id: &str) -> Result<(), String> {
        let _ = parse_prefixed_uuid(old_ilk_id, "ilk")?;
        if old_ilk_id == canonical_ilk_id {
            return Err("INVALID_MERGE_SOURCE".to_string());
        }
        let source = self
            .ilks
            .get(old_ilk_id)
            .ok_or_else(|| "INVALID_MERGE_SOURCE".to_string())?;
        // Every merge passes here, whatever path asked for it: none joins a virtual person, in or
        // out (docs/digital-executive-v1-design.md §3.1). Its callers refuse first with their own
        // action's name; this is the net under them.
        if source.is_virtual
            || self
                .ilks
                .get(canonical_ilk_id)
                .is_some_and(|canonical| canonical.is_virtual)
        {
            return Err(virtual_refusal(
                "merge",
                "a virtual person takes no merge, in or out",
            ));
        }
        if source.deleted_at_ms.is_some() || source.registration_status != "temporary" {
            return Err("INVALID_MERGE_SOURCE".to_string());
        }
        match self.ilks.get(canonical_ilk_id) {
            // Both charged to the same tenant, as merge_registration requires: joining identities
            // across tenants needs its own explicit step (docs/ilk-tenant-model-v1.md §2.1).
            Some(canonical) if canonical.deleted_at_ms.is_none() => {
                if canonical.tenant_id != source.tenant_id {
                    return Err("ILK_TENANT_MISMATCH".to_string());
                }
                Ok(())
            }
            _ => Err("ILK_NOT_FOUND".to_string()),
        }
    }

    /// Merge the temporary `old_ilk_id` into `canonical_ilk_id`: its channels MOVE to the
    /// canonical ilk (their lookups follow), and it stays as an alias of it for
    /// `merge_alias_ttl_secs`, after which the alias GC marks it deleted. Validates before it
    /// mutates.
    fn merge_temporary_ilk(
        &mut self,
        old_ilk_id: &str,
        canonical_ilk_id: &str,
        merge_alias_ttl_secs: u64,
    ) -> Result<(), String> {
        self.check_merge_source(old_ilk_id, canonical_ilk_id)?;
        let Some(source) = self.ilks.get_mut(old_ilk_id) else {
            return Err("INVALID_MERGE_SOURCE".to_string());
        };
        let moved = std::mem::take(&mut source.channels);
        for channel in &moved {
            self.ich_lookup
                .insert(channel_key(channel), canonical_ilk_id.to_string());
        }
        if let Some(canonical) = self.ilks.get_mut(canonical_ilk_id) {
            for channel in moved {
                if !canonical
                    .channels
                    .iter()
                    .any(|existing| existing.ich_id == channel.ich_id)
                {
                    canonical.channels.push(channel);
                }
            }
        }

        let ttl_ms = merge_alias_ttl_secs.saturating_mul(1000);
        let expires_at_ms = now_epoch_ms().saturating_add(ttl_ms);
        self.aliases.insert(
            old_ilk_id.to_string(),
            AliasRecord {
                canonical_ilk_id: canonical_ilk_id.to_string(),
                expires_at_ms,
            },
        );
        Ok(())
    }

    /// The alias a merge left for `old_ilk_id`, as it is persisted and replicated.
    fn alias_snapshot(&self, old_ilk_id: &str) -> Option<AliasSnapshotRecord> {
        self.aliases
            .get(old_ilk_id)
            .map(|alias| AliasSnapshotRecord {
                old_ilk_id: old_ilk_id.to_string(),
                canonical_ilk_id: alias.canonical_ilk_id.clone(),
                expires_at_ms: alias.expires_at_ms,
            })
    }

    fn add_channel(
        &mut self,
        req: IlkAddChannelRequest,
        owner_l2_name: Option<&str>,
        merge_alias_ttl_secs: u64,
        cloud_relay: &str,
    ) -> Result<Value, String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        validate_channel_input(&req.channel)?;
        let normalized_owner_l2_name = normalize_optional_owner_l2_name(owner_l2_name)?;
        // SY.cloud adds its own door channel to its own system ILK, and nothing else: no other
        // target, no merge (docs/io-to-sy-v1.md §2, decision 5; FINDINGS A-387 left a system ILK
        // as a target unguarded for the others).
        if owner_l2_name.map(str::trim) == Some(cloud_relay)
            && (req.ilk_id != deterministic_system_ilk_id(cloud_relay)
                || req.merge_from_ilk_id.is_some())
        {
            return Err(lifecycle_error(
                "UNAUTHORIZED",
                "SY.cloud adds a channel to its own ILK alone, and merges nothing",
            ));
        }
        let target_tenant_id = self
            .ilks
            .get(&req.ilk_id)
            .map(|ilk| ilk.tenant_id.clone())
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        // No merge joins a virtual person, in or out (docs/digital-executive-v1-stage-1.md §2.1):
        // a merge into one is refused by `check_merge_source` below, as every merge is.
        if let Some(old_ilk) = req.merge_from_ilk_id.as_deref() {
            if self.ilks.get(old_ilk).is_some_and(|ilk| ilk.is_virtual) {
                return Err(virtual_refusal(
                    MSG_ILK_ADD_CHANNEL,
                    "a virtual person is never merged into another ILK",
                ));
            }
        }
        // A virtual person's channels are its own IOs' addresses, in the installation's scope
        // (docs/digital-executive-v1-stage-4.md §1.2).
        if req.merge_from_ilk_id.is_none()
            && self.ilks.get(&req.ilk_id).is_some_and(|ilk| ilk.is_virtual)
        {
            return self.add_virtual_channel(req, normalized_owner_l2_name);
        }
        // An ED's email is no one else's (FINDINGS A-383): as a person's email channel or Fluxbee
        // Cloud login, in any tenant, it is refused (ADDRESS_TAKEN), as a signup and a
        // registration refuse it.
        if is_email_channel(&req.channel.channel_type)
            || is_cloud_account_channel(&req.channel.channel_type)
        {
            self.check_email_not_an_eds(&req.channel.address)?;
        }
        let scope = resolve_channel_scope(
            &req.channel.channel_type,
            req.channel.scope.as_deref(),
            &target_tenant_id,
            owner_l2_name,
            cloud_relay,
        )?;
        let canonical_ilk_id = req.ilk_id.clone();
        let response_ich_id = req.channel.ich_id.clone();
        // The ILKs this request joins: the target, and a merge's source.
        let mut joined = vec![canonical_ilk_id.as_str()];
        joined.extend(req.merge_from_ilk_id.as_deref());
        let key = canonical_ich_key(&req.channel.channel_type, &req.channel.address, &scope);
        self.check_channel_free(&key, &joined)?;

        match self.ilks.get(&canonical_ilk_id) {
            Some(target) if target.deleted_at_ms.is_none() => {}
            _ => return Err("ILK_NOT_FOUND".to_string()),
        }
        if let Some(old_ilk) = req.merge_from_ilk_id.as_deref() {
            self.check_merge_source(old_ilk, &canonical_ilk_id)?;
            // A Fluxbee Cloud account moves with the relay or a frontdesk only: a tenant's IO
            // node must not carry an abandoned signup's email onto an ILK it names.
            let io_node = owner_l2_name
                .map(str::trim)
                .is_some_and(|caller| caller.starts_with("IO.") && caller != cloud_relay);
            let holds_account = self.ilks.get(old_ilk).is_some_and(|source| {
                source
                    .channels
                    .iter()
                    .any(|channel| is_cloud_account_channel(&channel.channel_type))
            });
            if io_node && holds_account {
                return Err("CLOUD_CHANNEL_RESERVED".to_string());
            }
        }
        self.check_ich_id_free(&req.channel.ich_id, &joined)?;
        let target = self
            .ilks
            .get_mut(&canonical_ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;

        self.ich_lookup.insert(key, canonical_ilk_id.clone());

        let already = target
            .channels
            .iter()
            .any(|c| c.ich_id == req.channel.ich_id);
        if !already {
            target.channels.push(ChannelRecord {
                ich_id: req.channel.ich_id,
                channel_type: req.channel.channel_type,
                address: req.channel.address,
                owner_l2_name: normalized_owner_l2_name.clone(),
                enabled: false,
                scope,
            });
        }

        if let Some(old_ilk) = req.merge_from_ilk_id.as_deref() {
            self.merge_temporary_ilk(old_ilk, &canonical_ilk_id, merge_alias_ttl_secs)?;
        }

        Ok(json!({
            "status": "ok",
            "ilk_id": canonical_ilk_id,
            "ich_id": response_ich_id,
            "owner_l2_name": normalized_owner_l2_name,
            "enabled": false,
            "change_reason": req.change_reason,
        }))
    }

    /// ILK_ADD_CHANNEL to a virtual person, with no merge (docs/digital-executive-v1-stage-4.md
    /// §1.2): an address that an IO carries for its ED. In this order, each refusal before anything
    /// changes:
    /// - the ED is active (`ILK_NOT_FOUND`);
    /// - the caller is one of its channel IOs: its own ILK, found by the router-stamped node name
    ///   (`identification.node_name`), works for the ED with the role `channel`. Anyone else, the
    ///   frontdesk included, answers `NOT_ITS_CHANNEL`: an ED takes no channel in a tenant's scope;
    /// - no `cloud` channel (`CLOUD_CHANNEL_RESERVED`): an ED holds no Fluxbee Cloud account;
    /// - the scope is the installation's, which an unnamed one means (`INVALID_SCOPE` otherwise);
    /// - the address is the ED's alone in the installation, as its identifying email is
    ///   (`check_address_free`: `ADDRESS_TAKEN`, or `ILK_DELETED` while a marked ILK keeps it);
    /// - a new channel id is nobody's (`check_ich_id_free`, `ICH_ID_CONFLICT`).
    ///
    /// A key the ED already holds (its identifying email, or the IO's call again) is taken over:
    /// its owner becomes the caller and its id the request's, and it keeps whether it is enabled;
    /// no second record is made for one key. Another address is a new channel, enabled once its IO
    /// asks (`ICH_SET_ENABLED`), as every channel added is. Answers as ILK_ADD_CHANNEL does, with
    /// the record's id, owner and state.
    fn add_virtual_channel(
        &mut self,
        req: IlkAddChannelRequest,
        caller: Option<String>,
    ) -> Result<Value, String> {
        let ed = req.ilk_id.as_str();
        match self.ilks.get(ed) {
            Some(target) if target.deleted_at_ms.is_none() => {}
            _ => return Err("ILK_NOT_FOUND".to_string()),
        }
        let its_channel_io = caller
            .as_deref()
            .and_then(|caller| self.find_active_ilk_by_identification_key("node_name", caller))
            .and_then(|node| self.ilks.get(&node))
            .is_some_and(|node| {
                node.works_for.as_deref() == Some(ed)
                    && node.work_role.as_deref() == Some(WORK_ROLE_CHANNEL)
            });
        if !its_channel_io {
            return Err(lifecycle_error(
                NOT_ITS_CHANNEL,
                "a virtual person takes a channel only from an IO whose ILK works for it as its channel",
            ));
        }
        if is_cloud_account_channel(&req.channel.channel_type) {
            return Err("CLOUD_CHANNEL_RESERVED".to_string());
        }
        if req
            .channel
            .scope
            .as_deref()
            .map(str::trim)
            .is_some_and(|scope| !scope.is_empty() && scope != INSTALLATION_SCOPE)
        {
            return Err(lifecycle_error(
                "INVALID_SCOPE",
                "a virtual person's channel lives in the installation's scope, the root tenant's id",
            ));
        }
        self.check_address_free(&req.channel.channel_type, &req.channel.address, Some(ed))?;
        let key = canonical_ich_key(
            &req.channel.channel_type,
            &req.channel.address,
            INSTALLATION_SCOPE,
        );
        let held = self.ilks[ed]
            .channels
            .iter()
            .position(|channel| channel_key(channel) == key);
        let same_id =
            held.is_some_and(|index| self.ilks[ed].channels[index].ich_id == req.channel.ich_id);
        if !same_id {
            self.check_ich_id_free(&req.channel.ich_id, &[])?;
        }
        let target = self
            .ilks
            .get_mut(ed)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        let record = match held {
            Some(index) => {
                let channel = &mut target.channels[index];
                channel.owner_l2_name = caller;
                channel.ich_id = req.channel.ich_id.clone();
                channel.clone()
            }
            None => {
                let channel = ChannelRecord {
                    ich_id: req.channel.ich_id.clone(),
                    channel_type: req.channel.channel_type.clone(),
                    address: req.channel.address.clone(),
                    owner_l2_name: caller,
                    enabled: false,
                    scope: INSTALLATION_SCOPE.to_string(),
                };
                target.channels.push(channel.clone());
                channel
            }
        };
        self.ich_lookup.insert(key, ed.to_string());
        Ok(json!({
            "status": "ok",
            "ilk_id": ed,
            "ich_id": record.ich_id,
            "owner_l2_name": record.owner_l2_name,
            "enabled": record.enabled,
            "change_reason": req.change_reason,
        }))
    }

    fn update_ilk(&mut self, req: IlkUpdateRequest) -> Result<Value, String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;

        let tenant_id = match self.ilks.get(&req.ilk_id) {
            Some(entry) if entry.deleted_at_ms.is_none() => entry.tenant_id.clone(),
            _ => return Err("ILK_NOT_FOUND".to_string()),
        };
        // A node's own channels, and a virtual person is none: its channels come from the IOs that
        // work for it (`add_virtual_channel`, docs/digital-executive-v1-stage-4.md §1.2).
        if self.ilks.get(&req.ilk_id).is_some_and(|ilk| ilk.is_virtual) {
            return Err(virtual_refusal(
                MSG_ILK_UPDATE,
                "a virtual person takes its channels only from the IOs that work for it",
            ));
        }
        // The orchestrator adds a node's own channels: they live in the node's tenant, a Fluxbee
        // Cloud account is never one of them, and none is another ILK's. All checked before
        // anything changes.
        for ch in &req.add_channels {
            validate_channel_input(ch)?;
            if is_cloud_account_channel(&ch.channel_type) {
                return Err("CLOUD_CHANNEL_RESERVED".to_string());
            }
            if ch
                .scope
                .as_deref()
                .map(str::trim)
                .is_some_and(|scope| scope != tenant_id)
            {
                return Err("INVALID_SCOPE".to_string());
            }
            self.check_ich_id_free(&ch.ich_id, &[req.ilk_id.as_str()])?;
            self.check_channel_free(
                &canonical_ich_key(&ch.channel_type, &ch.address, &tenant_id),
                &[req.ilk_id.as_str()],
            )?;
        }

        let entry = self
            .ilks
            .get_mut(&req.ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        for ch in &req.add_channels {
            let key = canonical_ich_key(&ch.channel_type, &ch.address, &entry.tenant_id);
            self.ich_lookup.insert(key, req.ilk_id.clone());
            let exists = entry.channels.iter().any(|c| c.ich_id == ch.ich_id);
            if !exists {
                entry.channels.push(ChannelRecord {
                    ich_id: ch.ich_id.clone(),
                    channel_type: ch.channel_type.clone(),
                    address: ch.address.clone(),
                    owner_l2_name: None,
                    enabled: false,
                    scope: entry.tenant_id.clone(),
                });
            }
        }

        Ok(json!({
            "status": "ok",
            "ilk_id": req.ilk_id,
            "change_reason": req.change_reason,
        }))
    }

    fn set_ilk_definition(&mut self, req: IlkSetDefinitionRequest) -> Result<Value, String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        let entry = self
            .ilks
            .get_mut(&req.ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        if entry.deleted_at_ms.is_some() {
            return Err("ILK_NOT_FOUND".to_string());
        }
        if entry.ilk_type != "agent" {
            return Err("INVALID_ILK_TYPE".to_string());
        }
        let normalized = normalize_agent_definition(&req.definition)?;
        entry.definition = normalized.clone();
        Ok(json!({
            "status": "ok",
            "ilk_id": req.ilk_id,
            "definition": normalized,
        }))
    }

    /// ILK_SET_WORKS_FOR (docs/digital-executive-v1-stage-2.md §1.1): whom a node's ILK works for,
    /// and its role. The ILK is an active `agent`, a node's (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`). A
    /// person and a role set it: the person is an active `human`, real or virtual, of the ILK's own
    /// tenant (`PERSON_NOT_FOUND`, `INVALID_ILK_TYPE`, `TENANT_MISMATCH`). The role `capability`
    /// alone may name no person: a capability of every ED of the ILK's tenant
    /// (docs/digital-executive-v1-stage-3.md §2). Two nulls clear it. A role that is not
    /// `conscious`, `channel`, `agent`, `connector` or `capability`, a person without a role and any
    /// other role without a person answer `INVALID_REQUEST`. It checks everything before it changes
    /// anything. Answers `{ilk_id, works_for, work_role}`, and whether the record changed: the same
    /// relation again changes nothing.
    fn set_ilk_works_for(&mut self, req: &IlkSetWorksForRequest) -> Result<(Value, bool), String> {
        let ilk_id = req.ilk_id.as_str();
        let _ = parse_prefixed_uuid(ilk_id, "ilk")?;
        let works_for = req.works_for.as_deref();
        let work_role = req.work_role.as_deref();
        if work_role.is_some_and(|role| ilk_work_role_code(role).is_none()) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "work_role must be conscious, channel, agent, connector, capability or null",
            ));
        }
        match (works_for, work_role) {
            (Some(_), None) => {
                return Err(lifecycle_error(
                    "INVALID_REQUEST",
                    "works_for names a person, so work_role must name the ILK's role to it",
                ))
            }
            (None, Some(role)) if role != WORK_ROLE_CAPABILITY => {
                return Err(lifecycle_error(
                    "INVALID_REQUEST",
                    "work_role needs works_for, the person it is a role to; only a capability \
                     may work for nobody, for every ED of its tenant",
                ))
            }
            _ => {}
        }
        if works_for.is_some_and(|person| !is_canonical_id(person, "ilk")) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "works_for must be ilk:<uuid>, the uuid lowercase and hyphenated, or null",
            ));
        }
        let target = match self.ilks.get(ilk_id) {
            Some(target) if target.deleted_at_ms.is_none() => target,
            _ => return Err("ILK_NOT_FOUND".to_string()),
        };
        if target.ilk_type != "agent" {
            return Err(lifecycle_error(
                "INVALID_ILK_TYPE",
                "only a node's ILK (agent) works for a person",
            ));
        }
        if let Some(person_id) = works_for {
            let person = match self.ilks.get(person_id) {
                Some(person) if person.deleted_at_ms.is_none() => person,
                _ => {
                    return Err(lifecycle_error(
                        PERSON_NOT_FOUND,
                        "works_for names no active ILK",
                    ))
                }
            };
            if person.ilk_type != "human" {
                return Err(lifecycle_error(
                    "INVALID_ILK_TYPE",
                    "works_for must name a person (human), real or virtual",
                ));
            }
            if person.tenant_id != target.tenant_id {
                return Err(lifecycle_error(
                    TENANT_MISMATCH,
                    "works_for names a person of another tenant than the ILK's",
                ));
            }
        }
        let changed =
            target.works_for.as_deref() != works_for || target.work_role.as_deref() != work_role;
        if changed {
            if let Some(target) = self.ilks.get_mut(ilk_id) {
                target.works_for = works_for.map(str::to_string);
                target.work_role = work_role.map(str::to_string);
            }
        }
        Ok((
            json!({
                "status": "ok",
                "ilk_id": ilk_id,
                "works_for": works_for,
                "work_role": work_role,
            }),
            changed,
        ))
    }

    /// ILK_SET_DOCUMENT's checks (docs/digital-executive-v1-stage-2.md §1.2), which change nothing:
    /// exactly one of `document` and `settings`; the ILK is an active `human`, real or virtual
    /// (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`); settings change the document it holds
    /// (`document_with_settings`); and the document passes `check_person_document`. The document's
    /// canonical value, bytes and hash, and whether it is a new version: the same document again
    /// (the same hash) is none.
    fn prepare_person_document(&self, req: IlkSetDocumentRequest) -> Result<IlkDocument, String> {
        let (ilk_id, change) = req.change()?;
        let _ = parse_prefixed_uuid(&ilk_id, "ilk")?;
        let person = match self.ilks.get(&ilk_id) {
            Some(person) if person.deleted_at_ms.is_none() => person,
            _ => return Err("ILK_NOT_FOUND".to_string()),
        };
        if person.ilk_type != "human" {
            return Err(lifecycle_error(
                "INVALID_ILK_TYPE",
                "only a person (human), real or virtual, has a document",
            ));
        }
        let document = match change {
            DocumentChange::Whole(document) => document,
            DocumentChange::Settings(settings) => {
                document_with_settings(person.document.as_ref(), &settings)?
            }
        };
        let (document, bytes) = check_person_document(&document)?;
        let hash = sha256_hex_of(&bytes);
        let changed = person.document_hash.as_deref() != Some(hash.as_str());
        Ok(IlkDocument {
            ilk_id,
            file_prefix: PERSON_FILE_PREFIX,
            document,
            bytes,
            hash,
            changed,
        })
    }

    /// Writes a checked document into its person's record (`prepare_person_document`).
    fn apply_person_document(&mut self, document: &IlkDocument) {
        if let Some(person) = self.ilks.get_mut(&document.ilk_id) {
            person.document = Some(document.document.clone());
            person.document_hash = Some(document.hash.clone());
        }
    }

    // ---- The legal entity (docs/digital-executive-v1-layer-3.md §3 to §5, §14 step 1) ----
    // Fluxbee Cloud writes it (SY.admin stamps the tenant Cloud claims): its name, then one
    // position at a time; identity applies each change to the whole and checks the whole (§5),
    // and refuses the change, with each rule it breaks, when it fails.

    /// The tenant a legal entity's request names: canonical, known, not marked, not the root one.
    fn legal_entity_tenant<'a>(&self, tenant_id: &'a str) -> Result<&'a str, String> {
        let _ = parse_prefixed_uuid(tenant_id, "tnt")?;
        let Some(tenant) = self.tenants.get(tenant_id) else {
            return Err("TENANT_NOT_FOUND".to_string());
        };
        if tenant.deleted_at_ms.is_some() {
            return Err("TENANT_DELETED".to_string());
        }
        if tenant_id == DEFAULT_ROOT_TENANT_ID {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "the root tenant holds the system and has no legal entity",
            ));
        }
        Ok(tenant_id)
    }

    /// The tenant's legal entity, its record and its structure (`LEGAL_ENTITY_NOT_FOUND` when it
    /// has none yet).
    fn legal_entity_of(
        &self,
        tenant_id: &str,
    ) -> Result<(&IlkRecord, LegalEntityDocument), String> {
        let ilk_id = fluxbee_sdk::legal_entity_ilk_id(tenant_id);
        let record = self
            .ilks
            .get(&ilk_id)
            .filter(|ilk| ilk.ilk_type == ILK_TYPE_LEGAL_ENTITY && ilk.deleted_at_ms.is_none())
            .ok_or_else(|| {
                lifecycle_error(
                    LEGAL_ENTITY_NOT_FOUND,
                    "the tenant has no legal entity yet: name it first (set_legal_entity)",
                )
            })?;
        let structure = record
            .document
            .clone()
            .and_then(|document| serde_json::from_value::<LegalEntityDocument>(document).ok())
            .ok_or_else(|| {
                lifecycle_error(
                    "INTERNAL",
                    "the legal entity's document does not read as a structure",
                )
            })?;
        Ok((record, structure))
    }

    /// Whether `ilk_id` is a member a position may hold (§5): an active registered person of the
    /// tenant, a human with an email or an ED, never an agent, nor an ILK merged into another. A
    /// holder that stops being one reads as nobody (§5: its position reads as vacant).
    fn is_structure_member(&self, tenant_id: &str, ilk_id: &str) -> bool {
        self.ilks.get(ilk_id).is_some_and(|ilk| {
            ilk.deleted_at_ms.is_none()
                && ilk.ilk_type == "human"
                && ilk.tenant_id == tenant_id
                && ilk.registration_status == "complete"
                && !self.aliases.contains_key(ilk_id)
                && (ilk.is_virtual || identification_str(&ilk.identification, "email").is_some())
        })
    }

    /// Whether a position's holder is a member who is an ED.
    fn holder_is_an_ed(&self, tenant_id: &str, holder: &PositionHolder) -> bool {
        self.is_structure_member(tenant_id, &holder.ilk)
            && self.ilks.get(&holder.ilk).is_some_and(|ilk| ilk.is_virtual)
    }

    /// The positions whose holder is an ED with no filled position above it (§5): up the chain of
    /// `reports_to`, no position held by a member. A position held by a holder who is gone is
    /// vacant. A cycle ends the walk.
    fn eds_without_boss(
        &self,
        tenant_id: &str,
        structure: &LegalEntityDocument,
    ) -> std::collections::BTreeSet<String> {
        let by_id: HashMap<&str, &Position> = structure
            .positions
            .iter()
            .map(|position| (position.id.as_str(), position))
            .collect();
        let mut out = std::collections::BTreeSet::new();
        for position in &structure.positions {
            let Some(holder) = &position.holder else {
                continue;
            };
            if !self.holder_is_an_ed(tenant_id, holder) {
                continue;
            }
            let mut seen = HashSet::from([position.id.as_str()]);
            let mut above = position.reports_to.as_deref();
            let mut boss = false;
            while let Some(id) = above {
                if !seen.insert(id) {
                    break;
                }
                let Some(up) = by_id.get(id) else {
                    break;
                };
                if up
                    .holder
                    .as_ref()
                    .is_some_and(|holder| self.is_structure_member(tenant_id, &holder.ilk))
                {
                    boss = true;
                    break;
                }
                above = up.reports_to.as_deref();
            }
            if !boss {
                out.insert(position.id.clone());
            }
        }
        out
    }

    /// What `after` breaks of §5, each rule with what fails, as `CODE: detail`: a `reports_to` or
    /// an approver that names no position, positions in a cycle, a responsibility id two
    /// responsibilities share, the written position's holder who is no member (`written`), and an
    /// ED left with no filled position above: the written position's, or one that had a boss
    /// `before`. Ids are named, never a name or a text.
    fn structure_failures(
        &self,
        tenant_id: &str,
        before: &LegalEntityDocument,
        after: &LegalEntityDocument,
        written: Option<&Position>,
    ) -> Vec<(&'static str, String)> {
        let mut failures: Vec<(&'static str, String)> = Vec::new();
        let ids: HashSet<&str> = after.positions.iter().map(|p| p.id.as_str()).collect();
        for position in &after.positions {
            if let Some(boss) = position.reports_to.as_deref() {
                if !ids.contains(boss) {
                    failures.push((
                        REPORTS_TO_UNKNOWN,
                        format!(
                            "position {} reports to {boss}, which is no position",
                            position.id
                        ),
                    ));
                }
            }
        }
        // A cycle: a position whose chain up comes back to it.
        let by_id: HashMap<&str, &Position> =
            after.positions.iter().map(|p| (p.id.as_str(), p)).collect();
        let mut in_cycle: Vec<&str> = Vec::new();
        for position in &after.positions {
            let mut above = position.reports_to.as_deref();
            let mut steps = 0usize;
            while let Some(id) = above {
                if id == position.id {
                    in_cycle.push(position.id.as_str());
                    break;
                }
                steps += 1;
                if steps > after.positions.len() {
                    break;
                }
                above = by_id.get(id).and_then(|up| up.reports_to.as_deref());
            }
        }
        if !in_cycle.is_empty() {
            failures.push((
                REPORTS_IN_A_CYCLE,
                format!(
                    "positions that would answer to themselves: {}",
                    in_cycle.join(", ")
                ),
            ));
        }
        let mut owners: HashMap<&str, &str> = HashMap::new();
        for position in &after.positions {
            for responsibility in &position.responsibilities {
                if let Some(owner) = owners.insert(responsibility.id.as_str(), position.id.as_str())
                {
                    failures.push((
                        RESPONSIBILITY_ID_TAKEN,
                        format!(
                            "responsibility {} of position {} is position {owner}'s too",
                            responsibility.id, position.id
                        ),
                    ));
                }
                if let Some(approver) = responsibility.approver.as_deref() {
                    if !ids.contains(approver) {
                        failures.push((
                            APPROVER_UNKNOWN,
                            format!(
                                "responsibility {} of position {} is approved by {approver}, which is no position",
                                responsibility.id, position.id
                            ),
                        ));
                    }
                }
            }
        }
        if let Some(written) = written {
            if let Some(holder) = &written.holder {
                if !self.is_structure_member(tenant_id, &holder.ilk) {
                    failures.push((
                        HOLDER_NOT_A_MEMBER,
                        format!(
                            "the holder of position {}, {}, is no registered person of the tenant \
                             (a human with an email, or an ED)",
                            written.id, holder.ilk
                        ),
                    ));
                }
            }
        }
        let had_boss_before = self.eds_without_boss(tenant_id, before);
        let without_boss: Vec<String> = self
            .eds_without_boss(tenant_id, after)
            .into_iter()
            .filter(|id| {
                written.is_some_and(|written| &written.id == id) || !had_boss_before.contains(id)
            })
            .collect();
        if !without_boss.is_empty() {
            failures.push((
                ED_WITHOUT_BOSS,
                format!(
                    "positions held by an ED with no filled position above: {}",
                    without_boss.join(", ")
                ),
            ));
        }
        failures
    }

    /// The legal entity's record with `structure` as its document, checked whole against its
    /// bound, and the document's bytes and hash (`LEGAL_ENTITY_TOO_LARGE` past 1 MiB).
    fn legal_entity_with(
        record: &IlkRecord,
        structure: &LegalEntityDocument,
    ) -> Result<(IlkRecord, IlkDocument), String> {
        let value = serde_json::to_value(structure)
            .map_err(|_| lifecycle_error("INTERNAL", "the structure could not be serialized"))?;
        let canonical = canonical_json(&value);
        let bytes = serde_json::to_vec(&canonical)
            .map_err(|_| lifecycle_error("INTERNAL", "the structure could not be serialized"))?;
        if bytes.len() > LEGAL_ENTITY_DOCUMENT_MAX_BYTES {
            return Err(lifecycle_error(
                LEGAL_ENTITY_TOO_LARGE,
                &format!(
                    "the structure would take {} bytes, past its bound of {LEGAL_ENTITY_DOCUMENT_MAX_BYTES}",
                    bytes.len()
                ),
            ));
        }
        let hash = sha256_hex_of(&bytes);
        let changed = record.document_hash.as_deref() != Some(hash.as_str());
        let mut record = record.clone();
        record.document = Some(canonical.clone());
        record.document_hash = Some(hash.clone());
        record.identification = json!({ "display_name": structure.name });
        let document = IlkDocument {
            ilk_id: record.ilk_id.clone(),
            file_prefix: LEGAL_ENTITY_FILE_PREFIX,
            document: canonical,
            bytes,
            hash,
            changed,
        };
        Ok((record, document))
    }

    /// LEGAL_ENTITY_SET: the tenant's legal entity named (§3). The first call creates it, an ILK of
    /// type `legal_entity` with the id the tenant fixes and an empty structure; any other renames
    /// it. Answers its record and document to commit, and whether it was created.
    fn prepare_legal_entity_name(
        &self,
        req: &LegalEntitySetRequest,
    ) -> Result<(IlkRecord, IlkDocument, bool), String> {
        let tenant_id = self.legal_entity_tenant(&req.tenant_id)?;
        let name = check_structure_text(&req.name, STRUCTURE_NAME_MAX_BYTES, false)
            .map_err(|why| lifecycle_error("INVALID_REQUEST", &format!("name {why}")))?;
        let ilk_id = fluxbee_sdk::legal_entity_ilk_id(tenant_id);
        let (record, mut structure, created) = match self.ilks.get(&ilk_id) {
            Some(existing) if existing.ilk_type != ILK_TYPE_LEGAL_ENTITY => {
                return Err(lifecycle_error(
                    ILK_ID_TAKEN,
                    "the legal entity's id is another ILK's",
                ))
            }
            Some(existing) if existing.deleted_at_ms.is_some() => {
                return Err("ILK_DELETED".to_string())
            }
            Some(_) => {
                let (record, structure) = self.legal_entity_of(tenant_id)?;
                (record.clone(), structure, false)
            }
            None => (
                IlkRecord {
                    ilk_id: ilk_id.clone(),
                    ilk_type: ILK_TYPE_LEGAL_ENTITY.to_string(),
                    registration_status: "complete".to_string(),
                    tenant_id: tenant_id.to_string(),
                    identification: json!({}),
                    definition: json!({}),
                    channels: Vec::new(),
                    deleted_at_ms: None,
                    deleted_reason: None,
                    is_virtual: false,
                    works_for: None,
                    work_role: None,
                    document: None,
                    document_hash: None,
                },
                LegalEntityDocument {
                    schema: LEGAL_ENTITY_DOCUMENT_SCHEMA,
                    name: String::new(),
                    positions: Vec::new(),
                },
                true,
            ),
        };
        structure.name = name;
        let (record, document) = Self::legal_entity_with(&record, &structure)?;
        Ok((record, document, created))
    }

    /// LEGAL_ENTITY_SET_POSITION: one position, whole, created or replaced (§14, step 1's
    /// contract), applied to the structure and the whole checked (`structure_failures`). Answers
    /// the record and document to commit, and whether the position is new.
    fn prepare_position_write(
        &self,
        req: LegalEntitySetPositionRequest,
    ) -> Result<(IlkRecord, IlkDocument, bool), String> {
        let tenant_id = self.legal_entity_tenant(&req.tenant_id)?;
        let position = serde_json::from_value::<Position>(req.position).map_err(|_| {
            lifecycle_error(
                INVALID_POSITION,
                "position takes {id, name, reports_to, holder, responsibilities}: reports_to a \
                 position's id or null; holder {ilk, contact_channels} or null; responsibilities a \
                 list of {id, text, limits?, approver?}; and nothing else",
            )
        })?;
        let position = checked_position(position)?;
        let (record, before) = self.legal_entity_of(tenant_id)?;
        let mut after = before.clone();
        let created = match after.positions.iter_mut().find(|p| p.id == position.id) {
            Some(existing) => {
                *existing = position.clone();
                false
            }
            None => {
                after.positions.push(position.clone());
                after.positions.sort_by(|a, b| a.id.cmp(&b.id));
                true
            }
        };
        refuse_failures(self.structure_failures(tenant_id, &before, &after, Some(&position)))?;
        let (record, document) = Self::legal_entity_with(record, &after)?;
        Ok((record, document, created))
    }

    /// LEGAL_ENTITY_REMOVE_POSITION: one position, by its id, and never while another answers to
    /// it or names it as an approver (`POSITION_HAS_REPORTS`): they are moved first.
    fn prepare_position_removal(
        &self,
        req: &LegalEntityRemovePositionRequest,
    ) -> Result<(IlkRecord, IlkDocument), String> {
        let tenant_id = self.legal_entity_tenant(&req.tenant_id)?;
        let (record, before) = self.legal_entity_of(tenant_id)?;
        if !before.positions.iter().any(|p| p.id == req.id) {
            return Err(lifecycle_error(
                POSITION_NOT_FOUND,
                "the legal entity has no position with that id",
            ));
        }
        let mut dependents: Vec<String> = Vec::new();
        for position in before.positions.iter().filter(|p| p.id != req.id) {
            if position.reports_to.as_deref() == Some(req.id.as_str()) {
                dependents.push(format!("position {} reports to it", position.id));
            }
            for responsibility in &position.responsibilities {
                if responsibility.approver.as_deref() == Some(req.id.as_str()) {
                    dependents.push(format!(
                        "responsibility {} of position {} is approved by it",
                        responsibility.id, position.id
                    ));
                }
            }
        }
        if !dependents.is_empty() {
            return Err(lifecycle_error(
                POSITION_HAS_REPORTS,
                &format!("move them first: {}", dependents.join("; ")),
            ));
        }
        let mut after = before.clone();
        after.positions.retain(|p| p.id != req.id);
        refuse_failures(self.structure_failures(tenant_id, &before, &after, None))?;
        Self::legal_entity_with(record, &after)
    }

    /// LEGAL_ENTITY_GET: the legal entity in force, its positions sorted by id, a page at a time
    /// (at most `LIST_PAGE_MAX_BYTES` of them, with `next_cursor` while positions follow, and
    /// `total`), always paged, since the whole may pass a frame. A holder who is no longer a member
    /// reads `"holder": null, "holder_gone": "ilk:…"` (§5). `document_hash` names the version a
    /// page is of: a reader that sees it change between pages reads again from the first.
    fn legal_entity_page(&self, req: &LegalEntityGetRequest) -> Result<Value, String> {
        let tenant_id = self.legal_entity_tenant(&req.tenant_id)?;
        let mut ask_fields = Map::new();
        if let Some(limit) = &req.limit {
            ask_fields.insert("limit".to_string(), limit.clone());
        }
        if let Some(cursor) = &req.cursor {
            ask_fields.insert("cursor".to_string(), cursor.clone());
        }
        let mut ask = mesh_reply::PageAsk::from_payload(&Value::Object(ask_fields))
            .map_err(|why| lifecycle_error("INVALID_REQUEST", &why))?;
        if ask
            .cursor
            .as_deref()
            .is_some_and(|cursor| !is_structure_id(cursor))
        {
            return Err(lifecycle_error(
                mesh_reply::INVALID_CURSOR,
                "cursor must be the next_cursor of the page before",
            ));
        }
        if !ask.is_page() {
            ask.limit = Some(usize::MAX);
        }
        let (record, structure) = self.legal_entity_of(tenant_id)?;
        let rows: Vec<(String, Value)> = structure
            .positions
            .iter()
            .map(|position| {
                let mut row = serde_json::to_value(position).unwrap_or(Value::Null);
                if let Some(holder) = &position.holder {
                    if !self.is_structure_member(tenant_id, &holder.ilk) {
                        row["holder"] = Value::Null;
                        row["holder_gone"] = json!(holder.ilk);
                    }
                }
                (position.id.clone(), row)
            })
            .collect();
        let page =
            mesh_reply::list_page(rows, &ask, mesh_reply::LIST_PAGE_MAX_BYTES, |id, cursor| {
                id > cursor
            });
        Ok(page.into_answer(
            "positions",
            json!({
                "status": "ok",
                "legal_entity": record.ilk_id,
                "tenant_id": tenant_id,
                "name": structure.name,
                "document_hash": record.document_hash,
            }),
        ))
    }

    /// ILK_UPDATE_PERSON (docs/digital-executive-v1-layer-3.md §9): a person's informative data,
    /// the name and the phone, either or both; a `null` phone removes it. The person is an active
    /// human of the claimed tenant (`ILK_NOT_FOUND`, `INVALID_ILK_TYPE`, `ILK_TENANT_MISMATCH`),
    /// registered, never a contact who only wrote (`INVALID_REQUEST`), and never an ED, whose
    /// name, surname and email are born once (`PERSON_IS_AN_ED`). The email is
    /// never changed: it is the key of the person's account. Answers the person's name and phone as
    /// they stand, and whether the record changed.
    fn update_person(&mut self, req: &IlkUpdatePersonRequest) -> Result<(Value, bool), String> {
        let _ = parse_prefixed_uuid(&req.tenant_id, "tnt")?;
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        if req.display_name.is_none() && req.phones.is_none() {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "ILK_UPDATE_PERSON changes display_name, phones or both: name at least one",
            ));
        }
        let display_name = req
            .display_name
            .as_deref()
            .map(|name| check_structure_text(name, STRUCTURE_NAME_MAX_BYTES, false))
            .transpose()
            .map_err(|why| lifecycle_error("INVALID_REQUEST", &format!("display_name {why}")))?;
        let phones = req
            .phones
            .as_deref()
            .map(person_phone_keys)
            .transpose()
            .map_err(|why| lifecycle_error("INVALID_REQUEST", &why))?;
        let person = match self.ilks.get(&req.ilk_id) {
            Some(person) if person.deleted_at_ms.is_none() => person,
            _ => return Err("ILK_NOT_FOUND".to_string()),
        };
        if person.ilk_type != "human" {
            return Err(lifecycle_error(
                "INVALID_ILK_TYPE",
                "only a person (human) has a name and phones to change",
            ));
        }
        if person.tenant_id != req.tenant_id {
            return Err("ILK_TENANT_MISMATCH".to_string());
        }
        if person.is_virtual {
            return Err(lifecycle_error(
                PERSON_IS_AN_ED,
                "an ED's name, surname and email are born once",
            ));
        }
        if person.registration_status != "complete" {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "only a registered person's data change: a contact who wrote is not registered",
            ));
        }
        if let Some(phones) = &phones {
            for phone in phones {
                self.check_phone_free(&req.tenant_id, phone, &[req.ilk_id.as_str()])?;
            }
        }
        let mut changed = false;
        if let Some(name) = &display_name {
            if let Some(person) = self.ilks.get_mut(&req.ilk_id) {
                if !person.identification.is_object() {
                    person.identification = json!({});
                }
                if let Some(fields) = person.identification.as_object_mut() {
                    if fields.get("display_name") != Some(&json!(name)) {
                        fields.insert("display_name".to_string(), json!(name));
                        changed = true;
                    }
                }
            }
        }
        if let Some(phones) = &phones {
            changed |= self.put_person_phones(&req.ilk_id, phones, false)?;
        }
        let person = &self.ilks[&req.ilk_id];
        let answer = json!({
            "status": "ok",
            "ilk_id": req.ilk_id,
            "display_name": identification_str(&person.identification, "display_name"),
            "phones": person_phones(person),
        });
        Ok((answer, changed))
    }

    /// Whether `phone` (a `phone_key`) may be a channel of one of `allowed`, in the scope of
    /// `tenant_id` (step 2's contract, point 1): `ILK_DELETED` while a marked ILK keeps it reserved,
    /// `ADDRESS_TAKEN` while another ILK of the tenant holds it.
    /// A provision's phone (FINDINGS A-495): only a Fluxbee Cloud account's provision carries one,
    /// it must be a phone (`phone_key`), and nobody of the tenant may hold it but the person the
    /// account's email already names (its key's ILK, or the person whose vouched email it is, whom
    /// the registration merges into).
    fn check_provision_phone(
        &self,
        raw: &str,
        account_key: bool,
        key: &(String, String, String),
        tenant_id: &str,
        address: &str,
    ) -> Result<(), String> {
        if !account_key {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "a phone goes only with a Fluxbee Cloud account's provision",
            ));
        }
        let phone = phone_key(raw).ok_or_else(|| {
            lifecycle_error(
                "INVALID_REQUEST",
                &format!("phone is no phone: {PHONE_RULE}"),
            )
        })?;
        let allowed: Vec<String> = self
            .ich_lookup
            .get(key)
            .cloned()
            .into_iter()
            .chain(self.vouched_email_holder(tenant_id, address))
            .collect();
        let allowed: Vec<&str> = allowed.iter().map(String::as_str).collect();
        self.check_phone_free(tenant_id, &phone, &allowed)
    }

    fn check_phone_free(
        &self,
        tenant_id: &str,
        phone: &str,
        allowed: &[&str],
    ) -> Result<(), String> {
        let key = canonical_ich_key(PHONE_CHANNEL, phone, tenant_id);
        match self.check_channel_free(&key, allowed) {
            Err(code) if code == "ICH_CONFLICT" => Err(lifecycle_error(
                ADDRESS_TAKEN,
                &format!("the phone {phone} is another person's of the tenant"),
            )),
            other => other,
        }
    }

    /// Makes `phones` (each a `phone_key`, checked with `check_phone_free`) the channels `phone`
    /// of the person `ilk_id`, in their tenant's scope: in place of the ones they hold, or, when
    /// `keep`, beside them, as a registration adds a phone and never removes one. An old
    /// `identification.phone` goes. Whether anything changed.
    fn put_person_phones(
        &mut self,
        ilk_id: &str,
        phones: &[String],
        keep: bool,
    ) -> Result<bool, String> {
        let Some(person) = self.ilks.get_mut(ilk_id) else {
            return Err("ILK_NOT_FOUND".to_string());
        };
        let scope = person.tenant_id.clone();
        let mut wanted = Vec::new();
        for phone in phones {
            let ich_id = fluxbee_sdk::stable_ich_id(PHONE_CHANNEL, phone, &scope)
                .map_err(|err| lifecycle_error("INVALID_REQUEST", &err.to_string()))?;
            wanted.push(ChannelRecord {
                ich_id,
                channel_type: PHONE_CHANNEL.to_string(),
                address: phone.clone(),
                owner_l2_name: None,
                enabled: false,
                scope: scope.clone(),
            });
        }
        let before = person.channels.clone();
        let (held, others): (Vec<ChannelRecord>, Vec<ChannelRecord>) = before
            .iter()
            .cloned()
            .partition(|channel| channel.channel_type == PHONE_CHANNEL);
        let mut phones_after = if keep { held.clone() } else { Vec::new() };
        for channel in wanted {
            if !phones_after
                .iter()
                .any(|kept| channel_key(kept) == channel_key(&channel))
            {
                phones_after.push(channel);
            }
        }
        let mut channels = others;
        channels.extend(phones_after.iter().cloned());
        let old_phone = person
            .identification
            .as_object_mut()
            .and_then(|fields| fields.remove("phone"))
            .is_some();
        let changed = old_phone || channels != before;
        person.channels = channels;
        for channel in &held {
            let key = channel_key(channel);
            if self.ich_lookup.get(&key).map(String::as_str) == Some(ilk_id) {
                self.ich_lookup.remove(&key);
            }
        }
        for channel in &phones_after {
            self.ich_lookup
                .insert(channel_key(channel), ilk_id.to_string());
        }
        Ok(changed)
    }

    // ---- lifecycle: active -> deleted (marked: reversible, hidden, keys RESERVED) -> purged ----
    // Operator decision (2026-09-28): a normal delete only MARKS; purge is a separate,
    // deliberate step that requires the mark first. A tenant mark disables the tenant and marks no
    // ILK (2026-10-14, docs/ilk-tenant-model-v1.md §2.3). Every op VALIDATES before it mutates,
    // and the handler restores a snapshot on any error.

    fn tenant_is_deleted(&self, tenant_id: &str) -> bool {
        self.tenants
            .get(tenant_id)
            .map(|tenant| tenant.deleted_at_ms.is_some())
            .unwrap_or(false)
    }

    /// A new channel's `ich_id` must be nobody else's: the DB keys channels by it, and a second
    /// channel with the same id would quietly move the first one's row (a channel the scope
    /// migration moved keeps the id seeded from its old scope). `allowed` are the ILKs a merge
    /// joins, which may already hold it.
    fn check_ich_id_free(&self, ich_id: &str, allowed: &[&str]) -> Result<(), String> {
        let ich_id = ich_id.trim();
        let holder = self.ilks.values().find(|ilk| {
            ilk.channels
                .iter()
                .any(|channel| channel.ich_id.trim().eq_ignore_ascii_case(ich_id))
        });
        match holder {
            Some(ilk) if !allowed.contains(&ilk.ilk_id.as_str()) => {
                Err("ICH_ID_CONFLICT".to_string())
            }
            _ => Ok(()),
        }
    }

    /// A channel key (`canonical_ich_key`) names one ILK, and nothing takes it over: adding it to
    /// an ILK answers ILK_DELETED while a marked ILK keeps it reserved, and ICH_CONFLICT while an
    /// active one holds it. `allowed` are the ILKs the request joins (its target, a merge's
    /// source), which may hold it already.
    fn check_channel_free(
        &self,
        key: &(String, String, String),
        allowed: &[&str],
    ) -> Result<(), String> {
        let reserved = self.ilks.values().any(|ilk| {
            ilk.deleted_at_ms.is_some()
                && !allowed.contains(&ilk.ilk_id.as_str())
                && ilk
                    .channels
                    .iter()
                    .any(|channel| channel_key(channel) == *key)
        });
        if reserved {
            return Err("ILK_DELETED".to_string());
        }
        match self.ich_lookup.get(key) {
            Some(holder) if !allowed.contains(&holder.as_str()) => Err("ICH_CONFLICT".to_string()),
            _ => Ok(()),
        }
    }

    /// A marked ilk keeps its channels RESERVED until purged: provisioning or adding the same
    /// (channel, address, scope) answers ILK_DELETED instead of minting a new identity.
    fn deleted_ilk_holding_channel(
        &self,
        channel_type: &str,
        address: &str,
        scope: &str,
    ) -> Option<String> {
        let key = canonical_ich_key(channel_type, address, scope);
        self.ilks
            .values()
            .find(|ilk| {
                ilk.deleted_at_ms.is_some()
                    && ilk
                        .channels
                        .iter()
                        .any(|channel| channel_key(channel) == key)
            })
            .map(|ilk| ilk.ilk_id.clone())
    }

    /// Same reservation for identification keys (node_name, email).
    fn deleted_ilk_holding_identification(&self, key: &str, expected: &str) -> Option<String> {
        let expected = expected.trim();
        if expected.is_empty() {
            return None;
        }
        self.ilks
            .values()
            .find(|ilk| {
                ilk.deleted_at_ms.is_some()
                    && identification_str(&ilk.identification, key) == Some(expected)
            })
            .map(|ilk| ilk.ilk_id.clone())
    }

    fn check_ilk_tenant_scope(&self, req: &IlkDeleteRequest) -> Result<(), String> {
        let expected_tenant = req
            .tenant_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let expected_type = req
            .ilk_type
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        if expected_tenant.is_none() && expected_type.is_none() {
            return Ok(());
        }
        let entry = self
            .ilks
            .get(&req.ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        if expected_tenant.is_some_and(|expected| entry.tenant_id != expected) {
            return Err("ILK_TENANT_MISMATCH".to_string());
        }
        if expected_type.is_some_and(|expected| entry.ilk_type.trim() != expected) {
            return Err("ILK_TYPE_MISMATCH".to_string());
        }
        Ok(())
    }

    /// The people charged to `tenant_id` and not marked: accounts, temporaries and pending
    /// signups alike. Nothing that happens to their tenant marks or removes them; purging it waits
    /// until they are charged elsewhere (operator, 2026-10-14: *"I don't want to delete or make
    /// humans' ILKs disappear"*).
    /// A temporary merged into another ILK is not one: it is an alias of that ILK until the alias
    /// expires, and it goes with a purge.
    fn tenant_people(&self, tenant_id: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .ilks
            .values()
            .filter(|ilk| {
                ilk.tenant_id == tenant_id
                    && ilk.deleted_at_ms.is_none()
                    && ilk.ilk_type.trim() == "human"
                    && !self.aliases.contains_key(&ilk.ilk_id)
            })
            .map(|ilk| ilk.ilk_id.clone())
            .collect();
        out.sort_unstable();
        out
    }

    /// ILK_SET_TENANT: charge a person to another tenant, their cost center
    /// (docs/ilk-tenant-model-v1.md §2.1); never a node (D6). An account moves from anywhere. A
    /// temporary is a contact of the tenant it wrote to, whose frontdesk registers it in that
    /// tenant's case, so it moves only out of a deleted tenant: that is how a tenant is emptied
    /// before its purge (stage 3). Every check runs before anything changes; channels keep their
    /// scope, so no key moves. Answers the change for the history table, or none when the ILK is
    /// already charged there.
    fn set_ilk_tenant(
        &mut self,
        req: &IlkSetTenantRequest,
        changed_by: &str,
    ) -> Result<(Value, Option<TenantChange>), String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        let target = req.tenant_id.trim().to_string();
        let _ = parse_prefixed_uuid(&target, "tnt")?;
        if target == DEFAULT_ROOT_TENANT_ID {
            return Err("TENANT_ROOT_PROTECTED".to_string());
        }
        let tenant = self
            .tenants
            .get(&target)
            .ok_or_else(|| "TENANT_NOT_FOUND".to_string())?;
        if tenant.deleted_at_ms.is_some() {
            return Err("TENANT_DELETED".to_string());
        }
        if tenant.status.trim() != "active" {
            return Err("TENANT_NOT_ACTIVE".to_string());
        }
        let ilk = self
            .ilks
            .get(&req.ilk_id)
            .filter(|ilk| ilk.deleted_at_ms.is_none())
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        if ilk.ilk_type.trim() != "human" {
            return Err("ILK_TYPE_MISMATCH".to_string());
        }
        let previous = ilk.tenant_id.clone();
        if previous == target {
            return Ok((
                json!({"status": "ok", "ilk_id": req.ilk_id, "tenant_id": target,
                       "previous_tenant_id": previous, "changed": false}),
                None,
            ));
        }
        if ilk.registration_status != "complete" && !self.tenant_is_deleted(&previous) {
            return Err(lifecycle_error(
                "INVALID_TENANT_TRANSITION",
                &format!(
                    "a temporary is registered in the case of {previous}, the tenant it wrote to; \
                     it is charged elsewhere only once that tenant is deleted"
                ),
            ));
        }
        // Email is still unique per tenant (in memory and in the DB): another person holding it
        // in the target refuses the move before anything changes.
        if let Some(email) = identification_str(&ilk.identification, "email") {
            let email = email.to_string();
            for deleted in [false, true] {
                if let Some(other) = self.ilk_holding_email(&target, &email, deleted) {
                    if other != req.ilk_id {
                        return Err("DUPLICATE_EMAIL".to_string());
                    }
                }
            }
        }
        let ilk = self
            .ilks
            .get_mut(&req.ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        ilk.tenant_id = target.clone();
        Ok((
            json!({"status": "ok", "ilk_id": req.ilk_id, "tenant_id": target,
                   "previous_tenant_id": previous, "changed": true}),
            Some(TenantChange {
                ilk_id: req.ilk_id.clone(),
                from_tenant_id: previous,
                to_tenant_id: target,
                changed_by: changed_by.to_string(),
            }),
        ))
    }

    /// What ILK_DELETE and ILK_RESTORE take: any ILK but a system one (SYSTEM_ILK_PROTECTED). Only
    /// the retire paths mark a system ILK, and only the seed or a join again of its hive un-marks
    /// it (FINDINGS A-191).
    fn check_ilk_markable(&self, ilk_id: &str) -> Result<&IlkRecord, String> {
        let entry = self
            .ilks
            .get(ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        if is_system_ilk(entry) {
            return Err("SYSTEM_ILK_PROTECTED".to_string());
        }
        // A tenant's legal entity is neither deleted nor restored on its own: it goes with its
        // tenant's purge (docs/digital-executive-v1-layer-3.md §3).
        if entry.ilk_type == ILK_TYPE_LEGAL_ENTITY {
            return Err(lifecycle_error(
                "INVALID_ILK_TYPE",
                "a legal entity goes with its tenant, never on its own",
            ));
        }
        Ok(entry)
    }

    /// What ILK_PURGE takes: any ILK `check_ilk_markable` takes, and a retired system ILK
    /// (`is_retired_system_ilk`, FINDINGS A-191), which the operator purges once it made no
    /// history. Any other system ILK answers SYSTEM_ILK_PROTECTED, one marked for another reason
    /// included.
    fn check_ilk_purgeable(&self, ilk_id: &str) -> Result<&IlkRecord, String> {
        match self.ilks.get(ilk_id) {
            Some(entry) if is_retired_system_ilk(entry) => Ok(entry),
            _ => self.check_ilk_markable(ilk_id),
        }
    }

    /// Mark one ilk (validated by the caller). Hidden at once: out of the ich lookup (and so out
    /// of the identity SHM), but every row stays so its keys remain reserved.
    fn mark_ilk_unchecked(&mut self, ilk_id: &str, reason: &str, now_ms: u64) -> Option<IlkRecord> {
        let entry = self.ilks.get_mut(ilk_id)?;
        if entry.deleted_at_ms.is_some() {
            return None;
        }
        entry.deleted_at_ms = Some(now_ms);
        entry.deleted_reason = Some(reason.to_string());
        let record = entry.clone();
        self.ich_lookup.retain(|_, mapped_ilk| mapped_ilk != ilk_id);
        Some(record)
    }

    /// Would un-marking this ilk collide with a key an ACTIVE ilk holds now? (Keys are reserved
    /// while marked, so this only trips on data that predates the reservation.) An ED's addresses
    /// are checked first, as its birth and its IOs' adds check them (FINDINGS A-377): its email and
    /// each of its channels must be its alone in the installation, in every form an address takes
    /// and whatever tenant holds it (`check_address_free`: `ADDRESS_TAKEN`, or `ILK_DELETED` while
    /// another marked ILK keeps one).
    fn check_ilk_restorable(&self, ilk_id: &str) -> Result<(), String> {
        let entry = self
            .ilks
            .get(ilk_id)
            .ok_or_else(|| "ILK_NOT_FOUND".to_string())?;
        if entry.is_virtual {
            let email = identification_str(&entry.identification, "email")
                .map(|email| (EMAIL_CHANNEL, email));
            let channels = entry
                .channels
                .iter()
                .map(|channel| (channel.channel_type.as_str(), channel.address.as_str()));
            for (channel_type, address) in email.into_iter().chain(channels) {
                self.check_address_free(channel_type, address, Some(ilk_id))?;
            }
        } else {
            // A person comes back holding no ED's email (FINDINGS A-383): not as its vouched
            // email, nor as an email channel or a Fluxbee Cloud login of any scope.
            let email =
                identification_str(&entry.identification, "email").map(|email| ("email", email));
            let channels = entry
                .channels
                .iter()
                .filter(|channel| {
                    is_email_channel(&channel.channel_type)
                        || is_cloud_account_channel(&channel.channel_type)
                })
                .map(|channel| ("channel", channel.address.as_str()));
            for (what, address) in email.into_iter().chain(channels) {
                if self.check_email_not_an_eds(address).is_err() {
                    return Err(lifecycle_error(
                        "ILK_KEY_CONFLICT",
                        &format!("{ilk_id}: its {what} is an ED's address"),
                    ));
                }
            }
        }
        for channel in &entry.channels {
            let mut keys = vec![channel_key(channel)];
            // A person's Cloud account left in its old scope (marked before the scope migration)
            // must not come back as a second account next to the installation-wide one.
            if is_cloud_account_channel(&channel.channel_type) && entry.ilk_type.trim() == "human" {
                keys.push(canonical_ich_key(
                    &channel.channel_type,
                    &channel.address,
                    INSTALLATION_SCOPE,
                ));
            }
            for key in keys {
                if let Some(other) = self.ich_lookup.get(&key) {
                    if other != ilk_id {
                        return Err(lifecycle_error(
                            "ILK_KEY_CONFLICT",
                            &format!(
                                "{ilk_id}: channel {}:{} is now held by {other}",
                                channel.channel_type, channel.address
                            ),
                        ));
                    }
                }
            }
        }
        for key in ["node_name", "email"] {
            if let Some(value) = identification_str(&entry.identification, key) {
                // A node's name is unique across the installation; a person's email only within
                // its tenant, the scope registration checks (an ED's is checked above).
                let holder = if key == "email" {
                    self.ilk_holding_email(&entry.tenant_id, value, false)
                } else {
                    self.find_active_ilk_by_identification_key(key, value)
                };
                if let Some(other) = holder {
                    if other != ilk_id {
                        return Err(lifecycle_error(
                            "ILK_KEY_CONFLICT",
                            &format!("{ilk_id}: {key} {value} is now held by {other}"),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Un-mark one ilk (validated by the caller) into `changes`: its keys back in the lookup, and a
    /// person's Fluxbee Cloud account left in its old scope moved to the installation-wide one.
    fn unmark_ilk_unchecked(&mut self, ilk_id: &str, changes: &mut LifecycleChanges) {
        let Some(entry) = self.ilks.get_mut(ilk_id) else {
            return;
        };
        entry.deleted_at_ms = None;
        entry.deleted_reason = None;
        let record = entry.clone();
        for channel in &record.channels {
            self.ich_lookup
                .insert(channel_key(channel), ilk_id.to_string());
        }
        changes
            .rescoped_ichs
            .extend(self.move_account_to_installation_scope(ilk_id));
        changes.ilks.extend(self.ilks.get(ilk_id).cloned());
    }

    /// A complete person marked before the scope migration comes back with their `cloud` channel in
    /// their old scope, where provisioning never looks: move it to the installation-wide scope when
    /// that key is free (nobody holds it, marked or not, and the email is not ambiguous), as the
    /// migration would have. Answers the channels moved.
    fn move_account_to_installation_scope(&mut self, ilk_id: &str) -> Vec<String> {
        let Some(ilk) = self.ilks.get(ilk_id) else {
            return Vec::new();
        };
        if ilk.ilk_type.trim() != "human" || ilk.registration_status != "complete" {
            return Vec::new();
        }
        let candidates: Vec<ChannelRecord> = ilk
            .channels
            .iter()
            .filter(|channel| {
                is_cloud_account_channel(&channel.channel_type)
                    && channel_scope(channel) != INSTALLATION_SCOPE
            })
            .cloned()
            .collect();
        let mut moved = Vec::new();
        for channel in candidates {
            let to = canonical_ich_key(&channel.channel_type, &channel.address, INSTALLATION_SCOPE);
            let free = !self.ich_lookup.contains_key(&to)
                && self
                    .deleted_ilk_holding_channel(
                        &channel.channel_type,
                        &channel.address,
                        INSTALLATION_SCOPE,
                    )
                    .is_none()
                && !self
                    .ambiguous_account_emails
                    .contains(&channel.address.trim().to_ascii_lowercase());
            if !free {
                continue;
            }
            let from = channel_key(&channel);
            if self.ich_lookup.get(&from).map(String::as_str) == Some(ilk_id) {
                self.ich_lookup.remove(&from);
            }
            self.ich_lookup.insert(to, ilk_id.to_string());
            if let Some(held) = self
                .ilks
                .get_mut(ilk_id)
                .and_then(|ilk| ilk.channels.iter_mut().find(|c| c.ich_id == channel.ich_id))
            {
                held.scope = INSTALLATION_SCOPE.to_string();
            }
            moved.push(channel.ich_id);
        }
        if !moved.is_empty() {
            tracing::info!(
                ilk_id,
                channels = moved.len(),
                "a restored person's Fluxbee Cloud account moved to the installation-wide scope"
            );
        }
        moved
    }

    /// Enumerate alias `old_ilk_id`s that reference `ilk_id` either as their
    /// own key or as their canonical target. Purge emits explicit `AliasDelete`
    /// deltas for them so replicas and the identity SHM converge —
    /// `apply_identity_shm_event`'s `IlkDelete` arm only clears ich/ilk entries,
    /// never aliases.
    fn alias_old_ids_referencing(&self, ilk_id: &str) -> Vec<String> {
        self.aliases
            .iter()
            .filter(|&(old_ilk_id, alias)| old_ilk_id == ilk_id || alias.canonical_ilk_id == ilk_id)
            .map(|(old_ilk_id, _alias)| old_ilk_id.clone())
            .collect()
    }

    /// Physical removal (the old delete_ilk): the ilk, its ich lookups and its aliases.
    fn remove_ilk_physically(&mut self, ilk_id: &str) -> Vec<String> {
        let removed_aliases = self.alias_old_ids_referencing(ilk_id);
        for old_ilk_id in &removed_aliases {
            self.aliases.remove(old_ilk_id);
        }
        self.ich_lookup.retain(|_, mapped_ilk| mapped_ilk != ilk_id);
        self.ilks.remove(ilk_id);
        removed_aliases
    }

    /// ILK_DELETE: MARK (reversible). Idempotent: an already-marked ilk answers ok, and keeps the
    /// reason it was marked with. The reason is `direct`, or with `reason: "node_retired"`, which
    /// only an orchestrator sends (`authorize_delete_reason`), `node_retired`; any other value is
    /// `INVALID_REQUEST`.
    fn delete_ilk(
        &mut self,
        req: IlkDeleteRequest,
        now_ms: u64,
    ) -> Result<(Value, LifecycleChanges), String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        let reason = match req.reason.as_deref() {
            None => DELETED_REASON_DIRECT,
            Some(reason) if reason == DELETED_REASON_NODE_RETIRED => DELETED_REASON_NODE_RETIRED,
            Some(_) => {
                return Err(lifecycle_error(
                    "INVALID_REQUEST",
                    "reason takes only node_retired, or is left out",
                ))
            }
        };
        self.check_ilk_markable(&req.ilk_id)?;
        self.check_ilk_tenant_scope(&req)?;
        let mut changes = LifecycleChanges::default();
        let marked = self.mark_ilk_unchecked(&req.ilk_id, reason, now_ms);
        let already_deleted = marked.is_none();
        changes.ilks.extend(marked);
        Ok((
            json!({
                "status": "ok",
                "ilk_id": req.ilk_id,
                "state": "deleted",
                "already_deleted": already_deleted,
            }),
            changes,
        ))
    }

    /// ILK_RESTORE: un-mark. A person also comes back while their tenant is marked, still charged
    /// to it, and can then be charged elsewhere (`set_ilk_tenant`): what happens to a tenant never
    /// strands a person. Any other ILK waits for its tenant to be restored (a node is born and dies
    /// in its tenant, D6). A retired system ILK comes back only with its node (FINDINGS A-191). An
    /// ED comes back only while no other ILK holds one of its addresses (`check_ilk_restorable`).
    fn restore_ilk(&mut self, req: IlkDeleteRequest) -> Result<(Value, LifecycleChanges), String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        if req.reason.is_some() {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "ILK_RESTORE takes no reason",
            ));
        }
        self.check_ilk_tenant_scope(&req)?;
        let entry = self.check_ilk_markable(&req.ilk_id)?;
        if entry.deleted_at_ms.is_none() {
            return Err("ILK_NOT_DELETED".to_string());
        }
        if entry.ilk_type.trim() != "human" && self.tenant_is_deleted(&entry.tenant_id) {
            return Err(lifecycle_error(
                "TENANT_DELETED",
                &format!(
                    "tenant {} is marked deleted; restore the tenant",
                    entry.tenant_id
                ),
            ));
        }
        self.check_ilk_restorable(&req.ilk_id)?;
        let mut changes = LifecycleChanges::default();
        self.unmark_ilk_unchecked(&req.ilk_id, &mut changes);
        Ok((
            json!({"status": "ok", "ilk_id": req.ilk_id, "state": "active"}),
            changes,
        ))
    }

    /// ILK_PURGE: physical and final. Only a MARKED ilk can be purged, a system ILK only once it
    /// is retired (`check_ilk_purgeable`, FINDINGS A-191).
    fn purge_ilk(&mut self, req: IlkDeleteRequest) -> Result<(Value, LifecycleChanges), String> {
        let _ = parse_prefixed_uuid(&req.ilk_id, "ilk")?;
        if req.reason.is_some() {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "ILK_PURGE takes no reason",
            ));
        }
        self.check_ilk_tenant_scope(&req)?;
        let entry = self.check_ilk_purgeable(&req.ilk_id)?;
        if entry.deleted_at_ms.is_none() {
            return Err(lifecycle_error(
                "ILK_NOT_DELETED",
                "purge requires the ilk to be marked deleted first (ILK_DELETE)",
            ));
        }
        let mut changes = LifecycleChanges {
            purged_aliases: self.remove_ilk_physically(&req.ilk_id),
            ..Default::default()
        };
        changes.purged_ilks.push(req.ilk_id.clone());
        Ok((
            json!({
                "status": "ok",
                "ilk_id": req.ilk_id,
                "state": "purged",
                "removed_alias_count": changes.purged_aliases.len(),
            }),
            changes,
        ))
    }

    /// ILK_RETIRE_HIVE (FINDINGS A-191): marks retired every system ILK of `hive_id`, a hive
    /// SY.admin removed (`is_system_ilk_of_hive`). The mark is the delete model's and nothing
    /// more: the ILKs leave every lookup and the identity SHM, their rows stay, and nothing purges
    /// one but the operator. A hive joined again under the same name gets them back unmarked, from
    /// its replica's seed. Refused for `own_hive`, the primary's, which is never removed. Answers
    /// how many it marked and which, and how many were marked already.
    fn retire_hive_system_ilks(
        &mut self,
        hive_id: &str,
        own_hive: &str,
        now_ms: u64,
    ) -> Result<(Value, LifecycleChanges), String> {
        let hive_id = hive_id.trim();
        if !json_router::mesh_hmac::is_valid_hive_id(hive_id) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "hive_id must be a hive id: 1 to 64 letters, digits, '_' or '-'",
            ));
        }
        if hive_id == own_hive {
            return Err(lifecycle_error(
                "HIVE_NOT_REMOVED",
                "the primary's own hive is never removed: its system ILKs are never retired",
            ));
        }
        let mut ilk_ids: Vec<String> = self
            .ilks
            .values()
            .filter(|ilk| is_system_ilk_of_hive(ilk, hive_id))
            .map(|ilk| ilk.ilk_id.clone())
            .collect();
        ilk_ids.sort_unstable();
        let mut changes = LifecycleChanges::default();
        let mut already_retired = 0usize;
        for ilk_id in &ilk_ids {
            match self.mark_ilk_unchecked(ilk_id, RETIRED_REASON_HIVE, now_ms) {
                Some(marked) => changes.ilks.push(marked),
                None => already_retired += 1,
            }
        }
        let retired: Vec<&str> = changes.ilks.iter().map(|ilk| ilk.ilk_id.as_str()).collect();
        Ok((
            json!({
                "status": "ok",
                "hive_id": hive_id,
                "count": retired.len(),
                "ilk_ids": retired,
                "already_retired": already_retired,
            }),
            changes,
        ))
    }

    fn tenant_record_for_lifecycle(&self, tenant_id: &str) -> Result<&TenantRecord, String> {
        let _ = parse_prefixed_uuid(tenant_id, "tnt")?;
        let tenant = self
            .tenants
            .get(tenant_id)
            .ok_or_else(|| "TENANT_NOT_FOUND".to_string())?;
        if tenant_id == DEFAULT_ROOT_TENANT_ID {
            return Err("TENANT_ROOT_PROTECTED".to_string());
        }
        Ok(tenant)
    }

    /// Ilks a tenant mark/purge must not take down: running nodes belong to the orchestrator.
    fn tenant_node_ilks(&self, tenant_id: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .ilks
            .values()
            .filter(|ilk| {
                ilk.tenant_id == tenant_id
                    && ilk.deleted_at_ms.is_none()
                    && (ilk.ilk_type.trim() == "system"
                        || identification_str(&ilk.identification, "node_name").is_some())
            })
            .map(|ilk| {
                identification_str(&ilk.identification, "node_name")
                    .unwrap_or(&ilk.ilk_id)
                    .to_string()
            })
            .collect();
        out.sort_unstable();
        out
    }

    fn tenant_children(&self, tenant_id: &str, include_deleted: bool) -> Vec<String> {
        let mut out: Vec<String> = self
            .tenants
            .values()
            .filter(|tenant| {
                tenant.sponsor_tenant_id.as_deref() == Some(tenant_id)
                    && (include_deleted || tenant.deleted_at_ms.is_none())
            })
            .map(|tenant| tenant.tenant_id.clone())
            .collect();
        out.sort_unstable();
        out
    }

    /// TNT_DELETE: mark the tenant, i.e. disable it (docs/ilk-tenant-model-v1.md §2.3). No ILK is
    /// marked: its people stay usable and can be charged elsewhere, and restoring the tenant brings
    /// it back as it was. Refused while it still runs nodes or sponsors active tenants. Answers how
    /// many people are still charged to it (they block its purge).
    fn delete_tenant(
        &mut self,
        req: TntLifecycleRequest,
        now_ms: u64,
    ) -> Result<(Value, LifecycleChanges), String> {
        let tenant = self.tenant_record_for_lifecycle(&req.tenant_id)?;
        let people_charged = self.tenant_people(&req.tenant_id).len();
        if tenant.deleted_at_ms.is_some() {
            return Ok((
                json!({"status": "ok", "tenant_id": req.tenant_id, "state": "deleted",
                       "already_deleted": true, "people_charged": people_charged}),
                LifecycleChanges::default(),
            ));
        }
        let children = self.tenant_children(&req.tenant_id, false);
        if !children.is_empty() {
            return Err(lifecycle_error(
                "TENANT_HAS_CHILDREN",
                &format!("sponsors active tenants: {}", children.join(", ")),
            ));
        }
        let nodes = self.tenant_node_ilks(&req.tenant_id);
        if !nodes.is_empty() {
            return Err(lifecycle_error(
                "TENANT_HAS_NODES",
                &format!(
                    "node identities still in the tenant (kill+purge them first): {}",
                    nodes.join(", ")
                ),
            ));
        }
        let mut changes = LifecycleChanges::default();
        if let Some(tenant) = self.tenants.get_mut(&req.tenant_id) {
            tenant.deleted_at_ms = Some(now_ms);
            changes.tenants.push(tenant.clone());
        }
        Ok((
            json!({"status": "ok", "tenant_id": req.tenant_id, "state": "deleted",
                   "already_deleted": false, "people_charged": people_charged}),
            changes,
        ))
    }

    /// TNT_RESTORE: un-mark the tenant. Its people were never marked, so it comes back as it was.
    fn restore_tenant(
        &mut self,
        req: TntLifecycleRequest,
    ) -> Result<(Value, LifecycleChanges), String> {
        let tenant = self.tenant_record_for_lifecycle(&req.tenant_id)?;
        if tenant.deleted_at_ms.is_none() {
            return Err("TENANT_NOT_DELETED".to_string());
        }
        if let Some(sponsor) = tenant.sponsor_tenant_id.as_deref() {
            if self.tenant_is_deleted(sponsor) {
                return Err(lifecycle_error(
                    "TENANT_DELETED",
                    &format!("its sponsor {sponsor} is marked deleted; restore the sponsor first"),
                ));
            }
        }
        let mut changes = LifecycleChanges::default();
        if let Some(tenant) = self.tenants.get_mut(&req.tenant_id) {
            tenant.deleted_at_ms = None;
            changes.tenants.push(tenant.clone());
        }
        Ok((
            json!({"status": "ok", "tenant_id": req.tenant_id, "state": "active",
                   "people_charged": self.tenant_people(&req.tenant_id).len()}),
            changes,
        ))
    }

    /// TNT_PURGE: physical and final -- the tenant and every ilk in it. Only a MARKED tenant;
    /// never one that still sponsors tenants (deleted or not), runs nodes or has people charged to
    /// it: a person is moved out first (`set_ilk_tenant`), never removed with the tenant. A person
    /// already marked on their own goes with it. Vault references are checked by SY.admin before it
    /// calls this (identity cannot see the vault).
    fn purge_tenant(
        &mut self,
        req: TntLifecycleRequest,
    ) -> Result<(Value, LifecycleChanges), String> {
        let tenant = self.tenant_record_for_lifecycle(&req.tenant_id)?;
        if tenant.deleted_at_ms.is_none() {
            return Err(lifecycle_error(
                "TENANT_NOT_DELETED",
                "purge requires the tenant to be marked deleted first (TNT_DELETE)",
            ));
        }
        let children = self.tenant_children(&req.tenant_id, true);
        if !children.is_empty() {
            return Err(lifecycle_error(
                "TENANT_HAS_CHILDREN",
                &format!(
                    "sponsors tenants (purge them first): {}",
                    children.join(", ")
                ),
            ));
        }
        let nodes = self.tenant_node_ilks(&req.tenant_id);
        if !nodes.is_empty() {
            return Err(lifecycle_error(
                "TENANT_HAS_NODES",
                &format!("node identities still in the tenant: {}", nodes.join(", ")),
            ));
        }
        let people = self.tenant_people(&req.tenant_id);
        if !people.is_empty() {
            const SHOWN: usize = 20;
            let more = people.len().saturating_sub(SHOWN);
            return Err(lifecycle_error(
                "TENANT_HAS_PEOPLE",
                &format!(
                    "{} people are still charged to the tenant; charge them elsewhere first \
                     (set_ilk_tenant): {}{}",
                    people.len(),
                    people[..people.len().min(SHOWN)].join(", "),
                    if more > 0 {
                        format!(" and {more} more")
                    } else {
                        String::new()
                    }
                ),
            ));
        }
        let mut ilk_ids: Vec<String> = self
            .ilks
            .values()
            .filter(|ilk| ilk.tenant_id == req.tenant_id)
            .map(|ilk| ilk.ilk_id.clone())
            .collect();
        ilk_ids.sort_unstable();
        for ilk_id in &ilk_ids {
            if self
                .ilks
                .get(ilk_id)
                .map(is_well_known_system_ilk)
                .unwrap_or(false)
            {
                return Err("SYSTEM_ILK_PROTECTED".to_string());
            }
        }
        let mut changes = LifecycleChanges::default();
        for ilk_id in &ilk_ids {
            changes
                .purged_aliases
                .extend(self.remove_ilk_physically(ilk_id));
            changes.purged_ilks.push(ilk_id.clone());
        }
        let dropped_channels = self.drop_channels_in_scope(&req.tenant_id, &mut changes);
        self.tenants.remove(&req.tenant_id);
        changes.purged_tenants.push(req.tenant_id.clone());
        Ok((
            json!({"status": "ok", "tenant_id": req.tenant_id, "state": "purged",
                   "purged_ilks": changes.purged_ilks.len(),
                   "dropped_channels": dropped_channels}),
            changes,
        ))
    }

    /// The channels other ILKs still hold in a purged tenant's scope (a person charged elsewhere
    /// keeps the keys of the tenant they left) go with it: their namespace is gone, and no node of
    /// that tenant is left to look them up (TENANT_HAS_NODES). Answers how many.
    fn drop_channels_in_scope(&mut self, scope: &str, changes: &mut LifecycleChanges) -> usize {
        let mut holders: Vec<String> = self
            .ilks
            .values()
            .filter(|ilk| {
                ilk.channels
                    .iter()
                    .any(|channel| channel_scope(channel) == scope)
            })
            .map(|ilk| ilk.ilk_id.clone())
            .collect();
        holders.sort_unstable();
        let mut dropped = 0;
        for ilk_id in holders {
            let Some(ilk) = self.ilks.get_mut(&ilk_id) else {
                continue;
            };
            let (gone, kept): (Vec<ChannelRecord>, Vec<ChannelRecord>) =
                std::mem::take(&mut ilk.channels)
                    .into_iter()
                    .partition(|channel| channel_scope(channel) == scope);
            ilk.channels = kept;
            for channel in &gone {
                let key = channel_key(channel);
                if self.ich_lookup.get(&key) == Some(&ilk_id) {
                    self.ich_lookup.remove(&key);
                }
            }
            dropped += gone.len();
            changes.trimmed_ilks.push(ilk.clone());
        }
        dropped
    }

    fn create_tenant(&mut self, req: TntCreateRequest) -> Result<Value, String> {
        validate_non_empty("name", &req.name)?;
        if let Some(sponsor_tenant_id) = req.sponsor_tenant_id.as_deref() {
            let _ = parse_prefixed_uuid(sponsor_tenant_id, "tnt")?;
            if !self.tenants.contains_key(sponsor_tenant_id) {
                return Err("INVALID_SPONSOR_TENANT".to_string());
            }
            if self.tenant_is_deleted(sponsor_tenant_id) {
                return Err("TENANT_DELETED".to_string());
            }
        }
        let normalized_name = req.name.trim().to_string();
        let normalized_domain = req
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string());
        let status = req
            .status
            .unwrap_or_else(|| "pending".to_string())
            .trim()
            .to_ascii_lowercase();
        if !matches!(status.as_str(), "pending" | "active" | "suspended") {
            return Err("INVALID_REQUEST".to_string());
        }

        if let Some((tenant, matched_by)) =
            self.find_tenant_by_hint(&normalized_name, normalized_domain.as_deref())
        {
            if tenant.deleted_at_ms.is_some() {
                return Err("TENANT_DELETED".to_string());
            }
            return Ok(json!({
                "status": "ok",
                "tenant_id": tenant.tenant_id,
                "created": false,
                "matched_by": matched_by,
                "sponsor_tenant_id": tenant.sponsor_tenant_id,
            }));
        }

        let tenant_id = format!("tnt:{}", Uuid::new_v4());
        let sponsor_tenant_id = req.sponsor_tenant_id.clone();
        self.tenants.insert(
            tenant_id.clone(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: tenant_id.clone(),
                name: normalized_name,
                domain: normalized_domain,
                status,
                settings: req.settings.unwrap_or_else(|| json!({})),
                sponsor_tenant_id: sponsor_tenant_id.clone(),
            },
        );

        Ok(json!({
            "status": "ok",
            "tenant_id": tenant_id,
            "created": true,
            "matched_by": serde_json::Value::Null,
            "sponsor_tenant_id": sponsor_tenant_id,
        }))
    }

    fn validate_sponsor_assignment(
        &self,
        tenant_id: &str,
        sponsor_tenant_id: Option<&str>,
    ) -> Result<Option<String>, String> {
        let tenant_id = tenant_id.trim();
        let _ = parse_prefixed_uuid(tenant_id, "tnt")?;
        let Some(sponsor_tenant_id) = sponsor_tenant_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Ok(None);
        };
        let _ = parse_prefixed_uuid(sponsor_tenant_id, "tnt")?;
        if sponsor_tenant_id == tenant_id {
            return Err("INVALID_SPONSOR_RELATION".to_string());
        }
        if !self.tenants.contains_key(sponsor_tenant_id) {
            return Err("INVALID_SPONSOR_TENANT".to_string());
        }

        let mut cursor = Some(sponsor_tenant_id.to_string());
        while let Some(current_id) = cursor {
            if current_id == tenant_id {
                return Err("INVALID_SPONSOR_RELATION".to_string());
            }
            cursor = self
                .tenants
                .get(&current_id)
                .and_then(|tenant| tenant.sponsor_tenant_id.clone());
        }

        Ok(Some(sponsor_tenant_id.to_string()))
    }

    fn parse_optional_sponsor_update(
        &self,
        tenant_id: &str,
        sponsor_tenant_id: Option<Value>,
    ) -> Result<Option<Option<String>>, String> {
        let Some(raw_value) = sponsor_tenant_id else {
            return Ok(None);
        };
        match raw_value {
            Value::Null => Ok(Some(None)),
            Value::String(value) => self
                .validate_sponsor_assignment(tenant_id, Some(&value))
                .map(Some),
            _ => Err("INVALID_REQUEST".to_string()),
        }
    }

    fn update_tenant(&mut self, req: TntUpdateRequest) -> Result<Value, String> {
        let tenant_id = req.tenant_id.trim().to_string();
        let _ = parse_prefixed_uuid(&tenant_id, "tnt")?;
        // The root tenant is the system's own: SY.identity rewrites it at every boot and resync
        // (`ensure_default_root_tenant`), so an edit would be undone later without a word. Refused
        // up front, like delete, restore and purge.
        if tenant_id == DEFAULT_ROOT_TENANT_ID {
            return Err("TENANT_ROOT_PROTECTED".to_string());
        }
        let sponsor_update =
            self.parse_optional_sponsor_update(&tenant_id, req.sponsor_tenant_id)?;
        if let Some(Some(sponsor)) = sponsor_update.as_ref() {
            if self.tenant_is_deleted(sponsor) {
                return Err("TENANT_DELETED".to_string());
            }
        }

        let current = self
            .tenants
            .get(&tenant_id)
            .ok_or_else(|| "TENANT_NOT_FOUND".to_string())?;
        if current.deleted_at_ms.is_some() {
            return Err("TENANT_DELETED".to_string());
        }

        // Every field is checked before any changes, so a refused update leaves the tenant as it
        // was.
        let name = match req.name {
            Some(name) => {
                validate_non_empty("name", &name)?;
                Some(name.trim().to_string())
            }
            None => None,
        };
        // `Some(None)` clears the domain (an empty string).
        let domain = req
            .domain
            .map(|domain| normalize_tenant_domain(Some(&domain)));
        let status = match req.status {
            Some(status) => {
                let status = status.trim().to_ascii_lowercase();
                if !matches!(status.as_str(), "pending" | "active" | "suspended") {
                    return Err("INVALID_REQUEST".to_string());
                }
                Some(status)
            }
            None => None,
        };
        // create_tenant finds a tenant by its domain, then by its name, so two tenants must never
        // share either. Another tenant holding it, marked deleted or not (a deleted tenant keeps
        // its name and domain reserved), refuses the change; keeping the current value is no change.
        if let Some(name) = name.as_deref() {
            if normalize_tenant_name(name) != normalize_tenant_name(&current.name)
                && self.another_tenant_holds(&tenant_id, |other| {
                    normalize_tenant_name(&other.name) == normalize_tenant_name(name)
                })
            {
                return Err("TENANT_NAME_TAKEN".to_string());
            }
        }
        if let Some(Some(domain)) = domain.as_ref() {
            if normalize_tenant_domain(current.domain.as_deref()).as_deref()
                != Some(domain.as_str())
                && self.another_tenant_holds(&tenant_id, |other| {
                    normalize_tenant_domain(other.domain.as_deref()).as_deref()
                        == Some(domain.as_str())
                })
            {
                return Err("TENANT_DOMAIN_TAKEN".to_string());
            }
        }

        let tenant = self
            .tenants
            .get_mut(&tenant_id)
            .ok_or_else(|| "TENANT_NOT_FOUND".to_string())?;
        if let Some(name) = name {
            tenant.name = name;
        }
        if let Some(domain) = domain {
            tenant.domain = domain;
        }
        if let Some(status) = status {
            tenant.status = status;
        }
        if let Some(settings) = req.settings {
            tenant.settings = settings;
        }
        if let Some(sponsor_tenant_id) = sponsor_update {
            tenant.sponsor_tenant_id = sponsor_tenant_id;
        }

        Ok(json!({
            "status": "ok",
            "tenant_id": tenant_id,
            "sponsor_tenant_id": tenant.sponsor_tenant_id,
        }))
    }

    /// Whether a tenant other than `tenant_id` matches `holds`.
    fn another_tenant_holds(&self, tenant_id: &str, holds: impl Fn(&TenantRecord) -> bool) -> bool {
        self.tenants
            .values()
            .any(|other| other.tenant_id != tenant_id && holds(other))
    }

    fn set_tenant_sponsor(&mut self, req: TntSetSponsorRequest) -> Result<Value, String> {
        self.update_tenant(TntUpdateRequest {
            tenant_id: req.tenant_id,
            name: None,
            domain: None,
            status: None,
            settings: None,
            sponsor_tenant_id: Some(req.sponsor_tenant_id),
        })
    }

    fn set_ich_enabled(&mut self, ich_id: &str, enabled: bool) -> Result<Value, String> {
        let _ = parse_prefixed_uuid(ich_id, "ich")?;
        let mut updated: Option<(String, Option<String>)> = None;
        for (ilk_id, ilk) in &mut self.ilks {
            if ilk.deleted_at_ms.is_some() {
                continue;
            }
            if let Some(channel) = ilk
                .channels
                .iter_mut()
                .find(|channel| channel.ich_id == ich_id)
            {
                channel.enabled = enabled;
                updated = Some((ilk_id.clone(), channel.owner_l2_name.clone()));
                break;
            }
        }
        let Some((ilk_id, owner_l2_name)) = updated else {
            return Err("ICH_NOT_FOUND".to_string());
        };
        Ok(json!({
            "status": "ok",
            "ilk_id": ilk_id,
            "ich_id": ich_id,
            "enabled": enabled,
            "owner_l2_name": owner_l2_name,
        }))
    }

    fn ich_owner_l2_name(&self, ich_id: &str) -> Result<Option<String>, String> {
        let _ = parse_prefixed_uuid(ich_id, "ich")?;
        for ilk in self.ilks.values() {
            if ilk.deleted_at_ms.is_some() {
                continue;
            }
            if let Some(channel) = ilk.channels.iter().find(|channel| channel.ich_id == ich_id) {
                return Ok(channel.owner_l2_name.clone());
            }
        }
        Err("ICH_NOT_FOUND".to_string())
    }

    fn metrics(&self) -> Value {
        let deleted_ilks = self
            .ilks
            .values()
            .filter(|entry| entry.deleted_at_ms.is_some())
            .count();
        json!({
            "tenant_count": self.tenants.len(),
            "ilk_count": self.ilks.len(),
            "ich_count": self.ich_lookup.len(),
            "alias_count": self.aliases.len(),
            "deleted_ilk_count": deleted_ilks,
        })
    }

    fn gc_expired_aliases(&mut self, now_ms: u64) -> usize {
        let mut expired_old_ids = Vec::new();
        self.aliases.retain(|old_ilk_id, entry| {
            let keep = entry.expires_at_ms > now_ms;
            if !keep {
                expired_old_ids.push(old_ilk_id.clone());
            }
            keep
        });

        for old_ilk_id in &expired_old_ids {
            if let Some(ilk) = self.ilks.get_mut(old_ilk_id) {
                if ilk.registration_status == "temporary" && ilk.deleted_at_ms.is_none() {
                    ilk.deleted_at_ms = Some(now_ms);
                }
            }
        }
        if !expired_old_ids.is_empty() {
            self.ich_lookup
                .retain(|_, ilk_id| !expired_old_ids.iter().any(|old| old == ilk_id));
        }
        expired_old_ids.len()
    }

    fn build_full_sync_chunks(
        &self,
        chunk_items: usize,
        chunk_bytes: usize,
    ) -> Vec<IdentityFullSyncChunk> {
        let chunk_items = chunk_items.max(1);
        let mut tenants: Vec<TenantRecord> = self.tenants.values().cloned().collect();
        let mut ilks: Vec<IlkRecord> = self.ilks.values().cloned().collect();
        let mut aliases: Vec<AliasSnapshotRecord> = self
            .aliases
            .iter()
            .map(|(old_ilk_id, alias)| AliasSnapshotRecord {
                old_ilk_id: old_ilk_id.clone(),
                canonical_ilk_id: alias.canonical_ilk_id.clone(),
                expires_at_ms: alias.expires_at_ms,
            })
            .collect();
        tenants.sort_by(|a, b| a.tenant_id.cmp(&b.tenant_id));
        ilks.sort_by(|a, b| a.ilk_id.cmp(&b.ilk_id));
        aliases.sort_by(|a, b| a.old_ilk_id.cmp(&b.old_ilk_id));

        // The ILKs in groups of at most `chunk_items` records and `chunk_bytes` serialized, each
        // with one record at least, so a record past the bytes alone still goes, in a chunk of its
        // own.
        let mut ilk_groups: Vec<Vec<IlkRecord>> = Vec::new();
        let mut group: Vec<IlkRecord> = Vec::new();
        let mut group_bytes = 0usize;
        for ilk in ilks {
            let size = serde_json::to_vec(&ilk)
                .map(|bytes| bytes.len())
                .unwrap_or(0);
            if !group.is_empty() && (group.len() >= chunk_items || group_bytes + size > chunk_bytes)
            {
                ilk_groups.push(std::mem::take(&mut group));
                group_bytes = 0;
            }
            group_bytes += size;
            group.push(ilk);
        }
        if !group.is_empty() {
            ilk_groups.push(group);
        }
        let tenant_chunks = tenants.len().div_ceil(chunk_items);
        let ilk_chunks = ilk_groups.len();
        let alias_chunks = aliases.len().div_ceil(chunk_items);
        let total_chunks = tenant_chunks.max(ilk_chunks).max(alias_chunks).max(1);
        let mut ilk_groups = ilk_groups.into_iter();

        let mut out = Vec::with_capacity(total_chunks);
        for i in 0..total_chunks {
            out.push(IdentityFullSyncChunk {
                version: IDENTITY_SYNC_VERSION,
                operation: SYNC_OP_FULL_SYNC.to_string(),
                chunk: (i + 1) as u32,
                total_chunks: total_chunks as u32,
                tenants: slice_chunk(&tenants, i, chunk_items),
                ilks: ilk_groups.next().unwrap_or_default(),
                aliases: slice_chunk(&aliases, i, chunk_items),
            });
        }
        out
    }

    fn from_full_sync_chunks(chunks: &[IdentityFullSyncChunk]) -> Result<Self, String> {
        let mut ordered = chunks.to_vec();
        ordered.sort_by_key(|chunk| chunk.chunk);

        let mut store = IdentityStore::default();

        for chunk in &ordered {
            for tenant in &chunk.tenants {
                store
                    .tenants
                    .insert(tenant.tenant_id.clone(), tenant.clone());
            }
            for ilk in &chunk.ilks {
                store.ilks.insert(ilk.ilk_id.clone(), ilk.clone());
            }
            for alias in &chunk.aliases {
                store.aliases.insert(
                    alias.old_ilk_id.clone(),
                    AliasRecord {
                        canonical_ilk_id: alias.canonical_ilk_id.clone(),
                        expires_at_ms: alias.expires_at_ms,
                    },
                );
            }
        }

        for (ilk_id, ilk) in &store.ilks {
            if ilk.deleted_at_ms.is_some() {
                continue;
            }
            for channel in &ilk.channels {
                store
                    .ich_lookup
                    .insert(channel_key(channel), ilk_id.clone());
            }
        }

        if store.tenants.is_empty() {
            return Err("full sync payload did not include tenants".to_string());
        }
        Ok(store)
    }

    fn apply_delta(&mut self, delta: IdentityDelta) {
        match delta {
            IdentityDelta::TenantUpsert { tenant } => {
                self.tenants.insert(tenant.tenant_id.clone(), tenant);
            }
            IdentityDelta::TenantDelete { tenant_id } => {
                self.tenants.remove(&tenant_id);
            }
            IdentityDelta::IlkUpsert { ilk } => {
                let ilk_id = ilk.ilk_id.clone();
                self.ich_lookup
                    .retain(|_, mapped_ilk| mapped_ilk != &ilk_id);
                if ilk.deleted_at_ms.is_none() {
                    for channel in &ilk.channels {
                        self.ich_lookup.insert(channel_key(channel), ilk_id.clone());
                    }
                }
                self.ilks.insert(ilk_id, ilk);
            }
            IdentityDelta::IlkDelete { ilk_id } => {
                // Never hard-remove a well-known system ilk: mirrors the delete_ilk handler's
                // SYSTEM_ILK_PROTECTED guard, a net under the primary's deltas. Unless this copy
                // is retired (FINDINGS A-191): the operator's purge of a retired one reaches every
                // replica as this delta.
                if self
                    .ilks
                    .get(&ilk_id)
                    .is_some_and(|ilk| is_well_known_system_ilk(ilk) && !is_retired_system_ilk(ilk))
                {
                    return;
                }
                self.aliases.retain(|old_ilk_id, alias| {
                    old_ilk_id != &ilk_id && alias.canonical_ilk_id != ilk_id
                });
                self.ich_lookup
                    .retain(|_, mapped_ilk| mapped_ilk != &ilk_id);
                self.ilks.remove(&ilk_id);
            }
            IdentityDelta::AliasUpsert { alias } => {
                self.aliases.insert(
                    alias.old_ilk_id.clone(),
                    AliasRecord {
                        canonical_ilk_id: alias.canonical_ilk_id,
                        expires_at_ms: alias.expires_at_ms,
                    },
                );
            }
            IdentityDelta::AliasDelete { old_ilk_id } => {
                self.aliases.remove(&old_ilk_id);
            }
        }
    }

    /// A replica applies one of the primary's deltas, then seeds this hive's system ILKs again
    /// (FINDINGS A-191): a mark the primary put on the ILK of a node this release runs here (a
    /// hive's retirement that crossed a join again under its name) comes off at once, here and in
    /// the replica's next frame to the primary, as the seed takes it off at every start. The
    /// records the seed changed.
    fn apply_primary_delta(&mut self, delta: IdentityDelta, hive: &HiveFile) -> Vec<IlkRecord> {
        self.apply_delta(delta);
        self.ensure_system_ilks_from_hive(hive)
    }

    /// What a replica publishes to the primary (FINDINGS A-385): its own hive's SY nodes' system
    /// ILKs, active and retired, exactly as its seed writes them (`is_seed_record`), by id. A
    /// replica writes no other ILK: every write answers NOT_PRIMARY there, so the rest of its store
    /// is the primary's, and an echo of it could only be as new or older. So is a system ILK of
    /// this hive in another shape (one another node gave a channel on the primary), which stays
    /// out, as the primary holds it.
    fn seeded_system_ilks(&self, hive_id: &str) -> Vec<IlkRecord> {
        let mut ilks: Vec<IlkRecord> = self
            .ilks
            .values()
            .filter(|ilk| is_seed_record(ilk, hive_id))
            .cloned()
            .collect();
        ilks.sort_by(|a, b| a.ilk_id.cmp(&b.ilk_id));
        ilks
    }
}

/// The hive that owns an ilk: the `@<hive>` suffix of its L2 `node_name`. A hive's system ILK names
/// its hive there and in its `identification.hive_id` (`is_system_ilk_of_hive`). Falls back to the
/// explicit `identification.hive_id` only when the node_name carries no `@`.
fn ilk_owning_hive(ilk: &IlkRecord) -> Option<String> {
    if let Some(node_name) = ilk.identification.get("node_name").and_then(|v| v.as_str()) {
        if let Some((_, hive)) = node_name.rsplit_once('@') {
            let hive = hive.trim();
            if !hive.is_empty() {
                return Some(hive.to_string());
            }
        }
    }
    ilk.identification
        .get("hive_id")
        .and_then(|v| v.as_str())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
}

/// An ILK's document once checked: a person's, as ILK_SET_DOCUMENT checked it
/// (`IdentityStore::prepare_person_document`), or a legal entity's, as a write of its structure
/// left it (`IdentityStore::prepare_legal_entity_*`).
#[derive(Debug, Clone)]
struct IlkDocument {
    ilk_id: String,
    /// Its file's prefix in the people folder: `PERSON_FILE_PREFIX` or `LEGAL_ENTITY_FILE_PREFIX`.
    file_prefix: &'static str,
    /// The document's canonical form, which the record keeps.
    document: Value,
    /// Its canonical bytes (`canonical_document_bytes`), its file's content.
    bytes: Vec<u8>,
    /// The SHA-256 of `bytes`, 64 lowercase hex.
    hash: String,
    /// The record holds another document, or none: this one is a new version.
    changed: bool,
}

impl IlkDocument {
    fn file_name(&self) -> Option<String> {
        document_file_name(self.file_prefix, &self.ilk_id, &self.hash)
    }
}

/// A person's document with `settings` written into its `personality`, every other field as it was:
/// ILK_SET_DOCUMENT's settings mode (docs/digital-executive-v1-cloud-asks.md §1.4), which changes the
/// document a person was born with and never makes one. `settings` is an object of at least one of
/// `PERSON_SETTINGS`, each text within its limit with no control character, as the plain ED's blank
/// takes it; a removable one may be `null`, which removes it. The zone is checked with the whole
/// document (`check_person_document`). Each refusal is `INVALID_REQUEST` and names what the settings
/// take, never a value (FINDINGS A-232).
fn document_with_settings(document: Option<&Value>, settings: &Value) -> Result<Value, String> {
    let invalid = |detail: &str| lifecycle_error("INVALID_REQUEST", detail);
    let takes = format!(
        "settings takes {}, at least one",
        PERSON_SETTINGS.map(|setting| setting.field).join(", ")
    );
    let Some(settings) = settings.as_object().filter(|settings| !settings.is_empty()) else {
        return Err(invalid(&format!("{takes}, in a JSON object")));
    };
    for (field, value) in settings {
        let Some(setting) = PERSON_SETTINGS
            .iter()
            .find(|setting| setting.field == field)
        else {
            return Err(invalid(&format!("{takes}, and nothing else")));
        };
        let removed = setting.removable && value.is_null();
        let text = value.as_str().is_some_and(|text| {
            !text.trim().is_empty()
                && text.len() <= setting.max_bytes
                && !text.chars().any(char::is_control)
        });
        if !removed && !text {
            let or_null = if setting.removable {
                ", or null to remove it"
            } else {
                ""
            };
            return Err(invalid(&format!(
                "settings' {field} is text of at most {} bytes, not empty, with no control \
                 character{or_null}",
                setting.max_bytes
            )));
        }
    }
    let Some(mut document) = document.cloned() else {
        return Err(invalid(
            "the person has no document yet: settings change the document a person was born with",
        ));
    };
    let Some(personality) = document
        .get_mut("personality")
        .and_then(Value::as_object_mut)
    else {
        return Err(invalid(
            "the person's document has no personality for the settings to change",
        ));
    };
    for (field, value) in settings {
        if value.is_null() {
            personality.remove(field);
        } else {
            personality.insert(field.clone(), value.clone());
        }
    }
    Ok(document)
}

/// A person's document's checks (docs/digital-executive-v1-stage-2.md §1.2): a JSON object, of
/// `"schema": 1`, with top-level keys from `PERSON_DOCUMENT_KEYS` only, its personality's zone, when
/// it names one, a name the IANA database spells so (`EdZone::is_iana_name`, docs/digital-
/// executive-v1-cloud-asks.md §1.4), at most 64 KiB in its canonical bytes. Each refusal is
/// `INVALID_REQUEST` and names what the document takes, never a value it holds (FINDINGS A-232).
/// Answers its canonical form and its canonical bytes:
/// serde_json's compact serialization (`to_vec`, no spaces) of the canonical form (`canonical_json`,
/// every object's keys sorted by their bytes, at every depth). Their SHA-256 is the document's hash,
/// and they are its file's content.
fn check_person_document(document: &Value) -> Result<(Value, Vec<u8>), String> {
    let Some(fields) = document.as_object() else {
        return Err(lifecycle_error(
            "INVALID_REQUEST",
            "document must be a JSON object",
        ));
    };
    if fields
        .keys()
        .any(|key| !PERSON_DOCUMENT_KEYS.contains(&key.as_str()))
    {
        return Err(lifecycle_error(
            "INVALID_REQUEST",
            &format!(
                "document takes only the top-level keys {}",
                PERSON_DOCUMENT_KEYS.join(", ")
            ),
        ));
    }
    if fields.get("schema").and_then(Value::as_u64) != Some(PERSON_DOCUMENT_SCHEMA) {
        return Err(lifecycle_error(
            "INVALID_REQUEST",
            "document must hold \"schema\": 1",
        ));
    }
    // The zone an ED's clock runs in: whoever writes it, a name its conscious reads, never a typo
    // that would leave the ED in UTC.
    if let Some(zone) = fields
        .get("personality")
        .and_then(|personality| personality.get("timezone"))
    {
        if !zone.as_str().is_some_and(EdZone::is_iana_name) {
            return Err(lifecycle_error(
                "INVALID_REQUEST",
                "document's personality.timezone must be a zone as the IANA database spells it, \
                 such as Europe/Madrid",
            ));
        }
    }
    let canonical = canonical_json(document);
    let bytes = serde_json::to_vec(&canonical)
        .map_err(|_| lifecycle_error("INVALID_REQUEST", "document could not be serialized"))?;
    if bytes.len() > PERSON_DOCUMENT_MAX_BYTES {
        return Err(lifecycle_error(
            "INVALID_REQUEST",
            "document must be at most 65536 bytes serialized",
        ));
    }
    Ok((canonical, bytes))
}

/// ILK_UPDATE_PERSON's `phones`, each as its channel's key (`phone_key`): at most
/// `PERSON_PHONES_MAX`, none twice. Why not, naming the first that fails.
fn person_phone_keys(phones: &[String]) -> Result<Vec<String>, String> {
    if phones.len() > PERSON_PHONES_MAX {
        return Err(format!(
            "phones holds {} numbers, past its {PERSON_PHONES_MAX}",
            phones.len()
        ));
    }
    let mut keys: Vec<String> = Vec::new();
    for (index, phone) in phones.iter().enumerate() {
        let Some(key) = phone_key(phone) else {
            return Err(format!("phones[{index}] is no phone: {PHONE_RULE}"));
        };
        if keys.contains(&key) {
            return Err(format!("phones[{index}] is {key} again"));
        }
        keys.push(key);
    }
    Ok(keys)
}

/// The phone a registration carries in its identification (`register_human`'s, the frontdesk's),
/// taken out of it as its channel's key (`phone_key`): None when it carries none, or an empty
/// one. Only a person's registration carries one.
fn take_registration_phone(
    identification: &mut Value,
    ilk_type: &str,
) -> Result<Option<String>, String> {
    let Some(value) = identification
        .as_object_mut()
        .and_then(|fields| fields.remove("phone"))
    else {
        return Ok(None);
    };
    if identification_value_is_empty(&value) {
        return Ok(None);
    }
    if ilk_type.trim() != "human" {
        return Err(lifecycle_error(
            "INVALID_IDENTIFICATION",
            "only a person's registration carries a phone",
        ));
    }
    value.as_str().and_then(phone_key).map(Some).ok_or_else(|| {
        lifecycle_error(
            "INVALID_IDENTIFICATION",
            &format!("phone is no phone: {PHONE_RULE}"),
        )
    })
}

/// A person's phones: their channels `phone`, in the order they hold them.
fn person_phones(person: &IlkRecord) -> Vec<String> {
    person
        .channels
        .iter()
        .filter(|channel| channel.channel_type == PHONE_CHANNEL)
        .map(|channel| channel.address.clone())
        .collect()
}

/// Whether `value` is an id of the structure: a position's or a responsibility's, Cloud's own, 1
/// to 64 lower case letters, digits and hyphens.
fn is_structure_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= STRUCTURE_ID_MAX_BYTES
        && value
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

/// Text of the structure, trimmed: not blank, at most `max_bytes`, with no control character, but
/// line breaks where `lines`. Answers the trimmed text, or what the text takes.
fn check_structure_text(value: &str, max_bytes: usize, lines: bool) -> Result<String, String> {
    let text = value.trim();
    let control = text
        .chars()
        .any(|c| c.is_control() && !(lines && (c == '\n' || c == '\t')));
    if text.is_empty() || text.len() > max_bytes || control {
        let breaks = if lines { ", but line breaks" } else { "" };
        return Err(format!(
            "is text of at most {max_bytes} bytes, not blank, with no control character{breaks}"
        ));
    }
    Ok(text.to_string())
}

/// A position's form (`INVALID_POSITION`, with what in it is wrong, never a value), its texts
/// trimmed: its id and every id it names of the structure's form (`is_structure_id`), its name
/// and texts within their bounds, the holder's ILK canonical and its channels some of `email` and
/// `phone`, each once. What a position names of the rest of the structure is the whole's check
/// (`IdentityStore::structure_failures`).
fn checked_position(mut position: Position) -> Result<Position, String> {
    let invalid = |detail: String| lifecycle_error(INVALID_POSITION, &detail);
    let id_form = "1 to 64 lower case letters, digits and hyphens";
    if !is_structure_id(&position.id) {
        return Err(invalid(format!("id is {id_form}")));
    }
    position.name = check_structure_text(&position.name, STRUCTURE_NAME_MAX_BYTES, false)
        .map_err(|why| invalid(format!("name {why}")))?;
    if position
        .reports_to
        .as_deref()
        .is_some_and(|boss| !is_structure_id(boss))
    {
        return Err(invalid(format!(
            "reports_to is a position's id, {id_form}, or null"
        )));
    }
    if let Some(holder) = &position.holder {
        if !is_canonical_id(&holder.ilk, "ilk") {
            return Err(invalid(
                "holder.ilk is ilk:<uuid>, the uuid lower case and hyphenated".to_string(),
            ));
        }
        let mut seen = HashSet::new();
        if holder
            .contact_channels
            .iter()
            .any(|channel| !CONTACT_CHANNELS.contains(&channel.as_str()) || !seen.insert(channel))
        {
            return Err(invalid(format!(
                "holder.contact_channels takes {}, each once",
                CONTACT_CHANNELS.join(" and ")
            )));
        }
    }
    for responsibility in &mut position.responsibilities {
        if !is_structure_id(&responsibility.id) {
            return Err(invalid(format!("a responsibility's id is {id_form}")));
        }
        let which = format!("responsibility {}'s", responsibility.id);
        responsibility.text =
            check_structure_text(&responsibility.text, RESPONSIBILITY_TEXT_MAX_BYTES, true)
                .map_err(|why| invalid(format!("{which} text {why}")))?;
        let limits = responsibility.limits.trim();
        if !limits.is_empty() {
            responsibility.limits =
                check_structure_text(limits, RESPONSIBILITY_LIMITS_MAX_BYTES, true)
                    .map_err(|why| invalid(format!("{which} limits {why}")))?;
        } else {
            responsibility.limits = String::new();
        }
        if responsibility
            .approver
            .as_deref()
            .is_some_and(|approver| !is_structure_id(approver))
        {
            return Err(invalid(format!(
                "{which} approver is a position's id, {id_form}, or null"
            )));
        }
    }
    Ok(position)
}

/// `Ok` for no failure; else the refusal, the first rule's code and every failure, `CODE: detail`.
fn refuse_failures(failures: Vec<(&'static str, String)>) -> Result<(), String> {
    let Some((code, _)) = failures.first() else {
        return Ok(());
    };
    let detail = failures
        .iter()
        .map(|(code, detail)| format!("{code}: {detail}"))
        .collect::<Vec<_>>()
        .join("; ");
    Err(lifecycle_error(code, &detail))
}

/// A JSON value with every object's keys in sorted order, at every depth. serde_json's `Map` keeps
/// its keys sorted already, but its `preserve_order` feature, which any crate of the build can turn
/// on for all of them, keeps them in insertion order instead: rebuilt in sorted order, the value
/// serializes the same either way.
fn canonical_json(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut keys: Vec<&String> = fields.keys().collect();
            keys.sort_unstable();
            Value::Object(
                keys.into_iter()
                    .map(|key| (key.clone(), canonical_json(&fields[key.as_str()])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_json).collect()),
        other => other.clone(),
    }
}

fn sha256_hex_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// An ILK's document's file in the people folder: `person-<uuid>_<hash16>.json` for a person
/// (docs/digital-executive-v1-stage-2.md §1.2), `legal-<uuid>_<hash16>.json` for a legal entity
/// (docs/digital-executive-v1-layer-3.md §14): `file_prefix`, the ILK's uuid without `ilk:` and the
/// hash's 16-hex prefix, the blob store's flat `<name>_<hash16>.<ext>`. `None` for an id or a hash
/// that is not canonical.
fn document_file_name(file_prefix: &str, ilk_id: &str, hash: &str) -> Option<String> {
    let uuid = parse_prefixed_uuid(ilk_id, "ilk").ok()?;
    let short = hash.get(..16)?;
    (hash.len() == 64
        && hash
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then(|| format!("{file_prefix}-{uuid}_{short}.json"))
}

/// Whether `name` is one of an ILK's files: `<person_prefix><16 lowercase hex>.json`, with
/// `person_prefix` = `person-<uuid>_` (or `legal-<uuid>_`).
fn is_person_document_file(name: &str, person_prefix: &str) -> bool {
    name.strip_prefix(person_prefix)
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|hash16| {
            hash16.len() == 16
                && hash16
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Writes a person's document into the people folder (docs/digital-executive-v1-stage-2.md §1.2):
/// `<people_dir>/<file>`, exactly its canonical bytes, and answers the file's name. It creates the
/// folder when it is missing. The folder is shared with the workers by Syncthing, so the file is
/// written next to it, in the blob root (the same filesystem, and shared by nobody), synced, and
/// renamed in whole, as SY.architect writes the agent assets: a worker never sees half a file. Its
/// mode is 0644, whatever the umask. Only the primary writes; a replica never does.
fn write_person_document_file(people_dir: &Path, document: &IlkDocument) -> io::Result<String> {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    let file_name = document.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the person's id or the document's hash is not canonical",
        )
    })?;
    let blob_root = people_dir.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the people folder has no parent directory",
        )
    })?;
    fs::create_dir_all(people_dir)?;
    let tmp_path = blob_root.join(format!(".{file_name}.tmp"));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;
        file.write_all(&document.bytes)?;
        file.sync_all()?;
        drop(file);
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o644))?;
        fs::rename(&tmp_path, people_dir.join(&file_name))
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(file_name)
}

/// Keeps a person's newest `PERSON_DOCUMENT_VERSIONS_KEPT` files in the people folder and removes
/// the older ones (docs/digital-executive-v1-stage-2.md §1.2): another hive's SHM may still name a
/// version that its newer one has not replaced yet (A-338). `current`, the file the record names, is
/// always kept; the person's other files (`is_person_document_file`) are ranked by their
/// modification time, newest first, and by name on a tie. Nothing else in the folder is touched.
/// Answers the names it removed.
fn prune_person_documents(
    people_dir: &Path,
    file_prefix: &str,
    ilk_id: &str,
    current: &str,
) -> io::Result<Vec<String>> {
    let uuid = parse_prefixed_uuid(ilk_id, "ilk").map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the person's id is not canonical",
        )
    })?;
    let person_prefix = format!("{file_prefix}-{uuid}_");
    let mut others: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in fs::read_dir(people_dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == current || !is_person_document_file(&name, &person_prefix) {
            continue;
        }
        // The entry itself, never what a link names.
        let metadata = entry.metadata()?;
        if !metadata.is_file() {
            continue;
        }
        let modified = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
        others.push((modified, name));
    }
    others.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut removed = Vec::new();
    for (_, name) in others
        .into_iter()
        .skip(PERSON_DOCUMENT_VERSIONS_KEPT.saturating_sub(1))
    {
        fs::remove_file(people_dir.join(&name))?;
        removed.push(name);
    }
    Ok(removed)
}

/// Removes every document of the purged `ilk_ids` from the people folder (FINDINGS A-425): a
/// purge is physical and final, and the folder reaches every worker, which Syncthing empties of
/// them too. Only their files (`is_person_document_file`, a person's or a legal entity's) go, the
/// entries themselves and never what a link names; an id that is not canonical, or one with no
/// file (a node's), removes nothing, and so does a folder that is not there. Answers the names it
/// removed, sorted.
fn remove_people_documents(people_dir: &Path, ilk_ids: &[String]) -> io::Result<Vec<String>> {
    let prefixes: Vec<String> = ilk_ids
        .iter()
        .filter_map(|ilk_id| parse_prefixed_uuid(ilk_id, "ilk").ok())
        .flat_map(|uuid| {
            [PERSON_FILE_PREFIX, LEGAL_ENTITY_FILE_PREFIX]
                .map(|file_prefix| format!("{file_prefix}-{uuid}_"))
        })
        .collect();
    if prefixes.is_empty() {
        return Ok(Vec::new());
    }
    let entries = match fs::read_dir(people_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut removed = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !prefixes
            .iter()
            .any(|prefix| is_person_document_file(&name, prefix))
            || !entry.metadata()?.is_file()
        {
            continue;
        }
        fs::remove_file(entry.path())?;
        removed.push(name);
    }
    removed.sort();
    Ok(removed)
}

struct IdentityRuntime {
    hive_id: String,
    is_primary: bool,
    db_config: Option<PgConfig>,
    merge_alias_ttl_secs: u64,
    store: IdentityStore,
    // action -> allowed prefixes by node name
    // e.g. "ILK_PROVISION" -> ["IO."]
    // special full names allowed are represented as exacts in `allowed_exacts`.
    allowed_prefixes: HashMap<&'static str, Vec<&'static str>>,
    allowed_exacts: HashMap<&'static str, HashSet<String>>,
    /// The Fluxbee Cloud relay, the only caller that may write a `cloud` channel (an account's
    /// email) and the installation-wide scope. SY.cloud runs on the primary's hive.
    cloud_relay: String,
    /// The people folder, `<blob_root>/people` (`configured_blob_root`), where the primary writes
    /// each person's document (ILK_SET_DOCUMENT). A replica never writes there: Syncthing brings the
    /// folder to the workers.
    people_dir: PathBuf,
    /// The postgres secret the primary's pool runs with, and the vault client to ask about it
    /// again when SY.vault re-announces it at its boot (FINDINGS A-420). `None` on a replica, which
    /// ignores the notice; a primary runs only with its database (FINDINGS A-438).
    postgres_in_use: Option<(VaultClient, fluxbee_sdk::SecretInUse)>,
}

impl IdentityRuntime {
    fn new(
        hive: &HiveFile,
        _state_dir: PathBuf,
        is_primary: bool,
        db_config: Option<PgConfig>,
    ) -> Self {
        let mut allowed_prefixes: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        allowed_prefixes.insert(MSG_ILK_PROVISION, vec!["IO."]);
        allowed_prefixes.insert(MSG_ILK_LIST, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_ILK_GET, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_LEGAL_ENTITY_GET, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_TNT_LIST, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_TNT_GET, vec!["SY.admin@"]);
        // The orchestrator of any hive registers, updates, deletes and purges the ILKs of the nodes
        // it runs, and only those: `authorize_orchestrator_ilk_scope` holds it to its own hive's.
        allowed_prefixes.insert(
            MSG_ILK_REGISTER,
            vec!["SY.frontdesk.gov@", "SY.orchestrator@"],
        );
        allowed_prefixes.insert(MSG_ILK_ADD_CHANNEL, vec!["IO.", "SY.frontdesk.gov@"]);
        allowed_prefixes.insert(MSG_ILK_UPDATE, vec!["SY.orchestrator@"]);
        allowed_prefixes.insert(MSG_ILK_SET_DEFINITION, vec!["SY.admin@", "SY.architect@"]);
        allowed_prefixes.insert(MSG_ILK_DELETE, vec!["SY.admin@", "SY.orchestrator@"]);
        allowed_prefixes.insert(
            MSG_ICH_SET_ENABLED,
            vec!["IO.", "SY.admin@", "SY.architect@", "SY.frontdesk.gov@"],
        );
        // Tenants come from the operator (SY.admin, which also relays Fluxbee Cloud) and from
        // Archi. The frontdesk never creates or changes one: a registration goes into the tenant
        // its case already has (operator decision 2026-10-02).
        allowed_prefixes.insert(MSG_TNT_CREATE, vec!["SY.admin@", "SY.architect@"]);
        allowed_prefixes.insert(MSG_TNT_UPDATE, vec!["SY.admin@", "SY.architect@"]);
        allowed_prefixes.insert(MSG_TNT_SET_SPONSOR, vec!["SY.admin@", "SY.architect@"]);
        allowed_prefixes.insert(MSG_ILK_RESTORE, vec!["SY.admin@"]);
        // Charging a person to another tenant: the operator and Fluxbee Cloud (both through
        // SY.admin) and Archi.
        allowed_prefixes.insert(MSG_ILK_SET_TENANT, vec!["SY.admin@", "SY.architect@"]);
        // The orchestrator purges the ilk of a node it kills with purge_instance.
        allowed_prefixes.insert(MSG_ILK_PURGE, vec!["SY.admin@", "SY.orchestrator@"]);
        allowed_prefixes.insert(MSG_TNT_DELETE, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_TNT_RESTORE, vec!["SY.admin@"]);
        allowed_prefixes.insert(MSG_TNT_PURGE, vec!["SY.admin@"]);
        allowed_prefixes.insert("CONFIG_GET", vec!["SY.admin@"]);
        allowed_prefixes.insert("CONFIG_SET", vec!["SY.admin@"]);

        let mut allowed_exacts: HashMap<&'static str, HashSet<String>> = HashMap::new();
        let mut bootstrap = HashSet::new();
        bootstrap.insert(format!("SY.identity@{}", hive.hive_id));
        allowed_exacts.insert(MSG_ILK_REGISTER, bootstrap.clone());
        allowed_exacts.insert(MSG_ILK_UPDATE, bootstrap.clone());
        allowed_exacts.insert(MSG_ILK_SET_DEFINITION, bootstrap.clone());
        allowed_exacts.insert(MSG_ILK_DELETE, bootstrap);
        // SY.cloud, Fluxbee Cloud's door (docs/io-to-sy-v1.md §2, decision 5), by its exact name: a
        // signup's temporary person (`register_human`), and its own door channel on its own ILK
        // alone (`add_channel`, `authorize_ich_enabled_mutation`). Being SY grants it nothing else.
        let cloud = HashSet::from([fluxbee_sdk::cloud::CLOUD_DOOR_NODE.to_string()]);
        for action in [MSG_ILK_PROVISION, MSG_ILK_ADD_CHANNEL, MSG_ICH_SET_ENABLED] {
            allowed_exacts.insert(action, cloud.clone());
        }
        // A removed hive's system ILKs are retired on the operator's SY.admin's word alone
        // (FINDINGS A-191): no prefix, no other hive's SY.admin.
        allowed_exacts.insert(
            MSG_ILK_RETIRE_HIVE,
            HashSet::from([format!("SY.admin@{PRIMARY_HIVE_ID}")]),
        );
        // A virtual person is born on the operator's SY.admin's word alone, as a hive's retirement
        // is: no prefix, no other hive's SY.admin, never Archi or the frontdesk directly
        // (docs/digital-executive-v1-stage-1.md §1.2).
        allowed_exacts.insert(
            MSG_ILK_CREATE_VIRTUAL,
            HashSet::from([format!("SY.admin@{PRIMARY_HIVE_ID}")]),
        );
        // Whom a node's ILK works for and a person's document, likewise: SY.deploy, the operator
        // and Archi reach them through SY.admin's actions (docs/digital-executive-v1-stage-2.md §1).
        allowed_exacts.insert(
            MSG_ILK_SET_WORKS_FOR,
            HashSet::from([format!("SY.admin@{PRIMARY_HIVE_ID}")]),
        );
        allowed_exacts.insert(
            MSG_ILK_SET_DOCUMENT,
            HashSet::from([format!("SY.admin@{PRIMARY_HIVE_ID}")]),
        );
        // A tenant's legal entity and a person's informative data: Fluxbee Cloud writes them,
        // through SY.admin's actions, which stamp the tenant it claims
        // (docs/digital-executive-v1-layer-3.md §9).
        for action in [
            MSG_LEGAL_ENTITY_SET,
            MSG_LEGAL_ENTITY_SET_POSITION,
            MSG_LEGAL_ENTITY_REMOVE_POSITION,
            MSG_ILK_UPDATE_PERSON,
        ] {
            allowed_exacts.insert(
                action,
                HashSet::from([format!("SY.admin@{PRIMARY_HIVE_ID}")]),
            );
        }
        if let Some(frontdesk_node) = configured_identity_frontdesk_node_name(hive) {
            allowed_exacts
                .entry(MSG_ILK_REGISTER)
                .or_default()
                .insert(frontdesk_node.clone());
            allowed_exacts
                .entry(MSG_ILK_ADD_CHANNEL)
                .or_default()
                .insert(frontdesk_node.clone());
            allowed_exacts
                .entry(MSG_ICH_SET_ENABLED)
                .or_default()
                .insert(frontdesk_node);
        }

        let merge_alias_ttl_secs = hive
            .identity
            .as_ref()
            .and_then(|cfg| cfg.merge_alias_ttl_secs)
            .unwrap_or(DEFAULT_MERGE_ALIAS_TTL_SECS);

        Self {
            hive_id: hive.hive_id.clone(),
            is_primary,
            db_config,
            merge_alias_ttl_secs,
            store: IdentityStore::with_default_tenant(),
            allowed_prefixes,
            allowed_exacts,
            cloud_relay: fluxbee_sdk::cloud::CLOUD_DOOR_NODE.to_string(),
            people_dir: configured_blob_root(hive).join(PEOPLE_DIR_NAME),
            postgres_in_use: None,
        }
    }

    /// Run one lifecycle op: snapshot -> op -> persist in ONE transaction -> the purged people's
    /// documents removed (the primary's, FINDINGS A-425) -> deltas. Any error (validation or DB)
    /// restores the snapshot, so a half-applied op never survives in memory.
    async fn run_lifecycle_op(
        &mut self,
        deltas: &mut Vec<IdentityDeltaEnvelope>,
        context: &str,
        op: impl FnOnce(&mut IdentityStore) -> Result<(Value, LifecycleChanges), String>,
    ) -> Value {
        let snapshot = self.store.clone();
        let (ok, changes) = match op(&mut self.store) {
            Ok(done) => done,
            Err(code) => {
                self.store = snapshot;
                return op_error_payload(&code, context);
            }
        };
        if self.is_primary {
            if let Some(database_config) = self.db_config.as_ref() {
                if let Err(err) = persist_lifecycle_in_db(database_config, &changes).await {
                    self.store = snapshot;
                    return db_write_error_payload(context, err.as_ref());
                }
            }
            // Only the primary writes the people folder. The purge stands whatever this does: a
            // file it could not remove is named for the operator.
            match remove_people_documents(&self.people_dir, &changes.purged_ilks) {
                Ok(removed) if !removed.is_empty() => tracing::info!(
                    purged = changes.purged_ilks.len(),
                    removed = ?removed,
                    "identity removed the purged people's documents"
                ),
                Ok(_) => {}
                Err(err) => tracing::warn!(
                    purged = ?changes.purged_ilks,
                    people_dir = %self.people_dir.display(),
                    error = %err,
                    "identity could not remove the purged people's documents: they stay until the operator removes them"
                ),
            }
        }
        for tenant in changes.tenants {
            deltas.push(delta_envelope(IdentityDelta::TenantUpsert { tenant }));
        }
        for ilk in changes.ilks.into_iter().chain(changes.trimmed_ilks) {
            deltas.push(delta_envelope(IdentityDelta::IlkUpsert { ilk }));
        }
        for old_ilk_id in changes.purged_aliases {
            deltas.push(delta_envelope(IdentityDelta::AliasDelete { old_ilk_id }));
        }
        for ilk_id in changes.purged_ilks {
            deltas.push(delta_envelope(IdentityDelta::IlkDelete { ilk_id }));
        }
        for tenant_id in changes.purged_tenants {
            deltas.push(delta_envelope(IdentityDelta::TenantDelete { tenant_id }));
        }
        ok
    }

    /// Persist (on the primary) the ilks one action changed, with the alias a merge left, in ONE
    /// transaction, then queue their deltas. A DB error restores `snapshot` and answers the error
    /// instead of `ok`.
    async fn commit_ilk_changes(
        &mut self,
        deltas: &mut Vec<IdentityDeltaEnvelope>,
        snapshot: Option<IdentityStore>,
        ilk_ids: &[String],
        alias: Option<AliasSnapshotRecord>,
        context: &str,
        ok: Value,
    ) -> Value {
        self.commit_ilk_changes_with_history(deltas, snapshot, ilk_ids, alias, None, context, ok)
            .await
    }

    /// Persist changed ilks (plus a merge's alias and a tenant change's history row) in one
    /// transaction, then queue their deltas; on a DB error the store goes back to `snapshot`.
    async fn commit_ilk_changes_with_history(
        &mut self,
        deltas: &mut Vec<IdentityDeltaEnvelope>,
        snapshot: Option<IdentityStore>,
        ilk_ids: &[String],
        alias: Option<AliasSnapshotRecord>,
        history: Option<&TenantChange>,
        context: &str,
        ok: Value,
    ) -> Value {
        let ilks: Vec<IlkRecord> = ilk_ids
            .iter()
            .filter_map(|ilk_id| self.store.ilks.get(ilk_id).cloned())
            .collect();
        if ilks.is_empty() {
            return ok;
        }
        if self.is_primary {
            if let Some(database_config) = self.db_config.as_ref() {
                if let Err(err) =
                    persist_ilks_state_in_db(database_config, &ilks, alias.as_ref(), history).await
                {
                    if let Some(snapshot) = snapshot {
                        self.store = snapshot;
                    }
                    return db_write_error_payload(context, err.as_ref());
                }
            }
        }
        for ilk in ilks {
            deltas.push(delta_envelope(IdentityDelta::IlkUpsert { ilk }));
        }
        if let Some(alias) = alias {
            deltas.push(delta_envelope(IdentityDelta::AliasUpsert { alias }));
        }
        ok
    }

    /// ILK_SET_DOCUMENT's write, once its checks passed (`prepare_person_document`;
    /// docs/digital-executive-v1-stage-2.md §1.2): `commit_document`, which answers
    /// `{ilk_id, document_hash, file}`.
    async fn commit_person_document(
        &mut self,
        deltas: &mut Vec<IdentityDeltaEnvelope>,
        document: IlkDocument,
    ) -> Value {
        let Some(file) = document.file_name() else {
            return error_payload("INVALID_REQUEST", "the person's id is not canonical");
        };
        let ok = json!({
            "status": "ok",
            "ilk_id": document.ilk_id,
            "document_hash": document.hash,
            "file": file,
        });
        self.commit_document(
            deltas,
            document,
            None,
            ok,
            "failed to persist the person's document",
        )
        .await
    }

    /// An ILK's document's write, once its checks passed: a person's (`commit_person_document`) or
    /// a legal entity's, whose record (`record`, the whole of it with the new document) a write of
    /// its structure makes or changes. A new version is written to its file in the people folder
    /// first (`write_person_document_file`), so the record never names a file that is not there;
    /// then the record takes it and is persisted, replicated and projected as any ILK write
    /// (`commit_ilk_changes`); then the ILK's older files beyond the newest three go
    /// (`prune_person_documents`). A file that cannot be written answers `DOCUMENT_WRITE_FAILED` and
    /// changes nothing; a database error leaves the new file unnamed, for the next prune. The same
    /// document again is no new version: it answers `ok`, and writes its file again only when the
    /// file is missing, so a retry converges.
    async fn commit_document(
        &mut self,
        deltas: &mut Vec<IdentityDeltaEnvelope>,
        document: IlkDocument,
        record: Option<IlkRecord>,
        ok: Value,
        context: &str,
    ) -> Value {
        let Some(file) = document.file_name() else {
            return error_payload("INVALID_REQUEST", "the ILK's id is not canonical");
        };
        if !document.changed && self.people_dir.join(&file).is_file() {
            return ok;
        }
        if let Err(err) = write_person_document_file(&self.people_dir, &document) {
            tracing::warn!(
                ilk_id = %document.ilk_id,
                people_dir = %self.people_dir.display(),
                file = %file,
                error = %err,
                "identity could not write a document to the people folder; nothing changed"
            );
            return error_payload(
                DOCUMENT_WRITE_FAILED,
                &format!("the document could not be written to the people folder: {err}"),
            );
        }
        if !document.changed {
            tracing::info!(
                ilk_id = %document.ilk_id,
                file = %file,
                "identity wrote a document again: its file was missing"
            );
            return ok;
        }
        let snapshot = if self.is_primary && self.db_config.is_some() {
            Some(self.store.clone())
        } else {
            None
        };
        match record {
            Some(record) => {
                self.store.ilks.insert(record.ilk_id.clone(), record);
            }
            None => self.store.apply_person_document(&document),
        }
        let answer = self
            .commit_ilk_changes(
                deltas,
                snapshot,
                std::slice::from_ref(&document.ilk_id),
                None,
                context,
                ok,
            )
            .await;
        if answer.get("status").and_then(Value::as_str) == Some("ok") {
            match prune_person_documents(
                &self.people_dir,
                document.file_prefix,
                &document.ilk_id,
                &file,
            ) {
                Ok(removed) if !removed.is_empty() => tracing::info!(
                    ilk_id = %document.ilk_id,
                    removed = ?removed,
                    "identity removed an ILK's documents older than its newest three"
                ),
                Ok(_) => {}
                Err(err) => tracing::warn!(
                    ilk_id = %document.ilk_id,
                    error = %err,
                    "identity could not remove an ILK's older documents; they stay until its next version"
                ),
            }
        }
        answer
    }

    async fn process_system_message(
        &mut self,
        sender: &NodeSender,
        msg: &Message,
        identity_shm: Option<&mut IdentityRegionWriter>,
        control_state: &mut IdentityControlState,
        node_name: &str,
    ) -> Result<Vec<IdentityDeltaEnvelope>, IdentityError> {
        if try_handle_default_node_status(sender, msg).await? {
            return Ok(Vec::new());
        }
        let Some(action) = msg.meta.msg.as_deref() else {
            return Ok(Vec::new());
        };
        let action_started = Instant::now();
        let trace_id = msg.routing.trace_id.clone();
        let src_l2_name = msg.routing.src_l2_name.as_deref();

        if action == MSG_ILK_PROVISION {
            // Not the payload: its `address` is the person's own handle (phone, email, user id).
            let ich_id = msg
                .payload
                .get("ich_id")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let channel_type = msg
                .payload
                .get("channel_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            tracing::info!(
                action,
                trace_id = %trace_id,
                src_uuid = %msg.routing.src,
                src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                ich_id,
                channel_type,
                "identity received ILK_PROVISION request"
            );
        }
        // Vault broadcast: handled before the table-driven auth check (which has
        // no entry for VAULT_SECRET_CHANGED). handle_vault_secret_changed does
        // its OWN fail-closed origin check on the router-stamped src_l2_name so a
        // forged broadcast cannot restart-loop the identity primary.
        if action == MSG_VAULT_SECRET_CHANGED {
            handle_vault_secret_changed(
                msg,
                self.is_primary,
                node_name,
                src_l2_name,
                &self.hive_id,
                self.postgres_in_use.as_ref(),
            );
            return Ok(Vec::new());
        }
        if !self.is_authorized(action, src_l2_name) {
            let payload =
                unauthorized_identity_source_payload(action, &msg.routing.src, src_l2_name);
            send_system_response(sender, msg, response_name(action), payload).await?;
            return Ok(Vec::new());
        }
        if action == "CONFIG_GET" {
            let payload =
                build_identity_config_get_payload(self.is_primary, node_name, control_state);
            let response = build_node_config_response_message(msg, sender.uuid(), payload);
            sender.send(response).await?;
            return Ok(Vec::new());
        }
        if action == "CONFIG_SET" {
            let payload =
                apply_identity_config_set(msg, self.is_primary, node_name, control_state)?;
            let response = build_node_config_response_message(msg, sender.uuid(), payload);
            sender.send(response).await?;
            return Ok(Vec::new());
        }
        if action == "PING" {
            let payload = json!({
                "status": "ok",
                "ok": true,
                "node_name": node_name,
                "state": identity_state_label(self.is_primary, control_state),
                "database": {
                    "mode": "postgres",
                    "source": identity_effective_source(self.is_primary, control_state),
                    "configured": identity_secret_configured(self.is_primary, control_state),
                    "ready": control_state.db_ready
                }
            });
            send_system_response(sender, msg, "PONG", payload).await?;
            return Ok(Vec::new());
        }
        if action == "STATUS" {
            let payload = json!({
                "status": "ok",
                "ok": true,
                "node_name": node_name,
                "role": if self.is_primary { "primary" } else { "replica" },
                "state": identity_state_label(self.is_primary, control_state),
                "schema_version": control_state.schema_version,
                "config_version": control_state.config_version,
                "database": {
                    "mode": "postgres",
                    "source": identity_effective_source(self.is_primary, control_state),
                    "configured": identity_secret_configured(self.is_primary, control_state),
                    "ready": control_state.db_ready,
                    "last_error": control_state.last_error.clone()
                }
            });
            send_system_response(sender, msg, "STATUS_RESPONSE", payload).await?;
            return Ok(Vec::new());
        }
        if !self.is_primary && action_requires_primary(action) {
            let payload = json!({
                "status": "error",
                "error_code": "NOT_PRIMARY",
                "message": "identity replica is read-only for this action; route request to primary",
                "action": action,
                "replica_hive_id": self.hive_id,
            });
            send_system_response(sender, msg, response_name(action), payload).await?;
            return Ok(Vec::new());
        }
        if self.is_primary && action_requires_primary(action) && self.db_config.is_none() {
            let payload = json!({
                "status": "error",
                "error_code": "DB_NOT_READY",
                "message": control_state
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "identity primary DB is not ready; configure DB secret and restart sy-identity".to_string()),
                "action": action,
                "node_name": node_name,
                "state": identity_state_label(self.is_primary, control_state),
            });
            send_system_response(sender, msg, response_name(action), payload).await?;
            return Ok(Vec::new());
        }
        if let Err(payload) = authorize_delete_reason(action, &msg.payload, src_l2_name) {
            tracing::warn!(
                action,
                trace_id = %trace_id,
                src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                "identity refused a delete reason from a sender other than an orchestrator"
            );
            send_system_response(sender, msg, response_name(action), payload).await?;
            return Ok(Vec::new());
        }
        if let Err(payload) =
            authorize_orchestrator_ilk_scope(&self.store, action, &msg.payload, src_l2_name)
        {
            let ilk_id = msg
                .payload
                .get("ilk_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            let node_name = msg
                .payload
                .get("identification")
                .and_then(|identification| identification_str(identification, "node_name"))
                .unwrap_or("");
            tracing::warn!(
                action,
                trace_id = %trace_id,
                src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                ilk_id,
                node_name,
                "identity refused an orchestrator outside its own hive's nodes"
            );
            send_system_response(sender, msg, response_name(action), payload).await?;
            return Ok(Vec::new());
        }

        let mut deltas: Vec<IdentityDeltaEnvelope> = Vec::new();
        let payload = match action {
            MSG_ILK_LIST => match list_page_ask(&msg.payload, "ilk") {
                Ok(page) => self.store.list_ilks_payload(
                    payload_include_deleted(&msg.payload),
                    msg.payload.get("pending_signup").and_then(Value::as_bool) == Some(true),
                    &page,
                ),
                Err(refusal) => refusal,
            },
            MSG_ILK_GET => match serde_json::from_value::<IlkGetRequest>(msg.payload.clone()) {
                Ok(req) => match self
                    .store
                    .get_ilk_payload(&req.ilk_id, req.tenant_id.as_deref())
                {
                    Ok(ok) => ok,
                    Err(code) => error_payload(&code, "failed to get ilk"),
                },
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_TNT_LIST => match list_page_ask(&msg.payload, "tnt") {
                Ok(page) => self.store.list_tenants_payload(
                    payload_include_deleted(&msg.payload),
                    msg.payload.get("exclude_root").and_then(Value::as_bool) == Some(true),
                    &page,
                ),
                Err(refusal) => refusal,
            },
            MSG_TNT_GET => match serde_json::from_value::<TntGetRequest>(msg.payload.clone()) {
                Ok(req) => match self.store.get_tenant_payload(&req.tenant_id) {
                    Ok(ok) => ok,
                    Err(code) => error_payload(&code, "failed to get tenant"),
                },
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_ILK_PROVISION => {
                match serde_json::from_value::<IlkProvisionRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        let provision_started = Instant::now();
                        match self.store.provision_temporary_ilk(
                            req,
                            src_l2_name,
                            &self.cloud_relay,
                        ) {
                            Ok((ok, change)) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    elapsed_us = provision_started.elapsed().as_micros() as u64,
                                    response = %ok,
                                    recharged = change.is_some(),
                                    "identity store provision completed"
                                );
                                if let Some(change) = change.as_ref() {
                                    tracing::info!(
                                        trace_id = %trace_id,
                                        ilk_id = %change.ilk_id,
                                        from_tenant_id = %change.from_tenant_id,
                                        to_tenant_id = %change.to_tenant_id,
                                        changed_by = %change.changed_by,
                                        "a temporary from an abandoned signup is charged to the requesting tenant"
                                    );
                                }
                                // Nothing changed on a plain hit: no write, no delta.
                                let created =
                                    ok.get("created").and_then(Value::as_bool) == Some(true);
                                let changed: Vec<String> = ok
                                    .get("ilk_id")
                                    .and_then(Value::as_str)
                                    .filter(|_| created || change.is_some())
                                    .map(str::to_string)
                                    .into_iter()
                                    .collect();
                                self.commit_ilk_changes_with_history(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    None,
                                    change.as_ref(),
                                    "failed to persist provisioned ilk",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => op_error_payload(&code, "failed to provision ilk"),
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_SET_TENANT => {
                match serde_json::from_value::<IlkSetTenantRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        let changed_by = match req.on_behalf_of.as_deref().map(str::trim) {
                            Some(on_behalf_of) if !on_behalf_of.is_empty() => {
                                format!("{} for {on_behalf_of}", src_l2_name.unwrap_or("unknown"))
                            }
                            _ => src_l2_name.unwrap_or("unknown").to_string(),
                        };
                        match self.store.set_ilk_tenant(&req, &changed_by) {
                            Ok((ok, change)) => {
                                let changed: Vec<String> = change
                                    .as_ref()
                                    .map(|change| change.ilk_id.clone())
                                    .into_iter()
                                    .collect();
                                self.commit_ilk_changes_with_history(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    None,
                                    change.as_ref(),
                                    "failed to persist the tenant change",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => {
                                op_error_payload(&code, "failed to change the ilk's tenant")
                            }
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_REGISTER => {
                match serde_json::from_value::<IlkRegisterRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.register_ilk(req, self.merge_alias_ttl_secs) {
                            Ok(ok) => {
                                // A merge by email also changed the temporary ilk it absorbed.
                                let merged_from = ok
                                    .get("merged_from_ilk_id")
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                                let changed: Vec<String> = ok
                                    .get("ilk_id")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .into_iter()
                                    .chain(merged_from.clone())
                                    .collect();
                                let alias = merged_from
                                    .as_deref()
                                    .and_then(|old_ilk_id| self.store.alias_snapshot(old_ilk_id));
                                self.commit_ilk_changes(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    alias,
                                    "failed to persist registered ilk",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => op_error_payload(&code, "failed to register ilk"),
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_ADD_CHANNEL => {
                match serde_json::from_value::<IlkAddChannelRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.add_channel(
                            req.clone(),
                            src_l2_name,
                            self.merge_alias_ttl_secs,
                            &self.cloud_relay,
                        ) {
                            Ok(ok) => {
                                // A merge also changed the temporary ilk it absorbed.
                                let changed: Vec<String> = ok
                                    .get("ilk_id")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                    .into_iter()
                                    .chain(req.merge_from_ilk_id.clone())
                                    .collect();
                                let alias = req
                                    .merge_from_ilk_id
                                    .as_deref()
                                    .and_then(|old_ilk_id| self.store.alias_snapshot(old_ilk_id));
                                self.commit_ilk_changes(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    alias,
                                    "failed to persist channel/merge update",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => op_error_payload(&code, "failed to add channel"),
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ICH_SET_ENABLED => {
                match serde_json::from_value::<IchSetEnabledRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        if let Value::Bool(enabled) = req.enabled {
                            if let Err(payload) = authorize_ich_enabled_mutation(
                                &self.store,
                                &req.ich_id,
                                src_l2_name,
                            ) {
                                payload
                            } else {
                                let snapshot = if self.is_primary && self.db_config.is_some() {
                                    Some(self.store.clone())
                                } else {
                                    None
                                };
                                match self.store.set_ich_enabled(&req.ich_id, enabled) {
                                    Ok(ok) => {
                                        if let Some(ilk_id) =
                                            ok.get("ilk_id").and_then(Value::as_str)
                                        {
                                            if let Some(ilk) = self.store.ilks.get(ilk_id).cloned()
                                            {
                                                if self.is_primary {
                                                    if let Some(database_config) =
                                                        self.db_config.as_ref()
                                                    {
                                                        if let Err(err) = persist_ilk_state_in_db(
                                                            database_config,
                                                            &ilk,
                                                            None,
                                                        )
                                                        .await
                                                        {
                                                            if let Some(snapshot) = snapshot {
                                                                self.store = snapshot;
                                                            }
                                                            db_write_error_payload(
                                                            "failed to persist ich enabled update",
                                                            err.as_ref(),
                                                        )
                                                        } else {
                                                            deltas.push(delta_envelope(
                                                                IdentityDelta::IlkUpsert { ilk },
                                                            ));
                                                            ok
                                                        }
                                                    } else {
                                                        deltas.push(delta_envelope(
                                                            IdentityDelta::IlkUpsert { ilk },
                                                        ));
                                                        ok
                                                    }
                                                } else {
                                                    deltas.push(delta_envelope(
                                                        IdentityDelta::IlkUpsert { ilk },
                                                    ));
                                                    ok
                                                }
                                            } else {
                                                ok
                                            }
                                        } else {
                                            ok
                                        }
                                    }
                                    Err(code) => {
                                        error_payload(&code, "failed to set ich enabled state")
                                    }
                                }
                            }
                        } else {
                            error_payload("INVALID_ICH_STATE", "enabled must be boolean")
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_UPDATE => match serde_json::from_value::<IlkUpdateRequest>(msg.payload.clone())
            {
                Ok(req) => {
                    let snapshot = if self.is_primary && self.db_config.is_some() {
                        Some(self.store.clone())
                    } else {
                        None
                    };
                    match self.store.update_ilk(req) {
                        Ok(ok) => {
                            if let Some(ilk_id) = ok.get("ilk_id").and_then(Value::as_str) {
                                if let Some(ilk) = self.store.ilks.get(ilk_id).cloned() {
                                    if self.is_primary {
                                        if let Some(database_config) = self.db_config.as_ref() {
                                            if let Err(err) =
                                                persist_ilk_state_in_db(database_config, &ilk, None)
                                                    .await
                                            {
                                                if let Some(snapshot) = snapshot {
                                                    self.store = snapshot;
                                                }
                                                db_write_error_payload(
                                                    "failed to persist ilk update",
                                                    err.as_ref(),
                                                )
                                            } else {
                                                deltas.push(delta_envelope(
                                                    IdentityDelta::IlkUpsert { ilk },
                                                ));
                                                ok
                                            }
                                        } else {
                                            deltas.push(delta_envelope(IdentityDelta::IlkUpsert {
                                                ilk,
                                            }));
                                            ok
                                        }
                                    } else {
                                        deltas
                                            .push(delta_envelope(IdentityDelta::IlkUpsert { ilk }));
                                        ok
                                    }
                                } else {
                                    ok
                                }
                            } else {
                                ok
                            }
                        }
                        Err(code) => op_error_payload(&code, "failed to update ilk"),
                    }
                }
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_ILK_SET_DEFINITION => {
                match serde_json::from_value::<IlkSetDefinitionRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.set_ilk_definition(req) {
                            Ok(ok) => {
                                if let Some(ilk_id) = ok.get("ilk_id").and_then(Value::as_str) {
                                    if let Some(ilk) = self.store.ilks.get(ilk_id).cloned() {
                                        if self.is_primary {
                                            if let Some(database_config) = self.db_config.as_ref() {
                                                if let Err(err) = persist_ilk_state_in_db(
                                                    database_config,
                                                    &ilk,
                                                    None,
                                                )
                                                .await
                                                {
                                                    if let Some(snapshot) = snapshot {
                                                        self.store = snapshot;
                                                    }
                                                    db_write_error_payload(
                                                        "failed to persist ilk definition",
                                                        err.as_ref(),
                                                    )
                                                } else {
                                                    deltas.push(delta_envelope(
                                                        IdentityDelta::IlkUpsert { ilk },
                                                    ));
                                                    ok
                                                }
                                            } else {
                                                deltas.push(delta_envelope(
                                                    IdentityDelta::IlkUpsert { ilk },
                                                ));
                                                ok
                                            }
                                        } else {
                                            deltas.push(delta_envelope(IdentityDelta::IlkUpsert {
                                                ilk,
                                            }));
                                            ok
                                        }
                                    } else {
                                        ok
                                    }
                                } else {
                                    ok
                                }
                            }
                            Err(code) => error_payload(&code, "failed to set ilk definition"),
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_DELETE => match serde_json::from_value::<IlkDeleteRequest>(msg.payload.clone())
            {
                Ok(req) => {
                    let now_ms = now_epoch_ms();
                    self.run_lifecycle_op(&mut deltas, "failed to delete ilk", |store| {
                        store.delete_ilk(req, now_ms)
                    })
                    .await
                }
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_ILK_RESTORE => {
                match serde_json::from_value::<IlkDeleteRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        self.run_lifecycle_op(&mut deltas, "failed to restore ilk", |store| {
                            store.restore_ilk(req)
                        })
                        .await
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_PURGE => {
                match serde_json::from_value::<IlkDeleteRequest>(msg.payload.clone()) {
                    Ok(req) => match refuse_system_ilk_purge(&self.store, &req.ilk_id, src_l2_name)
                    {
                        Some(refusal) => refusal,
                        None => {
                            self.run_lifecycle_op(&mut deltas, "failed to purge ilk", |store| {
                                store.purge_ilk(req)
                            })
                            .await
                        }
                    },
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_ILK_RETIRE_HIVE => {
                match serde_json::from_value::<IlkRetireHiveRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let now_ms = now_epoch_ms();
                        let own_hive = self.hive_id.clone();
                        self.run_lifecycle_op(
                            &mut deltas,
                            "failed to retire the hive's system ilks",
                            |store| store.retire_hive_system_ilks(&req.hive_id, &own_hive, now_ms),
                        )
                        .await
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "ILK_RETIRE_HIVE takes {hive_id}, the removed hive's id, and nothing else",
                    ),
                }
            }
            MSG_ILK_CREATE_VIRTUAL => {
                match serde_json::from_value::<IlkCreateVirtualRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.create_virtual_person(req) {
                            Ok((ok, created)) => {
                                // The same person asked for again with its id changes nothing and
                                // sends no delta.
                                let changed: Vec<String> = ok
                                    .get("ilk_id")
                                    .and_then(Value::as_str)
                                    .filter(|_| created)
                                    .map(str::to_string)
                                    .into_iter()
                                    .collect();
                                self.commit_ilk_changes(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    None,
                                    "failed to persist the virtual person",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => {
                                op_error_payload(&code, "failed to create the virtual person")
                            }
                        }
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "ILK_CREATE_VIRTUAL takes {tenant_id, display_name, company_name?, ilk_id?} and nothing else",
                    ),
                }
            }
            MSG_ILK_SET_WORKS_FOR => {
                match serde_json::from_value::<IlkSetWorksForRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.set_ilk_works_for(&req) {
                            Ok((ok, changed)) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                    ilk_id = %req.ilk_id,
                                    works_for = req.works_for.as_deref().unwrap_or("<nobody>"),
                                    work_role = req.work_role.as_deref().unwrap_or("<none>"),
                                    change_reason = req.change_reason.as_deref().unwrap_or(""),
                                    changed,
                                    "identity set whom an ILK works for"
                                );
                                let changed: Vec<String> =
                                    changed.then(|| req.ilk_id.clone()).into_iter().collect();
                                self.commit_ilk_changes(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    None,
                                    "failed to persist whom the ILK works for",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => {
                                op_error_payload(&code, "failed to set whom the ILK works for")
                            }
                        }
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "ILK_SET_WORKS_FOR takes {ilk_id, works_for, work_role, change_reason?}, works_for and work_role both ilk:<uuid> and a role, null and capability, or both null, and nothing else",
                    ),
                }
            }
            MSG_ILK_SET_DOCUMENT => {
                match serde_json::from_value::<IlkSetDocumentRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let mode = req.mode();
                        match self.store.prepare_person_document(req) {
                            Ok(document) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                    ilk_id = %document.ilk_id,
                                    mode,
                                    document_hash = %document.hash,
                                    bytes = document.bytes.len(),
                                    changed = document.changed,
                                    "identity received a person's document"
                                );
                                self.commit_person_document(&mut deltas, document).await
                            }
                            Err(code) => {
                                op_error_payload(&code, "failed to set the person's document")
                            }
                        }
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "ILK_SET_DOCUMENT takes {ilk_id, document} or {ilk_id, settings}, and nothing else",
                    ),
                }
            }
            MSG_LEGAL_ENTITY_SET => {
                match serde_json::from_value::<LegalEntitySetRequest>(msg.payload.clone()) {
                    Ok(req) => match self.store.prepare_legal_entity_name(&req) {
                        Ok((record, document, created)) => {
                            tracing::info!(
                                action,
                                trace_id = %trace_id,
                                src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                tenant_id = %req.tenant_id,
                                legal_entity = %record.ilk_id,
                                created,
                                changed = document.changed,
                                document_hash = %document.hash,
                                "identity named a legal entity"
                            );
                            let ok = json!({
                                "status": "ok",
                                "legal_entity": record.ilk_id,
                                "tenant_id": record.tenant_id,
                                "name": identification_str(&record.identification, "display_name"),
                                "created": created,
                                "document_hash": document.hash,
                            });
                            self.commit_document(
                                &mut deltas,
                                document,
                                Some(record),
                                ok,
                                "failed to persist the legal entity",
                            )
                            .await
                        }
                        Err(code) => op_error_payload(&code, "failed to name the legal entity"),
                    },
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "LEGAL_ENTITY_SET takes {tenant_id, name}, and nothing else",
                    ),
                }
            }
            MSG_LEGAL_ENTITY_SET_POSITION => {
                match serde_json::from_value::<LegalEntitySetPositionRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let tenant_id = req.tenant_id.clone();
                        let position_id = req
                            .position
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|id| is_structure_id(id))
                            .unwrap_or("<invalid>")
                            .to_string();
                        match self.store.prepare_position_write(req) {
                            Ok((record, document, created)) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                    tenant_id = %tenant_id,
                                    position = %position_id,
                                    created,
                                    changed = document.changed,
                                    bytes = document.bytes.len(),
                                    document_hash = %document.hash,
                                    "identity wrote a position of a legal entity"
                                );
                                let ok = json!({
                                    "status": "ok",
                                    "legal_entity": record.ilk_id,
                                    "position": position_id,
                                    "created": created,
                                    "document_hash": document.hash,
                                });
                                self.commit_document(
                                    &mut deltas,
                                    document,
                                    Some(record),
                                    ok,
                                    "failed to persist the legal entity's position",
                                )
                                .await
                            }
                            Err(code) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    tenant_id = %tenant_id,
                                    position = %position_id,
                                    refusal = %code.split('|').next().unwrap_or(""),
                                    "identity refused a position of a legal entity"
                                );
                                op_error_payload(&code, "failed to write the position")
                            }
                        }
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "LEGAL_ENTITY_SET_POSITION takes {tenant_id, position}, and nothing else",
                    ),
                }
            }
            MSG_LEGAL_ENTITY_REMOVE_POSITION => {
                match serde_json::from_value::<LegalEntityRemovePositionRequest>(
                    msg.payload.clone(),
                ) {
                    Ok(req) => match self.store.prepare_position_removal(&req) {
                        Ok((record, document)) => {
                            tracing::info!(
                                action,
                                trace_id = %trace_id,
                                src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                tenant_id = %req.tenant_id,
                                position = %req.id,
                                document_hash = %document.hash,
                                "identity removed a position of a legal entity"
                            );
                            let ok = json!({
                                "status": "ok",
                                "legal_entity": record.ilk_id,
                                "position": req.id,
                                "removed": true,
                                "document_hash": document.hash,
                            });
                            self.commit_document(
                                &mut deltas,
                                document,
                                Some(record),
                                ok,
                                "failed to persist the legal entity without the position",
                            )
                            .await
                        }
                        Err(code) => op_error_payload(&code, "failed to remove the position"),
                    },
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "LEGAL_ENTITY_REMOVE_POSITION takes {tenant_id, id}, and nothing else",
                    ),
                }
            }
            MSG_LEGAL_ENTITY_GET => {
                match serde_json::from_value::<LegalEntityGetRequest>(msg.payload.clone()) {
                    Ok(req) => match self.store.legal_entity_page(&req) {
                        Ok(page) => page,
                        Err(code) => op_error_payload(&code, "failed to read the legal entity"),
                    },
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "LEGAL_ENTITY_GET takes {tenant_id, limit?, cursor?}, and nothing else",
                    ),
                }
            }
            MSG_ILK_UPDATE_PERSON => {
                match serde_json::from_value::<IlkUpdatePersonRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.update_person(&req) {
                            Ok((ok, changed)) => {
                                tracing::info!(
                                    action,
                                    trace_id = %trace_id,
                                    src_l2_name = src_l2_name.unwrap_or("<unknown>"),
                                    ilk_id = %req.ilk_id,
                                    name = req.display_name.is_some(),
                                    phones = req.phones.as_ref().map(Vec::len),
                                    changed,
                                    "identity updated a person's data"
                                );
                                let changed: Vec<String> =
                                    changed.then(|| req.ilk_id.clone()).into_iter().collect();
                                self.commit_ilk_changes(
                                    &mut deltas,
                                    snapshot,
                                    &changed,
                                    None,
                                    "failed to persist the person's data",
                                    ok,
                                )
                                .await
                            }
                            Err(code) => op_error_payload(&code, "failed to update the person"),
                        }
                    }
                    // A fixed text: the request's values are not repeated (FINDINGS A-232).
                    Err(_) => error_payload(
                        "INVALID_REQUEST",
                        "ILK_UPDATE_PERSON takes {tenant_id, ilk_id, display_name?, phones?}, and nothing else",
                    ),
                }
            }
            MSG_TNT_DELETE => {
                match serde_json::from_value::<TntLifecycleRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let now_ms = now_epoch_ms();
                        self.run_lifecycle_op(&mut deltas, "failed to delete tenant", |store| {
                            store.delete_tenant(req, now_ms)
                        })
                        .await
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_TNT_RESTORE => {
                match serde_json::from_value::<TntLifecycleRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        self.run_lifecycle_op(&mut deltas, "failed to restore tenant", |store| {
                            store.restore_tenant(req)
                        })
                        .await
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_TNT_PURGE => {
                match serde_json::from_value::<TntLifecycleRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        self.run_lifecycle_op(&mut deltas, "failed to purge tenant", |store| {
                            store.purge_tenant(req)
                        })
                        .await
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            MSG_TNT_CREATE => match serde_json::from_value::<TntCreateRequest>(msg.payload.clone())
            {
                Ok(req) => {
                    // Snapshot BEFORE the mutation and restore on DB failure —
                    // mirroring TNT_UPDATE/ILK_DELETE. create_tenant is idempotent:
                    // for an already-existing tenant it returns created=false
                    // WITHOUT mutating the store, so the old blind
                    // `tenants.remove(tenant_id)` on DB error would evict a
                    // pre-existing (possibly root) tenant. Snapshot-restore is a
                    // no-op for the dedup path and a correct rollback for a real
                    // create.
                    let snapshot = if self.is_primary && self.db_config.is_some() {
                        Some(self.store.clone())
                    } else {
                        None
                    };
                    match self.store.create_tenant(req) {
                        Ok(ok) => {
                            if let Some(tenant_id) = ok
                                .get("tenant_id")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                            {
                                if let Some(tenant) = self.store.tenants.get(&tenant_id).cloned() {
                                    if self.is_primary {
                                        if let Some(database_config) = self.db_config.as_ref() {
                                            if let Err(err) =
                                                upsert_tenant_in_db(database_config, &tenant).await
                                            {
                                                if let Some(snapshot) = snapshot {
                                                    self.store = snapshot;
                                                }
                                                db_write_error_payload(
                                                    "failed to persist tenant",
                                                    err.as_ref(),
                                                )
                                            } else {
                                                deltas.push(delta_envelope(
                                                    IdentityDelta::TenantUpsert { tenant },
                                                ));
                                                ok
                                            }
                                        } else {
                                            deltas.push(delta_envelope(
                                                IdentityDelta::TenantUpsert { tenant },
                                            ));
                                            ok
                                        }
                                    } else {
                                        deltas.push(delta_envelope(IdentityDelta::TenantUpsert {
                                            tenant,
                                        }));
                                        ok
                                    }
                                } else {
                                    ok
                                }
                            } else {
                                ok
                            }
                        }
                        Err(code) => error_payload(&code, "failed to create tenant"),
                    }
                }
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_TNT_UPDATE => match serde_json::from_value::<TntUpdateRequest>(msg.payload.clone())
            {
                Ok(req) => {
                    let snapshot = if self.is_primary && self.db_config.is_some() {
                        Some(self.store.clone())
                    } else {
                        None
                    };
                    match self.store.update_tenant(req) {
                        Ok(ok) => {
                            if let Some(tenant_id) = ok
                                .get("tenant_id")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                            {
                                if let Some(tenant) = self.store.tenants.get(&tenant_id).cloned() {
                                    if self.is_primary {
                                        if let Some(database_config) = self.db_config.as_ref() {
                                            if let Err(err) =
                                                upsert_tenant_in_db(database_config, &tenant).await
                                            {
                                                if let Some(snapshot) = snapshot {
                                                    self.store = snapshot;
                                                }
                                                db_write_error_payload(
                                                    "failed to persist tenant update",
                                                    err.as_ref(),
                                                )
                                            } else {
                                                deltas.push(delta_envelope(
                                                    IdentityDelta::TenantUpsert { tenant },
                                                ));
                                                ok
                                            }
                                        } else {
                                            deltas.push(delta_envelope(
                                                IdentityDelta::TenantUpsert { tenant },
                                            ));
                                            ok
                                        }
                                    } else {
                                        deltas.push(delta_envelope(IdentityDelta::TenantUpsert {
                                            tenant,
                                        }));
                                        ok
                                    }
                                } else {
                                    ok
                                }
                            } else {
                                ok
                            }
                        }
                        Err(code) => error_payload(&code, "failed to update tenant"),
                    }
                }
                Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
            },
            MSG_TNT_SET_SPONSOR => {
                match serde_json::from_value::<TntSetSponsorRequest>(msg.payload.clone()) {
                    Ok(req) => {
                        let snapshot = if self.is_primary && self.db_config.is_some() {
                            Some(self.store.clone())
                        } else {
                            None
                        };
                        match self.store.set_tenant_sponsor(req) {
                            Ok(ok) => {
                                if let Some(tenant_id) = ok
                                    .get("tenant_id")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                                {
                                    if let Some(tenant) =
                                        self.store.tenants.get(&tenant_id).cloned()
                                    {
                                        if self.is_primary {
                                            if let Some(database_config) = self.db_config.as_ref() {
                                                if let Err(err) =
                                                    upsert_tenant_in_db(database_config, &tenant)
                                                        .await
                                                {
                                                    if let Some(snapshot) = snapshot {
                                                        self.store = snapshot;
                                                    }
                                                    db_write_error_payload(
                                                        "failed to persist tenant sponsor update",
                                                        err.as_ref(),
                                                    )
                                                } else {
                                                    deltas.push(delta_envelope(
                                                        IdentityDelta::TenantUpsert { tenant },
                                                    ));
                                                    ok
                                                }
                                            } else {
                                                deltas.push(delta_envelope(
                                                    IdentityDelta::TenantUpsert { tenant },
                                                ));
                                                ok
                                            }
                                        } else {
                                            deltas.push(delta_envelope(
                                                IdentityDelta::TenantUpsert { tenant },
                                            ));
                                            ok
                                        }
                                    } else {
                                        ok
                                    }
                                } else {
                                    ok
                                }
                            }
                            Err(code) => error_payload(&code, "failed to set tenant sponsor"),
                        }
                    }
                    Err(err) => error_payload("INVALID_REQUEST", &err.to_string()),
                }
            }
            "IDENTITY_METRICS" => {
                json!({
                    "status": "ok",
                    "metrics": self.store.metrics(),
                })
            }
            _ => error_payload(
                "INVALID_REQUEST",
                &format!("action '{}' is not supported", action),
            ),
        };

        if !deltas.is_empty() {
            if let Some(writer) = identity_shm {
                let shm_apply_started = Instant::now();
                // G-8: a LOCAL SHM write failure must NOT suppress replication of
                // an already-committed (DB) change or the client response. The
                // old `?` here returned Err out of the handler, so the caller
                // skipped broadcast_deltas AND send_system_response, leaving the
                // primary ahead of replicas and the caller hung. Log and press on;
                // the local SHM is stale until the next successful apply, but the
                // durable store, replicas, and the response stay consistent.
                match apply_identity_shm_deltas(writer, &self.store, action, &deltas) {
                    Ok(()) => {
                        let shm_state = writer.debug_state();
                        tracing::info!(
                            action,
                            trace_id = %trace_id,
                            delta_count = deltas.len(),
                            elapsed_us = shm_apply_started.elapsed().as_micros() as u64,
                            shm_seq = shm_state.map(|s| s.seq),
                            shm_tenant_count = shm_state.map(|s| s.tenant_count),
                            shm_ilk_count = shm_state.map(|s| s.ilk_count),
                            shm_ich_count = shm_state.map(|s| s.ich_count),
                            shm_mapping_count = shm_state.map(|s| s.ich_mapping_count),
                            shm_updated_at = shm_state.map(|s| s.updated_at),
                            "identity shm delta apply completed"
                        );
                    }
                    Err(err) => {
                        tracing::error!(
                            action,
                            trace_id = %trace_id,
                            delta_count = deltas.len(),
                            error = %err,
                            "identity shm delta apply FAILED; broadcasting delta and \
                             responding anyway (local SHM stale until next apply)"
                        );
                    }
                }
            }
        }

        tracing::info!(
            action,
            trace_id = %trace_id,
            elapsed_us = action_started.elapsed().as_micros() as u64,
            "identity sending system response"
        );
        send_system_response(sender, msg, response_name(action), payload).await?;
        Ok(deltas)
    }

    async fn run_alias_gc(&mut self) -> Result<Vec<IdentityDeltaEnvelope>, IdentityError> {
        let now_ms = now_epoch_ms();
        let expired_aliases: Vec<String> = self
            .store
            .aliases
            .iter()
            .filter_map(|(old_ilk_id, alias)| {
                if alias.expires_at_ms <= now_ms {
                    Some(old_ilk_id.clone())
                } else {
                    None
                }
            })
            .collect();
        // Snapshot before mutating memory so a DB GC failure rolls back cleanly.
        // Otherwise (G-6) memory drops the expired alias / tombstones the ilk,
        // the DB write errors and the deltas built from `expired_aliases` are
        // discarded, and the NEXT cycle recomputes an empty expired set from the
        // already-mutated memory — so SHM and every replica keep the expired
        // alias and the un-tombstoned ilk indefinitely.
        let snapshot = if self.is_primary && self.db_config.is_some() {
            Some(self.store.clone())
        } else {
            None
        };
        let removed_local = self.store.gc_expired_aliases(now_ms);
        if removed_local > 0 {
            tracing::info!(removed = removed_local, "identity alias gc applied locally");
        }

        if self.is_primary {
            if let Some(database_config) = self.db_config.as_ref() {
                match gc_aliases_in_db(database_config).await {
                    Ok(removed_db) => {
                        if removed_db > 0 {
                            tracing::info!(
                                removed = removed_db,
                                "identity alias gc applied in database"
                            );
                        }
                    }
                    Err(err) => {
                        if let Some(snapshot) = snapshot {
                            self.store = snapshot;
                        }
                        tracing::warn!(
                            error = %err,
                            "identity alias gc DB write failed; rolled back in-memory gc, \
                             will retry next cycle (keeps memory/SHM/replicas consistent)"
                        );
                        return Ok(Vec::new());
                    }
                }
            }
        }

        let mut deltas = Vec::new();
        for old_ilk_id in expired_aliases {
            deltas.push(delta_envelope(IdentityDelta::AliasDelete {
                old_ilk_id: old_ilk_id.clone(),
            }));
            if let Some(ilk) = self.store.ilks.get(&old_ilk_id) {
                if ilk.deleted_at_ms.is_some() {
                    deltas.push(delta_envelope(IdentityDelta::IlkUpsert {
                        ilk: ilk.clone(),
                    }));
                }
            }
        }
        Ok(deltas)
    }

    fn is_authorized(&self, action: &str, source_name: Option<&str>) -> bool {
        if matches!(
            action,
            "IDENTITY_METRICS"
                | "IDENTITY_METRICS_RESPONSE"
                | "PING"
                | "PING_RESPONSE"
                | "STATUS"
                | "STATUS_RESPONSE"
        ) {
            return true;
        }

        let Some(name) = source_name else {
            return false;
        };

        if let Some(exacts) = self.allowed_exacts.get(action) {
            if exacts.contains(name) {
                return true;
            }
        }

        let Some(prefixes) = self.allowed_prefixes.get(action) else {
            return false;
        };
        // Same-hive-only roles: a privileged SY control-plane identity from ANOTHER hive must
        // not administer THIS hive's identity authority (F-07). The same-hive scoping LOGIC now
        // lives in system_policy::prefix_allowed_same_hive_scoped — shared with the router's
        // authorize_system rule so the two can't drift; only the per-message allowlist DATA stays
        // here. IO.* (worker IO provisioning against the sole motherbee authority) and
        // SY.orchestrator@ (each hive's orchestrator registers its nodes at the primary) come from
        // any hive; an orchestrator is then held to its own hive's nodes
        // (authorize_orchestrator_ilk_scope).
        const SAME_HIVE_ONLY_PREFIXES: [&str; 3] =
            ["SY.admin@", "SY.architect@", "SY.frontdesk.gov@"];
        json_router::router::system_policy::prefix_allowed_same_hive_scoped(
            name,
            &self.hive_id,
            prefixes,
            &SAME_HIVE_ONLY_PREFIXES,
        )
    }
}

fn configured_identity_frontdesk_node_name(hive: &HiveFile) -> Option<String> {
    hive.government
        .as_ref()
        .and_then(|government| government.identity_frontdesk.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.contains('@') {
                value.to_string()
            } else {
                format!("{value}@{}", hive.hive_id)
            }
        })
}

#[tokio::main]
async fn main() -> Result<(), IdentityError> {
    if cfg!(not(target_os = "linux")) {
        eprintln!("sy_identity supports only Linux targets.");
        std::process::exit(1);
    }

    let log_level = std::env::var("JSR_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
    fluxbee_sdk::logging::fmt()
        .with_env_filter(EnvFilter::new(log_level))
        .init();

    let config_dir = json_router::paths::config_dir();
    let state_dir = json_router::paths::state_dir();
    let socket_dir = json_router::paths::router_socket_dir();

    let hive = load_hive(&config_dir)?;
    let is_primary = is_mother_role(hive.role.as_deref());
    if !is_primary && !is_worker_role(hive.role.as_deref()) {
        return Err("sy.identity supports only role=motherbee|worker".into());
    }
    if is_primary && hive.hive_id != PRIMARY_HIVE_ID {
        return Err(format!(
            "invalid hive.yaml: role=motherbee requires hive_id='{}' (got '{}')",
            PRIMARY_HIVE_ID, hive.hive_id
        )
        .into());
    }
    if !is_primary && hive.hive_id == PRIMARY_HIVE_ID {
        return Err(format!(
            "invalid hive.yaml: hive_id='{}' is reserved for role=motherbee",
            PRIMARY_HIVE_ID
        )
        .into());
    }
    let node_name = ensure_l2_name(IDENTITY_NODE_BASE_NAME, &hive.hive_id);
    // Identity's own ILK is deterministic, so we can compute it locally
    // without waiting for any SHM to be populated (we're the one writing it).
    let self_ilk_id = deterministic_system_ilk_id(&node_name);

    let node_config = NodeConfig {
        name: IDENTITY_NODE_BASE_NAME.to_string(),
        router_socket: socket_dir.clone(),
        uuid_persistence_dir: state_dir.join("nodes"),
        uuid_mode: fluxbee_sdk::NodeUuidMode::Persistent,
        config_dir: config_dir.clone(),
        version: IDENTITY_NODE_VERSION.to_string(),
    };

    // Option-C fix (race ARCHI-BUG-12): connect persistently to the router
    // FIRST so we are announced BEFORE asking vault anything. The vault
    // lookup below reuses the same dispatcher and waits for a vault that
    // has not booted yet (`resolve_resource_awaiting_vault`, 60 s). A
    // primary that still has no database then does not start, and systemd
    // starts it again (FINDINGS A-438); a replica needs none.
    let profile = build_identity_rpc_profile()
        .map_err(|err| format!("sy.identity rpc profile invalid: {err}"))?;
    let dispatcher =
        RouterDispatcher::connect_with_retry(node_config, Duration::from_secs(1), profile).await?;
    let sender = dispatcher.sender_snapshot();
    tracing::info!(node_name = %sender.full_name(), "sy.identity connected to router");

    let vault_client = VaultClient::for_primary(
        dispatcher.clone(),
        VaultCallerOwned::new(self_ilk_id.clone(), node_name.clone()),
    );

    let (database_url, db_secret_source, vault_lookup_error, secret_in_use) = if is_primary {
        resolve_database_url(
            &vault_client,
            &node_name,
            fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
        )
        .await
    } else {
        (None, IdentityDbSecretSource::Missing, None, None)
    };
    let (db_config, db_init_error) = if is_primary {
        let (cfg, init_err) = initialize_identity_database_backend(database_url.as_deref()).await;
        let init_err = vault_lookup_error.or(init_err);
        (cfg, init_err)
    } else {
        tracing::info!(
            role = %hive.role.clone().unwrap_or_else(|| "unknown".to_string()),
            "sy.identity running without local DB (replica/non-primary mode)"
        );
        (None, None)
    };
    let mut control_state = bootstrap_identity_control_state(
        &node_name,
        db_secret_source,
        is_primary,
        db_config.is_some(),
        db_init_error,
    )?;
    // FINDINGS A-438: a primary that cannot open its database does not start. Run without it, its
    // store held only the root tenant and the system ILKs, and it handed that to its own SHM, to
    // every replica that synced and to every read, as if the installation were empty. It exits
    // with the reason, also in its config state file (written just above), and systemd starts it
    // again every 5 s until the database answers. A replica runs without a database by design.
    if is_primary && !control_state.db_ready {
        tracing::error!(
            node_name = %node_name,
            db_secret_source = %control_state.secret_source.as_str(),
            error = ?control_state.last_error,
            "sy.identity primary cannot open its database; not starting (FINDINGS A-438)"
        );
        return Err(format!(
            "identity primary without its database: {}",
            control_state
                .last_error
                .as_deref()
                .unwrap_or("no postgres secret in SY.vault")
        )
        .into());
    }
    let mut runtime = IdentityRuntime::new(&hive, state_dir.clone(), is_primary, db_config);
    if is_primary {
        if let Some(database_config) = runtime.db_config.clone() {
            match load_identity_store_from_db(&database_config).await {
                Ok(mut store) => {
                    if store.ensure_default_root_tenant() {
                        if let Some(default_tenant) =
                            store.tenants.get(DEFAULT_ROOT_TENANT_ID).cloned()
                        {
                            if let Err(err) =
                                upsert_tenant_in_db(&database_config, &default_tenant).await
                            {
                                tracing::warn!(error = %err, "failed to persist fixed default tenant in primary db bootstrap");
                            } else {
                                tracing::info!(
                                    tenant_id = %default_tenant.tenant_id,
                                    "persisted fixed default tenant in primary db bootstrap"
                                );
                            }
                        }
                    }
                    report_account_scopes(&mut store);
                    let metrics = store.metrics();
                    runtime.store = store;
                    tracing::info!(metrics = %metrics, "loaded identity store from primary db");
                }
                Err(err) => {
                    control_state.db_ready = false;
                    control_state.last_error = Some(format!(
                        "failed to load identity store from primary db: {err}"
                    ));
                    persist_identity_config_state(&node_name, is_primary, &control_state)?;
                    // FINDINGS A-438: an empty store never stands for the installation's.
                    tracing::error!(error = %err, "failed to load identity store from primary db; not starting (FINDINGS A-438)");
                    return Err(
                        format!("failed to load identity store from primary db: {err}").into(),
                    );
                }
            }
        }
    }
    // The secret the pool runs with, for SY.vault's boot re-announcement (FINDINGS A-420). A
    // primary runs only with its database (FINDINGS A-438), so here it always has one.
    if is_primary && control_state.db_ready {
        runtime.postgres_in_use = secret_in_use.map(|in_use| (vault_client.clone(), in_use));
    }
    let sync_port = identity_sync_port(&hive);
    let sync_upstream = identity_sync_upstream(&hive);
    let auth_required = identity_sync_auth_required(&hive);
    let self_hive = hive.hive_id.clone();
    // A replica needs its own per-hive HMAC key to run the client handshake.
    // Fail-closed: auth required but key missing aborts startup (rather than
    // silently falling back to an unauthenticated channel).
    let self_auth_key: Option<json_router::mesh_hmac::MeshHmacKey> = if auth_required && !is_primary
    {
        let path = identity_hmac_key_path(&self_hive);
        match json_router::mesh_hmac::MeshHmacKey::load_from_file(&path) {
            Ok(k) => Some(k),
            Err(err) => {
                return Err(format!(
                    "identity.sync.auth=required but HMAC key missing at {}: {err}",
                    path.display()
                )
                .into());
            }
        }
    } else {
        None
    };
    if auth_required {
        tracing::info!(
            role = if is_primary { "primary" } else { "replica" },
            "identity sync auth: required (per-hive HMAC)"
        );
    }
    let sync_listener = if is_primary {
        let bind_addr = format!("0.0.0.0:{sync_port}");
        let listener = TcpListener::bind(&bind_addr).await?;
        tracing::info!(bind = %bind_addr, "identity sync listener ready");
        Some(listener)
    } else {
        None
    };
    // A replica publishes its hive's system ILKs only once it holds the primary's state: before
    // it, a boot while the primary was unreachable, its store is its own seed alone, which knows
    // nothing of what the primary retired or purged meanwhile. (Before 0.1.171 it published every
    // ILK of its hive and the primary removed the ones missing: such a publish before any baseline
    // deleted every node ILK of this hive on the primary, lab 2026-09-30.) Set by the boot full
    // sync or by the first subscription snapshot.
    let mut replica_has_baseline = is_primary;
    if !is_primary {
        if let Some(upstream) = sync_upstream.as_deref() {
            match fetch_full_sync_from_primary(upstream, self_auth_key.as_ref(), &self_hive).await {
                Ok(store) => {
                    let metrics = store.metrics();
                    runtime.store = store;
                    replica_has_baseline = true;
                    tracing::info!(upstream = %upstream, metrics = %metrics, "identity full sync bootstrap applied");
                }
                Err(err) => {
                    // F-05: surface this LOUDLY (a replica running on stale/empty
                    // state serves inconsistent identity to router/vault/IO). We
                    // do NOT exit here — the primary may be briefly unreachable
                    // during firstboot ordering, and exiting would restart-storm.
                    // A delta gap after a successful boot DOES exit for re-sync.
                    tracing::error!(upstream = %upstream, error = %err, "identity full sync bootstrap FAILED; replica is DEGRADED and starting with local in-memory state (will converge once the delta stream reconnects)");
                }
            }
        } else {
            tracing::warn!("identity replica mode without identity.sync.upstream; starting with local in-memory state");
        }
    }
    let changed_ilks = runtime.store.ensure_system_ilks_from_hive(&hive);
    if !changed_ilks.is_empty() {
        tracing::info!(
            count = changed_ilks.len(),
            "seeded deterministic system ILKs for the release's SY nodes of this hive"
        );
    }
    if is_primary {
        if let Some(database_config) = runtime.db_config.clone() {
            for ilk in &changed_ilks {
                if let Err(err) = persist_ilk_state_in_db(&database_config, ilk, None).await {
                    tracing::warn!(
                        ilk_id = %ilk.ilk_id,
                        error = %err,
                        "failed to persist deterministic system ILK"
                    );
                }
            }
        }
    }
    // Opened only now that the store is complete (a replica's full sync included), so the limits
    // are checked against what the rebuild below writes.
    let identity_shm_name = identity_shm_name(&hive.hive_id);
    let identity_limits = identity_region_limits(&hive);
    if let Ok(entries) = identity_shm_entries(&runtime.store) {
        refuse_identity_limits_below_the_store(&identity_shm_name, identity_limits, &entries)?;
    }
    let mut identity_shm = match IdentityRegionWriter::open_or_create(
        &identity_shm_name,
        Uuid::new_v4(),
        &hive.hive_id,
        is_primary,
        identity_limits,
    ) {
        Ok(writer) => Some(writer),
        Err(err) => {
            tracing::warn!(
                shm = %identity_shm_name,
                error = %err,
                "identity shm unavailable; IO lookup via SHM will be degraded"
            );
            None
        }
    };
    if let Some(writer) = identity_shm.as_mut() {
        if let Err(err) = sync_identity_shm_mappings(writer, &runtime.store) {
            tracing::warn!(error = %err, "initial identity shm sync failed");
        }
    }
    // Identity is the SHM writer; it derives its own ILK locally rather than
    // waiting on the SHM read path it just populated.
    tracing::info!(self_ilk_id = %self_ilk_id, "resolved self system ILK");
    let (delta_event_tx, mut delta_event_rx) = mpsc::unbounded_channel::<ReplicaSyncEvent>();
    // Upstream publish (replica → primary, FINDINGS A-385): the latest set of this hive's system
    // ILKs, which the publish task sends as one frame. A watch holds the latest alone, so a set the
    // stream could not send while it was down is replaced by the next, never queued behind it.
    let (system_ilks_tx, system_ilks_rx) = watch::channel::<Vec<IlkRecord>>(Vec::new());
    // Ingest (primary): frames received from replicas' publish connections.
    // Bounded so a flooding replica backpressures its own connection instead of
    // growing primary memory unboundedly.
    let (ingest_tx, mut ingest_rx) = mpsc::channel::<SystemIlksFrame>(IDENTITY_INGEST_CHANNEL_CAP);
    // Primary: the hives the motherbee joined, read at each handshake, each request and each
    // recheck of an open session (FINDINGS A-277, `SyncAdmission`), and at each replica frame
    // (FINDINGS A-191, `replica_system_ilks_to_take`). Only the primary has replicas, and only the
    // motherbee a registry.
    let sync_admission = SyncAdmission::motherbee();
    if !is_primary {
        if let Some(upstream) = sync_upstream.clone() {
            let sub_key = self_auth_key.clone();
            let sub_hive = self_hive.clone();
            tokio::spawn(async move {
                run_delta_subscription_loop(upstream, delta_event_tx, sub_key, sub_hive).await;
            });
        }
        if let Some(upstream) = sync_upstream.clone() {
            let publish_hive = hive.hive_id.clone();
            let pub_key = self_auth_key.clone();
            tokio::spawn(async move {
                run_publish_loop(upstream, publish_hive, system_ilks_rx, pub_key).await;
            });
        }
    }
    tracing::info!(
        hive = %hive.hive_id,
        role = %hive.role.clone().unwrap_or_else(|| "unknown".to_string()),
        "sy.identity started"
    );

    // Vault changes arrive event-driven via VAULT_SECRET_CHANGED
    // broadcasts; the consumer handler (`handle_vault_secret_changed`)
    // triggers exit(0) so systemd restarts identity and the Postgres
    // pool reconnects with the new secret. SY.vault's boot re-announcement
    // does only when the vault answers another secret than the one the pool
    // runs with (FINDINGS A-420).

    let mut heartbeat = time::interval(Duration::from_secs(5));
    let mut alias_gc_tick = time::interval(Duration::from_secs(ALIAS_GC_INTERVAL_SECS));
    // Replica: the beat that publishes this hive's system ILKs (FINDINGS A-385). The first tick
    // fires at once, so the primary learns the seed's changes of this start as soon as the
    // replica holds a baseline.
    let mut publish_system_ilks_tick =
        time::interval(Duration::from_secs(IDENTITY_PUBLISH_SYSTEM_ILKS_SECS));
    let sync_listener = sync_listener;
    let mut delta_subscribers: Vec<mpsc::Sender<IdentityDeltaEnvelope>> = Vec::new();
    let mut next_delta_seq: u64 = 1;
    // F-02: each accepted :9100 connection is handled in its own task so a slow
    // reader cannot pin the event loop. The semaphore caps concurrent handlers;
    // handlers queue a new subscriber over `new_sub_rx` before answering it, and
    // request an on-demand full-sync snapshot over `chunks_req_rx` (built here, on
    // the loop, only for authenticated FULL_SYNC requests — G-9).
    let sync_conn_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_SYNC_CONNS));
    let (new_sub_tx, mut new_sub_rx) =
        mpsc::unbounded_channel::<mpsc::Sender<IdentityDeltaEnvelope>>();
    let (chunks_req_tx, mut chunks_req_rx) =
        mpsc::unbounded_channel::<oneshot::Sender<Arc<Vec<IdentityFullSyncChunk>>>>();
    let mut system_rx = dispatcher
        .take_command_receiver(RPC_CH_SYSTEM)
        .await
        .map_err(|err| format!("sy.identity system receiver: {err}"))?;
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                tracing::debug!(metrics = %runtime.store.metrics(), "identity heartbeat");
                if let Some(writer) = identity_shm.as_mut() {
                    writer.update_heartbeat();
                }
            }
            _ = publish_system_ilks_tick.tick() => {
                // Replica: hand the publish task this hive's system ILKs (FINDINGS A-385). No-op
                // on the primary.
                if !is_primary && replica_has_baseline {
                    system_ilks_tx.send_replace(runtime.store.seeded_system_ilks(&hive.hive_id));
                } else if !is_primary {
                    tracing::warn!("identity replica has no baseline from the primary yet; holding its system ILKs");
                }
            }
            maybe_ingest = ingest_rx.recv() => {
                // Primary: a replica published its hive's system ILKs. Take what changed
                // (`replica_system_ilks_to_take`), written to the database first, so that a record
                // the database refuses is not taken and the replica's next frame offers it again;
                // then update the SHM and pass it on to every subscriber (the other replicas).
                if let Some(frame) = maybe_ingest {
                    let taken = replica_system_ilks_to_take(
                        &runtime.store,
                        frame,
                        &hive.hive_id,
                        &sync_admission.registry,
                    );
                    let persisted = match runtime.db_config.as_ref() {
                        Some(cfg) if !taken.is_empty() => {
                            persist_ilks_state_in_db(cfg, &taken, None, None).await
                        }
                        _ => Ok(()),
                    };
                    if let Err(err) = persisted {
                        tracing::warn!(
                            error = %err,
                            count = taken.len(),
                            "identity failed to persist a replica's system ILKs: none taken, its next frame offers them again"
                        );
                    } else if !taken.is_empty() {
                        for ilk in &taken {
                            runtime
                                .store
                                .apply_delta(IdentityDelta::IlkUpsert { ilk: ilk.clone() });
                        }
                        if let Some(writer) = identity_shm.as_mut() {
                            if let Err(err) = sync_identity_shm_mappings(writer, &runtime.store) {
                                tracing::warn!(error = %err, "identity shm sync failed after replica ingest");
                            }
                        }
                        let mut envelopes: Vec<IdentityDeltaEnvelope> = taken
                            .into_iter()
                            .map(|ilk| delta_envelope(IdentityDelta::IlkUpsert { ilk }))
                            .collect();
                        assign_delta_seqs(&mut envelopes, &mut next_delta_seq);
                        broadcast_deltas(&mut delta_subscribers, &envelopes);
                    }
                }
            }
            _ = alias_gc_tick.tick() => {
                match runtime.run_alias_gc().await {
                    Ok(mut deltas) => {
                        if !deltas.is_empty() {
                            if let Some(writer) = identity_shm.as_mut() {
                                if let Err(err) = sync_identity_shm_mappings(writer, &runtime.store) {
                                    tracing::warn!(error = %err, "identity shm sync failed after alias gc");
                                }
                            }
                        }
                        // A replica's GC stays local: the primary runs its own on the same expiry
                        // and passes on what it changed.
                        if is_primary && !deltas.is_empty() {
                            assign_delta_seqs(&mut deltas, &mut next_delta_seq);
                            broadcast_deltas(&mut delta_subscribers, &deltas);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "identity alias gc failed");
                    }
                }
            }
            maybe_event = delta_event_rx.recv() => {
                if let Some(event) = maybe_event {
                    match event {
                        ReplicaSyncEvent::Snapshot(store) => {
                            // Same as the boot bootstrap: adopt the primary's state, then
                            // re-seed this hive's deterministic system ILKs on top of it. What the
                            // primary purged meanwhile is gone with the old store: a retired
                            // system ILK whose IlkDelete this replica missed included (A-191).
                            let metrics = store.metrics();
                            runtime.store = *store;
                            replica_has_baseline = true;
                            runtime.store.ensure_system_ilks_from_hive(&hive);
                            tracing::info!(metrics = %metrics, "identity full sync applied (delta stream subscribed)");
                        }
                        ReplicaSyncEvent::Delta(envelope) => {
                            let reseeded = runtime.store.apply_primary_delta(envelope.delta, &hive);
                            if !reseeded.is_empty() {
                                tracing::warn!(
                                    count = reseeded.len(),
                                    "the primary's delta changed this hive's system ILKs: seeded them again, published with the next frame"
                                );
                            }
                        }
                    }
                    if let Some(writer) = identity_shm.as_mut() {
                        if let Err(err) = sync_identity_shm_mappings(writer, &runtime.store) {
                            tracing::warn!(error = %err, "identity shm sync failed after replica sync");
                        }
                    }
                }
            }
            accepted = async {
                match sync_listener.as_ref() {
                    Some(listener) => listener.accept().await.ok(),
                    None => future::pending().await,
                }
            } => {
                if let Some((stream, remote_addr)) = accepted {
                    // F-02: handle the connection OFF the main loop so a slow
                    // reader (e.g. during full-sync streaming) cannot pin the
                    // event loop. Bound concurrency with a semaphore so a connect
                    // storm cannot exhaust fds/memory (excess dropped, peer retries).
                    match Arc::clone(&sync_conn_sem).try_acquire_owned() {
                        Ok(permit) => {
                            let ingest_tx2 = ingest_tx.clone();
                            let chunks_req_tx2 = chunks_req_tx.clone();
                            let new_sub_tx2 = new_sub_tx.clone();
                            let admission = sync_admission.clone();
                            tokio::spawn(async move {
                                let _permit = permit;
                                if let Err(err) = handle_sync_connection(
                                    stream,
                                    chunks_req_tx2,
                                    new_sub_tx2,
                                    ingest_tx2,
                                    auth_required,
                                    admission,
                                )
                                .await
                                {
                                    tracing::warn!(remote = %remote_addr, error = %err, "identity sync request failed");
                                }
                            });
                        }
                        Err(_) => {
                            tracing::warn!(
                                remote = %remote_addr,
                                cap = MAX_CONCURRENT_SYNC_CONNS,
                                "identity sync connection cap reached; dropping connection"
                            );
                        }
                    }
                }
            }
            maybe_new_sub = new_sub_rx.recv() => {
                if let Some(subscriber) = maybe_new_sub {
                    register_delta_subscriber(&mut delta_subscribers, subscriber);
                }
            }
            maybe_chunks_req = chunks_req_rx.recv() => {
                if let Some(reply) = maybe_chunks_req {
                    // A replica asks for its snapshot only after its subscription answered, and
                    // that subscriber was queued before the answer. Register every queued one
                    // first: a delta broadcast between this snapshot and a later registration
                    // would be in neither, and the replica would never know.
                    while let Ok(subscriber) = new_sub_rx.try_recv() {
                        register_delta_subscriber(&mut delta_subscribers, subscriber);
                    }
                    // On-demand full-sync snapshot for an authenticated FULL_SYNC
                    // request (G-9): bounded CPU (clone+sort), no I/O — the
                    // streaming to the peer happens in the spawned handler task.
                    let chunks =
                        Arc::new(runtime.store.build_full_sync_chunks(
                            IDENTITY_FULL_SYNC_CHUNK_ITEMS,
                            IDENTITY_FULL_SYNC_CHUNK_BYTES,
                        ));
                    let _ = reply.send(chunks);
                }
            }
            maybe_msg = system_rx.recv() => {
                let Some(msg) = maybe_msg else {
                    tracing::warn!("sy.identity system channel closed; exiting main loop");
                    return Ok(());
                };
                let sender = dispatcher.sender_snapshot();

                if !is_system_kind(&msg.meta.msg_type) {
                    continue;
                }

                match runtime
                    .process_system_message(
                        &sender,
                        &msg,
                        identity_shm.as_mut(),
                        &mut control_state,
                        &node_name,
                    )
                    .await
                {
                    Ok(mut deltas) => {
                        // A replica's answers make none: every write answers NOT_PRIMARY there
                        // (`action_requires_primary`).
                        if is_primary && !deltas.is_empty() {
                            assign_delta_seqs(&mut deltas, &mut next_delta_seq);
                            broadcast_deltas(&mut delta_subscribers, &deltas);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, action = ?msg.meta.msg, "failed to process system message");
                    }
                }
            }
        }
    }
}

fn identity_sync_port(hive: &HiveFile) -> u16 {
    hive.identity
        .as_ref()
        .and_then(|identity| identity.sync.as_ref())
        .and_then(|sync| sync.port)
        .unwrap_or(DEFAULT_IDENTITY_SYNC_PORT)
}

fn identity_sync_upstream(hive: &HiveFile) -> Option<String> {
    hive.identity
        .as_ref()
        .and_then(|identity| identity.sync.as_ref())
        .and_then(|sync| sync.upstream.as_ref())
        .map(|raw| raw.trim().to_string())
        .filter(|raw| !raw.is_empty())
}

/// Whether the :9100 channel requires the per-hive HMAC handshake.
///
/// FAIL-CLOSED: auth is REQUIRED unless the operator explicitly opts out with a
/// recognized token. An absent `identity.sync.auth`, an empty value, or any typo
/// (`require`, `enabled`, `true`, …) all resolve to `required` — a config
/// mistake can no longer silently leave the identity authority's replication
/// channel open to exfiltration/poisoning. The only way to run without auth is a
/// deliberate, loudly-logged `disabled`/`off`/`none`.
fn identity_sync_auth_required(hive: &HiveFile) -> bool {
    let raw = hive
        .identity
        .as_ref()
        .and_then(|identity| identity.sync.as_ref())
        .and_then(|sync| sync.auth.as_deref());
    auth_mode_required(raw)
}

/// Fail-closed core of [`identity_sync_auth_required`]: an absent value, empty
/// string, or any unrecognized token resolves to REQUIRED; only the explicit,
/// loudly-logged `disabled`/`off`/`none` disables auth.
fn auth_mode_required(raw: Option<&str>) -> bool {
    match raw {
        None => true,
        Some(mode) => match mode.trim().to_ascii_lowercase().as_str() {
            "required" | "" => true,
            "disabled" | "off" | "none" => {
                tracing::warn!(
                    "identity.sync.auth={} — :9100 identity sync authentication is DISABLED. \
                     Any host reaching the port can exfiltrate and poison identity state. \
                     Only use this on a strictly isolated/loopback network.",
                    mode.trim()
                );
                false
            }
            other => {
                tracing::warn!(
                    "identity.sync.auth='{other}' is unrecognized; treating as REQUIRED \
                     (fail-closed). Use 'required', or (insecure) 'disabled'."
                );
                true
            }
        },
    }
}

fn identity_hmac_key_path(hive_id: &str) -> std::path::PathBuf {
    json_router::mesh_hmac::key_path(hive_id)
}

fn identity_shm_name(hive_id: &str) -> String {
    format!("/jsr-identity-{}", hive_id.trim())
}

fn identity_region_limits(hive: &HiveFile) -> IdentityRegionLimits {
    let section = hive.identity.as_ref();
    let max_ilks = section
        .and_then(|identity| identity.max_ilks)
        .unwrap_or(DEFAULT_IDENTITY_SHM_MAX_ILKS)
        .max(1);
    let max_tenants = section
        .and_then(|identity| identity.max_tenants)
        .unwrap_or(DEFAULT_IDENTITY_SHM_MAX_TENANTS)
        .max(1);
    let max_vocabulary = section
        .and_then(|identity| identity.max_vocabulary)
        .unwrap_or(DEFAULT_IDENTITY_SHM_MAX_VOCABULARY)
        .max(1);
    let max_ilk_aliases = section
        .and_then(|identity| identity.max_ilk_aliases)
        .unwrap_or(max_ilks)
        .max(1);
    IdentityRegionLimits {
        max_ilks,
        max_tenants,
        max_vocabulary,
        max_ilk_aliases,
    }
}

/// Stops the start when hive.yaml lowered the limits below what the store holds. The region would
/// be created again for them, empty, and the rebuild then refused, so every reader on this hive
/// would find nothing; the region is left as it is instead.
fn refuse_identity_limits_below_the_store(
    shm_name: &str,
    limits: IdentityRegionLimits,
    entries: &IdentityShmEntries,
) -> Result<(), IdentityError> {
    let Ok(region) = IdentityRegionReader::open_read_only_auto(shm_name) else {
        return Ok(());
    };
    let current = region.limits();
    if current == limits || entries.fit(limits) {
        return Ok(());
    }
    Err(format!(
        "identity limits in hive.yaml ({limits}) are below what the store holds: {} tenants, {} \
         ILKs, {} channels (room for 4 per ILK), {} aliases. {shm_name} keeps its limits \
         ({current}); raise identity.max_* in hive.yaml",
        entries.tenants.len(),
        entries.ilks.len(),
        entries.ichs.len(),
        entries.aliases.len(),
    )
    .into())
}

fn parse_ilk_type_for_shm(value: &str) -> u8 {
    match value.trim() {
        "human" => SHM_ILK_TYPE_HUMAN,
        "agent" => SHM_ILK_TYPE_AGENT,
        "system" => SHM_ILK_TYPE_SYSTEM,
        ILK_TYPE_LEGAL_ENTITY => SHM_ILK_TYPE_LEGAL_ENTITY,
        // Fail SAFE, not open: an unrecognized/empty ilk_type must NOT be
        // published as the most-privileged `system` type (vault treats `system`
        // as a root-pool master key). Map the unknown to the least-privileged
        // `human` so corruption / a partial sync / a bad writer denies rather
        // than grants. Legit `system` ilks always carry the exact "system"
        // string; anything else here is a bug worth surfacing.
        other => {
            tracing::warn!(
                ilk_type = %other,
                "unrecognized ilk_type published to SHM; defaulting to human (fail-safe)"
            );
            SHM_ILK_TYPE_HUMAN
        }
    }
}

fn parse_registration_status_for_shm(value: &str) -> u8 {
    match value.trim() {
        "temporary" => SHM_REG_STATUS_TEMPORARY,
        "partial" => SHM_REG_STATUS_PARTIAL,
        "complete" => SHM_REG_STATUS_COMPLETE,
        _ => SHM_REG_STATUS_TEMPORARY,
    }
}

fn parse_tenant_status_for_shm(value: &str) -> u8 {
    match value.trim() {
        "pending" => SHM_TENANT_STATUS_PENDING,
        "active" => SHM_TENANT_STATUS_ACTIVE,
        "suspended" => SHM_TENANT_STATUS_SUSPENDED,
        _ => SHM_TENANT_STATUS_PENDING,
    }
}

fn identification_str<'a>(identification: &'a Value, key: &str) -> Option<&'a str> {
    identification
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// The name an ILK has in the shared memory: its `display_name`, else its `node_name`; none, empty,
/// when it has neither, as a person not registered yet. Never its id: a reader takes the name for a
/// name (FINDINGS A-483).
fn shm_name(ilk: &IlkRecord) -> &str {
    identification_str(&ilk.identification, "display_name")
        .or_else(|| identification_str(&ilk.identification, "node_name"))
        .unwrap_or_default()
}

/// Merge of a registration into an ilk that already has identification data: fill what `target`
/// lacks from `incoming` and never overwrite a value already there. Objects merge key by key; a
/// value is missing when it is absent, null, a blank string or an empty object or list.
fn fill_missing_identification(target: &mut Value, incoming: &Value) {
    if target.is_null() {
        *target = json!({});
    }
    let (Some(target), Some(incoming)) = (target.as_object_mut(), incoming.as_object()) else {
        return;
    };
    for (key, value) in incoming {
        if identification_value_is_empty(value) {
            continue;
        }
        match target.get_mut(key) {
            Some(existing) if !identification_value_is_empty(existing) => {
                if existing.is_object() && value.is_object() {
                    fill_missing_identification(existing, value);
                }
            }
            _ => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

fn identification_value_is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Object(map) => map.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// The store as the identity region holds it: marked tenants and ILKs and expired aliases are left
/// out.
fn identity_shm_entries(store: &IdentityStore) -> Result<IdentityShmEntries, IdentityError> {
    let now_ms = now_epoch_ms();
    let mut tenant_entries: Vec<TenantEntry> = Vec::new();
    let mut ilk_entries: Vec<IlkEntry> = Vec::new();
    let mut ich_entries: Vec<IchEntry> = Vec::new();
    let mut alias_entries: Vec<IlkAliasEntry> = Vec::new();
    let vocabulary_entries: Vec<VocabularyEntry> = Vec::new();

    let mut tenant_ids: Vec<String> = store.tenants.keys().cloned().collect();
    tenant_ids.sort_unstable();
    for tenant_id in tenant_ids {
        let Some(tenant) = store.tenants.get(&tenant_id) else {
            continue;
        };
        if tenant.deleted_at_ms.is_some() {
            continue;
        }
        let Ok(tenant_uuid) = parse_prefixed_uuid(&tenant.tenant_id, "tnt") else {
            tracing::warn!(
                tenant_id = %tenant.tenant_id,
                "skipping invalid tenant_id during identity shm sync"
            );
            continue;
        };
        let mut entry = TenantEntry {
            tenant_id: *tenant_uuid.as_bytes(),
            name: [0u8; 128],
            domain: [0u8; 128],
            status: parse_tenant_status_for_shm(&tenant.status),
            flags: FLAG_ACTIVE,
            _pad0: [0u8; 5],
            max_ilks: tenant
                .settings
                .get("max_ilks")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(u32::MAX as u64) as u32,
            sponsor_tenant_id: tenant
                .sponsor_tenant_id
                .as_deref()
                .map(|sponsor_id| {
                    parse_prefixed_uuid(sponsor_id, "tnt").map(|uuid| *uuid.as_bytes())
                })
                .transpose()?
                .unwrap_or([0u8; 16]),
            created_at: now_ms,
            updated_at: now_ms,
        };
        copy_bytes_with_len(&mut entry.name, tenant.name.trim());
        if let Some(domain) = tenant
            .domain
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            copy_bytes_with_len(&mut entry.domain, domain);
        }
        tenant_entries.push(entry);
    }

    let mut channel_to_ich: HashMap<(String, String, String), [u8; 16]> = HashMap::new();
    let mut ilk_ids: Vec<String> = store.ilks.keys().cloned().collect();
    ilk_ids.sort_unstable();
    for ilk_id in ilk_ids {
        let Some(ilk) = store.ilks.get(&ilk_id) else {
            continue;
        };
        if ilk.deleted_at_ms.is_some() {
            continue;
        }
        let Ok(ilk_uuid) = parse_prefixed_uuid(&ilk.ilk_id, "ilk") else {
            tracing::warn!(
                ilk_id = %ilk.ilk_id,
                "skipping invalid ilk_id during identity shm sync"
            );
            continue;
        };
        let Ok(tenant_uuid) = parse_prefixed_uuid(&ilk.tenant_id, "tnt") else {
            tracing::warn!(
                ilk_id = %ilk.ilk_id,
                tenant_id = %ilk.tenant_id,
                "skipping ILK with invalid tenant_id during identity shm sync"
            );
            continue;
        };

        let ich_offset = ich_entries.len() as u32;
        let mut ich_count: u16 = 0;
        for (idx, channel) in ilk.channels.iter().enumerate() {
            let channel_type = channel.channel_type.trim().to_ascii_lowercase();
            let address = channel.address.trim().to_ascii_lowercase();
            if channel_type.is_empty() || address.is_empty() {
                continue;
            }
            let Ok(ich_uuid) = parse_prefixed_uuid(&channel.ich_id, "ich") else {
                tracing::warn!(
                    ilk_id = %ilk.ilk_id,
                    ich_id = %channel.ich_id,
                    "skipping invalid ich_id during identity shm sync"
                );
                continue;
            };
            let scope = channel_scope(channel);
            let Ok(scope_uuid) = parse_prefixed_uuid(scope, "tnt") else {
                tracing::warn!(
                    ilk_id = %ilk.ilk_id,
                    ich_id = %channel.ich_id,
                    "skipping a channel with an invalid scope during identity shm sync"
                );
                continue;
            };
            let mut ich_entry = IchEntry {
                ich_id: *ich_uuid.as_bytes(),
                ilk_id: *ilk_uuid.as_bytes(),
                tenant_id: *scope_uuid.as_bytes(),
                channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
                address: [0u8; ICH_ADDRESS_MAX_LEN],
                flags: FLAG_ACTIVE,
                owner_l2_name: [0u8; 128],
                is_primary: if idx == 0 { 1 } else { 0 },
                enabled: if channel.enabled { 1 } else { 0 },
                _pad0: [0u8; 5],
                added_at: now_ms,
            };
            copy_bytes_with_len(&mut ich_entry.channel_type, &channel_type);
            copy_bytes_with_len(&mut ich_entry.address, &address);
            if let Some(owner_l2_name) = channel.owner_l2_name.as_deref() {
                copy_bytes_with_len(&mut ich_entry.owner_l2_name, owner_l2_name);
            }
            ich_entries.push(ich_entry);
            ich_count = ich_count.saturating_add(1);
            channel_to_ich.insert(
                (channel_type, address, scope.trim().to_ascii_lowercase()),
                *ich_uuid.as_bytes(),
            );
        }

        let mut ilk_entry = IlkEntry {
            ilk_id: *ilk_uuid.as_bytes(),
            ilk_type: parse_ilk_type_for_shm(&ilk.ilk_type),
            registration_status: parse_registration_status_for_shm(&ilk.registration_status),
            flags: ilk_entry_flags(ilk),
            tenant_id: *tenant_uuid.as_bytes(),
            display_name: [0u8; 128],
            handler_node: [0u8; 128],
            ich_offset,
            ich_count,
            _pad0: [0u8; 2],
            role_hash: [0u8; 32],
            skill_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_SKILLS],
            skill_count: 0,
            handbook_count: 0,
            handbook_hashes: [[0u8; 32]; IDENTITY_DEFINITION_MAX_HANDBOOKS],
            created_at: now_ms,
            updated_at: now_ms,
            personality_hash: [0u8; 32],
            works_for: [0u8; 16],
            work_role: 0,
            _pad1: [0u8; 7],
            document_hash: [0u8; 8],
        };
        apply_definition_to_ilk_entry(&mut ilk_entry, &ilk.definition)?;
        apply_work_relation_to_ilk_entry(&mut ilk_entry, ilk);
        apply_document_hash_to_ilk_entry(&mut ilk_entry, ilk);
        copy_bytes_with_len(&mut ilk_entry.display_name, shm_name(ilk));
        if let Some(handler_node) = identification_str(&ilk.identification, "node_name") {
            copy_bytes_with_len(&mut ilk_entry.handler_node, handler_node);
        }
        ilk_entries.push(ilk_entry);
    }

    let mut alias_keys: Vec<String> = store.aliases.keys().cloned().collect();
    alias_keys.sort_unstable();
    for old_ilk_id in alias_keys {
        let Some(alias) = store.aliases.get(&old_ilk_id) else {
            continue;
        };
        if alias.expires_at_ms <= now_ms {
            continue;
        }
        let Ok(old_uuid) = parse_prefixed_uuid(&old_ilk_id, "ilk") else {
            tracing::warn!(
                old_ilk_id = %old_ilk_id,
                "skipping invalid alias old_ilk_id during identity shm sync"
            );
            continue;
        };
        let Ok(canonical_uuid) = parse_prefixed_uuid(&alias.canonical_ilk_id, "ilk") else {
            tracing::warn!(
                old_ilk_id = %old_ilk_id,
                canonical_ilk_id = %alias.canonical_ilk_id,
                "skipping invalid alias canonical_ilk_id during identity shm sync"
            );
            continue;
        };
        alias_entries.push(IlkAliasEntry {
            old_ilk_id: *old_uuid.as_bytes(),
            canonical_ilk_id: *canonical_uuid.as_bytes(),
            expires_at: alias.expires_at_ms,
            flags: FLAG_ACTIVE,
            _reserved: [0u8; 22],
        });
    }

    Ok(IdentityShmEntries {
        tenants: tenant_entries,
        ilks: ilk_entries,
        ichs: ich_entries,
        aliases: alias_entries,
        vocabulary: vocabulary_entries,
        channel_to_ich,
    })
}

/// What the full rebuild (`sync_identity_shm_mappings`) writes: the region's entries, and the
/// channel each lookup key names, from which it fills the mapping table.
struct IdentityShmEntries {
    tenants: Vec<TenantEntry>,
    ilks: Vec<IlkEntry>,
    ichs: Vec<IchEntry>,
    aliases: Vec<IlkAliasEntry>,
    vocabulary: Vec<VocabularyEntry>,
    channel_to_ich: HashMap<(String, String, String), [u8; 16]>,
}

impl IdentityShmEntries {
    /// Whether a region with `limits` holds them; `write_snapshot_entries` refuses them otherwise.
    fn fit(&self, limits: IdentityRegionLimits) -> bool {
        self.tenants.len() <= limits.max_tenants as usize
            && self.ilks.len() <= limits.max_ilks as usize
            && self.ichs.len() <= limits.max_ichs() as usize
            && self.aliases.len() <= limits.max_ilk_aliases as usize
            && self.vocabulary.len() <= limits.max_vocabulary as usize
    }
}

fn sync_identity_shm_mappings(
    writer: &mut IdentityRegionWriter,
    store: &IdentityStore,
) -> Result<(), IdentityError> {
    let entries = identity_shm_entries(store)?;
    let channel_to_ich = &entries.channel_to_ich;
    let mut mappings = Vec::new();
    let mut lookup_keys: Vec<(String, String, String)> = store.ich_lookup.keys().cloned().collect();
    lookup_keys.sort_unstable();
    for (channel_type, address, tenant_id_key) in lookup_keys {
        let Some(ilk_id) =
            store
                .ich_lookup
                .get(&(channel_type.clone(), address.clone(), tenant_id_key.clone()))
        else {
            continue;
        };
        let Ok(ilk_uuid) = parse_prefixed_uuid(ilk_id, "ilk") else {
            tracing::warn!(ilk_id = %ilk_id, "skipping invalid ilk_id during identity shm sync");
            continue;
        };
        let Some(ich_id) = channel_to_ich
            .get(&(channel_type.clone(), address.clone(), tenant_id_key.clone()))
            .copied()
        else {
            tracing::warn!(
                ilk_id = %ilk_id,
                channel_type = %channel_type,
                address = %address,
                "missing ich_id for lookup key during identity shm sync"
            );
            continue;
        };
        if !store.ilks.contains_key(ilk_id) {
            continue;
        }
        // The mapping is keyed by the channel's scope, the lookup key's third part.
        let Ok(scope_uuid) = parse_prefixed_uuid(&tenant_id_key, "tnt") else {
            tracing::warn!(
                ilk_id = %ilk_id,
                "skipping invalid scope during identity shm mapping sync"
            );
            continue;
        };
        match ich_mapping_entry(
            &channel_type,
            &address,
            ich_id,
            *ilk_uuid.as_bytes(),
            *scope_uuid.as_bytes(),
        ) {
            Ok(entry) => mappings.push(entry),
            Err(err) => tracing::warn!(
                ilk_id = %ilk_id,
                channel_type = %channel_type,
                address = %address,
                error = %err,
                "failed to build an identity shm ich mapping"
            ),
        }
    }
    writer.write_snapshot_entries(
        &entries.tenants,
        &entries.ilks,
        &entries.ichs,
        &mappings,
        &entries.aliases,
        &entries.vocabulary,
    )?;
    tracing::debug!(
        mapped_channels = mappings.len(),
        tenant_count = entries.tenants.len(),
        ilk_count = entries.ilks.len(),
        ich_count = entries.ichs.len(),
        alias_count = entries.aliases.len(),
        "identity shm snapshot sync applied"
    );
    Ok(())
}

fn tenant_entry_from_record(tenant: &TenantRecord) -> Result<TenantEntry, IdentityError> {
    let tenant_uuid = parse_prefixed_uuid(&tenant.tenant_id, "tnt")?;
    let now_ms = now_epoch_ms();
    let mut entry = TenantEntry {
        tenant_id: *tenant_uuid.as_bytes(),
        name: [0u8; 128],
        domain: [0u8; 128],
        status: parse_tenant_status_for_shm(&tenant.status),
        flags: FLAG_ACTIVE,
        _pad0: [0u8; 5],
        max_ilks: tenant
            .settings
            .get("max_ilks")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32,
        sponsor_tenant_id: tenant
            .sponsor_tenant_id
            .as_deref()
            .map(|sponsor_id| parse_prefixed_uuid(sponsor_id, "tnt").map(|uuid| *uuid.as_bytes()))
            .transpose()?
            .unwrap_or([0u8; 16]),
        created_at: now_ms,
        updated_at: now_ms,
    };
    copy_bytes_with_len(&mut entry.name, tenant.name.trim());
    if let Some(domain) = tenant
        .domain
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        copy_bytes_with_len(&mut entry.domain, domain);
    }
    Ok(entry)
}

/// An ILK entry's flags in the identity SHM: `FLAG_ACTIVE`, and `ILK_FLAG_VIRTUAL` for a virtual
/// person, so the router and the SDKs tell an ED from a person without asking identity
/// (docs/digital-executive-v1-stage-1.md §1.1). Every reader masks `FLAG_ACTIVE`, so one that does
/// not know the new bit ignores it.
fn ilk_entry_flags(ilk: &IlkRecord) -> u16 {
    if ilk.is_virtual {
        FLAG_ACTIVE | ILK_FLAG_VIRTUAL
    } else {
        FLAG_ACTIVE
    }
}

/// Whom an ILK works for, in its SHM entry: the person's ILK as its 16 bytes and the role's byte
/// (docs/digital-executive-v1-stage-2.md §1.1). The two go in together or not at all, so a reader
/// never sees a person without a role or a role without a person, but for a capability of every ED
/// of its tenant: the role `capability` and nobody, its person all zeros
/// (docs/digital-executive-v1-stage-3.md §2). An ILK that works for nobody, or whose record holds
/// no canonical `ilk:<uuid>` and a known role, is written as zeros (`ILK_WORK_ROLE_NONE`).
fn apply_work_relation_to_ilk_entry(entry: &mut IlkEntry, ilk: &IlkRecord) {
    let person = ilk
        .works_for
        .as_deref()
        .and_then(|works_for| parse_prefixed_uuid(works_for, "ilk").ok());
    let role = ilk.work_role.as_deref().and_then(ilk_work_role_code);
    let (works_for, work_role) = match (ilk.works_for.as_deref(), person, role) {
        (_, Some(person), Some(role)) => (*person.as_bytes(), role),
        (None, None, Some(ILK_WORK_ROLE_CAPABILITY)) => ([0u8; 16], ILK_WORK_ROLE_CAPABILITY),
        _ => ([0u8; 16], ILK_WORK_ROLE_NONE),
    };
    entry.works_for = works_for;
    entry.work_role = work_role;
}

/// A person's document in its SHM entry (docs/digital-executive-v1-stage-2.md §1.2): the first 8
/// bytes of its hash, which name its file in the people folder (`person-<uuid>_<hash16>.json`).
/// All zeros for an ILK without one, or whose record holds no 64-hex hash.
fn apply_document_hash_to_ilk_entry(entry: &mut IlkEntry, ilk: &IlkRecord) {
    entry.document_hash = ilk
        .document_hash
        .as_deref()
        .and_then(sha256_hex_to_bytes)
        .map(|hash| {
            let mut prefix = [0u8; 8];
            prefix.copy_from_slice(&hash[..8]);
            prefix
        })
        .unwrap_or([0u8; 8]);
}

fn ilk_entry_from_record(ilk: &IlkRecord) -> Result<IlkEntry, IdentityError> {
    let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?;
    let tenant_uuid = parse_prefixed_uuid(&ilk.tenant_id, "tnt")?;
    let now_ms = now_epoch_ms();
    let mut entry = IlkEntry {
        ilk_id: *ilk_uuid.as_bytes(),
        ilk_type: parse_ilk_type_for_shm(&ilk.ilk_type),
        registration_status: parse_registration_status_for_shm(&ilk.registration_status),
        flags: ilk_entry_flags(ilk),
        tenant_id: *tenant_uuid.as_bytes(),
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
        created_at: now_ms,
        updated_at: now_ms,
        personality_hash: [0u8; 32],
        works_for: [0u8; 16],
        work_role: 0,
        _pad1: [0u8; 7],
        document_hash: [0u8; 8],
    };
    apply_definition_to_ilk_entry(&mut entry, &ilk.definition)?;
    apply_work_relation_to_ilk_entry(&mut entry, ilk);
    apply_document_hash_to_ilk_entry(&mut entry, ilk);
    copy_bytes_with_len(&mut entry.display_name, shm_name(ilk));
    if let Some(handler_node) = identification_str(&ilk.identification, "node_name") {
        copy_bytes_with_len(&mut entry.handler_node, handler_node);
    }
    Ok(entry)
}

fn ich_entries_from_ilk_record(
    ilk: &IlkRecord,
) -> Result<Vec<(IchEntry, String, String)>, IdentityError> {
    let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?;
    let now_ms = now_epoch_ms();
    let mut entries = Vec::with_capacity(ilk.channels.len());
    for (idx, channel) in ilk.channels.iter().enumerate() {
        let ich_uuid = parse_prefixed_uuid(&channel.ich_id, "ich")?;
        let channel_type = channel.channel_type.trim().to_ascii_lowercase();
        let address = channel.address.trim().to_ascii_lowercase();
        if channel_type.is_empty() || address.is_empty() {
            continue;
        }
        let mut entry = IchEntry {
            ich_id: *ich_uuid.as_bytes(),
            ilk_id: *ilk_uuid.as_bytes(),
            // The channel's scope (docs/ilk-tenant-model-v1.md §2.1); the ILK's own entry carries
            // the tenant it is charged to.
            tenant_id: parse_prefixed_uuid(channel_scope(channel), "tnt")?.into_bytes(),
            channel_type: [0u8; ICH_CHANNEL_TYPE_MAX_LEN],
            address: [0u8; ICH_ADDRESS_MAX_LEN],
            flags: FLAG_ACTIVE,
            owner_l2_name: [0u8; 128],
            is_primary: if idx == 0 { 1 } else { 0 },
            enabled: if channel.enabled { 1 } else { 0 },
            _pad0: [0u8; 5],
            added_at: now_ms,
        };
        copy_bytes_with_len(&mut entry.channel_type, &channel_type);
        copy_bytes_with_len(&mut entry.address, &address);
        if let Some(owner_l2_name) = channel.owner_l2_name.as_deref() {
            copy_bytes_with_len(&mut entry.owner_l2_name, owner_l2_name);
        }
        entries.push((entry, channel_type, address));
    }
    Ok(entries)
}

fn alias_entry_from_record(alias: &AliasSnapshotRecord) -> Result<IlkAliasEntry, IdentityError> {
    let old_uuid = parse_prefixed_uuid(&alias.old_ilk_id, "ilk")?;
    let canonical_uuid = parse_prefixed_uuid(&alias.canonical_ilk_id, "ilk")?;
    Ok(IlkAliasEntry {
        old_ilk_id: *old_uuid.as_bytes(),
        canonical_ilk_id: *canonical_uuid.as_bytes(),
        expires_at: alias.expires_at_ms,
        flags: FLAG_ACTIVE,
        _reserved: [0u8; 22],
    })
}

fn apply_identity_shm_delta(
    writer: &mut IdentityRegionWriter,
    delta: &IdentityDelta,
) -> Result<(), IdentityError> {
    match delta {
        IdentityDelta::TenantUpsert { tenant } => {
            writer.upsert_tenant_entry(tenant_entry_from_record(tenant)?)?;
        }
        IdentityDelta::TenantDelete { .. } => {
            return Err("tenant purge rebuilds the full identity snapshot".into());
        }
        IdentityDelta::IlkUpsert { ilk } => {
            let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?;
            writer.upsert_ilk_entry(ilk_entry_from_record(ilk)?)?;
            writer.clear_ich_mappings_for_ilk(*ilk_uuid.as_bytes())?;
            let ich_entries = ich_entries_from_ilk_record(ilk)?;
            let entries_only: Vec<IchEntry> =
                ich_entries.iter().map(|(entry, _, _)| *entry).collect();
            writer.replace_ich_entries_for_ilk(*ilk_uuid.as_bytes(), &entries_only)?;
            for (entry, channel_type, address) in ich_entries {
                writer.upsert_ich_mapping(
                    &channel_type,
                    &address,
                    entry.ich_id,
                    *ilk_uuid.as_bytes(),
                    entry.tenant_id,
                )?;
            }
        }
        IdentityDelta::IlkDelete { ilk_id } => {
            let ilk_uuid = parse_prefixed_uuid(ilk_id, "ilk")?;
            writer.clear_ich_mappings_for_ilk(*ilk_uuid.as_bytes())?;
            writer.replace_ich_entries_for_ilk(*ilk_uuid.as_bytes(), &[])?;
            writer.remove_ilk_entry(*ilk_uuid.as_bytes())?;
        }
        IdentityDelta::AliasUpsert { alias } => {
            writer.upsert_ilk_alias_entry(alias_entry_from_record(alias)?)?;
        }
        IdentityDelta::AliasDelete { old_ilk_id } => {
            let old_uuid = parse_prefixed_uuid(old_ilk_id, "ilk")?;
            writer.remove_ilk_alias_entry(*old_uuid.as_bytes())?;
        }
    }
    Ok(())
}

fn apply_identity_shm_provision_fast(
    writer: &mut IdentityRegionWriter,
    ilk: &IlkRecord,
) -> Result<bool, IdentityError> {
    if ilk.registration_status != "temporary" || ilk.channels.is_empty() {
        return Ok(false);
    }

    let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?;
    if writer.read_snapshot().is_some_and(|snapshot| {
        snapshot
            .ilks
            .iter()
            .any(|entry| entry.ilk_id == *ilk_uuid.as_bytes())
    }) {
        tracing::debug!(
            ilk_id = %ilk.ilk_id,
            "identity shm fast provision skipped; ilk already present"
        );
        return Ok(false);
    }

    let ich_entries = ich_entries_from_ilk_record(ilk)?;
    if ich_entries.is_empty() {
        return Ok(false);
    }

    let entries_only: Vec<IchEntry> = ich_entries.iter().map(|(entry, _, _)| *entry).collect();
    let apply_started = Instant::now();
    let ilk_entry = ilk_entry_from_record(ilk)?;
    writer.provision_temporary_ilk(ilk_entry, &entries_only)?;
    tracing::info!(
        ilk_id = %ilk.ilk_id,
        channel_count = entries_only.len(),
        elapsed_us = apply_started.elapsed().as_micros() as u64,
        "identity shm provision fast path applied"
    );
    Ok(true)
}

fn apply_identity_shm_deltas(
    writer: &mut IdentityRegionWriter,
    store: &IdentityStore,
    action: &str,
    deltas: &[IdentityDeltaEnvelope],
) -> Result<(), IdentityError> {
    // Lifecycle changes always rebuild the full snapshot, whatever action carried them (a
    // replica applies the primary's deltas under its own action): the full sync is what skips
    // marked ilks/tenants, and the incremental IlkUpsert/TenantUpsert paths would re-publish them.
    if is_lifecycle_action(action)
        || deltas.iter().any(|delta| match &delta.delta {
            IdentityDelta::IlkDelete { .. } | IdentityDelta::TenantDelete { .. } => true,
            IdentityDelta::IlkUpsert { ilk } => ilk.deleted_at_ms.is_some(),
            IdentityDelta::TenantUpsert { tenant } => tenant.deleted_at_ms.is_some(),
            _ => false,
        })
    {
        sync_identity_shm_mappings(writer, store)?;
        return Ok(());
    }

    if action == MSG_ILK_PROVISION
        && deltas.len() == 1
        && matches!(&deltas[0].delta, IdentityDelta::IlkUpsert { .. })
    {
        if let IdentityDelta::IlkUpsert { ilk } = &deltas[0].delta {
            if apply_identity_shm_provision_fast(writer, ilk)? {
                return Ok(());
            }
        }
    }

    for delta in deltas {
        if let Err(err) = apply_identity_shm_delta(writer, &delta.delta) {
            tracing::warn!(
                action,
                error = %err,
                "identity shm incremental apply failed; rebuilding full snapshot"
            );
            sync_identity_shm_mappings(writer, store)?;
            return Ok(());
        }
    }
    Ok(())
}

// --- :9100 per-hive HMAC handshake (mutual challenge-response) ---

const AUTH_OP_HELLO: &str = "IDENTITY_AUTH_HELLO";
const AUTH_OP_CHALLENGE: &str = "IDENTITY_AUTH_CHALLENGE";
const AUTH_OP_RESPONSE: &str = "IDENTITY_AUTH_RESPONSE";
const AUTH_OP_OK: &str = "IDENTITY_AUTH_OK";
const AUTH_OP_ERROR: &str = "IDENTITY_AUTH_ERROR";
/// Per-read timeout during the handshake, so a peer that connects and stalls
/// cannot pin the primary's accept path (it awaits the handshake inline).
const AUTH_HANDSHAKE_READ_TIMEOUT_SECS: u64 = 10;

#[derive(Serialize, Deserialize)]
struct AuthHello {
    operation: String,
    hive: String,
    nonce: String,
}
#[derive(Serialize, Deserialize)]
struct AuthChallenge {
    operation: String,
    nonce: String,
}
#[derive(Serialize, Deserialize)]
struct AuthMac {
    operation: String,
    mac: String,
}
#[derive(Serialize, Deserialize)]
struct AuthErrorMsg {
    operation: String,
    message: String,
}

/// Write `buf` with a hard deadline (F-02): a peer that stops reading cannot pin
/// the writer task. On timeout the connection is errored and the caller drops it.
async fn write_timed(
    w: &mut tokio::net::tcp::OwnedWriteHalf,
    buf: &[u8],
) -> Result<(), IdentityError> {
    time::timeout(
        Duration::from_secs(IDENTITY_SYNC_WRITE_TIMEOUT_SECS),
        w.write_all(buf),
    )
    .await
    .map_err(|_| -> IdentityError { "sync write timeout".into() })??;
    Ok(())
}

/// Flush with the same deadline as [`write_timed`].
async fn flush_timed(w: &mut tokio::net::tcp::OwnedWriteHalf) -> Result<(), IdentityError> {
    time::timeout(
        Duration::from_secs(IDENTITY_SYNC_WRITE_TIMEOUT_SECS),
        w.flush(),
    )
    .await
    .map_err(|_| -> IdentityError { "sync flush timeout".into() })??;
    Ok(())
}

async fn auth_write_line(
    w: &mut tokio::net::tcp::OwnedWriteHalf,
    value: &impl Serialize,
) -> Result<(), IdentityError> {
    write_timed(w, serde_json::to_string(value)?.as_bytes()).await?;
    write_timed(w, b"\n").await?;
    flush_timed(w).await?;
    Ok(())
}

/// Read one `\n`-terminated frame with a HARD size cap (G-4). Unlike
/// `read_line`/`read_until`, which grow the buffer until EOF or newline, this
/// errors once `max_bytes` is exceeded, so a peer streaming bytes with no
/// newline cannot OOM the process. Uses the `AsyncBufRead` fill/consume API to
/// avoid per-byte awaits. Returns the number of bytes read into `line`.
async fn read_capped_line(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    line: &mut String,
    max_bytes: usize,
) -> Result<usize, IdentityError> {
    let mut raw: Vec<u8> = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            break; // EOF
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            raw.extend_from_slice(&available[..=pos]);
            let consumed = pos + 1;
            reader.consume(consumed);
            break;
        }
        raw.extend_from_slice(available);
        let consumed = available.len();
        reader.consume(consumed);
        if raw.len() > max_bytes {
            return Err(format!("sync frame exceeds max line size {max_bytes}").into());
        }
    }
    if raw.len() > max_bytes {
        return Err(format!("sync frame exceeds max line size {max_bytes}").into());
    }
    let n = raw.len();
    match std::str::from_utf8(&raw) {
        Ok(s) => line.push_str(s),
        Err(_) => return Err("sync frame is not valid utf-8".into()),
    }
    Ok(n)
}

/// Capped read (G-4) with an optional idle deadline for the whole frame. On
/// timeout the connection is errored (and the caller closes it), so a peer that
/// stalls mid-frame cannot pin a reader task.
async fn read_sync_line(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    line: &mut String,
    max_bytes: usize,
    timeout: Option<Duration>,
) -> Result<usize, IdentityError> {
    match timeout {
        Some(d) => time::timeout(d, read_capped_line(reader, line, max_bytes))
            .await
            .map_err(|_| -> IdentityError { "sync read timeout".into() })?,
        None => read_capped_line(reader, line, max_bytes).await,
    }
}

async fn auth_read_line(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> Result<String, IdentityError> {
    let mut line = String::new();
    let n = read_sync_line(
        reader,
        &mut line,
        MAX_SYNC_LINE_BYTES,
        Some(Duration::from_secs(AUTH_HANDSHAKE_READ_TIMEOUT_SECS)),
    )
    .await?;
    if n == 0 {
        return Err("auth handshake: connection closed".into());
    }
    Ok(line.trim().to_string())
}

/// Who the primary admits on :9100 (FINDINGS A-277): a hive the motherbee's registry lists
/// (`HiveRegistry::lists`, the authority on which hives exist, A-48) that proves it holds its key,
/// and only while the registry lists it. The key alone was enough until 0.1.137: a removed hive
/// whose key the removal could not delete (`identity_key_cleanup: delete_failed`) kept its delta
/// subscription and could take a new full sync, until the orchestrator's next start swept the key
/// (`sweep_orphan_identity_keys`). The registry is read, never the key, after the handshake: when
/// the removal deleted the key of a hive its cleanup did not reach, the orchestrator's restart of
/// SY.identity (`identity_restart`) is what ends that hive's sessions at once, and a session opened
/// with that key would otherwise outlive a join of the same hive again within one recheck.
///
/// A join is listed before its first handshake: the orchestrator creates the hive's directory when
/// it accepts the join, before the bootstrap creates the hive's key and starts its SY.identity, and
/// keeps it while the join runs, fails or is resumed. Only the removal deletes it for good.
#[derive(Clone, Debug)]
struct SyncAdmission {
    /// The motherbee's registry (`HiveRegistry::motherbee`), read at each handshake, at each
    /// request and at each recheck, so it always sees the orchestrator's last write.
    registry: HiveRegistry,
    /// One `<hive>.key` per hive: `json_router::mesh_hmac::KEYS_DIR`.
    keys_dir: PathBuf,
    /// How often an open session checks that its hive is still listed.
    recheck: Duration,
}

impl SyncAdmission {
    fn motherbee() -> Self {
        Self {
            registry: HiveRegistry::motherbee(),
            keys_dir: PathBuf::from(json_router::mesh_hmac::KEYS_DIR),
            recheck: Duration::from_secs(IDENTITY_REGISTRY_RECHECK_SECS),
        }
    }

    /// A hive's key file, as `json_router::mesh_hmac::key_path` names it under `keys_dir`. Only
    /// for a hive id `mesh_hmac::is_valid_hive_id` took.
    fn key_path(&self, hive: &str) -> PathBuf {
        self.keys_dir.join(format!("{hive}.key"))
    }

    /// Whether `hive`, the hive a connection authenticated as, is still listed: always without
    /// one (`identity.sync.auth` off).
    fn still_lists(&self, hive: Option<&str>) -> bool {
        hive.is_none_or(|hive| self.registry.lists(hive))
    }

    /// Runs `session`, a long-lived session of `hive` (a delta subscription, a publish stream),
    /// until it ends or the registry stops listing `hive`: checked before it starts (its answer
    /// may have waited on a slow peer since the request's check), then every `recheck`. Then the
    /// session is dropped, which closes its connection, and the hive's next handshake is refused.
    /// Without an authenticated hive (`identity.sync.auth` off) it runs until it ends.
    async fn while_listed(
        &self,
        hive: Option<&str>,
        what: &str,
        session: impl future::Future<Output = ()>,
    ) {
        let Some(hive) = hive else {
            session.await;
            return;
        };
        let closed = || {
            tracing::warn!(
                hive = %hive,
                session = what,
                "identity sync session closed: the hive is no longer in the registry (removed)"
            );
        };
        if !self.registry.lists(hive) {
            closed();
            return;
        }
        tokio::select! {
            () = session => {}
            () = self.registry.until_not(hive, self.recheck, HiveRegistry::lists) => closed(),
        }
    }
}

/// Server side: read HELLO, check that the registry lists the claimed hive and load its key,
/// challenge, verify the client's proof, then prove ourselves. Returns the authenticated hive_id.
/// On any failure sends AUTH_ERROR and errors out (the caller closes the conn).
async fn server_auth_handshake(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    admission: &SyncAdmission,
) -> Result<String, IdentityError> {
    use json_router::mesh_hmac::{self, MeshHmacKey};
    let hello: AuthHello = serde_json::from_str(&auth_read_line(reader).await?)
        .map_err(|e| -> IdentityError { format!("auth hello parse: {e}").into() })?;
    // Uniform wire-level rejection (no hive-existence / parse-vs-key oracle); the
    // specific reason is only logged locally via the returned Err.
    async fn reject(
        write_half: &mut tokio::net::tcp::OwnedWriteHalf,
        log: String,
    ) -> Result<String, IdentityError> {
        let _ = auth_write_line(
            write_half,
            &AuthErrorMsg {
                operation: AUTH_OP_ERROR.into(),
                message: "authentication failed".into(),
            },
        )
        .await;
        Err(log.into())
    }
    if hello.operation != AUTH_OP_HELLO {
        return reject(write_half, "auth: expected hello".into()).await;
    }
    let hive = hello.hive.trim().to_string();
    // Validate the attacker-controlled claimed hive_id BEFORE it touches the
    // filesystem path (guards against `/abs` or `..` traversal in key_path).
    if !mesh_hmac::is_valid_hive_id(&hive) {
        return reject(write_half, format!("auth: invalid hive id '{hive}'")).await;
    }
    // The registry before the key (FINDINGS A-277): a removed hive whose key survived is refused
    // like a hive that never had one, with the same answer.
    if !admission.registry.lists(&hive) {
        return reject(
            write_half,
            format!("auth: hive '{hive}' is not in the hive registry (removed or never joined)"),
        )
        .await;
    }
    let key = match MeshHmacKey::load_from_file(&admission.key_path(&hive)) {
        Ok(k) => k,
        Err(err) => {
            return reject(write_half, format!("auth: no key for hive '{hive}': {err}")).await;
        }
    };
    let server_nonce = mesh_hmac::random_nonce();
    auth_write_line(
        write_half,
        &AuthChallenge {
            operation: AUTH_OP_CHALLENGE.into(),
            nonce: server_nonce.clone(),
        },
    )
    .await?;
    let resp: AuthMac = serde_json::from_str(&auth_read_line(reader).await?)
        .map_err(|e| -> IdentityError { format!("auth response parse: {e}").into() })?;
    if resp.operation != AUTH_OP_RESPONSE {
        return reject(write_half, "auth: expected response".into()).await;
    }
    if mesh_hmac::verify_proof(
        &key,
        mesh_hmac::CLIENT_CONTEXT,
        &server_nonce,
        &hive,
        &resp.mac,
    )
    .is_err()
    {
        return reject(
            write_half,
            format!("auth: HMAC verification failed for hive '{hive}'"),
        )
        .await;
    }
    let server_proof = mesh_hmac::prove(&key, mesh_hmac::SERVER_CONTEXT, &hello.nonce, &hive);
    auth_write_line(
        write_half,
        &AuthMac {
            operation: AUTH_OP_OK.into(),
            mac: server_proof,
        },
    )
    .await?;
    Ok(hive)
}

/// Client side: identify as `self_hive`, answer the primary's challenge, and
/// verify the primary proves it holds the same key (mutual auth).
async fn client_auth_handshake(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    key: &json_router::mesh_hmac::MeshHmacKey,
    self_hive: &str,
) -> Result<(), IdentityError> {
    use json_router::mesh_hmac;
    let client_nonce = mesh_hmac::random_nonce();
    auth_write_line(
        write_half,
        &AuthHello {
            operation: AUTH_OP_HELLO.into(),
            hive: self_hive.to_string(),
            nonce: client_nonce.clone(),
        },
    )
    .await?;
    let challenge: AuthChallenge =
        serde_json::from_str(&auth_read_line(reader).await?).map_err(|e| -> IdentityError {
            format!("auth challenge parse (rejected?): {e}").into()
        })?;
    if challenge.operation != AUTH_OP_CHALLENGE {
        return Err("auth: primary did not challenge (rejected?)".into());
    }
    let response = mesh_hmac::prove(key, mesh_hmac::CLIENT_CONTEXT, &challenge.nonce, self_hive);
    auth_write_line(
        write_half,
        &AuthMac {
            operation: AUTH_OP_RESPONSE.into(),
            mac: response,
        },
    )
    .await?;
    let ok: AuthMac = serde_json::from_str(&auth_read_line(reader).await?)
        .map_err(|e| -> IdentityError { format!("auth ok parse (rejected?): {e}").into() })?;
    if ok.operation != AUTH_OP_OK {
        return Err("auth: primary rejected the handshake".into());
    }
    mesh_hmac::verify_proof(
        key,
        mesh_hmac::SERVER_CONTEXT,
        &client_nonce,
        self_hive,
        &ok.mac,
    )
    .map_err(|_| -> IdentityError {
        "auth: primary HMAC verification failed (wrong key?)".into()
    })?;
    Ok(())
}

/// Replica connect helper: TCP-connect to the primary and run the client auth
/// handshake when `auth_key` is set. Returns the framed (reader, writer) ready
/// for the sync protocol.
async fn connect_and_auth(
    upstream: &str,
    auth_key: Option<&json_router::mesh_hmac::MeshHmacKey>,
    self_hive: &str,
) -> Result<
    (
        BufReader<tokio::net::tcp::OwnedReadHalf>,
        tokio::net::tcp::OwnedWriteHalf,
    ),
    IdentityError,
> {
    let stream = TcpStream::connect(upstream).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    if let Some(key) = auth_key {
        client_auth_handshake(&mut reader, &mut write_half, key, self_hive).await?;
    }
    Ok((reader, write_half))
}

async fn handle_sync_connection(
    stream: TcpStream,
    chunks_req_tx: mpsc::UnboundedSender<oneshot::Sender<Arc<Vec<IdentityFullSyncChunk>>>>,
    new_sub_tx: mpsc::UnboundedSender<mpsc::Sender<IdentityDeltaEnvelope>>,
    ingest_tx: mpsc::Sender<SystemIlksFrame>,
    auth_required: bool,
    admission: SyncAdmission,
) -> Result<(), IdentityError> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    // Per-hive HMAC handshake before any protocol message (when required), of a hive the registry
    // lists (FINDINGS A-277).
    let authed_hive: Option<String> = if auth_required {
        Some(server_auth_handshake(&mut reader, &mut write_half, &admission).await?)
    } else {
        None
    };
    // Timed read (via auth_read_line) plus this whole function now running in a
    // per-connection task (F-02) so a peer that stalls cannot pin the main loop.
    let request_line = auth_read_line(&mut reader).await?;
    let request: IdentitySyncRequest = serde_json::from_str(&request_line)?;
    // A hive removed between its handshake and its request is served nothing (FINDINGS A-277): no
    // snapshot is built for it, no subscriber registered, no publish stream opened. The connection
    // closes unanswered, as a refused handshake's would, and its next handshake is refused.
    if !admission.still_lists(authed_hive.as_deref()) {
        let what = match request.operation.as_str() {
            SYNC_OP_FULL_SYNC_REQUEST => "full sync",
            SYNC_OP_DELTA_SUBSCRIBE => "delta subscription",
            SYNC_OP_PUBLISH => "publish",
            _ => "request",
        };
        return Err(format!(
            "auth: hive '{}' is no longer in the hive registry (removed after its handshake): its \
             {what} is refused",
            authed_hive.as_deref().unwrap_or_default()
        )
        .into());
    }
    match request.operation.as_str() {
        SYNC_OP_FULL_SYNC_REQUEST => {
            // Build the snapshot on-demand via the main loop (G-9: only for an
            // authenticated FULL_SYNC, never eagerly per connection). The
            // (potentially slow) streaming below runs in this spawned task, off
            // the main loop (F-02), with per-write deadlines.
            let (reply_tx, reply_rx) = oneshot::channel();
            chunks_req_tx.send(reply_tx).map_err(|_| -> IdentityError {
                "identity main loop unavailable for full sync".into()
            })?;
            let chunks = reply_rx
                .await
                .map_err(|_| -> IdentityError { "full sync snapshot request dropped".into() })?;
            for chunk in chunks.iter() {
                let encoded = serde_json::to_string(chunk)?;
                write_timed(&mut write_half, encoded.as_bytes()).await?;
                write_timed(&mut write_half, b"\n").await?;
            }
            flush_timed(&mut write_half).await?;
            Ok(())
        }
        SYNC_OP_DELTA_SUBSCRIBE => {
            // Bounded (G-5): a slow subscriber whose queue fills is dropped by
            // broadcast_deltas (it recovers via full-sync on reconnect) instead
            // of buffering deltas without bound and exhausting primary memory.
            let (tx, rx) = mpsc::channel::<IdentityDeltaEnvelope>(IDENTITY_SUBSCRIBER_CHANNEL_CAP);
            // Queue the registration (on the main loop, the only place that touches the
            // subscriber list) BEFORE answering: the replica asks for its snapshot only after the
            // answer, and the main loop registers queued subscribers before it builds a snapshot,
            // so no delta falls between the two. Deltas queued before the task below starts wait
            // in the channel and go out after the answer.
            new_sub_tx.send(tx).map_err(|_| -> IdentityError {
                "identity main loop unavailable for delta subscribe".into()
            })?;
            let ack = json!({
                "status": "ok",
                "operation": SYNC_OP_DELTA_SUBSCRIBED
            });
            write_timed(&mut write_half, serde_json::to_string(&ack)?.as_bytes()).await?;
            write_timed(&mut write_half, b"\n").await?;
            flush_timed(&mut write_half).await?;
            // It ends when its hive leaves the registry (FINDINGS A-277); its channel closes with
            // it, and the main loop drops the subscriber at its next broadcast.
            tokio::spawn(async move {
                let serve = serve_delta_subscriber(
                    reader,
                    write_half,
                    rx,
                    Duration::from_secs(IDENTITY_SYNC_HEARTBEAT_SECS),
                );
                admission
                    .while_listed(authed_hive.as_deref(), "delta subscription", serve)
                    .await;
            });
            Ok(())
        }
        SYNC_OP_PUBLISH => {
            // A replica publishes its hive's system ILKs (FINDINGS A-385). Require the hive_id,
            // the hive whose system ILKs alone its frames may carry.
            let Some(publisher_hive) = request
                .hive_id
                .as_deref()
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .map(str::to_string)
            else {
                let payload = IdentitySyncError {
                    status: "error".to_string(),
                    error_code: "INVALID_REQUEST".to_string(),
                    message: format!("{SYNC_OP_PUBLISH} requires hive_id"),
                };
                write_half
                    .write_all(serde_json::to_string(&payload)?.as_bytes())
                    .await?;
                write_half.write_all(b"\n").await?;
                write_half.flush().await?;
                return Ok(());
            };
            // Bind the HMAC-authenticated identity to the published-as hive_id:
            // a peer must not authenticate as one hive and publish another's system ILKs.
            if let Some(ref authed) = authed_hive {
                if authed != &publisher_hive {
                    let payload = IdentitySyncError {
                        status: "error".to_string(),
                        error_code: "AUTH_MISMATCH".to_string(),
                        message: format!(
                            "authenticated hive '{authed}' may not publish as '{publisher_hive}'"
                        ),
                    };
                    write_half
                        .write_all(serde_json::to_string(&payload)?.as_bytes())
                        .await?;
                    write_half.write_all(b"\n").await?;
                    write_half.flush().await?;
                    return Ok(());
                }
            }
            let ack = json!({ "status": "ok", "operation": SYNC_OP_PUBLISH_OK });
            write_half
                .write_all(serde_json::to_string(&ack)?.as_bytes())
                .await?;
            write_half.write_all(b"\n").await?;
            write_half.flush().await?;
            // Read the publish stream until the replica disconnects, or until its hive leaves the
            // registry (FINDINGS A-277); the main loop takes what it may of each frame
            // (`replica_system_ilks_to_take`).
            tokio::spawn(async move {
                let read = async {
                    if let Err(err) = run_publish_reader(
                        &mut reader,
                        &mut write_half,
                        publisher_hive.clone(),
                        ingest_tx,
                    )
                    .await
                    {
                        tracing::warn!(hive = %publisher_hive, error = %err, "identity publish reader ended");
                    }
                };
                admission
                    .while_listed(authed_hive.as_deref(), "publish", read)
                    .await;
            });
            Ok(())
        }
        _ => {
            let payload = IdentitySyncError {
                status: "error".to_string(),
                error_code: "INVALID_REQUEST".to_string(),
                message: format!("unsupported sync operation '{}'", request.operation),
            };
            let encoded = serde_json::to_string(&payload)?;
            write_half.write_all(encoded.as_bytes()).await?;
            write_half.write_all(b"\n").await?;
            write_half.flush().await?;
            Ok(())
        }
    }
}

/// Primary side of one delta subscription: write each delta and wait for the
/// replica's ack (retried), and write a heartbeat whenever no frame went out for
/// `heartbeat_every`. Returns, closing the stream, on a write error, when the acks
/// run out, or when the main loop drops the subscriber; the replica then
/// resubscribes from a full snapshot.
async fn serve_delta_subscriber(
    mut reader: BufReader<tokio::net::tcp::OwnedReadHalf>,
    mut write_half: tokio::net::tcp::OwnedWriteHalf,
    mut rx: mpsc::Receiver<IdentityDeltaEnvelope>,
    heartbeat_every: Duration,
) {
    let heartbeat = json!({ "operation": SYNC_OP_HEARTBEAT }).to_string();
    loop {
        let envelope = match time::timeout(heartbeat_every, rx.recv()).await {
            Ok(Some(envelope)) => envelope,
            Ok(None) => return,
            Err(_) => {
                // A quiet stream: the replica only needs to hear the primary
                // (P7-1). Heartbeats carry no seq and get no ack.
                if write_timed(&mut write_half, heartbeat.as_bytes())
                    .await
                    .is_err()
                    || write_timed(&mut write_half, b"\n").await.is_err()
                    || flush_timed(&mut write_half).await.is_err()
                {
                    return;
                }
                continue;
            }
        };
        let encoded = match serde_json::to_string(&envelope) {
            Ok(encoded) => encoded,
            Err(err) => {
                tracing::warn!(error = %err, seq = envelope.seq, "failed to encode identity delta frame");
                continue;
            }
        };
        let mut acked = false;
        for attempt in 1..=IDENTITY_DELTA_MAX_RETRIES {
            if write_timed(&mut write_half, encoded.as_bytes())
                .await
                .is_err()
            {
                return;
            }
            if write_timed(&mut write_half, b"\n").await.is_err() {
                return;
            }
            if flush_timed(&mut write_half).await.is_err() {
                return;
            }
            match wait_for_delta_ack(&mut reader, envelope.seq).await {
                Ok(()) => {
                    acked = true;
                    break;
                }
                Err(err) => {
                    tracing::warn!(
                        seq = envelope.seq,
                        attempt,
                        max_retries = IDENTITY_DELTA_MAX_RETRIES,
                        error = %err,
                        "identity delta ack not received; retrying"
                    );
                }
            }
        }
        if !acked {
            tracing::warn!(
                seq = envelope.seq,
                max_retries = IDENTITY_DELTA_MAX_RETRIES,
                "identity delta ack retries exhausted; closing subscriber stream"
            );
            return;
        }
    }
}

async fn fetch_full_sync_from_primary(
    upstream: &str,
    auth_key: Option<&json_router::mesh_hmac::MeshHmacKey>,
    self_hive: &str,
) -> Result<IdentityStore, IdentityError> {
    let (mut reader, mut write_half) = connect_and_auth(upstream, auth_key, self_hive).await?;
    let request = IdentitySyncRequest {
        operation: SYNC_OP_FULL_SYNC_REQUEST.to_string(),
        hive_id: None,
    };
    let encoded = serde_json::to_string(&request)?;
    write_half.write_all(encoded.as_bytes()).await?;
    write_half.write_all(b"\n").await?;
    write_half.flush().await?;

    let mut line = String::new();
    let mut expected_chunks: Option<usize> = None;
    let mut received: Vec<Option<IdentityFullSyncChunk>> = Vec::new();

    loop {
        line.clear();
        let n = read_sync_line(
            &mut reader,
            &mut line,
            MAX_SYNC_LINE_BYTES,
            Some(Duration::from_secs(IDENTITY_SYNC_READ_IDLE_SECS)),
        )
        .await?;
        if n == 0 {
            break;
        }
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }

        if let Ok(err_payload) = serde_json::from_str::<IdentitySyncError>(raw) {
            if err_payload.status == "error" {
                return Err(format!(
                    "full sync rejected: {} ({})",
                    err_payload.error_code, err_payload.message
                )
                .into());
            }
        }

        let chunk: IdentityFullSyncChunk = serde_json::from_str(raw)?;
        if chunk.operation != SYNC_OP_FULL_SYNC {
            return Err(format!("unexpected sync operation '{}'", chunk.operation).into());
        }

        let total = chunk.total_chunks as usize;
        let idx = chunk.chunk as usize;
        if total == 0 || idx == 0 || idx > total {
            return Err("invalid chunk numbering in full sync payload".into());
        }
        // G-7: bound the advertised chunk count BEFORE allocating the reassembly
        // buffer, so a crafted/corrupted total_chunks cannot drive a huge alloc
        // that aborts the process.
        if total > MAX_FULL_SYNC_CHUNKS {
            return Err(format!(
                "full sync total_chunks {total} exceeds max {MAX_FULL_SYNC_CHUNKS}"
            )
            .into());
        }

        if let Some(expected) = expected_chunks {
            if expected != total {
                return Err("inconsistent total_chunks in full sync payload".into());
            }
        } else {
            expected_chunks = Some(total);
            received.resize(total, None);
        }

        if let Some(slot) = received.get_mut(idx - 1) {
            *slot = Some(chunk);
        } else {
            return Err("chunk index out of range".into());
        }

        if received.iter().all(|entry| entry.is_some()) {
            break;
        }
    }

    if received.is_empty() || received.iter().any(|entry| entry.is_none()) {
        return Err("incomplete full sync stream".into());
    }

    let chunks: Vec<IdentityFullSyncChunk> = received.into_iter().flatten().collect();
    IdentityStore::from_full_sync_chunks(&chunks)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err).into())
}

fn slice_chunk<T: Clone>(items: &[T], chunk_index: usize, chunk_size: usize) -> Vec<T> {
    let start = chunk_index.saturating_mul(chunk_size);
    if start >= items.len() {
        return Vec::new();
    }
    let end = (start + chunk_size).min(items.len());
    items[start..end].to_vec()
}

fn delta_envelope(delta: IdentityDelta) -> IdentityDeltaEnvelope {
    IdentityDeltaEnvelope {
        version: IDENTITY_SYNC_VERSION,
        operation: SYNC_OP_DELTA.to_string(),
        seq: 0,
        delta,
    }
}

fn assign_delta_seqs(deltas: &mut [IdentityDeltaEnvelope], next_seq: &mut u64) {
    for delta in deltas.iter_mut() {
        delta.seq = *next_seq;
        *next_seq = next_seq.saturating_add(1);
    }
}

/// Registers a delta subscriber, first dropping those whose stream ended (their task exits on a
/// write error or a closed channel), so the cap counts live subscribers only.
fn register_delta_subscriber(
    subscribers: &mut Vec<mpsc::Sender<IdentityDeltaEnvelope>>,
    subscriber: mpsc::Sender<IdentityDeltaEnvelope>,
) {
    subscribers.retain(|tx| !tx.is_closed());
    if subscriber.is_closed() {
        // Its handler failed after queueing it (the answer never went out).
        return;
    }
    if subscribers.len() >= MAX_DELTA_SUBSCRIBERS {
        // Cap fan-out (G-5): drop the sender (its task exits when the channel closes). The peer
        // retries later.
        tracing::warn!(
            cap = MAX_DELTA_SUBSCRIBERS,
            "identity delta subscriber cap reached; rejecting new subscriber"
        );
    } else {
        tracing::info!("identity delta subscriber registered");
        subscribers.push(subscriber);
    }
}

fn broadcast_deltas(
    subscribers: &mut Vec<mpsc::Sender<IdentityDeltaEnvelope>>,
    deltas: &[IdentityDeltaEnvelope],
) {
    if deltas.is_empty() {
        return;
    }
    subscribers.retain(|tx| {
        for delta in deltas {
            // Non-blocking (G-5): a subscriber whose bounded queue is full (slow
            // or stuck) is DROPPED rather than blocking the main loop or letting
            // memory grow without bound. It recovers via full-sync on reconnect.
            if tx.try_send(delta.clone()).is_err() {
                return false;
            }
        }
        true
    });
}

/// What a replica's delta-subscription task hands the main loop, IN ORDER on one channel: a
/// full snapshot at the start of every subscription, then that subscription's deltas.
enum ReplicaSyncEvent {
    Snapshot(Box<IdentityStore>),
    Delta(IdentityDeltaEnvelope),
}

async fn run_delta_subscription_loop(
    upstream: String,
    sink: mpsc::UnboundedSender<ReplicaSyncEvent>,
    auth_key: Option<json_router::mesh_hmac::MeshHmacKey>,
    self_hive: String,
) {
    loop {
        match stream_deltas_from_primary(&upstream, &sink, auth_key.as_ref(), &self_hive).await {
            Ok(()) => {
                tracing::warn!(upstream = %upstream, "identity delta stream closed; reconnecting")
            }
            Err(err) => {
                tracing::warn!(upstream = %upstream, error = %err, "identity delta stream failed; reconnecting")
            }
        }
        time::sleep(Duration::from_secs(1)).await;
    }
}

async fn stream_deltas_from_primary(
    upstream: &str,
    sink: &mpsc::UnboundedSender<ReplicaSyncEvent>,
    auth_key: Option<&json_router::mesh_hmac::MeshHmacKey>,
    self_hive: &str,
) -> Result<(), IdentityError> {
    let (mut reader, mut write_half) = connect_and_auth(upstream, auth_key, self_hive).await?;
    let request = IdentitySyncRequest {
        operation: SYNC_OP_DELTA_SUBSCRIBE.to_string(),
        hive_id: None,
    };
    let encoded = serde_json::to_string(&request)?;
    write_half.write_all(encoded.as_bytes()).await?;
    write_half.write_all(b"\n").await?;
    write_half.flush().await?;

    let mut line = String::new();
    read_sync_line(
        &mut reader,
        &mut line,
        MAX_SYNC_LINE_BYTES,
        Some(Duration::from_secs(IDENTITY_SYNC_READ_IDLE_SECS)),
    )
    .await?;
    let ack: serde_json::Value = serde_json::from_str(line.trim())
        .map_err(|err| format!("delta subscribe: unreadable reply: {err}"))?;
    if ack.get("operation").and_then(|v| v.as_str()) != Some(SYNC_OP_DELTA_SUBSCRIBED) {
        return Err(format!("delta subscribe rejected: {}", line.trim()).into());
    }

    // Subscribed: every change from now on arrives on this stream. The primary keeps no backlog,
    // so whatever happened while we were NOT subscribed (a dropped stream, a boot while the
    // primary was down) is only recoverable from a full snapshot — take one now, before the
    // stream's deltas. Replaying a delta the snapshot already contains is harmless: deltas carry
    // whole records and arrive in order, so the store still ends at the primary's state.
    let snapshot = fetch_full_sync_from_primary(upstream, auth_key, self_hive).await?;
    if sink
        .send(ReplicaSyncEvent::Snapshot(Box::new(snapshot)))
        .is_err()
    {
        return Err("delta sink dropped".into());
    }

    read_delta_stream(
        &mut reader,
        &mut write_half,
        sink,
        Duration::from_secs(IDENTITY_SYNC_READ_IDLE_SECS),
    )
    .await
}

/// Replica side of a delta subscription, after its snapshot: hand each delta to
/// the main loop in order and ack it. Returns Ok when the primary closes the
/// stream, and Err on a rejection, a sequence gap, or `idle` without any frame;
/// either way the caller resubscribes from a full snapshot.
async fn read_delta_stream(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    sink: &mpsc::UnboundedSender<ReplicaSyncEvent>,
    idle: Duration,
) -> Result<(), IdentityError> {
    let mut line = String::new();
    let mut last_seq: Option<u64> = None;
    loop {
        line.clear();
        // Size-capped (G-4), with an idle deadline: the primary writes at least
        // a heartbeat every IDENTITY_SYNC_HEARTBEAT_SECS, so silence means the
        // link is gone even when no FIN or RST ever arrives (P7-1). A heartbeat
        // matches neither frame below; reading it only renews the deadline.
        let n = match time::timeout(
            idle,
            read_capped_line(reader, &mut line, MAX_SYNC_LINE_BYTES),
        )
        .await
        {
            Ok(read) => read?,
            Err(_) => {
                return Err(format!(
                    "no frame from the primary for {idle:?} (heartbeats stopped); \
                     resubscribing from a full snapshot"
                )
                .into())
            }
        };
        if n == 0 {
            return Ok(());
        }
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }

        if let Ok(err_payload) = serde_json::from_str::<IdentitySyncError>(raw) {
            if err_payload.status == "error" {
                return Err(format!(
                    "delta subscribe rejected: {} ({})",
                    err_payload.error_code, err_payload.message
                )
                .into());
            }
        }

        if let Ok(envelope) = serde_json::from_str::<IdentityDeltaEnvelope>(raw) {
            if envelope.operation == SYNC_OP_DELTA {
                if envelope.seq == 0 {
                    return Err("delta stream payload with seq=0 is invalid".into());
                }
                if let Some(last) = last_seq {
                    if envelope.seq == last {
                        send_delta_ack(write_half, envelope.seq).await?;
                        continue;
                    }
                    if envelope.seq != last.saturating_add(1) {
                        // F-05: a sequence gap means we missed one or more deltas — possibly
                        // a revocation/demotion, which vault trusts (lost => privilege
                        // RETENTION on this replica). Drop the stream: the next subscription
                        // starts from a full snapshot, so the gap is never adopted as a
                        // baseline.
                        return Err(format!(
                            "identity delta stream sequence gap (prev={last}, current={}); \
                             resubscribing from a full snapshot",
                            envelope.seq
                        )
                        .into());
                    }
                }
                if sink
                    .send(ReplicaSyncEvent::Delta(envelope.clone()))
                    .is_err()
                {
                    return Err("delta sink dropped".into());
                }
                last_seq = Some(envelope.seq);
                send_delta_ack(write_half, envelope.seq).await?;
            }
        }
    }
}

async fn wait_for_delta_ack(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    expected_seq: u64,
) -> Result<(), IdentityError> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = read_sync_line(
            reader,
            &mut line,
            MAX_SYNC_LINE_BYTES,
            Some(Duration::from_millis(IDENTITY_DELTA_ACK_TIMEOUT_MS)),
        )
        .await?;
        if read == 0 {
            return Err("delta subscriber closed while waiting ack".into());
        }
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }
        let ack: IdentityDeltaAck = serde_json::from_str(raw)?;
        if ack.operation != SYNC_OP_DELTA_ACK {
            return Err(format!("unexpected delta ack operation '{}'", ack.operation).into());
        }
        if ack.seq != expected_seq {
            return Err(format!(
                "unexpected delta ack seq {} (expected {})",
                ack.seq, expected_seq
            )
            .into());
        }
        return Ok(());
    }
}

async fn send_delta_ack(
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    seq: u64,
) -> Result<(), IdentityError> {
    let ack = IdentityDeltaAck {
        operation: SYNC_OP_DELTA_ACK.to_string(),
        seq,
    };
    let encoded = serde_json::to_string(&ack)?;
    write_half.write_all(encoded.as_bytes()).await?;
    write_half.write_all(b"\n").await?;
    write_half.flush().await?;
    Ok(())
}

// ===========================================================================
// Upstream push (replica → primary, FINDINGS A-385): a replica publishes its hive's SY nodes'
// system ILKs, the only ILKs it writes, so the primary learns them, their retirements and their
// return (FINDINGS A-191). Every other ILK is written on the primary and reaches the replicas down
// the delta stream; the primary takes none from a replica, and removes nothing because of a frame.
// ===========================================================================

/// What a primary's publish reader hands its main loop: one frame of a replica's system ILKs,
/// tagged with the hive its stream was opened for (the one it authenticated as, with
/// `identity.sync.auth` on).
struct SystemIlksFrame {
    publisher_hive: String,
    ilks: Vec<IlkRecord>,
}

/// Primary: the records it takes from one frame of a replica's system ILKs, in the frame's order.
/// The main loop writes them to the database, applies them, updates the SHM and passes them on to
/// every subscriber. A replica writes no ILK but its hive's SY nodes' system ILKs, which it seeds
/// (`ensure_system_ilks_from_hive`): every write answers NOT_PRIMARY there, so anything else it
/// holds is the primary's, and its echo could only be as new or older. An older one did harm
/// (FINDINGS A-385): it removed a node's ILK registered after it was taken, brought back one the
/// primary purged, and undid the primary's writes. So the primary takes no node's ILK from a
/// replica, and removes nothing because of a frame. The frame is dropped whole when:
/// - it claims the primary's own hive: the primary seeds its own system ILKs;
/// - its hive is no longer in the motherbee's registry (`HiveRegistry::lists`, the authority on
///   which hives exist, A-48; FINDINGS A-191): a hive SY.admin removed. Its SY.identity can outlive
///   the removal: for the moment before the hive's cleanup stops it, or, when the cleanup did not
///   reach it, until its publish stream ends (at once when the removal deleted its key, since the
///   orchestrator then restarts SY.identity, and within one registry recheck when it could not),
///   after which its handshakes are refused (`SyncAdmission`, FINDINGS A-277); with
///   `identity.sync.auth` off, for good. It seeds its hive's system ILKs again after each of the
///   primary's deltas (`apply_primary_delta`), so its next frame would take ILK_RETIRE_HIVE's
///   marks off them. The orchestrator deletes the hive's directory before it answers the removal,
///   and SY.admin retires the ILKs only after that answer, or of a hive the registry no longer
///   lists; a hive joined again is listed from the moment its join is accepted, before its
///   SY.identity starts;
/// - any record in it is not one of its hive's SY nodes' system ILKs exactly as the seed writes it
///   (`is_seed_record`): a node's ILK, another hive's, one that names the seed's source without
///   being the seed's (FINDINGS A-386), or the seed's in any other shape or with another mark.
///
/// Of a frame it keeps, the primary takes each record that differs from the one it holds, but:
/// - one whose id the primary holds as anything but a system ILK of that hive
///   (`is_system_ilk_of_hive`), which stays as it is;
/// - a retired one the primary does not hold (FINDINGS A-191): the operator purged it while the
///   replica was cut off, and the replica's next full sync drops it.
///
/// So a hive's first frame brings its system ILKs, a release that runs a node there no more has
/// its ILK retired, and a release that runs it again, or the hive joined again under its name,
/// takes the mark off.
fn replica_system_ilks_to_take(
    store: &IdentityStore,
    frame: SystemIlksFrame,
    own_hive: &str,
    registry: &HiveRegistry,
) -> Vec<IlkRecord> {
    let SystemIlksFrame {
        publisher_hive,
        ilks,
    } = frame;
    if publisher_hive == own_hive {
        tracing::warn!(hive = %publisher_hive, "rejected identity publish impersonating the primary hive");
        return Vec::new();
    }
    if !registry.lists(&publisher_hive) {
        // Debug-formatted: without the per-hive handshake (identity.sync.auth disabled) the name
        // is the publisher's own word, unchecked.
        tracing::warn!(
            hive = ?publisher_hive,
            "dropped an identity publish of a hive the registry no longer lists (removed)"
        );
        return Vec::new();
    }
    if let Some(stray) = ilks
        .iter()
        .find(|ilk| !is_seed_record(ilk, &publisher_hive))
    {
        // Debug-formatted: the id is the publisher's word.
        tracing::warn!(
            hive = %publisher_hive,
            ilk_id = ?stray.ilk_id,
            records = ilks.len(),
            "refused a replica's system-ILK frame whole: it holds a record that is not one of its hive's SY nodes' system ILKs as the seed writes them"
        );
        return Vec::new();
    }
    ilks.into_iter()
        .filter(|ilk| match store.ilks.get(&ilk.ilk_id) {
            Some(held) if held == ilk => false,
            Some(held) if !is_system_ilk_of_hive(held, &publisher_hive) => {
                tracing::warn!(
                    hive = %publisher_hive,
                    ilk_id = %ilk.ilk_id,
                    "replica system ILK ignored: the primary holds its id as another ILK"
                );
                false
            }
            None if ilk.deleted_at_ms.is_some() => {
                tracing::warn!(
                    hive = %publisher_hive,
                    ilk_id = %ilk.ilk_id,
                    "replica system ILK ignored: retired, and the primary holds it no more (purged while the replica was cut off)"
                );
                false
            }
            _ => true,
        })
        .collect()
}

/// Replica side: keep a publish stream to the primary open, opening it again a second after it
/// ends. Owns the receiver, so a set handed over while the stream was down goes out on the next.
async fn run_publish_loop(
    upstream: String,
    hive_id: String,
    mut rx: watch::Receiver<Vec<IlkRecord>>,
    auth_key: Option<json_router::mesh_hmac::MeshHmacKey>,
) {
    loop {
        match publish_to_primary(&upstream, &hive_id, &mut rx, auth_key.as_ref()).await {
            Ok(()) => {
                tracing::warn!(upstream = %upstream, "identity publish channel closed; reconnecting")
            }
            Err(err) => {
                tracing::warn!(upstream = %upstream, error = %err, "identity publish channel failed; reconnecting")
            }
        }
        time::sleep(Duration::from_secs(1)).await;
    }
}

/// One publish stream's life: it opens it (`SYNC_OP_PUBLISH {hive_id}`), then sends each set of
/// this hive's system ILKs the main loop hands over as one frame (`SYNC_OP_PUBLISH_SYSTEM_ILKS`)
/// and waits for the primary's ack, tried again on a timeout. A set the stream drops is not sent
/// again: the next one, `IDENTITY_PUBLISH_SYSTEM_ILKS_SECS` later, replaces it.
async fn publish_to_primary(
    upstream: &str,
    hive_id: &str,
    rx: &mut watch::Receiver<Vec<IlkRecord>>,
    auth_key: Option<&json_router::mesh_hmac::MeshHmacKey>,
) -> Result<(), IdentityError> {
    let (mut reader, mut write_half) = connect_and_auth(upstream, auth_key, hive_id).await?;
    let request = IdentitySyncRequest {
        operation: SYNC_OP_PUBLISH.to_string(),
        hive_id: Some(hive_id.to_string()),
    };
    write_half
        .write_all(serde_json::to_string(&request)?.as_bytes())
        .await?;
    write_half.write_all(b"\n").await?;
    write_half.flush().await?;

    // Handshake ack (the primary confirms it accepted the publish channel).
    let mut line = String::new();
    let n = read_sync_line(
        &mut reader,
        &mut line,
        MAX_SYNC_LINE_BYTES,
        Some(Duration::from_secs(AUTH_HANDSHAKE_READ_TIMEOUT_SECS)),
    )
    .await?;
    if n == 0 {
        return Err("publish handshake connection closed".into());
    }
    if let Ok(err_payload) = serde_json::from_str::<IdentitySyncError>(line.trim()) {
        if err_payload.status == "error" {
            return Err(format!(
                "publish rejected: {} ({})",
                err_payload.error_code, err_payload.message
            )
            .into());
        }
    }

    let mut next_seq: u64 = 1;
    while rx.changed().await.is_ok() {
        let ilks = rx.borrow_and_update().clone();
        let seq = next_seq;
        next_seq = next_seq.saturating_add(1);
        let encoded = serde_json::to_string(&IdentityPublishSystemIlks {
            operation: SYNC_OP_PUBLISH_SYSTEM_ILKS.to_string(),
            seq,
            ilks,
        })?;
        // Retry write+ack on ack timeout: the primary dedups by seq, so a
        // re-sent frame is idempotent. A write error (dead link) propagates
        // immediately to trigger a reconnect.
        let mut acked = false;
        for attempt in 1..=IDENTITY_DELTA_MAX_RETRIES {
            write_half.write_all(encoded.as_bytes()).await?;
            write_half.write_all(b"\n").await?;
            write_half.flush().await?;
            match wait_for_delta_ack(&mut reader, seq).await {
                Ok(()) => {
                    acked = true;
                    break;
                }
                Err(err) => {
                    tracing::warn!(seq, attempt, error = %err, "identity publish ack not received; retrying");
                }
            }
        }
        if !acked {
            return Err("identity publish ack retries exhausted".into());
        }
    }
    Ok(())
}

/// Primary side: read a replica's publish stream (after its `SYNC_OP_PUBLISH` request), handing
/// each frame of system ILKs to the main loop via `ingest_tx` and acking it. Runs until the replica
/// disconnects, and ends the stream at any other frame, before anything of it reaches the main
/// loop: a replica of 0.1.170's snapshot of every ILK of its hive and its deltas included (FINDINGS
/// A-385).
async fn run_publish_reader(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    publisher_hive: String,
    ingest_tx: mpsc::Sender<SystemIlksFrame>,
) -> Result<(), IdentityError> {
    let mut line = String::new();
    let mut last_seq: Option<u64> = None;
    loop {
        line.clear();
        // Size-capped (G-4) but NO idle timeout: a replica's publish stream carries
        // a frame every IDENTITY_PUBLISH_SYSTEM_ILKS_SECS and is quiet in between;
        // a timeout would churn reconnects. The cap stops the OOM vector.
        let n = read_sync_line(reader, &mut line, MAX_SYNC_LINE_BYTES, None).await?;
        if n == 0 {
            return Ok(());
        }
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(raw)?;
        let operation = value
            .get("operation")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let seq = value.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
        if seq == 0 {
            return Err("publish frame with seq=0 is invalid".into());
        }
        // Duplicate (retry) — ack and skip re-ingesting.
        if last_seq == Some(seq) {
            send_delta_ack(write_half, seq).await?;
            continue;
        }
        if let Some(last) = last_seq {
            if seq != last.saturating_add(1) {
                return Err(format!(
                    "publish sequence gap/out-of-order: prev={last} current={seq}"
                )
                .into());
            }
        }
        if operation != SYNC_OP_PUBLISH_SYSTEM_ILKS {
            return Err(format!(
                "unsupported publish frame operation {operation:?}: a replica publishes only its \
                 hive's system ILKs ({SYNC_OP_PUBLISH_SYSTEM_ILKS})"
            )
            .into());
        }
        let published: IdentityPublishSystemIlks = serde_json::from_value(value)?;
        let frame = SystemIlksFrame {
            publisher_hive: publisher_hive.clone(),
            ilks: published.ilks,
        };
        // Bounded send: a full queue backpressures here (we stop reading + the
        // replica's writes block) instead of growing primary memory. We ACK only
        // after the frame is queued, so the replica won't advance past an
        // unconsumed frame.
        if ingest_tx.send(frame).await.is_err() {
            return Err("identity ingest sink dropped".into());
        }
        last_seq = Some(seq);
        send_delta_ack(write_half, seq).await?;
    }
}

fn load_hive(config_dir: &Path) -> Result<HiveFile, IdentityError> {
    let raw = fs::read_to_string(config_dir.join("hive.yaml"))?;
    Ok(serde_yaml::from_str(&raw)?)
}

/// The `identification.source` of the system ILKs `ensure_system_ilks_from_hive` seeds. The name is
/// the one those records were first written with, when the list came from hive.yaml's
/// `system_nodes`; it names the seeded ILKs, and the list now comes from the release
/// (`release_settings`).
const SYSTEM_ILK_SOURCE: &str = "hive.system_nodes";

/// An ILK is well-known and seeded by `ensure_system_ilks_from_hive` when
/// `identification.source == SYSTEM_ILK_SOURCE`. These ILKs are the
/// deterministic SY identities and must not be removable through admin paths:
/// their deletion would silently break vault authorization and node bootstrap
/// the next time the SY node restarts.
fn is_well_known_system_ilk(ilk: &IlkRecord) -> bool {
    ilk.identification
        .get("source")
        .and_then(Value::as_str)
        .map(|value| value == SYSTEM_ILK_SOURCE)
        .unwrap_or(false)
}

/// A system ILK: a well-known one, or any of type `system`. The admin paths never mark one
/// (SYSTEM_ILK_PROTECTED); only the retire paths do (FINDINGS A-191).
fn is_system_ilk(ilk: &IlkRecord) -> bool {
    is_well_known_system_ilk(ilk) || ilk.ilk_type.trim() == "system"
}

/// A well-known system ILK marked retired (FINDINGS A-191): by a release that runs its node no
/// more on its hive, or by its hive's removal, its reason starting with `RETIRED_REASON_PREFIX`.
/// The only system ILK the operator may purge, and the only one a replica drops on the primary's
/// `IlkDelete`.
fn is_retired_system_ilk(ilk: &IlkRecord) -> bool {
    is_well_known_system_ilk(ilk)
        && ilk.deleted_at_ms.is_some()
        && ilk
            .deleted_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(RETIRED_REASON_PREFIX))
}

/// A well-known system ILK of `hive_id` (FINDINGS A-191): its `identification.hive_id` is that
/// hive, and so is the hive its node name carries (`ilk_owning_hive`).
fn is_system_ilk_of_hive(ilk: &IlkRecord, hive_id: &str) -> bool {
    is_well_known_system_ilk(ilk)
        && identification_str(&ilk.identification, "hive_id") == Some(hive_id)
        && ilk_owning_hive(ilk).as_deref() == Some(hive_id)
}

/// The SY node a system ILK of `hive_id` stands for, when the record has the shape
/// `ensure_system_ilks_from_hive` gives it there: a well-known ILK of that hive whose node name is
/// `<system_node>@<hive_id>` and whose id is that name's deterministic one. `None` for any other
/// ILK, another hive's above all.
fn seeded_system_node<'a>(ilk: &'a IlkRecord, hive_id: &str) -> Option<&'a str> {
    if !is_system_ilk_of_hive(ilk, hive_id) {
        return None;
    }
    let node = identification_str(&ilk.identification, "system_node")?;
    let node_name = identification_str(&ilk.identification, "node_name")?;
    (node_name == format!("{node}@{hive_id}")
        && ilk.ilk_id == deterministic_system_ilk_id(node_name))
    .then_some(node)
}

/// The system ILK `ensure_system_ilks_from_hive` seeds for the SY node `base_name` on `hive_id`,
/// active: its id is its node name's deterministic one, charged to the root tenant, `complete`,
/// with no definition, channel, relation or document.
fn seeded_system_ilk(base_name: &str, hive_id: &str) -> IlkRecord {
    let node_name = ensure_l2_name(base_name, hive_id);
    IlkRecord {
        ilk_id: deterministic_system_ilk_id(&node_name),
        ilk_type: "system".to_string(),
        registration_status: "complete".to_string(),
        tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
        identification: json!({
            "node_name": node_name,
            "system_node": base_name,
            "service": name_to_service(base_name),
            "hive_id": hive_id,
            "source": SYSTEM_ILK_SOURCE
        }),
        definition: json!({}),
        channels: Vec::new(),
        deleted_at_ms: None,
        deleted_reason: None,
        is_virtual: false,
        works_for: None,
        work_role: None,
        document: None,
        document_hash: None,
    }
}

/// A system ILK's mark as the retire paths give it (FINDINGS A-191), or none: active with no
/// reason, or marked `retired: node` (a release that runs its node no more on its hive) or
/// `retired: hive` (its hive's removal).
fn is_system_ilk_mark(ilk: &IlkRecord) -> bool {
    match ilk.deleted_at_ms {
        None => ilk.deleted_reason.is_none(),
        Some(_) => matches!(
            ilk.deleted_reason.as_deref(),
            Some(RETIRED_REASON_NODE | RETIRED_REASON_HIVE)
        ),
    }
}

/// Whether `ilk` is the system ILK of one of `hive_id`'s SY nodes exactly as that hive's seed
/// writes it (`seeded_system_ilk`, `seeded_system_node`), with a system ILK's mark or none
/// (`is_system_ilk_mark`): all a replica publishes, and all the primary takes from one (FINDINGS
/// A-385). A node's ILK never passes for one, whatever its identification says (FINDINGS A-386):
/// its id would have to be an SY node name's deterministic one.
fn is_seed_record(ilk: &IlkRecord, hive_id: &str) -> bool {
    let Some(node) = seeded_system_node(ilk, hive_id) else {
        return false;
    };
    let mut seeded = seeded_system_ilk(node, hive_id);
    seeded.deleted_at_ms = ilk.deleted_at_ms;
    seeded.deleted_reason = ilk.deleted_reason.clone();
    node.starts_with("SY.") && is_system_ilk_mark(ilk) && *ilk == seeded
}

/// The SY nodes this hive's system ILKs are seeded for: the release's list for the motherbee on
/// the primary, and the worker's on a replica (SY.identity runs on those two roles only).
fn system_nodes_for_hive(hive: &HiveFile) -> Vec<String> {
    let role = if is_mother_role(hive.role.as_deref()) {
        HiveRole::Motherbee
    } else {
        HiveRole::Worker
    };
    role.settings()
        .system_nodes
        .nodes
        .iter()
        .map(|name| name.to_string())
        .collect()
}

/// The systemd service of an SY node (`release_settings::service_name`, the orchestrator's too).
fn name_to_service(node_name: &str) -> String {
    release_settings::service_name(node_name)
}

fn ensure_l2_name(name: &str, hive_id: &str) -> String {
    if name.contains('@') {
        name.to_string()
    } else {
        format!("{}@{}", name, hive_id)
    }
}

// Re-exported from the SDK so sy_vault, sy_admin, and any future consumer
// of the well-known SY ILK formula share a single source of truth. Keeping
// a local alias here so existing call sites compile unchanged.
use fluxbee_sdk::deterministic_system_ilk_id;

fn response_name(action: &str) -> &'static str {
    match action {
        MSG_ILK_PROVISION => MSG_ILK_PROVISION_RESPONSE,
        MSG_ILK_SET_TENANT => MSG_ILK_SET_TENANT_RESPONSE,
        MSG_ILK_LIST => MSG_ILK_LIST_RESPONSE,
        MSG_ILK_GET => MSG_ILK_GET_RESPONSE,
        MSG_TNT_LIST => MSG_TNT_LIST_RESPONSE,
        MSG_TNT_GET => MSG_TNT_GET_RESPONSE,
        MSG_ILK_REGISTER => MSG_ILK_REGISTER_RESPONSE,
        MSG_ILK_ADD_CHANNEL => MSG_ILK_ADD_CHANNEL_RESPONSE,
        MSG_ILK_UPDATE => MSG_ILK_UPDATE_RESPONSE,
        MSG_ILK_SET_DEFINITION => MSG_ILK_SET_DEFINITION_RESPONSE,
        MSG_ILK_DELETE => MSG_ILK_DELETE_RESPONSE,
        MSG_ICH_SET_ENABLED => MSG_ICH_SET_ENABLED_RESPONSE,
        MSG_TNT_CREATE => MSG_TNT_CREATE_RESPONSE,
        MSG_TNT_UPDATE => MSG_TNT_UPDATE_RESPONSE,
        MSG_TNT_SET_SPONSOR => MSG_TNT_SET_SPONSOR_RESPONSE,
        MSG_ILK_RESTORE => MSG_ILK_RESTORE_RESPONSE,
        MSG_ILK_PURGE => MSG_ILK_PURGE_RESPONSE,
        MSG_TNT_DELETE => MSG_TNT_DELETE_RESPONSE,
        MSG_TNT_RESTORE => MSG_TNT_RESTORE_RESPONSE,
        MSG_TNT_PURGE => MSG_TNT_PURGE_RESPONSE,
        MSG_ILK_RETIRE_HIVE => MSG_ILK_RETIRE_HIVE_RESPONSE,
        MSG_ILK_CREATE_VIRTUAL => MSG_ILK_CREATE_VIRTUAL_RESPONSE,
        MSG_ILK_SET_WORKS_FOR => MSG_ILK_SET_WORKS_FOR_RESPONSE,
        MSG_ILK_SET_DOCUMENT => MSG_ILK_SET_DOCUMENT_RESPONSE,
        MSG_LEGAL_ENTITY_SET => MSG_LEGAL_ENTITY_SET_RESPONSE,
        MSG_LEGAL_ENTITY_SET_POSITION => MSG_LEGAL_ENTITY_SET_POSITION_RESPONSE,
        MSG_LEGAL_ENTITY_REMOVE_POSITION => MSG_LEGAL_ENTITY_REMOVE_POSITION_RESPONSE,
        MSG_LEGAL_ENTITY_GET => MSG_LEGAL_ENTITY_GET_RESPONSE,
        MSG_ILK_UPDATE_PERSON => MSG_ILK_UPDATE_PERSON_RESPONSE,
        "IDENTITY_METRICS" => "IDENTITY_METRICS_RESPONSE",
        "CONFIG_GET" | "CONFIG_SET" => "CONFIG_RESPONSE",
        _ => "SYSTEM_ERROR",
    }
}

fn action_requires_primary(action: &str) -> bool {
    matches!(
        action,
        MSG_ILK_PROVISION
            | MSG_ILK_REGISTER
            | MSG_ILK_SET_TENANT
            | MSG_ILK_ADD_CHANNEL
            | MSG_ILK_UPDATE
            | MSG_ILK_SET_DEFINITION
            | MSG_ILK_DELETE
            | MSG_ICH_SET_ENABLED
            | MSG_TNT_CREATE
            | MSG_TNT_UPDATE
            | MSG_TNT_SET_SPONSOR
            | MSG_ILK_RESTORE
            | MSG_ILK_PURGE
            | MSG_TNT_DELETE
            | MSG_TNT_RESTORE
            | MSG_TNT_PURGE
            | MSG_ILK_RETIRE_HIVE
            | MSG_ILK_CREATE_VIRTUAL
            | MSG_ILK_SET_WORKS_FOR
            | MSG_ILK_SET_DOCUMENT
            | MSG_LEGAL_ENTITY_SET
            | MSG_LEGAL_ENTITY_SET_POSITION
            | MSG_LEGAL_ENTITY_REMOVE_POSITION
            | MSG_ILK_UPDATE_PERSON
    )
}

fn is_lifecycle_action(action: &str) -> bool {
    matches!(
        action,
        MSG_ILK_DELETE
            | MSG_ILK_RESTORE
            | MSG_ILK_PURGE
            | MSG_TNT_DELETE
            | MSG_TNT_RESTORE
            | MSG_TNT_PURGE
            | MSG_ILK_RETIRE_HIVE
    )
}

/// Every SY.identity answer goes out here. One the frame refuses (FINDINGS A-198) is answered all
/// the same: `REPLY_TOO_LARGE` goes in its place with the answer's outcome
/// (`mesh_reply::reply_too_large_payload`), so the caller learns why at once and a write's deltas
/// still go out.
async fn send_system_response(
    sender: &NodeSender,
    request: &Message,
    msg_name: &str,
    payload: Value,
) -> Result<(), IdentityError> {
    let reply = |payload: Value| Message {
        routing: Routing {
            src: sender.uuid().to_string(),
            src_l2_name: None,
            dst: Destination::Unicast(request.routing.src.clone()),
            ttl: 16,
            trace_id: request.routing.trace_id.clone(),
        },
        meta: Meta {
            msg_type: SYSTEM_KIND.to_string(),
            msg: Some(msg_name.to_string()),
            src_ilk: None,
            scope: None,
            target: None,
            action: None,
            priority: None,
            context: None,
            ..Meta::default()
        },
        payload,
    };
    let outcome = mesh_reply::reply_outcome(&payload);
    let rows = mesh_reply::listing_rows(&payload);
    let message = reply(payload);
    // Measured against the frame less the router's reserve (FINDINGS A-202), and the SDK's own
    // refusal taken the same way.
    let size = match mesh_reply::oversized(&message) {
        Some(size) => size,
        None => match sender.send(message).await {
            Ok(()) => return Ok(()),
            Err(fluxbee_sdk::NodeError::MessageTooLarge { size, .. }) => size,
            Err(err) => return Err(err.into()),
        },
    };
    let max = mesh_reply::REPLY_MAX_BYTES;
    let request_msg = request.meta.msg.as_deref().unwrap_or(msg_name);
    tracing::warn!(
        request = request_msg,
        caller = request.routing.src_l2_name.as_deref().unwrap_or(""),
        size,
        max,
        "an identity answer does not fit one frame: REPLY_TOO_LARGE sent in its place"
    );
    let how = if matches!(request_msg, MSG_ILK_LIST | MSG_TNT_LIST) {
        "ask it in pages with limit and cursor, following next_cursor"
    } else {
        "it has no smaller form; read the record it names with its own read"
    };
    let small = mesh_reply::reply_too_large_payload(request_msg, size, max, outcome, rows, how);
    sender.send(reply(small)).await?;
    Ok(())
}

const RPC_CH_SYSTEM: &str = "system";

fn build_identity_rpc_profile() -> Result<OperationalRouteProfile, fluxbee_sdk::RpcError> {
    OperationalRouteProfile::builder()
        .command_channel(RPC_CH_SYSTEM)
        .post_pending_rule(
            RouteMatch::any_msg_type(SYSTEM_KIND),
            RouteTarget::Command(RPC_CH_SYSTEM),
        )
        .build()
}

fn unauthorized_identity_source_payload(
    action: &str,
    src_uuid: &str,
    src_l2_name: Option<&str>,
) -> Value {
    json!({
        "status": "error",
        "error_code": "UNAUTHORIZED_REGISTRAR",
        "message": "source not authorized for action",
        "action": action,
        "src_uuid": src_uuid,
        "src_l2_name": src_l2_name,
    })
}

fn authorize_ich_enabled_mutation(
    store: &IdentityStore,
    ich_id: &str,
    src_l2_name: Option<&str>,
) -> Result<(), Value> {
    // An IO, or SY.cloud for its door channel (docs/io-to-sy-v1.md §2, decision 5), changes the
    // enabled state of its own ICH alone.
    let Some(caller) = src_l2_name.map(str::trim).filter(|value| {
        value.starts_with("IO.") || *value == format!("SY.cloud@{PRIMARY_HIVE_ID}")
    }) else {
        return Ok(());
    };
    match store.ich_owner_l2_name(ich_id) {
        Ok(Some(owner)) if owner == caller => Ok(()),
        Ok(_) => Err(error_payload(
            "UNAUTHORIZED",
            "an IO, or SY.cloud, changes the enabled state of its own ICH alone",
        )),
        Err(code) => Err(error_payload(&code, "failed to set ich enabled state")),
    }
}

/// An orchestrator acts only on its own hive's nodes (docs/control-path-hardening-v1.md §4). From
/// `SY.orchestrator@H`:
/// - `ILK_REGISTER` registers a node of `H`: `identification.node_name` ends in `@H`, the type is
///   not a person's, and the ILK it lands on (the name's active holder, else the requested id) is a
///   node of `H` when it exists, so a registration takes no person's ILK and no other hive's;
/// - `ILK_UPDATE`, `ILK_DELETE` and `ILK_PURGE` act only on a node of `H`.
///
/// An ILK that does not exist passes, and its handler answers as before (`ILK_NOT_FOUND`); an id
/// in another spelling than the canonical one names none of its nodes. Every other caller passes:
/// the table in `IdentityRuntime::new` already admitted it.
/// ILK_DELETE's `reason` is the orchestrator's alone (docs/digital-executive-v1-stage-2.md §9): its
/// retire mode marks a node's ILK `node_retired`. From any other sender a request that names
/// `reason` at all is refused with `INVALID_REQUEST`, so an operator's or SY.admin's delete stays
/// `direct`. Its value is `delete_ilk`'s to check.
fn authorize_delete_reason(
    action: &str,
    payload: &Value,
    src_l2_name: Option<&str>,
) -> Result<(), Value> {
    if action != MSG_ILK_DELETE || payload.get("reason").is_none() {
        return Ok(());
    }
    let from_an_orchestrator = src_l2_name
        .map(str::trim)
        .and_then(|caller| caller.strip_prefix("SY.orchestrator@"))
        .is_some_and(|hive| !hive.is_empty());
    if from_an_orchestrator {
        return Ok(());
    }
    Err(error_payload(
        "INVALID_REQUEST",
        "ILK_DELETE takes reason from SY.orchestrator@<hive> only",
    ))
}

fn authorize_orchestrator_ilk_scope(
    store: &IdentityStore,
    action: &str,
    payload: &Value,
    src_l2_name: Option<&str>,
) -> Result<(), Value> {
    let Some(caller_hive) = src_l2_name
        .map(str::trim)
        .and_then(|caller| caller.strip_prefix("SY.orchestrator@"))
    else {
        return Ok(());
    };
    let requested_id = payload.get("ilk_id").and_then(Value::as_str);
    let requested = requested_id.and_then(|ilk_id| store.ilks.get(ilk_id));
    let canonical = requested_id.is_none_or(|ilk_id| is_canonical_id(ilk_id, "ilk"));
    let allowed = canonical
        && match action {
            MSG_ILK_REGISTER => {
                let identification = payload.get("identification").unwrap_or(&Value::Null);
                let ilk_type = payload.get("ilk_type").and_then(Value::as_str);
                // Where `register_ilk` writes: the ILK that holds the node name, else the
                // requested id.
                let lands_on = identification_str(identification, "node_name")
                    .and_then(|node_name| {
                        store.find_active_ilk_by_identification_key("node_name", node_name)
                    })
                    .and_then(|holder| store.ilks.get(&holder))
                    .or(requested);
                names_a_node_of(identification, caller_hive)
                    && ilk_type.map(str::trim) != Some("human")
                    && lands_on.is_none_or(|ilk| is_node_of(ilk, caller_hive))
            }
            MSG_ILK_UPDATE | MSG_ILK_DELETE | MSG_ILK_PURGE => {
                requested.is_none_or(|ilk| is_node_of(ilk, caller_hive))
            }
            _ => true,
        };
    if allowed {
        return Ok(());
    }
    Err(error_payload(
        "UNAUTHORIZED",
        "an orchestrator may only register, update, delete or purge its own hive's nodes",
    ))
}

/// Who purges a system ILK (FINDINGS A-191): the operator, through SY.admin, and only a retired one
/// (`check_ilk_purgeable`). An orchestrator purges the ILKs of the nodes it ran, never a system
/// one, whatever its hive: deleting a system ILK is the operator's explicit word, for one that made
/// no history. `None` lets the purge go on to its own checks.
fn refuse_system_ilk_purge(
    store: &IdentityStore,
    ilk_id: &str,
    caller: Option<&str>,
) -> Option<Value> {
    let system = store.ilks.get(ilk_id).is_some_and(is_system_ilk);
    let operator = caller.is_some_and(|caller| caller.trim().starts_with("SY.admin@"));
    (system && !operator).then(|| {
        error_payload(
            "SYSTEM_ILK_PROTECTED",
            "a system ILK is purged only by the operator, through SY.admin, once it is retired",
        )
    })
}

/// A node of `hive`: not a person, and its `identification.node_name` ends in `@<hive>`.
fn is_node_of(ilk: &IlkRecord, hive: &str) -> bool {
    ilk.ilk_type.trim() != "human" && names_a_node_of(&ilk.identification, hive)
}

/// Whether `identification.node_name` ends in `@<hive>`.
fn names_a_node_of(identification: &Value, hive: &str) -> bool {
    !hive.is_empty()
        && identification_str(identification, "node_name")
            .and_then(|node_name| node_name.rsplit_once('@'))
            .is_some_and(|(_, node_hive)| node_hive == hive)
}

fn error_payload(error_code: &str, message: &str) -> Value {
    json!({
        "status": "error",
        "error_code": error_code,
        "message": message,
    })
}

/// The reply for an op's error: a `CODE|detail` (`lifecycle_error`) is split so the caller sees the
/// code alone in `error_code`; a plain code keeps `fallback` as its message.
fn op_error_payload(error: &str, fallback: &str) -> Value {
    let (code, detail) = error.split_once('|').unwrap_or((error, fallback));
    error_payload(code, detail)
}

fn db_write_error_payload(context: &str, err: &(dyn std::error::Error + 'static)) -> Value {
    let code = map_db_write_error_code(err);
    error_payload(code, &format!("{}: {}", context, db_error_summary(err)))
}

/// A DB error as a caller may see it: Postgres' own message, without its DETAIL, which echoes the
/// row's values (a unique violation's DETAIL carries the email of the person being registered).
fn db_error_summary(err: &(dyn std::error::Error + 'static)) -> String {
    match err
        .downcast_ref::<tokio_postgres::Error>()
        .and_then(tokio_postgres::Error::as_db_error)
    {
        Some(db_err) => format!("{}: {}", db_err.severity(), db_err.message()),
        None => err.to_string(),
    }
}

fn map_db_write_error_code(err: &(dyn std::error::Error + 'static)) -> &'static str {
    if let Some(pg_err) = err.downcast_ref::<tokio_postgres::Error>() {
        if let Some(db_err) = pg_err.as_db_error() {
            if db_err.code() == &SqlState::UNIQUE_VIOLATION {
                if let Some(constraint) = db_err.constraint() {
                    return map_unique_constraint_code(constraint);
                }
                return "DUPLICATE_CONSTRAINT";
            }
        }
    }
    let message = err.to_string().to_ascii_lowercase();
    if message.contains("duplicate key value violates unique constraint")
        || message.contains("violates unique constraint")
    {
        if message.contains("idx_identity_ilks_email")
            || message.contains("identity_ilks_email")
            || message.contains("email")
        {
            return "DUPLICATE_EMAIL";
        }
        if message.contains("idx_identity_ilks_node_name")
            || message.contains("identity_ilks_node_name")
            || message.contains("node_name")
        {
            return "DUPLICATE_NODE_NAME";
        }
        if message.contains("identity_ichs_channel_type_address_tenant_id_key")
            || message.contains("identity_ichs")
        {
            return "DUPLICATE_ICH";
        }
        return "DUPLICATE_CONSTRAINT";
    }
    "DB_WRITE_FAILED"
}

fn map_unique_constraint_code(constraint: &str) -> &'static str {
    match constraint {
        "idx_identity_ilks_email" => "DUPLICATE_EMAIL",
        "idx_identity_ilks_node_name" => "DUPLICATE_NODE_NAME",
        "identity_ichs_channel_type_address_tenant_id_key" => "DUPLICATE_ICH",
        _ => "DUPLICATE_CONSTRAINT",
    }
}

/// After the primary loads: the Fluxbee Cloud account emails the scope migration left out
/// (docs/ilk-tenant-model-v1.md §2.1), reported once per boot and kept so provisioning one answers
/// ACCOUNT_AMBIGUOUS. An email is ambiguous when more than one active, complete person holds it
/// as a `cloud` channel, or when one does outside the installation-wide scope while another ILK
/// (a temporary, a node, a marked one) holds it there. People still charged to the root tenant
/// with an account are listed too: SY.cloud answers ACCOUNT_IN_ROOT_TENANT for them until the
/// operator reassigns or purges them. So are the pending signups left charged to a deleted tenant:
/// the next signup of their email takes them over, or they are charged elsewhere before the tenant
/// is purged. The report names ILK ids, never the emails.
fn report_account_scopes(store: &mut IdentityStore) {
    let mut holders: HashMap<String, HashSet<String>> = HashMap::new();
    let mut root_charged: Vec<String> = Vec::new();
    // Who holds each email's installation-wide key, whatever the ILK.
    let mut installation_holder: HashMap<String, String> = HashMap::new();
    for ilk in store.ilks.values() {
        for channel in &ilk.channels {
            if is_cloud_account_channel(&channel.channel_type)
                && channel_scope(channel) == INSTALLATION_SCOPE
            {
                installation_holder.insert(
                    channel.address.trim().to_ascii_lowercase(),
                    ilk.ilk_id.clone(),
                );
            }
        }
    }
    for ilk in store.ilks.values() {
        if ilk.deleted_at_ms.is_some()
            || ilk.ilk_type.trim() != "human"
            || ilk.registration_status != "complete"
        {
            continue;
        }
        let mut has_account = false;
        for channel in &ilk.channels {
            if is_cloud_account_channel(&channel.channel_type) {
                has_account = true;
                holders
                    .entry(channel.address.trim().to_ascii_lowercase())
                    .or_default()
                    .insert(ilk.ilk_id.clone());
            }
        }
        if has_account && ilk.tenant_id == DEFAULT_ROOT_TENANT_ID {
            root_charged.push(ilk.ilk_id.clone());
        }
    }
    let mut ambiguous_ilks: Vec<String> = Vec::new();
    store.ambiguous_account_emails = holders
        .into_iter()
        .filter(|(email, ilks)| {
            ilks.len() > 1
                || installation_holder
                    .get(email)
                    .is_some_and(|holder| !ilks.contains(holder))
        })
        .map(|(email, mut ilks)| {
            ilks.extend(installation_holder.get(&email).cloned());
            ambiguous_ilks.extend(ilks);
            email
        })
        .collect();
    ambiguous_ilks.sort_unstable();
    root_charged.sort_unstable();
    let mut stranded_signups: Vec<String> = store
        .ilks
        .values()
        .filter(|ilk| {
            ilk.deleted_at_ms.is_none()
                && is_pending_signup(ilk)
                && store
                    .tenants
                    .get(&ilk.tenant_id)
                    .is_none_or(|tenant| tenant.deleted_at_ms.is_some())
        })
        .map(|ilk| ilk.ilk_id.clone())
        .collect();
    stranded_signups.sort_unstable();
    if store.ambiguous_account_emails.is_empty()
        && root_charged.is_empty()
        && stranded_signups.is_empty()
    {
        tracing::info!(
            "cloud account scopes: no ambiguous email, no account charged to the root tenant, \
             no pending signup charged to a deleted tenant"
        );
        return;
    }
    tracing::warn!(
        ambiguous_emails = store.ambiguous_account_emails.len(),
        ambiguous_ilks = ?ambiguous_ilks,
        root_charged_accounts = ?root_charged,
        pending_signups_in_deleted_tenants = ?stranded_signups,
        "cloud account scopes need the operator: delete and purge the extra ILKs of each ambiguous \
         email (the next boot moves it), and reassign or purge the accounts charged to the root tenant. \
         A pending signup in a deleted tenant waits: the next signup of its email takes it over, or \
         it is charged elsewhere before the tenant is purged"
    );
}

fn canonical_ich_key(
    channel_type: &str,
    address: &str,
    tenant_id: &str,
) -> (String, String, String) {
    (
        channel_type.trim().to_ascii_lowercase(),
        address.trim().to_ascii_lowercase(),
        tenant_id.trim().to_ascii_lowercase(),
    )
}

/// The installation-wide scope: the root tenant's namespace, where a Fluxbee Cloud account's email
/// lives, so one email is one account (docs/ilk-tenant-model-v1.md §2.1).
const INSTALLATION_SCOPE: &str = DEFAULT_ROOT_TENANT_ID;

/// The channel type of a Fluxbee Cloud account: its address is the account's email. Only SY.cloud
/// writes it.
const CLOUD_ACCOUNT_CHANNEL: &str = "cloud";

/// The namespace a channel's address lives in: its recorded scope.
fn channel_scope(channel: &ChannelRecord) -> &str {
    channel.scope.trim()
}

/// A channel's lookup key: (type, address, scope), trimmed and lowercased. Never the ILK's
/// current tenant, so charging an ILK to another tenant moves no key.
fn channel_key(channel: &ChannelRecord) -> (String, String, String) {
    canonical_ich_key(
        &channel.channel_type,
        &channel.address,
        channel_scope(channel),
    )
}

fn is_cloud_account_channel(channel_type: &str) -> bool {
    channel_type
        .trim()
        .eq_ignore_ascii_case(CLOUD_ACCOUNT_CHANNEL)
}

fn is_email_channel(channel_type: &str) -> bool {
    channel_type.trim().eq_ignore_ascii_case(EMAIL_CHANNEL)
}

/// Does this ILK hold a Fluxbee Cloud account's key (a `cloud` channel in the installation-wide
/// scope)?
fn holds_installation_account(ilk: &IlkRecord) -> bool {
    ilk.channels.iter().any(|channel| {
        is_cloud_account_channel(&channel.channel_type)
            && channel_scope(channel) == INSTALLATION_SCOPE
    })
}

/// A pending Fluxbee Cloud signup: a temporary person holding an account's key. It is nobody's
/// account yet: the relay's next signup of that email takes it over, wherever it is charged. Like
/// any person, it is never marked by its tenant's delete and it blocks the tenant's purge until it
/// is charged elsewhere.
fn is_pending_signup(ilk: &IlkRecord) -> bool {
    ilk.ilk_type.trim() == "human"
        && ilk.registration_status == "temporary"
        && holds_installation_account(ilk)
}

/// The scope a new channel gets, and who may name which. `default_scope` is the tenant the
/// request or the target ILK carries (today's value). The installation-wide scope belongs to the
/// Cloud relay, for the `cloud` channel only; and a `cloud` channel from anyone else is refused, so
/// no node can take a Cloud account's email.
fn resolve_channel_scope(
    channel_type: &str,
    requested: Option<&str>,
    default_scope: &str,
    caller: Option<&str>,
    cloud_relay: &str,
) -> Result<String, String> {
    let from_cloud_relay = caller.map(str::trim) == Some(cloud_relay);
    if is_cloud_account_channel(channel_type) && caller.is_some() && !from_cloud_relay {
        return Err("CLOUD_CHANNEL_RESERVED".to_string());
    }
    let requested = requested.map(str::trim).filter(|value| !value.is_empty());
    match requested {
        None => Ok(default_scope.to_string()),
        Some(scope) if scope == default_scope => Ok(scope.to_string()),
        Some(scope)
            if scope == INSTALLATION_SCOPE
                && is_cloud_account_channel(channel_type)
                && from_cloud_relay =>
        {
            Ok(scope.to_string())
        }
        Some(_) => Err("INVALID_SCOPE".to_string()),
    }
}

fn normalize_tenant_name(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

fn normalize_tenant_domain(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase())
}

/// The page an `ILK_LIST` or `TNT_LIST` asks for (FINDINGS A-198): its `limit` and `cursor`, the
/// cursor an id of the listing's own kind (`prefix`, `ilk` or `tnt`), since each page goes on from
/// the id the page before ended at. Another listing's cursor answers INVALID_CURSOR, never an empty
/// page. A refusal names the field and what it takes, never the value (FINDINGS A-232): a link's
/// key pasted there by mistake would go back with it, into the caller's logs and Archi's provider.
fn list_page_ask(payload: &Value, prefix: &str) -> Result<PageAsk, Value> {
    let page = PageAsk::from_payload(payload)
        .map_err(|detail| error_payload("INVALID_REQUEST", &detail))?;
    if let Some(cursor) = page.cursor.as_deref() {
        if parse_prefixed_uuid(cursor, prefix).is_err() {
            return Err(error_payload(
                mesh_reply::INVALID_CURSOR,
                &format!("cursor is not a next_cursor of this listing, a {prefix}:<uuid>"),
            ));
        }
    }
    Ok(page)
}

/// `<prefix>:<uuid>` in its one canonical spelling: lowercase and hyphenated, with nothing around
/// it. The store keys every id by its string and the database by its uuid, so another spelling
/// (uppercase, no hyphens, braces, spaces) would name a second record in memory and an existing
/// row in the database, which the upsert would then overwrite. Any other spelling answers
/// INVALID_REQUEST.
fn parse_prefixed_uuid(value: &str, prefix: &str) -> Result<Uuid, String> {
    let uuid = value
        .strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix(':'))
        .and_then(|raw| Uuid::parse_str(raw).ok())
        .ok_or_else(|| "INVALID_REQUEST".to_string())?;
    if value != format!("{prefix}:{uuid}") {
        return Err("INVALID_REQUEST".to_string());
    }
    Ok(uuid)
}

fn is_canonical_id(value: &str, prefix: &str) -> bool {
    parse_prefixed_uuid(value, prefix).is_ok()
}

/// Validator for `ilk_type` arriving via ILK_REGISTER (frontdesk/orchestrator).
/// External registrars may only mint `human`/`agent` principals. `"system"` is
/// reserved for SY-internal creation (`ensure_system_ilks_from_hive`, driven by
/// the role's list, `release_settings`) and is exactly the type `sy_vault::authorize_read`
/// treats as a root-tenant pool master key — a compromised/buggy frontdesk must
/// not be able to stamp an external identity `system`. (F-08)
fn validate_ilk_type(value: &str) -> Result<(), String> {
    if matches!(value.trim(), "human" | "agent") {
        return Ok(());
    }
    Err("INVALID_REQUEST".to_string())
}

/// Validator for `ilk_type` arriving via ILK_PROVISION. IO nodes can only
/// declare humans or agents; `"system"` is reserved for SY-internal creation.
fn validate_provision_ilk_type(value: &str) -> Result<(), String> {
    if matches!(value.trim(), "human" | "agent") {
        return Ok(());
    }
    Err("INVALID_REQUEST".to_string())
}

fn validate_non_empty(field: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("INVALID_REQUEST: missing {}", field));
    }
    Ok(())
}

fn validate_max_len(field: &str, value: &str, max: usize) -> Result<(), String> {
    if value.len() > max {
        return Err(format!("INVALID_REQUEST: {} too long (max {})", field, max));
    }
    Ok(())
}

fn validate_channel_input(channel: &ChannelInput) -> Result<(), String> {
    let _ = parse_prefixed_uuid(&channel.ich_id, "ich")?;
    validate_non_empty("channel.type", &channel.channel_type)?;
    validate_non_empty("channel.address", &channel.address)?;
    validate_max_len(
        "channel.type",
        &channel.channel_type,
        ICH_CHANNEL_TYPE_MAX_LEN,
    )?;
    validate_max_len("channel.address", &channel.address, ICH_ADDRESS_MAX_LEN)?;
    Ok(())
}

/// The email that identifies an ED (docs/digital-executive-v1-stage-4.md §1.1), trimmed and
/// lowercased: a local part, one `@` and a domain with a dot inside it, with no spaces or control
/// characters, at most `ICH_ADDRESS_MAX_LEN` bytes. Anything else answers `INVALID_REQUEST`, whose
/// detail says what an email takes, never the value (FINDINGS A-232).
fn identifying_email(raw: &str) -> Result<String, String> {
    let email = raw.trim().to_ascii_lowercase();
    let shaped = email.len() <= ICH_ADDRESS_MAX_LEN
        && !email.chars().any(|c| c.is_whitespace() || c.is_control())
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        });
    if !shaped {
        return Err(lifecycle_error(
            "INVALID_REQUEST",
            &format!(
                "email must be one address: a local part, one @ and a domain with a dot, with no \
                 spaces, at most {ICH_ADDRESS_MAX_LEN} bytes"
            ),
        ));
    }
    Ok(email)
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn normalize_hash_array(
    definition: &Value,
    key: &str,
    max_len: usize,
) -> Result<Vec<String>, String> {
    let Some(raw) = definition.get(key) else {
        return Ok(Vec::new());
    };
    let Some(values) = raw.as_array() else {
        return Err("INVALID_DEFINITION".to_string());
    };
    if values.len() > max_len {
        return Err("DEFINITION_TOO_LARGE".to_string());
    }
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        let Some(hash) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) else {
            return Err("INVALID_DEFINITION".to_string());
        };
        if !is_sha256_hex(hash) {
            return Err("INVALID_DEFINITION_HASH".to_string());
        }
        out.push(hash.to_ascii_lowercase());
    }
    Ok(out)
}

fn normalize_optional_hash(definition: &Value, key: &str) -> Result<Option<String>, String> {
    let Some(raw) = definition.get(key) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(hash) = raw.as_str().map(str::trim).filter(|v| !v.is_empty()) else {
        return Err("INVALID_DEFINITION".to_string());
    };
    if !is_sha256_hex(hash) {
        return Err("INVALID_DEFINITION_HASH".to_string());
    }
    Ok(Some(hash.to_ascii_lowercase()))
}

fn normalize_agent_definition(definition: &Value) -> Result<Value, String> {
    let Some(obj) = definition.as_object() else {
        return Err("INVALID_DEFINITION".to_string());
    };
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "role_hash" | "skill_hashes" | "handbook_hashes" | "personality_hash"
        ) {
            return Err("INVALID_DEFINITION".to_string());
        }
    }

    let role_hash = normalize_optional_hash(definition, "role_hash")?;
    let skill_hashes =
        normalize_hash_array(definition, "skill_hashes", AGENT_DEFINITION_MAX_SKILLS)?;
    let handbook_hashes = normalize_hash_array(
        definition,
        "handbook_hashes",
        AGENT_DEFINITION_MAX_HANDBOOKS,
    )?;
    let personality_hash = normalize_optional_hash(definition, "personality_hash")?;

    if role_hash.is_none()
        && skill_hashes.is_empty()
        && handbook_hashes.is_empty()
        && personality_hash.is_none()
    {
        return Ok(json!({}));
    }

    let mut out = Map::new();
    if let Some(role_hash) = role_hash {
        out.insert("role_hash".to_string(), Value::String(role_hash));
    }
    out.insert(
        "skill_hashes".to_string(),
        Value::Array(skill_hashes.into_iter().map(Value::String).collect()),
    );
    out.insert(
        "handbook_hashes".to_string(),
        Value::Array(handbook_hashes.into_iter().map(Value::String).collect()),
    );
    if let Some(personality_hash) = personality_hash {
        out.insert(
            "personality_hash".to_string(),
            Value::String(personality_hash),
        );
    }
    Ok(Value::Object(out))
}

fn normalize_definition_for_ilk_type(ilk_type: &str, definition: Value) -> Value {
    if ilk_type == "agent" {
        normalize_agent_definition(&definition).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    }
}

fn agent_definition_present(definition: &Value) -> bool {
    definition
        .as_object()
        .map(|obj| {
            obj.get("role_hash").is_some()
                || obj
                    .get("skill_hashes")
                    .and_then(Value::as_array)
                    .map(|items| !items.is_empty())
                    .unwrap_or(false)
                || obj
                    .get("handbook_hashes")
                    .and_then(Value::as_array)
                    .map(|items| !items.is_empty())
                    .unwrap_or(false)
                || obj.get("personality_hash").is_some()
        })
        .unwrap_or(false)
}

fn definition_hash_array_for_shm<const N: usize>(
    definition: &Value,
    key: &str,
) -> Result<([[u8; 32]; N], u16), IdentityError> {
    let mut out = [[0u8; 32]; N];
    let Some(values) = definition.get(key).and_then(Value::as_array) else {
        return Ok((out, 0));
    };
    if values.len() > N {
        return Err(format!("definition {} exceeds shm limit {}", key, N).into());
    }
    for (idx, value) in values.iter().enumerate() {
        let hash = value
            .as_str()
            .and_then(sha256_hex_to_bytes)
            .ok_or_else(|| format!("invalid definition hash in {}", key))?;
        out[idx] = hash;
    }
    Ok((out, values.len() as u16))
}

fn apply_definition_to_ilk_entry(
    entry: &mut IlkEntry,
    definition: &Value,
) -> Result<(), IdentityError> {
    entry.role_hash = definition
        .get("role_hash")
        .and_then(Value::as_str)
        .and_then(sha256_hex_to_bytes)
        .unwrap_or([0u8; 32]);
    let (skill_hashes, skill_count) = definition_hash_array_for_shm::<
        IDENTITY_DEFINITION_MAX_SKILLS,
    >(definition, "skill_hashes")?;
    let (handbook_hashes, handbook_count) = definition_hash_array_for_shm::<
        IDENTITY_DEFINITION_MAX_HANDBOOKS,
    >(definition, "handbook_hashes")?;
    entry.skill_hashes = skill_hashes;
    entry.skill_count = skill_count;
    entry.handbook_hashes = handbook_hashes;
    entry.handbook_count = handbook_count;
    entry.personality_hash = definition
        .get("personality_hash")
        .and_then(Value::as_str)
        .and_then(sha256_hex_to_bytes)
        .unwrap_or([0u8; 32]);
    Ok(())
}

fn normalize_optional_owner_l2_name(owner_l2_name: Option<&str>) -> Result<Option<String>, String> {
    let Some(owner_l2_name) = owner_l2_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    validate_max_len("owner_l2_name", owner_l2_name, 128)?;
    Ok(Some(owner_l2_name.to_string()))
}

/// Migration v6 -- the virtual person (docs/digital-executive-v1-stage-1.md §1.1): a Digital
/// Executive's ILK is a person's row with `is_virtual` set. Every row that exists is a person or a
/// node, so false for all of them. The column takes the record's own name (`virtual` is a keyword
/// in Rust, and in newer Postgres' generated columns). Every boot; idempotent.
const MIGRATION_V6_VIRTUAL_PERSON: &str = "ALTER TABLE identity_ilks \
     ADD COLUMN IF NOT EXISTS is_virtual BOOLEAN NOT NULL DEFAULT false;\n\
     INSERT INTO identity_schema_migrations (version, name) \
     VALUES (6, 'virtual_person') ON CONFLICT (version) DO NOTHING;";

/// Migration v7 -- whom an ILK works for (docs/digital-executive-v1-stage-2.md §1.1): the person's
/// ILK (`ilk:<uuid>`) and the ILK's role to it (`conscious`, `channel`, `agent`). NULL for every
/// row that exists, since no ILK works for anyone yet. Every boot; idempotent.
const MIGRATION_V7_WORKS_FOR: &str = "ALTER TABLE identity_ilks \
     ADD COLUMN IF NOT EXISTS works_for TEXT NULL, \
     ADD COLUMN IF NOT EXISTS work_role TEXT NULL;\n\
     INSERT INTO identity_schema_migrations (version, name) \
     VALUES (7, 'works_for') ON CONFLICT (version) DO NOTHING;";

/// Migration v8 -- a person's document (docs/digital-executive-v1-stage-2.md §1.2): the document,
/// a JSON object, and the SHA-256 of its canonical bytes (64 hex), the name of its file in the
/// people folder. NULL for every row that exists, since no person has one yet. Every boot;
/// idempotent.
const MIGRATION_V8_PERSON_DOCUMENT: &str = "ALTER TABLE identity_ilks \
     ADD COLUMN IF NOT EXISTS document JSONB NULL, \
     ADD COLUMN IF NOT EXISTS document_hash TEXT NULL;\n\
     INSERT INTO identity_schema_migrations (version, name) \
     VALUES (8, 'person_document') ON CONFLICT (version) DO NOTHING;";

async fn ensure_primary_schema(database_config: &PgConfig) -> Result<(), IdentityError> {
    let (mut client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::error!(error = %err, "identity postgres connection closed");
        }
    });

    // F-10: serialize concurrent schema runs (primary + a fast restart) with a
    // session advisory lock, and keep an auditable, ordered version trail in
    // identity_schema_migrations instead of ad-hoc CREATE/ALTER IF NOT EXISTS
    // with no drift/version visibility. The current idempotent DDL is baseline
    // "v1": existing DBs run it as a no-op and simply get stamped. Future
    // breaking/backfill changes get their own numbered, transactional migration.
    const IDENTITY_SCHEMA_LOCK_KEY: i64 = 0x1DEA_0001;
    client
        .execute("SELECT pg_advisory_lock($1)", &[&IDENTITY_SCHEMA_LOCK_KEY])
        .await?;
    client
        .batch_execute(
            "CREATE TABLE IF NOT EXISTS identity_schema_migrations (\n\
             version INTEGER PRIMARY KEY,\n\
             name TEXT NOT NULL,\n\
             applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()\n\
             );",
        )
        .await?;

    client
        .batch_execute(
            r#"
CREATE TABLE IF NOT EXISTS identity_tenants (
    tenant_id UUID PRIMARY KEY,
    name VARCHAR(128) NOT NULL,
    domain VARCHAR(128),
    status VARCHAR(16) NOT NULL DEFAULT 'pending',
    settings JSONB NOT NULL DEFAULT '{}',
    sponsor_tenant_id UUID REFERENCES identity_tenants(tenant_id),
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_identity_tenants_sponsor
    ON identity_tenants(sponsor_tenant_id)
    WHERE sponsor_tenant_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS identity_ilks (
    ilk_id UUID PRIMARY KEY,
    ilk_type VARCHAR(16) NOT NULL,
    registration_status VARCHAR(16) NOT NULL DEFAULT 'temporary',
    tenant_id UUID NOT NULL REFERENCES identity_tenants(tenant_id),
    email VARCHAR(256),
    node_name VARCHAR(128),
    identification JSONB NOT NULL DEFAULT '{}',
    association JSONB NOT NULL DEFAULT '{}',
    definition JSONB NOT NULL DEFAULT '{}',
    registered_by UUID,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW(),
    deleted_at TIMESTAMPTZ
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_identity_ilks_email
    ON identity_ilks(email, tenant_id)
    WHERE email IS NOT NULL AND deleted_at IS NULL;

CREATE UNIQUE INDEX IF NOT EXISTS idx_identity_ilks_node_name
    ON identity_ilks(node_name)
    WHERE node_name IS NOT NULL AND deleted_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_identity_ilks_tenant
    ON identity_ilks(tenant_id);

CREATE INDEX IF NOT EXISTS idx_identity_ilks_type
    ON identity_ilks(ilk_type);

CREATE INDEX IF NOT EXISTS idx_identity_ilks_status
    ON identity_ilks(registration_status);

CREATE TABLE IF NOT EXISTS identity_ilk_aliases (
    old_ilk_id UUID PRIMARY KEY,
    canonical_ilk_id UUID NOT NULL REFERENCES identity_ilks(ilk_id),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_identity_ilk_aliases_canonical
    ON identity_ilk_aliases(canonical_ilk_id);

CREATE INDEX IF NOT EXISTS idx_identity_ilk_aliases_expires
    ON identity_ilk_aliases(expires_at);

CREATE TABLE IF NOT EXISTS identity_ichs (
    ich_id UUID PRIMARY KEY,
    ilk_id UUID NOT NULL REFERENCES identity_ilks(ilk_id),
    tenant_id UUID NOT NULL REFERENCES identity_tenants(tenant_id),
    channel_type VARCHAR(32) NOT NULL,
    address VARCHAR(256) NOT NULL,
    owner_l2_name VARCHAR(128),
    is_primary BOOLEAN DEFAULT FALSE,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    added_at TIMESTAMPTZ DEFAULT NOW(),
    UNIQUE(channel_type, address, tenant_id)
);

CREATE INDEX IF NOT EXISTS idx_identity_ichs_lookup
    ON identity_ichs(channel_type, address);

CREATE INDEX IF NOT EXISTS idx_identity_ichs_ilk
    ON identity_ichs(ilk_id);

CREATE INDEX IF NOT EXISTS idx_identity_ichs_owner
    ON identity_ichs(owner_l2_name)
    WHERE owner_l2_name IS NOT NULL;
"#,
        )
        .await?;
    client
        .batch_execute(
            r#"
ALTER TABLE identity_tenants
    ADD COLUMN IF NOT EXISTS sponsor_tenant_id UUID REFERENCES identity_tenants(tenant_id);

ALTER TABLE identity_ichs
    ADD COLUMN IF NOT EXISTS owner_l2_name VARCHAR(128);

ALTER TABLE identity_ichs
    ADD COLUMN IF NOT EXISTS enabled BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX IF NOT EXISTS idx_identity_tenants_sponsor
    ON identity_tenants(sponsor_tenant_id)
    WHERE sponsor_tenant_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_identity_ichs_owner
    ON identity_ichs(owner_l2_name)
    WHERE owner_l2_name IS NOT NULL;
"#,
        )
        .await?;

    // Stamp the baseline version (idempotent). Future migrations append higher
    // versions, each in its own transaction, keyed off this table.
    client
        .execute(
            "INSERT INTO identity_schema_migrations (version, name) VALUES (1, 'baseline') \
             ON CONFLICT (version) DO NOTHING",
            &[],
        )
        .await?;

    // v2 -- lifecycle: mark deleted (reversible) vs purge (physical). Tenants get a
    // deleted_at like ilks already had; ilks record WHY they are marked (`direct` or `tenant`
    // cascade) so a tenant restore only brings back what its cascade took. Keys of marked rows
    // stay reserved until purge -- enforced by SY.identity (the single writer), which answers
    // ILK_DELETED / TENANT_DELETED instead of reusing them.
    {
        let tx = client.transaction().await?;
        tx.batch_execute(
            "ALTER TABLE identity_tenants ADD COLUMN IF NOT EXISTS deleted_at TIMESTAMPTZ;\n\
             ALTER TABLE identity_ilks ADD COLUMN IF NOT EXISTS deleted_reason VARCHAR(16);\n\
             INSERT INTO identity_schema_migrations (version, name) VALUES (2, 'lifecycle_mark_purge') \
             ON CONFLICT (version) DO NOTHING;",
        )
        .await?;
        tx.commit().await?;
    }

    // v3 -- the channel scope (docs/ilk-tenant-model-v1.md §2.1). identity_ichs.tenant_id is a
    // channel's scope, and a Fluxbee Cloud account's email lives in the installation-wide scope
    // (the root tenant's), so one email is one account. Every boot, before the store loads (so
    // memory loads what this leaves): move the `cloud` channels of active, complete people there,
    // unless the email is ambiguous -- held by more than one of them, or already held in the
    // installation-wide scope by another ILK, marked or not -- in which case it stays where it is
    // and SY.identity reports it after loading. One channel per email moves. Idempotent.
    {
        let tx = client.transaction().await?;
        tx.batch_execute(&format!(
            r#"
CREATE TABLE IF NOT EXISTS identity_ilk_tenant_history (
    id BIGSERIAL PRIMARY KEY,
    ilk_id UUID NOT NULL REFERENCES identity_ilks(ilk_id) ON DELETE CASCADE,
    from_tenant_id UUID NOT NULL,
    to_tenant_id UUID NOT NULL,
    changed_by VARCHAR(256) NOT NULL,
    changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_identity_ilk_tenant_history_ilk
    ON identity_ilk_tenant_history(ilk_id);

WITH accounts AS (
    SELECT c.ich_id, c.ilk_id, lower(trim(c.address)) AS email, c.tenant_id AS scope
    FROM identity_ichs c
    JOIN identity_ilks i ON i.ilk_id = c.ilk_id
    WHERE c.channel_type = '{channel}'
      AND i.ilk_type = 'human'
      AND i.registration_status = 'complete'
      AND i.deleted_at IS NULL
),
ambiguous AS (
    SELECT email FROM accounts GROUP BY email HAVING count(DISTINCT ilk_id) > 1
),
installation_held AS (
    SELECT lower(trim(address)) AS email
    FROM identity_ichs
    WHERE channel_type = '{channel}' AND tenant_id = '{scope}'::uuid
),
movable AS (
    SELECT DISTINCT ON (a.email) a.ich_id
    FROM accounts a
    WHERE a.scope <> '{scope}'::uuid
      AND EXISTS (SELECT 1 FROM identity_tenants WHERE tenant_id = '{scope}'::uuid)
      AND a.email NOT IN (SELECT email FROM ambiguous)
      AND a.email NOT IN (SELECT email FROM installation_held)
    ORDER BY a.email, a.ich_id
)
UPDATE identity_ichs
SET tenant_id = '{scope}'::uuid
WHERE ich_id IN (SELECT ich_id FROM movable);

INSERT INTO identity_schema_migrations (version, name) VALUES (3, 'channel_scope')
ON CONFLICT (version) DO NOTHING;
"#,
            channel = CLOUD_ACCOUNT_CHANNEL,
            scope = INSTALLATION_SCOPE.trim_start_matches("tnt:"),
        ))
        .await?;
        tx.commit().await?;
    }
    // v4 -- deleting a tenant marks no ILK (docs/ilk-tenant-model-v1.md §2.3, stage 3). Until 0.1.66
    // it marked the ILKs charged to it (reason `tenant`): they come back, still charged to their
    // tenant, as if it had been deleted under today's rule. Every boot, before the store loads;
    // idempotent. A channel key is unique in the DB counting marked rows, so un-marking collides
    // with none; an email is unique among active rows only, so an ILK whose email another active
    // ILK of its tenant now holds stays marked (one per email), and both lists are logged by id.
    let (unmarked, left_marked) = {
        let tx = client.transaction().await?;
        let unmarked = tx
            .query(
                r#"
WITH free AS (
    SELECT DISTINCT ON (coalesce(i.email, i.ilk_id::text), i.tenant_id) i.ilk_id
    FROM identity_ilks i
    WHERE i.deleted_reason = 'tenant'
      AND i.node_name IS NULL
      AND NOT EXISTS (
          SELECT 1 FROM identity_ilks o
          WHERE o.deleted_at IS NULL
            AND i.email IS NOT NULL
            AND o.email = i.email
            AND o.tenant_id = i.tenant_id)
    ORDER BY coalesce(i.email, i.ilk_id::text), i.tenant_id, i.ilk_id
)
UPDATE identity_ilks
SET deleted_at = NULL, deleted_reason = NULL
WHERE ilk_id IN (SELECT ilk_id FROM free)
RETURNING ilk_id::text
"#,
                &[],
            )
            .await?;
        let left_marked = tx
            .query(
                "SELECT ilk_id::text FROM identity_ilks WHERE deleted_reason = 'tenant' ORDER BY 1",
                &[],
            )
            .await?;
        tx.execute(
            "INSERT INTO identity_schema_migrations (version, name) VALUES (4, 'tenant_marks_no_ilk') \
             ON CONFLICT (version) DO NOTHING",
            &[],
        )
        .await?;
        tx.commit().await?;
        let ids = |rows: Vec<tokio_postgres::Row>| -> Vec<String> {
            rows.iter()
                .map(|row| format!("ilk:{}", row.get::<_, String>(0)))
                .collect()
        };
        (ids(unmarked), ids(left_marked))
    };
    if !unmarked.is_empty() {
        tracing::warn!(
            count = unmarked.len(),
            ilks = ?unmarked,
            "migration v4: un-marked the ILKs an old tenant delete had marked; they stay charged \
             to their tenant"
        );
    }
    if !left_marked.is_empty() {
        tracing::warn!(
            count = left_marked.len(),
            ilks = ?left_marked,
            "migration v4: these ILKs an old tenant delete marked stay marked, because an active \
             ILK of their tenant now holds their email; restore or purge them on purpose"
        );
    }
    // v5 -- the dead identity surface goes (FINDINGS A-218): nothing wrote `identity_vocabulary` and
    // nothing read it, and `identity_tenants.approved_by` was TNT_APPROVE's, which no node sent and
    // which never wrote it either. The baseline creates neither any more. Every boot; idempotent.
    // The identity shared memory keeps its vocabulary region as it is, empty: SY.identity never
    // filled it from this table.
    {
        let tx = client.transaction().await?;
        tx.batch_execute(
            "DROP TABLE IF EXISTS identity_vocabulary;\n\
             ALTER TABLE identity_tenants DROP COLUMN IF EXISTS approved_by;\n\
             INSERT INTO identity_schema_migrations (version, name) \
             VALUES (5, 'drop_vocabulary_and_approved_by') ON CONFLICT (version) DO NOTHING;",
        )
        .await?;
        tx.commit().await?;
    }
    // v6 -- the virtual person, a Digital Executive's ILK (MIGRATION_V6_VIRTUAL_PERSON).
    {
        let tx = client.transaction().await?;
        tx.batch_execute(MIGRATION_V6_VIRTUAL_PERSON).await?;
        tx.commit().await?;
    }
    // v7 -- whom an ILK works for, and its role (MIGRATION_V7_WORKS_FOR).
    {
        let tx = client.transaction().await?;
        tx.batch_execute(MIGRATION_V7_WORKS_FOR).await?;
        tx.commit().await?;
    }
    // v8 -- a person's document and its hash (MIGRATION_V8_PERSON_DOCUMENT).
    {
        let tx = client.transaction().await?;
        tx.batch_execute(MIGRATION_V8_PERSON_DOCUMENT).await?;
        tx.commit().await?;
    }
    let _ = client
        .execute(
            "SELECT pg_advisory_unlock($1)",
            &[&IDENTITY_SCHEMA_LOCK_KEY],
        )
        .await;

    tracing::info!("identity primary schema ensured (migrations through v8, person_document)");
    Ok(())
}

async fn gc_aliases_in_db(database_config: &PgConfig) -> Result<u64, IdentityError> {
    let (client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity alias gc postgres connection closed");
        }
    });

    let rows = client
        .query(
            r#"
WITH expired AS (
    DELETE FROM identity_ilk_aliases
    WHERE expires_at <= NOW()
    RETURNING old_ilk_id
),
soft_deleted AS (
    UPDATE identity_ilks i
    SET deleted_at = NOW(), updated_at = NOW()
    FROM expired e
    WHERE i.ilk_id = e.old_ilk_id
      AND i.registration_status = 'temporary'
      AND i.deleted_at IS NULL
    RETURNING i.ilk_id
)
SELECT COUNT(*)::BIGINT AS removed_count FROM expired
"#,
            &[],
        )
        .await?;

    let removed = rows
        .first()
        .map(|row| row.get::<_, i64>(0))
        .unwrap_or(0)
        .max(0) as u64;
    Ok(removed)
}

fn optional_identification_string(
    identification: &Value,
    key: &str,
    max_len: usize,
) -> Result<Option<String>, IdentityError> {
    let value = identification
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_string());
    if let Some(ref value) = value {
        if value.len() > max_len {
            return Err(format!("identification.{} too long (max {})", key, max_len).into());
        }
    }
    Ok(value)
}

fn association_json_from_ilk(ilk: &IlkRecord) -> Value {
    let channels: Vec<Value> = ilk
        .channels
        .iter()
        .map(|channel| {
            json!({
                "ich_id": channel.ich_id,
                "type": channel.channel_type,
                "address": channel.address,
                "owner_l2_name": channel.owner_l2_name,
                "enabled": channel.enabled,
            })
        })
        .collect();
    json!({
        "tenant_id": ilk.tenant_id,
        "channels": channels,
    })
}

fn definition_json_from_ilk(ilk: &IlkRecord) -> Value {
    normalize_definition_for_ilk_type(&ilk.ilk_type, ilk.definition.clone())
}

async fn persist_ilk_state_in_db(
    database_config: &PgConfig,
    ilk: &IlkRecord,
    alias: Option<&AliasSnapshotRecord>,
) -> Result<(), IdentityError> {
    persist_ilks_state_in_db(database_config, std::slice::from_ref(ilk), alias, None).await
}

/// Upsert ilks (their row and ICH rows) and the alias a merge left, in ONE transaction: a merge
/// moves ICH rows from the temporary ilk to the canonical one, so it lands whole or not at all.
async fn persist_ilks_state_in_db(
    database_config: &PgConfig,
    ilks: &[IlkRecord],
    alias: Option<&AliasSnapshotRecord>,
    history: Option<&TenantChange>,
) -> Result<(), IdentityError> {
    let (mut client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity ilk persist postgres connection closed");
        }
    });

    let tx = client.transaction().await?;
    for ilk in ilks {
        upsert_ilk_rows(&tx, ilk).await?;
    }
    if let Some(change) = history {
        tx.execute(
            "INSERT INTO identity_ilk_tenant_history (ilk_id, from_tenant_id, to_tenant_id, changed_by) \
             VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4)",
            &[
                &parse_prefixed_uuid(&change.ilk_id, "ilk")?.to_string(),
                &parse_prefixed_uuid(&change.from_tenant_id, "tnt")?.to_string(),
                &parse_prefixed_uuid(&change.to_tenant_id, "tnt")?.to_string(),
                &change.changed_by,
            ],
        )
        .await?;
    }

    if let Some(alias_record) = alias {
        let old_uuid = parse_prefixed_uuid(&alias_record.old_ilk_id, "ilk")?.to_string();
        let canonical_uuid =
            parse_prefixed_uuid(&alias_record.canonical_ilk_id, "ilk")?.to_string();
        let expires_at_ms = i64::try_from(alias_record.expires_at_ms)
            .map_err(|_| "alias expires_at_ms overflow")?;
        tx.execute(
            r#"
INSERT INTO identity_ilk_aliases (old_ilk_id, canonical_ilk_id, expires_at)
VALUES (
    $1::text::uuid,
    $2::text::uuid,
    to_timestamp(($3::BIGINT)::DOUBLE PRECISION / 1000.0)
)
ON CONFLICT (old_ilk_id) DO UPDATE
SET
    canonical_ilk_id = EXCLUDED.canonical_ilk_id,
    expires_at = EXCLUDED.expires_at
"#,
            &[&old_uuid, &canonical_uuid, &expires_at_ms],
        )
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

/// One ilk's row and its ICH rows (an ICH row follows its channel to whichever ilk holds it now).
async fn upsert_ilk_rows(
    tx: &tokio_postgres::Transaction<'_>,
    ilk: &IlkRecord,
) -> Result<(), IdentityError> {
    let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?.to_string();
    let tenant_uuid = parse_prefixed_uuid(&ilk.tenant_id, "tnt")?.to_string();
    // The indexed column holds the vouched email only; a `claimed_email` stays in the JSONB.
    let email = optional_identification_string(&ilk.identification, "email", 256)?;
    let node_name = optional_identification_string(&ilk.identification, "node_name", 128)?;
    let association = association_json_from_ilk(ilk);
    let definition = definition_json_from_ilk(ilk);
    let deleted_at_ms = ilk
        .deleted_at_ms
        .and_then(|value| i64::try_from(value).ok());
    let registered_by: Option<String> = None;

    tx.execute(
        r#"
INSERT INTO identity_ilks (
    ilk_id,
    ilk_type,
    registration_status,
    tenant_id,
    email,
    node_name,
    identification,
    association,
    definition,
    registered_by,
    deleted_at,
    deleted_reason,
    is_virtual,
    works_for,
    work_role,
    document,
    document_hash,
    updated_at
)
VALUES (
    $1::text::uuid,
    $2,
    $3,
    $4::text::uuid,
    $5,
    $6,
    $7::jsonb,
    $8::jsonb,
    $9::jsonb,
    $10::text::uuid,
    CASE WHEN $11::BIGINT IS NULL THEN NULL ELSE to_timestamp(($11::DOUBLE PRECISION) / 1000.0) END,
    $12,
    $13,
    $14,
    $15,
    $16::jsonb,
    $17,
    NOW()
)
ON CONFLICT (ilk_id) DO UPDATE
SET
    ilk_type = EXCLUDED.ilk_type,
    registration_status = EXCLUDED.registration_status,
    tenant_id = EXCLUDED.tenant_id,
    email = EXCLUDED.email,
    node_name = EXCLUDED.node_name,
    identification = EXCLUDED.identification,
    association = EXCLUDED.association,
    definition = EXCLUDED.definition,
    registered_by = EXCLUDED.registered_by,
    deleted_at = EXCLUDED.deleted_at,
    deleted_reason = EXCLUDED.deleted_reason,
    is_virtual = EXCLUDED.is_virtual,
    works_for = EXCLUDED.works_for,
    work_role = EXCLUDED.work_role,
    document = EXCLUDED.document,
    document_hash = EXCLUDED.document_hash,
    updated_at = NOW()
"#,
        &[
            &ilk_uuid,
            &ilk.ilk_type,
            &ilk.registration_status,
            &tenant_uuid,
            &email,
            &node_name,
            &ilk.identification,
            &association,
            &definition,
            &registered_by,
            &deleted_at_ms,
            &ilk.deleted_reason,
            &ilk.is_virtual,
            &ilk.works_for,
            &ilk.work_role,
            &ilk.document,
            &ilk.document_hash,
        ],
    )
    .await?;

    if ilk.deleted_at_ms.is_some() {
        tx.execute(
            "DELETE FROM identity_ichs WHERE ilk_id = $1::text::uuid",
            &[&ilk_uuid],
        )
        .await?;
    } else {
        for (index, channel) in ilk.channels.iter().enumerate() {
            let ich_uuid = parse_prefixed_uuid(&channel.ich_id, "ich")?.to_string();
            // identity_ichs.tenant_id is the channel's scope (docs/ilk-tenant-model-v1.md §2.1).
            let scope_uuid = parse_prefixed_uuid(channel_scope(channel), "tnt")?.to_string();
            let is_primary = index == 0;
            // An ED's address that its IO took over carries the IO's channel id
            // (`add_virtual_channel`, docs/digital-executive-v1-stage-4.md §1.2), and a key has
            // one record: its row under the old id goes, or the key's unique index would refuse
            // the new one. Only a virtual person's channels change their id this way.
            if ilk.is_virtual {
                tx.execute(
                    "DELETE FROM identity_ichs WHERE ilk_id = $1::text::uuid \
                     AND tenant_id = $2::text::uuid AND channel_type = $3 AND address = $4 \
                     AND ich_id <> $5::text::uuid",
                    &[
                        &ilk_uuid,
                        &scope_uuid,
                        &channel.channel_type,
                        &channel.address,
                        &ich_uuid,
                    ],
                )
                .await?;
            }
            tx.execute(
                r#"
INSERT INTO identity_ichs (
    ich_id,
    ilk_id,
    tenant_id,
    channel_type,
    address,
    owner_l2_name,
    is_primary,
    enabled,
    added_at
)
VALUES ($1::text::uuid, $2::text::uuid, $3::text::uuid, $4, $5, $6, $7, $8, NOW())
ON CONFLICT (ich_id) DO UPDATE
SET
    ilk_id = EXCLUDED.ilk_id,
    tenant_id = EXCLUDED.tenant_id,
    channel_type = EXCLUDED.channel_type,
    address = EXCLUDED.address,
    owner_l2_name = EXCLUDED.owner_l2_name,
    is_primary = EXCLUDED.is_primary,
    enabled = EXCLUDED.enabled
"#,
                &[
                    &ich_uuid,
                    &ilk_uuid,
                    &scope_uuid,
                    &channel.channel_type,
                    &channel.address,
                    &channel.owner_l2_name,
                    &is_primary,
                    &channel.enabled,
                ],
            )
            .await?;
        }
    }
    Ok(())
}

/// Persist what a lifecycle op changed in ONE transaction: marks/restores are column updates
/// (the rest of the row is untouched); purges delete ichs, aliases and ilks, then tenants.
async fn persist_lifecycle_in_db(
    database_config: &PgConfig,
    changes: &LifecycleChanges,
) -> Result<(), IdentityError> {
    let (mut client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity lifecycle postgres connection closed");
        }
    });
    let tx = client.transaction().await?;
    for tenant in &changes.tenants {
        let tenant_uuid = parse_prefixed_uuid(&tenant.tenant_id, "tnt")?.to_string();
        let deleted_at_ms = tenant
            .deleted_at_ms
            .and_then(|value| i64::try_from(value).ok());
        tx.execute(
            "UPDATE identity_tenants SET deleted_at = CASE WHEN $2::BIGINT IS NULL THEN NULL \
             ELSE to_timestamp(($2::DOUBLE PRECISION) / 1000.0) END, updated_at = NOW() \
             WHERE tenant_id = $1::text::uuid",
            &[&tenant_uuid, &deleted_at_ms],
        )
        .await?;
    }
    for ilk in &changes.ilks {
        let ilk_uuid = parse_prefixed_uuid(&ilk.ilk_id, "ilk")?.to_string();
        let deleted_at_ms = ilk
            .deleted_at_ms
            .and_then(|value| i64::try_from(value).ok());
        tx.execute(
            "UPDATE identity_ilks SET deleted_at = CASE WHEN $2::BIGINT IS NULL THEN NULL \
             ELSE to_timestamp(($2::DOUBLE PRECISION) / 1000.0) END, deleted_reason = $3, \
             updated_at = NOW() WHERE ilk_id = $1::text::uuid",
            &[&ilk_uuid, &deleted_at_ms, &ilk.deleted_reason],
        )
        .await?;
    }
    for ich_id in &changes.rescoped_ichs {
        let ich_uuid = parse_prefixed_uuid(ich_id, "ich")?.to_string();
        let scope_uuid = parse_prefixed_uuid(INSTALLATION_SCOPE, "tnt")?.to_string();
        tx.execute(
            "UPDATE identity_ichs SET tenant_id = $2::text::uuid WHERE ich_id = $1::text::uuid",
            &[&ich_uuid, &scope_uuid],
        )
        .await?;
    }
    for ilk_id in &changes.purged_ilks {
        let ilk_uuid = parse_prefixed_uuid(ilk_id, "ilk")?.to_string();
        tx.execute(
            "DELETE FROM identity_ichs WHERE ilk_id = $1::text::uuid",
            &[&ilk_uuid],
        )
        .await?;
        tx.execute(
            "DELETE FROM identity_ilk_aliases WHERE old_ilk_id = $1::text::uuid OR canonical_ilk_id = $1::text::uuid",
            &[&ilk_uuid],
        )
        .await?;
        tx.execute(
            "DELETE FROM identity_ilks WHERE ilk_id = $1::text::uuid",
            &[&ilk_uuid],
        )
        .await?;
    }
    for tenant_id in &changes.purged_tenants {
        let tenant_uuid = parse_prefixed_uuid(tenant_id, "tnt")?.to_string();
        // The channels other ILKs still held in its scope (`trimmed_ilks`).
        tx.execute(
            "DELETE FROM identity_ichs WHERE tenant_id = $1::text::uuid",
            &[&tenant_uuid],
        )
        .await?;
        tx.execute(
            "DELETE FROM identity_tenants WHERE tenant_id = $1::text::uuid",
            &[&tenant_uuid],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

fn payload_include_deleted(payload: &Value) -> bool {
    payload
        .get("include_deleted")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

async fn load_identity_store_from_db(
    database_config: &PgConfig,
) -> Result<IdentityStore, IdentityError> {
    let (client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity tenant load postgres connection closed");
        }
    });

    let rows = client
        .query(
            r#"
SELECT
    tenant_id::text AS tenant_id,
    name,
    domain,
    status,
    settings,
    sponsor_tenant_id::text AS sponsor_tenant_id,
    CASE
        WHEN deleted_at IS NULL THEN NULL
        ELSE (EXTRACT(EPOCH FROM deleted_at) * 1000)::BIGINT
    END AS deleted_at_ms
FROM identity_tenants
ORDER BY created_at ASC
"#,
            &[],
        )
        .await?;

    let mut store = IdentityStore::default();
    for row in rows {
        let tenant_uuid: String = row.get("tenant_id");
        let tenant_id = format!("tnt:{}", tenant_uuid);
        let name: String = row.get("name");
        let domain: Option<String> = row.get("domain");
        let status: String = row.get("status");
        let settings: Value = row.get("settings");
        let sponsor_tenant_uuid: Option<String> = row.get("sponsor_tenant_id");
        store.tenants.insert(
            tenant_id.clone(),
            TenantRecord {
                tenant_id,
                name,
                domain,
                status,
                settings,
                sponsor_tenant_id: sponsor_tenant_uuid.map(|uuid| format!("tnt:{uuid}")),
                deleted_at_ms: row
                    .get::<_, Option<i64>>("deleted_at_ms")
                    .and_then(|value| u64::try_from(value).ok()),
            },
        );
    }

    let ilk_rows = client
        .query(
            r#"
SELECT
    ilk_id::text AS ilk_id,
    ilk_type,
    registration_status,
    tenant_id::text AS tenant_id,
    identification,
    definition,
    CASE
        WHEN deleted_at IS NULL THEN NULL
        ELSE (EXTRACT(EPOCH FROM deleted_at) * 1000)::BIGINT
    END AS deleted_at_ms,
    deleted_reason,
    is_virtual,
    works_for,
    work_role,
    document,
    document_hash
FROM identity_ilks
ORDER BY created_at ASC
"#,
            &[],
        )
        .await?;
    for row in ilk_rows {
        let ilk_uuid: String = row.get("ilk_id");
        let tenant_uuid: String = row.get("tenant_id");
        let definition: Value = row.get("definition");
        let ilk_type: String = row.get("ilk_type");
        let deleted_at_ms: Option<i64> = row.get("deleted_at_ms");
        store.ilks.insert(
            format!("ilk:{}", ilk_uuid),
            IlkRecord {
                ilk_id: format!("ilk:{}", ilk_uuid),
                ilk_type: ilk_type.clone(),
                registration_status: row.get("registration_status"),
                tenant_id: format!("tnt:{}", tenant_uuid),
                identification: row.get("identification"),
                definition: normalize_definition_for_ilk_type(&ilk_type, definition),
                channels: Vec::new(),
                deleted_at_ms: deleted_at_ms.and_then(|value| u64::try_from(value).ok()),
                deleted_reason: row.get("deleted_reason"),
                is_virtual: row.get("is_virtual"),
                works_for: row.get("works_for"),
                work_role: row.get("work_role"),
                document: row.get("document"),
                document_hash: row.get("document_hash"),
            },
        );
    }

    let ich_rows = client
        .query(
            r#"
SELECT
    ich_id::text AS ich_id,
    ilk_id::text AS ilk_id,
    tenant_id::text AS scope,
    channel_type,
    address,
    owner_l2_name,
    enabled
FROM identity_ichs
ORDER BY added_at ASC
"#,
            &[],
        )
        .await?;
    for row in ich_rows {
        let ilk_id = format!("ilk:{}", row.get::<_, String>("ilk_id"));
        let channel = ChannelRecord {
            ich_id: format!("ich:{}", row.get::<_, String>("ich_id")),
            channel_type: row.get("channel_type"),
            address: row.get("address"),
            owner_l2_name: row.get("owner_l2_name"),
            enabled: row.get("enabled"),
            // The stored scope, never the ILK's current tenant: a reassigned person keeps their
            // keys across a restart.
            scope: format!("tnt:{}", row.get::<_, String>("scope")),
        };
        if let Some(ilk) = store.ilks.get_mut(&ilk_id) {
            if !ilk
                .channels
                .iter()
                .any(|existing| existing.ich_id == channel.ich_id)
            {
                ilk.channels.push(channel.clone());
            }
            if ilk.deleted_at_ms.is_none() {
                store
                    .ich_lookup
                    .insert(channel_key(&channel), ilk_id.clone());
            }
        }
    }

    let alias_rows = client
        .query(
            r#"
SELECT
    old_ilk_id::text AS old_ilk_id,
    canonical_ilk_id::text AS canonical_ilk_id,
    (EXTRACT(EPOCH FROM expires_at) * 1000)::BIGINT AS expires_at_ms
FROM identity_ilk_aliases
"#,
            &[],
        )
        .await?;
    for row in alias_rows {
        let expires_at_ms: i64 = row.get("expires_at_ms");
        if let Ok(expires_at_ms) = u64::try_from(expires_at_ms) {
            store.aliases.insert(
                format!("ilk:{}", row.get::<_, String>("old_ilk_id")),
                AliasRecord {
                    canonical_ilk_id: format!("ilk:{}", row.get::<_, String>("canonical_ilk_id")),
                    expires_at_ms,
                },
            );
        }
    }

    Ok(store)
}

async fn upsert_tenant_in_db(
    database_config: &PgConfig,
    tenant: &TenantRecord,
) -> Result<(), IdentityError> {
    let tenant_uuid = parse_prefixed_uuid(&tenant.tenant_id, "tnt")?;
    let tenant_uuid = tenant_uuid.to_string();
    let sponsor_tenant_uuid = tenant
        .sponsor_tenant_id
        .as_deref()
        .map(|tenant_id| parse_prefixed_uuid(tenant_id, "tnt").map(|uuid| uuid.to_string()))
        .transpose()?;
    let (client, connection) = database_config.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity tenant upsert postgres connection closed");
        }
    });

    client
        .execute(
            r#"
INSERT INTO identity_tenants (
    tenant_id,
    name,
    domain,
    status,
    settings,
    sponsor_tenant_id,
    deleted_at,
    updated_at
)
VALUES (
    $1::text::uuid, $2, $3, $4, $5::jsonb, $6::text::uuid,
    CASE WHEN $7::BIGINT IS NULL THEN NULL ELSE to_timestamp(($7::DOUBLE PRECISION) / 1000.0) END,
    NOW()
)
ON CONFLICT (tenant_id) DO UPDATE
SET
    name = EXCLUDED.name,
    domain = EXCLUDED.domain,
    status = EXCLUDED.status,
    settings = EXCLUDED.settings,
    sponsor_tenant_id = EXCLUDED.sponsor_tenant_id,
    deleted_at = EXCLUDED.deleted_at,
    updated_at = NOW()
"#,
            &[
                &tenant_uuid,
                &tenant.name,
                &tenant.domain,
                &tenant.status,
                &tenant.settings,
                &sponsor_tenant_uuid,
                &tenant
                    .deleted_at_ms
                    .and_then(|value| i64::try_from(value).ok()),
            ],
        )
        .await?;
    Ok(())
}

fn identity_secret_configured(is_primary: bool, control_state: &IdentityControlState) -> bool {
    is_primary && control_state.secret_source != IdentityDbSecretSource::Missing
}

fn identity_effective_source(
    is_primary: bool,
    control_state: &IdentityControlState,
) -> &'static str {
    if is_primary {
        control_state.secret_source.as_str()
    } else {
        "replica_non_primary"
    }
}

fn identity_state_label(is_primary: bool, control_state: &IdentityControlState) -> &'static str {
    if !is_primary {
        "replica_non_primary"
    } else if control_state.db_ready {
        "configured"
    } else if control_state.secret_source == IdentityDbSecretSource::Missing {
        "missing_secret"
    } else {
        "db_not_ready"
    }
}

fn bootstrap_identity_control_state(
    node_name: &str,
    secret_source: IdentityDbSecretSource,
    is_primary: bool,
    db_ready: bool,
    last_error: Option<String>,
) -> Result<IdentityControlState, IdentityError> {
    let persisted = load_identity_config_state(node_name);
    let state = IdentityControlState {
        schema_version: persisted
            .as_ref()
            .map(|value| value.schema_version)
            .unwrap_or(IDENTITY_CONFIG_SCHEMA_VERSION),
        config_version: persisted
            .as_ref()
            .map(|value| value.config_version)
            .unwrap_or(0),
        secret_source,
        db_ready,
        last_error,
    };
    persist_identity_config_state(node_name, is_primary, &state)?;
    Ok(state)
}

fn load_identity_config_state(node_name: &str) -> Option<IdentityConfigStateFile> {
    let path = managed_node_config_path(node_name).ok()?;
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<IdentityConfigStateFile>(&raw).ok()
}

fn persist_identity_config_state(
    node_name: &str,
    is_primary: bool,
    state: &IdentityControlState,
) -> Result<(), IdentityError> {
    let path = managed_node_config_path(node_name)?;
    let payload = IdentityConfigStateFile {
        schema_version: state.schema_version,
        config_version: state.config_version,
        node_name: node_name.to_string(),
        config: identity_public_config(is_primary, node_name, state),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    write_json_atomic(&path, &serde_json::to_string_pretty(&payload)?)?;
    Ok(())
}

fn identity_public_config(
    is_primary: bool,
    _node_name: &str,
    state: &IdentityControlState,
) -> Value {
    json!({
        "database": {
            "mode": "postgres",
            "source": identity_effective_source(is_primary, state),
            "resolved_from": if is_primary {
                Value::String("vault://resource_type=postgres".to_string())
            } else {
                Value::Null
            },
            "db_name": if is_primary {
                Value::String(IDENTITY_DB_NAME.to_string())
            } else {
                Value::Null
            }
        }
    })
}

fn build_identity_config_get_payload(
    is_primary: bool,
    node_name: &str,
    control_state: &IdentityControlState,
) -> Value {
    let configured = identity_secret_configured(is_primary, control_state);
    let mut notes = vec![
        Value::String("SY.identity uses PostgreSQL only on motherbee primary.".to_string()),
        Value::String(
            "Model D': credentials live entirely in SY.vault. Operator loads them with vault_put + resource_type=postgres; identity resolves from the pool at boot.".to_string(),
        ),
        Value::String(
            "VAULT_SECRET_CHANGED broadcasts trigger exit(0) for systemd-managed restart so the pool reconnects with the new secret; SY.vault's boot re-announcement does only when the vault answers another secret than the one the pool runs with (FINDINGS A-420). CONFIG_SET on SY.identity takes no secret-bearing fields.".to_string(),
        ),
    ];
    let error = if !is_primary {
        notes.push(Value::String(
            "Replica nodes do not use a local PostgreSQL backend.".to_string(),
        ));
        json!({
            "code": "not_primary",
            "message": "SY.identity uses local PostgreSQL only on motherbee primary."
        })
    } else if configured && control_state.db_ready {
        Value::Null
    } else if let Some(message) = control_state.last_error.as_ref() {
        json!({
            "code": if control_state.secret_source == IdentityDbSecretSource::Missing {
                "missing_secret"
            } else {
                "db_not_ready"
            },
            "message": message
        })
    } else {
        json!({
            "code": "missing_secret",
            "message": "postgres secret not resolvable from vault pool; load it via vault_put with resource_type=postgres."
        })
    };
    let resources = if is_primary {
        json!([
            {
                "resource_type": "postgres",
                "required": true,
                "configured": configured,
                "scope": "pool (tenant or root)",
                "consumer_dbname": IDENTITY_DB_NAME
            }
        ])
    } else {
        json!([])
    };
    json!({
        "ok": is_primary && control_state.db_ready,
        "node_name": node_name,
        "state": identity_state_label(is_primary, control_state),
        "schema_version": control_state.schema_version,
        "config_version": control_state.config_version,
        "config": identity_public_config(is_primary, node_name, control_state),
        "contract": {
            "node_family": "SY",
            "node_kind": "SY.identity",
            "supports": ["CONFIG_GET", "CONFIG_SET"],
            "required_fields": [],
            "optional_fields": [],
            "resources": resources,
            "notes": notes,
        },
        "error": error
    })
}

fn apply_identity_config_set(
    msg: &Message,
    is_primary: bool,
    node_name: &str,
    control_state: &mut IdentityControlState,
) -> Result<Value, IdentityError> {
    if !is_primary {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "not_primary",
            "SY.identity uses local PostgreSQL only on motherbee primary.".to_string(),
        ));
    }
    let Some(requested_node_name) = msg.payload.get("node_name").and_then(Value::as_str) else {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            "Missing required field: payload.node_name".to_string(),
        ));
    };
    if requested_node_name != node_name && requested_node_name != IDENTITY_NODE_BASE_NAME {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            format!(
                "Invalid payload.node_name: expected '{}' or '{}', got '{}'",
                node_name, IDENTITY_NODE_BASE_NAME, requested_node_name
            ),
        ));
    }
    let Some(schema_version_raw) = msg.payload.get("schema_version").and_then(Value::as_u64) else {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            "Missing required field: payload.schema_version".to_string(),
        ));
    };
    let schema_version = schema_version_raw as u32;
    let Some(config_version) = msg.payload.get("config_version").and_then(Value::as_u64) else {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            "Missing required field: payload.config_version".to_string(),
        ));
    };
    if config_version < control_state.config_version {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "stale_config_version",
            format!(
                "Stale config_version: received {}, current {}",
                config_version, control_state.config_version
            ),
        ));
    }
    let Some(apply_mode) = msg.payload.get("apply_mode").and_then(Value::as_str) else {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            "Missing required field: payload.apply_mode".to_string(),
        ));
    };
    if apply_mode != NODE_CONFIG_APPLY_MODE_REPLACE {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "unsupported_apply_mode",
            format!("Unsupported payload.apply_mode='{apply_mode}'"),
        ));
    }
    let Some(config) = msg.payload.get("config").and_then(Value::as_object) else {
        return Ok(identity_config_error_response(
            is_primary,
            node_name,
            control_state,
            "invalid_config",
            "Missing required field: payload.config".to_string(),
        ));
    };
    // Model D' — sy.identity has no secret-bearing config fields on the
    // CONFIG_SET surface. Postgres credentials live entirely in vault
    // (operator: vault_put + resource_type=postgres). On boot identity
    // discovers them via `resolve_resource`. So CONFIG_SET here accepts
    // only the envelope (schema_version/config_version/apply_mode) and
    // rejects any secret-bearing field with a clear error.
    let database = config.get("database").and_then(Value::as_object);
    if let Some(database) = database {
        for forbidden in ["postgres_url", "postgres_url_ref"] {
            if database.contains_key(forbidden) {
                return Ok(identity_config_error_response(
                    is_primary,
                    node_name,
                    control_state,
                    "invalid_config",
                    format!(
                        "config.database.{forbidden} is no longer accepted; load the postgres secret via vault_put (resource_type=postgres) and identity will discover it from the pool"
                    ),
                ));
            }
        }
    }
    control_state.schema_version = schema_version;
    control_state.config_version = config_version;
    persist_identity_config_state(node_name, is_primary, control_state)?;
    Ok(json!({
        "ok": true,
        "node_name": node_name,
        "state": identity_state_label(is_primary, control_state),
        "schema_version": control_state.schema_version,
        "config_version": control_state.config_version,
        "config": identity_public_config(is_primary, node_name, control_state),
        "notes": [
            "sy.identity has no secret-bearing CONFIG_SET fields in Model D'.",
            "Load postgres credentials via vault_put with resource_type=postgres; identity will pick them up at boot from the pool."
        ],
        "error": Value::Null
    }))
}

fn identity_config_error_response(
    is_primary: bool,
    node_name: &str,
    control_state: &IdentityControlState,
    code: &str,
    message: String,
) -> Value {
    json!({
        "ok": false,
        "node_name": node_name,
        "state": identity_state_label(is_primary, control_state),
        "schema_version": control_state.schema_version,
        "config_version": control_state.config_version,
        "config": identity_public_config(is_primary, node_name, control_state),
        "error": {
            "code": code,
            "message": message
        }
    })
}

/// Model D' — resolve identity's Postgres credentials by discovering the
/// `postgres` resource in SY.vault (pool match: dedicated → tenant pool →
/// root-tenant pool). Connects an ephemeral SDK client because identity's own
/// router connection hasn't been built yet at boot. Returns
/// `Ok((None, Missing))` if vault has no postgres secret reachable from
/// our (ilk, tenant) match rules. Returns `Ok((None, last_error))` with
/// the error text if vault is unreachable or denies. With a URL, also the
/// secret it came from (`SecretInUse`), for SY.vault's boot re-announcement
/// (FINDINGS A-420).
async fn resolve_database_url(
    vault: &VaultClient,
    node_name: &str,
    my_tenant: &str,
) -> (
    Option<String>,
    IdentityDbSecretSource,
    Option<String>,
    Option<fluxbee_sdk::SecretInUse>,
) {
    // Option-C fix (race ARCHI-BUG-12): vault lookup uses the caller's
    // PERSISTENT router connection. The caller must already be announced
    // before calling this, so that if vault boots after us its bootstrap
    // VAULT_SECRET_CHANGED broadcast lands in the dispatcher's system
    // channel (rescued by `handle_vault_secret_changed`).
    // The retry itself lives in the SDK (`resolve_resource_awaiting_vault`) so identity and
    // SY.storage wait for the vault the same way — storage used not to wait at all, and a lost
    // boot race left the hive's admin plane down behind STORAGE_NOT_READY.
    let result = vault
        .resolve_resource_awaiting_vault(
            fluxbee_sdk::ResourceType::Postgres,
            my_tenant,
            Duration::from_secs(5),
            fluxbee_sdk::VAULT_BOOT_WAIT,
            node_name,
        )
        .await
        .map_err(|err| err.to_string());
    match result {
        Ok(Some(value)) => match extract_postgres_url_from_vault_value(&value) {
            Some(url) => (
                Some(url),
                IdentityDbSecretSource::LocalFile,
                None,
                Some(fluxbee_sdk::SecretInUse::of(&value)),
            ),
            None => (
                None,
                IdentityDbSecretSource::Missing,
                Some("vault postgres secret did not carry a usable URL value".to_string()),
                None,
            ),
        },
        Ok(None) => (None, IdentityDbSecretSource::Missing, None, None),
        Err(err) => (
            None,
            IdentityDbSecretSource::Missing,
            Some(format!(
                "vault resource lookup for postgres failed after boot retries: {err}"
            )),
            None,
        ),
    }
}

/// Accept either a bare string or `{"postgres_url": "..."}` shape.
fn extract_postgres_url_from_vault_value(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) {
        return Some(s.to_string());
    }
    value
        .get("postgres_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

/// Handle a `VAULT_SECRET_CHANGED` broadcast. Identity reacts only on
/// motherbee primary (replicas don't connect to Postgres) and only for
/// the `postgres` resource scoped to its own (ilk, tenant) match. The
/// reaction is `exit(0)` so systemd reboots the node and identity
/// re-resolves vault with the secret cleanly. See `handle_vault_secret_changed`
/// in `sy_storage.rs` for the rationale (Model D' VA-J'-13).
///
/// SY.vault's boot re-announcement (FINDINGS A-420) restarts identity only
/// when the vault now answers another secret than the one the pool runs with
/// (`postgres_in_use`): the vault is asked in a task of its own, so this loop
/// never waits on it, as SY.edge does with its TLS key (PB-9). Without a
/// secret in use, the re-announcement restarts it, as a change always does.
/// A patch, not the fix: the mechanism is to be reviewed (FINDINGS A-437).
fn handle_vault_secret_changed(
    msg: &Message,
    is_primary: bool,
    node_name: &str,
    src_l2_name: Option<&str>,
    hive_id: &str,
    postgres_in_use: Option<&(VaultClient, fluxbee_sdk::SecretInUse)>,
) {
    tracing::info!(
        node_name = %node_name,
        is_primary = is_primary,
        trace_id = %msg.routing.trace_id,
        "sy.identity handle_vault_secret_changed: entered"
    );
    if !is_primary {
        // Replicas have no local Postgres pool; nothing to reconnect.
        tracing::info!(
            node_name = %node_name,
            "sy.identity handle_vault_secret_changed: not primary, ignoring"
        );
        return;
    }
    // Fail-closed origin check: the reaction is exit(0) (systemd restart), so
    // only the LOCAL SY.vault may trigger it. src_l2_name is stamped
    // authoritatively by the router; a VAULT_SECRET_CHANGED forged by any other
    // node (or another hive's vault) must NOT be able to restart-loop the
    // identity primary. (F-03: this handler runs before is_authorized, and the
    // auth table has no entry for this action, so this is the enforced gate.)
    let expected_origin = format!("SY.vault@{}", hive_id.trim());
    match src_l2_name.map(str::trim) {
        Some(origin) if origin == expected_origin => {}
        other => {
            tracing::warn!(
                node_name = %node_name,
                src_l2_name = %other.unwrap_or("<none>"),
                expected = %expected_origin,
                "VAULT_SECRET_CHANGED from a non-vault / cross-hive origin; refusing to restart identity"
            );
            return;
        }
    }
    let payload: VaultSecretChangedPayload = match serde_json::from_value(msg.payload.clone()) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(error = %err, "ignoring malformed VAULT_SECRET_CHANGED payload");
            return;
        }
    };
    let self_ilk_id = deterministic_system_ilk_id(node_name);
    let interest = VaultSecretInterest {
        resource_type: "postgres",
        my_tenant: fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
        my_ilk: Some(self_ilk_id.as_str()),
        system_caller: true,
    };
    if !payload.matches_interest(&interest) {
        tracing::info!(
            node_name = %node_name,
            resource_type = %payload.resource_type,
            payload_tenant = %payload.tenant_id,
            payload_ilk = %payload.ilk.as_deref().unwrap_or(""),
            my_tenant = %fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
            my_ilk = %self_ilk_id,
            "VAULT_SECRET_CHANGED does not match our interest; ignoring"
        );
        return;
    }
    if fluxbee_sdk::is_vault_bootstrap(&msg.meta) {
        if let Some((vault, in_use)) = postgres_in_use {
            tracing::info!(
                node_name = %node_name,
                version = payload.version,
                key = %payload.key,
                "SY.vault re-announced a postgres secret at its boot; asking it whether it still answers the one the pool runs with"
            );
            tokio::spawn(confirm_postgres_secret_or_restart(
                vault.clone(),
                in_use.clone(),
            ));
            return;
        }
    }
    tracing::warn!(
        node_name = %node_name,
        op = %payload.op.as_str(),
        resource_type = %payload.resource_type,
        version = payload.version,
        key = %payload.key,
        "VAULT_SECRET_CHANGED matches our interest; exiting for systemd-managed restart to reconnect the postgres pool"
    );
    std::process::exit(0);
}

/// SY.vault's boot re-announcement of the postgres secret the pool runs with (FINDINGS A-420):
/// nothing moves while the vault still answers it. Another secret, none, or no answer exits for a
/// systemd restart, as a change does.
async fn confirm_postgres_secret_or_restart(vault: VaultClient, in_use: fluxbee_sdk::SecretInUse) {
    match vault
        .still_resolves_to(
            fluxbee_sdk::ResourceType::Postgres,
            fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
            &in_use,
            Duration::from_secs(5),
        )
        .await
    {
        Ok(true) => tracing::info!(
            "the vault still answers the postgres secret the pool runs with; nothing restarts"
        ),
        Ok(false) => {
            tracing::warn!(
                "the vault now answers another postgres secret, or none; exiting for systemd-managed restart to reconnect the postgres pool"
            );
            std::process::exit(0);
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                "the vault did not confirm the postgres secret the pool runs with; exiting for systemd-managed restart, as for a change"
            );
            std::process::exit(0);
        }
    }
}

async fn initialize_identity_database_backend(
    database_url: Option<&str>,
) -> (Option<PgConfig>, Option<String>) {
    let Some(database_url) = database_url
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return (
            None,
            Some(
                "postgres secret not resolvable from SY.vault at boot. Load it with vault_put (resource_type=postgres, value={\"postgres_url\":\"postgresql://user:pass@host:port\"}, no dbname). Until then the primary does not start, and systemd starts it again every 5 s (FINDINGS A-438)."
                    .to_string(),
            ),
        );
    };
    let base = match database_url.parse::<PgConfig>() {
        Ok(value) => value,
        Err(err) => return (None, Some(format!("invalid postgres_url: {err}"))),
    };
    if !base.get_dbname().map(str::trim).unwrap_or("").is_empty() {
        return (
            None,
            Some(format!(
                "postgres secret must not include a dbname (got '{}'); load only credentials + host (postgresql://user:pass@host:port)",
                base.get_dbname().unwrap_or("")
            )),
        );
    }
    if let Err(err) = ensure_database_exists(&base, IDENTITY_DB_NAME).await {
        return (
            None,
            Some(format!("failed to ensure identity database exists: {err}")),
        );
    }
    let cfg = with_dbname(&base, IDENTITY_DB_NAME);
    if let Err(err) = ensure_primary_schema(&cfg).await {
        return (
            None,
            Some(format!("failed to ensure identity primary schema: {err}")),
        );
    }
    (Some(cfg), None)
}

fn with_dbname(base: &PgConfig, dbname: &str) -> PgConfig {
    let mut cfg = base.clone();
    cfg.dbname(dbname);
    cfg
}

fn admin_db_config(base: &PgConfig) -> PgConfig {
    with_dbname(base, "postgres")
}

async fn ensure_database_exists(base: &PgConfig, dbname: &str) -> Result<(), IdentityError> {
    let admin_cfg = admin_db_config(base);
    let (client, connection) = admin_cfg.connect(NoTls).await?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::warn!(error = %err, "identity postgres admin connection closed");
        }
    });
    let exists = client
        .query_opt("SELECT 1 FROM pg_database WHERE datname = $1", &[&dbname])
        .await?
        .is_some();
    if !exists {
        let create_sql = format!("CREATE DATABASE \"{dbname}\"");
        if let Err(err) = client.execute(&create_sql, &[]).await {
            if err.code() == Some(&SqlState::DUPLICATE_DATABASE) {
                tracing::info!(db = dbname, "identity database already exists (race)");
            } else {
                return Err(err.into());
            }
        } else {
            tracing::info!(db = dbname, "created identity database");
        }
    }
    Ok(())
}

fn write_json_atomic(path: &Path, content: &str) -> Result<(), IdentityError> {
    let Some(parent) = path.parent() else {
        return Err("target path has no parent directory".into());
    };
    fs::create_dir_all(parent)?;
    let tmp_name = format!(
        ".{}.tmp.{}.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("state"),
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let tmp_path = parent.join(tmp_name);
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp_path)?;
    use std::io::Write;
    file.write_all(content.as_bytes())?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(&tmp_path, path)?;
    if let Ok(dir_file) = OpenOptions::new().read(true).open(parent) {
        let _ = dir_file.sync_all();
    }
    Ok(())
}

fn is_mother_role(role: Option<&str>) -> bool {
    matches!(role.map(|r| r.trim().to_ascii_lowercase()), Some(ref r) if r == "motherbee")
}

fn is_worker_role(role: Option<&str>) -> bool {
    matches!(role.map(|r| r.trim().to_ascii_lowercase()), Some(ref r) if r == "worker")
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_CLOUD_RELAY: &str = "SY.cloud@motherbee";

    #[test]
    fn identity_limits_lowered_below_the_store_stop_the_start() {
        let suffix = &Uuid::new_v4().simple().to_string()[..8];
        let name = format!("/jsid-fit-{suffix}");
        let current = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 4,
            max_vocabulary: 1,
            max_ilk_aliases: 4,
        };
        let writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, current)
                .expect("identity region");
        let mut store = IdentityStore::default();
        for n in 1..=3 {
            let tenant_id = format!("tnt:11111111-1111-1111-1111-11111111111{n}");
            store.tenants.insert(
                tenant_id.clone(),
                TenantRecord {
                    deleted_at_ms: None,
                    tenant_id,
                    name: format!("tenant-{n}"),
                    domain: None,
                    status: "active".to_string(),
                    settings: json!({}),
                    sponsor_tenant_id: None,
                },
            );
        }
        let entries = identity_shm_entries(&store).expect("region entries");
        let with_tenants = |max_tenants| IdentityRegionLimits {
            max_tenants,
            ..current
        };

        let err = refuse_identity_limits_below_the_store(&name, with_tenants(2), &entries)
            .expect_err("3 tenants do not fit in 2");
        assert!(err.to_string().contains("3 tenants"), "{err}");
        // Lower limits the store still fits in, the region's own limits, or no region at all.
        assert!(refuse_identity_limits_below_the_store(&name, with_tenants(3), &entries).is_ok());
        assert!(refuse_identity_limits_below_the_store(&name, current, &entries).is_ok());
        let missing = format!("/jsid-none-{suffix}");
        assert!(
            refuse_identity_limits_below_the_store(&missing, with_tenants(2), &entries).is_ok()
        );

        drop(writer);
        if let Ok(cstr) = std::ffi::CString::new(name) {
            let _ = nix::sys::mman::shm_unlink(cstr.as_c_str());
        }
    }

    fn test_hive(identity_frontdesk: Option<&str>) -> HiveFile {
        HiveFile {
            hive_id: "motherbee".to_string(),
            role: Some("motherbee".to_string()),
            government: Some(GovernmentSection {
                identity_frontdesk: identity_frontdesk.map(str::to_string),
            }),
            identity: None,
            blob: None,
        }
    }

    #[test]
    fn configured_identity_frontdesk_node_name_normalizes_local_name() {
        let hive = test_hive(Some("SY.frontdesk.gov"));
        assert_eq!(
            configured_identity_frontdesk_node_name(&hive).as_deref(),
            Some("SY.frontdesk.gov@motherbee")
        );
    }

    #[test]
    fn identity_runtime_authorizes_configured_frontdesk_exact_name() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);

        assert!(runtime.is_authorized(MSG_ILK_REGISTER, Some("SY.frontdesk.gov@motherbee")));
        assert!(runtime.is_authorized(MSG_ILK_ADD_CHANNEL, Some("SY.frontdesk.gov@motherbee")));
        assert!(runtime.is_authorized(MSG_TNT_CREATE, Some("SY.admin@motherbee")));
        assert!(runtime.is_authorized(MSG_TNT_CREATE, Some("SY.architect@motherbee")));
    }

    #[test]
    fn identity_runtime_never_lets_the_frontdesk_create_or_change_a_tenant() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);

        for action in [MSG_TNT_CREATE, MSG_TNT_UPDATE, MSG_TNT_SET_SPONSOR] {
            assert!(
                !runtime.is_authorized(action, Some("SY.frontdesk.gov@motherbee")),
                "{action}"
            );
        }
    }

    #[test]
    fn identity_runtime_rejects_missing_src_l2_name_for_protected_actions() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);

        assert!(!runtime.is_authorized(MSG_ILK_REGISTER, None));
        assert!(!runtime.is_authorized(MSG_TNT_CREATE, None));
    }

    #[test]
    fn identity_runtime_rejects_orchestrator_relay_for_protected_actions() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);

        assert!(!runtime.is_authorized(
            MSG_ILK_REGISTER,
            Some("SY.orchestrator.relay.123@motherbee")
        ));
        assert!(runtime.is_authorized(MSG_ILK_REGISTER, Some("SY.orchestrator@motherbee")));
    }

    #[test]
    fn unauthorized_identity_source_payload_uses_src_l2_name_field() {
        let payload = unauthorized_identity_source_payload(
            MSG_ILK_REGISTER,
            "11111111-1111-1111-1111-111111111111",
            Some("WF.example@motherbee"),
        );

        assert_eq!(
            payload.get("src_uuid").and_then(Value::as_str),
            Some("11111111-1111-1111-1111-111111111111")
        );
        assert_eq!(
            payload.get("src_l2_name").and_then(Value::as_str),
            Some("WF.example@motherbee")
        );
        assert!(payload.get("source_name").is_none());
    }

    #[test]
    fn identity_store_get_ilk_payload_resolves_alias_and_embeds_tenant() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:11111111-1111-1111-1111-111111111111".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:11111111-1111-1111-1111-111111111111".to_string(),
                name: "tenant-a".to_string(),
                domain: Some("tenant-a.local".to_string()),
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.ilks.insert(
            "ilk:22222222-2222-2222-2222-222222222222".to_string(),
            IlkRecord {
                ilk_id: "ilk:22222222-2222-2222-2222-222222222222".to_string(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:11111111-1111-1111-1111-111111111111".to_string(),
                identification: json!({"display_name":"Jane","node_name":"SY.frontdesk.gov@motherbee"}),
                definition: json!({}),
                channels: vec![ChannelRecord {
                    ich_id: "ich:33333333-3333-3333-3333-333333333333".to_string(),
                    channel_type: "slack".to_string(),
                    address: "U123".to_string(),
                    owner_l2_name: Some("IO.slack@motherbee".to_string()),
                    enabled: true,
                    scope: "tnt:11111111-1111-1111-1111-111111111111".to_string(),
                }],
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        store.aliases.insert(
            "ilk:44444444-4444-4444-4444-444444444444".to_string(),
            AliasRecord {
                canonical_ilk_id: "ilk:22222222-2222-2222-2222-222222222222".to_string(),
                expires_at_ms: 4_102_444_800_000,
            },
        );

        let payload = store
            .get_ilk_payload("ilk:44444444-4444-4444-4444-444444444444", None)
            .expect("payload");

        assert_eq!(
            payload.get("canonical_ilk_id").and_then(Value::as_str),
            Some("ilk:22222222-2222-2222-2222-222222222222")
        );
        assert_eq!(
            payload.get("alias_resolved").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            payload
                .get("tenant")
                .and_then(|value| value.get("tenant_id"))
                .and_then(Value::as_str),
            Some("tnt:11111111-1111-1111-1111-111111111111")
        );

        // Scoped to its own tenant (through the alias too): the same payload.
        assert!(store
            .get_ilk_payload(
                "ilk:44444444-4444-4444-4444-444444444444",
                Some("tnt:11111111-1111-1111-1111-111111111111"),
            )
            .is_ok());
        // Scoped to another tenant: NOT_FOUND, exactly like an ilk that does not exist.
        for requested in [
            "ilk:22222222-2222-2222-2222-222222222222",
            "ilk:44444444-4444-4444-4444-444444444444",
        ] {
            assert_eq!(
                store.get_ilk_payload(requested, Some("tnt:99999999-9999-4999-8999-999999999999")),
                Err("NOT_FOUND".to_string())
            );
        }
        assert_eq!(
            store.get_ilk_payload(
                "ilk:55555555-5555-4555-8555-555555555555",
                Some("tnt:99999999-9999-4999-8999-999999999999"),
            ),
            Err("NOT_FOUND".to_string())
        );
    }

    fn update_fixture() -> IdentityStore {
        let mut store = IdentityStore::with_default_tenant();
        for (tenant_id, name, domain, deleted) in [
            (
                "tnt:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
                "Acme",
                Some("acme.com"),
                None,
            ),
            (
                "tnt:bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
                "Globex",
                Some("globex.com"),
                None,
            ),
            (
                "tnt:cccccccc-cccc-4ccc-8ccc-cccccccccccc",
                "Initech",
                Some("initech.com"),
                Some(1),
            ),
        ] {
            store.tenants.insert(
                tenant_id.to_string(),
                TenantRecord {
                    tenant_id: tenant_id.to_string(),
                    name: name.to_string(),
                    domain: domain.map(str::to_string),
                    status: "active".to_string(),
                    settings: json!({}),
                    sponsor_tenant_id: None,
                    deleted_at_ms: deleted,
                },
            );
        }
        store
    }

    fn tenant_update(
        tenant_id: &str,
        name: Option<&str>,
        domain: Option<&str>,
    ) -> TntUpdateRequest {
        TntUpdateRequest {
            tenant_id: tenant_id.to_string(),
            name: name.map(str::to_string),
            domain: domain.map(str::to_string),
            status: None,
            settings: None,
            sponsor_tenant_id: None,
        }
    }

    #[test]
    fn update_tenant_never_takes_another_tenants_name_or_domain() {
        let acme = "tnt:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let mut store = update_fixture();
        let refused = [
            // Another active tenant's name or domain, whatever the case and spaces.
            (
                tenant_update(acme, Some("  globex "), None),
                "TENANT_NAME_TAKEN",
            ),
            (
                tenant_update(acme, None, Some("GLOBEX.com")),
                "TENANT_DOMAIN_TAKEN",
            ),
            // A tenant marked deleted keeps its name and domain reserved.
            (
                tenant_update(acme, Some("Initech"), None),
                "TENANT_NAME_TAKEN",
            ),
            (
                tenant_update(acme, None, Some("initech.com")),
                "TENANT_DOMAIN_TAKEN",
            ),
            // The root tenant's name too.
            (
                tenant_update(acme, Some(DEFAULT_DEFAULT_TENANT_NAME), None),
                "TENANT_NAME_TAKEN",
            ),
        ];
        for (req, code) in refused {
            assert_eq!(store.update_tenant(req), Err(code.to_string()));
        }
        let tenant = store.tenants.get(acme).unwrap();
        assert_eq!(
            (tenant.name.as_str(), tenant.domain.as_deref()),
            ("Acme", Some("acme.com"))
        );

        // Its own current values (another spelling of them) and new free ones are fine.
        store
            .update_tenant(tenant_update(acme, Some("ACME"), Some("Acme.com")))
            .unwrap();
        store
            .update_tenant(tenant_update(acme, Some("Acme S.A."), Some("acme.example")))
            .unwrap();
        let tenant = store.tenants.get(acme).unwrap();
        assert_eq!(
            (tenant.name.as_str(), tenant.domain.as_deref()),
            ("Acme S.A.", Some("acme.example"))
        );
        // An empty domain clears it.
        store
            .update_tenant(tenant_update(acme, None, Some("")))
            .unwrap();
        assert_eq!(store.tenants.get(acme).unwrap().domain, None);
    }

    #[test]
    fn update_tenant_refuses_the_root_and_changes_nothing_when_refused() {
        let acme = "tnt:aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let mut store = update_fixture();
        assert_eq!(
            store.update_tenant(tenant_update(DEFAULT_ROOT_TENANT_ID, Some("Other"), None)),
            Err("TENANT_ROOT_PROTECTED".to_string())
        );
        // A bad status after a good name: nothing changes (it used to keep the new name).
        let mut req = tenant_update(acme, Some("Renamed"), Some("renamed.com"));
        req.status = Some("bogus".to_string());
        assert_eq!(store.update_tenant(req), Err("INVALID_REQUEST".to_string()));
        let tenant = store.tenants.get(acme).unwrap();
        assert_eq!(
            (tenant.name.as_str(), tenant.domain.as_deref()),
            ("Acme", Some("acme.com"))
        );
    }

    #[test]
    fn get_tenant_payload_returns_tenant_sponsor_and_counts() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "root".to_string(),
                domain: Some("root.local".to_string()),
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.tenants.insert(
            "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                name: "child".to_string(),
                domain: Some("child.local".to_string()),
                status: "active".to_string(),
                settings: json!({"tier":"pro"}),
                sponsor_tenant_id: Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string()),
            },
        );
        store.ilks.insert(
            "ilk:11111111-1111-1111-1111-111111111111".to_string(),
            IlkRecord {
                ilk_id: "ilk:11111111-1111-1111-1111-111111111111".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let payload = store
            .get_tenant_payload("tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
            .expect("tenant payload");

        assert_eq!(
            payload.get("tenant_id").and_then(Value::as_str),
            Some("tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
        );
        assert_eq!(payload.get("child_count").and_then(Value::as_u64), Some(0));
        assert_eq!(payload.get("ilk_count").and_then(Value::as_u64), Some(1));
        assert_eq!(payload.get("is_root").and_then(Value::as_bool), Some(false));
        assert_eq!(
            payload.get("is_sponsor").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            payload
                .get("children")
                .and_then(Value::as_array)
                .map(|items| items.len()),
            Some(0)
        );
        assert_eq!(
            payload
                .get("sponsor")
                .and_then(|value| value.get("tenant_id"))
                .and_then(Value::as_str),
            Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        );
    }

    #[test]
    fn list_tenants_payload_sorts_and_includes_summary_counts() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                name: "child".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string()),
            },
        );
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "root".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );

        let payload = store.list_tenants_payload(false, false, &PageAsk::default());
        let tenants = payload
            .get("tenants")
            .and_then(Value::as_array)
            .expect("tenant list");
        assert_eq!(payload.get("count").and_then(Value::as_u64), Some(2));
        assert_eq!(
            tenants[0].get("tenant_id").and_then(Value::as_str),
            Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        );
        assert_eq!(
            tenants[0].get("child_count").and_then(Value::as_u64),
            Some(1)
        );
        assert_eq!(
            tenants[0].get("is_root").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            tenants[0].get("is_sponsor").and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            tenants[1].get("tenant_id").and_then(Value::as_str),
            Some("tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb")
        );
        assert_eq!(
            tenants[1].get("is_root").and_then(Value::as_bool),
            Some(false)
        );
    }

    #[test]
    fn create_tenant_returns_existing_tenant_for_same_name_or_domain() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "4iPlatform".to_string(),
                domain: Some("4iplatform.com".to_string()),
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );

        let by_name = store
            .create_tenant(TntCreateRequest {
                name: "4iplatform".to_string(),
                domain: None,
                status: Some("active".to_string()),
                settings: None,
                sponsor_tenant_id: None,
            })
            .expect("resolve by name");
        assert_eq!(
            by_name.get("tenant_id").and_then(Value::as_str),
            Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        );
        assert_eq!(by_name.get("created").and_then(Value::as_bool), Some(false));
        assert_eq!(
            by_name.get("matched_by").and_then(Value::as_str),
            Some("name")
        );

        let by_domain = store
            .create_tenant(TntCreateRequest {
                name: "another-name".to_string(),
                domain: Some("4iplatform.com".to_string()),
                status: Some("active".to_string()),
                settings: None,
                sponsor_tenant_id: None,
            })
            .expect("resolve by domain");
        assert_eq!(
            by_domain.get("tenant_id").and_then(Value::as_str),
            Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        );
        assert_eq!(
            by_domain.get("created").and_then(Value::as_bool),
            Some(false)
        );
        assert_eq!(
            by_domain.get("matched_by").and_then(Value::as_str),
            Some("domain")
        );
    }

    #[test]
    fn default_root_tenant_is_fixed_by_code() {
        let store = IdentityStore::with_default_tenant();

        let tenant = store
            .tenants
            .get(DEFAULT_ROOT_TENANT_ID)
            .expect("fixed default tenant must exist");
        assert_eq!(tenant.name, DEFAULT_DEFAULT_TENANT_NAME);
        assert_eq!(tenant.status, "active");
        assert_eq!(tenant.sponsor_tenant_id, None);
        assert_eq!(
            store.default_tenant_id().as_deref(),
            Some(DEFAULT_ROOT_TENANT_ID)
        );
    }

    #[test]
    fn ensure_default_root_tenant_repairs_existing_fixed_record() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            DEFAULT_ROOT_TENANT_ID.to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                name: "other".to_string(),
                domain: Some("example.invalid".to_string()),
                status: "suspended".to_string(),
                settings: json!({"kept": true}),
                sponsor_tenant_id: Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string()),
            },
        );

        assert!(store.ensure_default_root_tenant());
        let tenant = store.tenants.get(DEFAULT_ROOT_TENANT_ID).unwrap();
        assert_eq!(tenant.name, DEFAULT_DEFAULT_TENANT_NAME);
        assert_eq!(tenant.status, "active");
        assert_eq!(tenant.sponsor_tenant_id, None);
        assert_eq!(tenant.domain, None);
        assert_eq!(tenant.settings, json!({}));
    }

    #[test]
    fn default_tenant_id_does_not_fall_back_to_legacy_roots() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                name: "child".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string()),
            },
        );
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "root".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );

        assert_eq!(store.default_tenant_id().as_deref(), None);

        store.ensure_default_root_tenant();
        assert_eq!(
            store.default_tenant_id().as_deref(),
            Some(DEFAULT_ROOT_TENANT_ID)
        );
    }

    #[test]
    fn system_ilks_are_seeded_deterministically_from_hive() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let mut store = IdentityStore::default();

        let changed = store.ensure_system_ilks_from_hive(&hive);
        assert_eq!(
            changed.len(),
            HiveRole::Motherbee.settings().system_nodes.nodes.len()
        );

        let identity_node = "SY.identity@motherbee";
        let identity_ilk_id = deterministic_system_ilk_id(identity_node);
        let identity_ilk = store
            .ilks
            .get(&identity_ilk_id)
            .expect("identity system ilk");
        assert_eq!(identity_ilk.ilk_type, "system");
        assert_eq!(identity_ilk.registration_status, "complete");
        assert_eq!(identity_ilk.tenant_id, DEFAULT_ROOT_TENANT_ID);
        assert_eq!(
            identity_ilk
                .identification
                .get("node_name")
                .and_then(Value::as_str),
            Some(identity_node)
        );

        let changed_again = store.ensure_system_ilks_from_hive(&hive);
        assert!(changed_again.is_empty());
    }

    /// The system ILKs come from the release's list for the hive (the motherbee's on the primary,
    /// the worker's on a replica), the lists hive.yaml's `system_nodes` gave, with SY.deploy and then
    /// SY.cloud, SY.web and SY.blob (docs/io-to-sy-v1.md) added on the motherbee since; a
    /// `system_nodes` still in the file is ignored, whatever it says.
    #[test]
    fn system_ilks_come_from_the_release_s_lists_not_hive_yaml() {
        let old_lists = [
            (
                "motherbee",
                "motherbee",
                &[
                    "SY.config.routes",
                    "SY.identity",
                    "SY.opa.rules",
                    "SY.admin",
                    "SY.architect",
                    "SY.storage",
                    "SY.cognition",
                    "SY.timer",
                    "SY.wf-rules",
                    "SY.deploy",
                    "SY.frontdesk.gov",
                    "SY.cloud",
                    "SY.web",
                    "SY.blob",
                    "SY.vault",
                ][..],
            ),
            (
                "worker9",
                "worker",
                &[
                    "SY.config.routes",
                    "SY.identity",
                    "SY.opa.rules",
                    "SY.cognition",
                    "SY.timer",
                    "SY.wf-rules",
                ][..],
            ),
        ];
        for (hive_id, role, expected) in old_lists {
            let hive: HiveFile = serde_yaml::from_str(&format!(
                "hive_id: {hive_id}\nrole: {role}\nsystem_nodes:\n  {role}:\n    nodes:\n      - SY.identity\n      - IO.blob\n"
            ))
            .expect("a hive.yaml with the old key");
            assert_eq!(system_nodes_for_hive(&hive), expected, "{role}");
            let mut store = IdentityStore::default();
            let seeded: HashSet<String> = store
                .ensure_system_ilks_from_hive(&hive)
                .into_iter()
                .map(|ilk| ilk.ilk_id)
                .collect();
            let wanted: HashSet<String> = expected
                .iter()
                .map(|node| deterministic_system_ilk_id(&format!("{node}@{hive_id}")))
                .collect();
            assert_eq!(seeded, wanted, "{role}");
            assert!(!seeded.contains(&deterministic_system_ilk_id(&format!("IO.blob@{hive_id}"))));
            assert!(store
                .ilks
                .values()
                .all(|ilk| ilk.ilk_type != "system" || is_well_known_system_ilk(ilk)));
        }
    }

    #[test]
    fn set_tenant_sponsor_updates_and_clears_sponsor() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "root".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.tenants.insert(
            "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                name: "child".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );

        let set_out = store
            .set_tenant_sponsor(TntSetSponsorRequest {
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                sponsor_tenant_id: Value::String(
                    "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                ),
            })
            .expect("set sponsor");
        assert_eq!(
            set_out.get("sponsor_tenant_id").and_then(Value::as_str),
            Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        );

        let clear_out = store
            .set_tenant_sponsor(TntSetSponsorRequest {
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                sponsor_tenant_id: Value::Null,
            })
            .expect("clear sponsor");
        assert!(clear_out.get("sponsor_tenant_id").is_some());
        assert!(clear_out.get("sponsor_tenant_id").unwrap().is_null());
    }

    #[test]
    fn set_tenant_sponsor_rejects_cycles_and_self_sponsorship() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "root".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.tenants.insert(
            "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                name: "child".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: Some("tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string()),
            },
        );

        let self_err = store
            .set_tenant_sponsor(TntSetSponsorRequest {
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                sponsor_tenant_id: Value::String(
                    "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                ),
            })
            .expect_err("self sponsor must fail");
        assert_eq!(self_err, "INVALID_SPONSOR_RELATION");

        let cycle_err = store
            .set_tenant_sponsor(TntSetSponsorRequest {
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                sponsor_tenant_id: Value::String(
                    "tnt:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ),
            })
            .expect_err("cycle must fail");
        assert_eq!(cycle_err, "INVALID_SPONSOR_RELATION");
    }

    #[test]
    fn set_ich_enabled_updates_existing_channel() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "fluxbee".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: vec![ChannelRecord {
                    ich_id: "ich:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                    channel_type: "slack".to_string(),
                    address: "U123".to_string(),
                    owner_l2_name: Some("IO.slack.support@motherbee".to_string()),
                    enabled: false,
                    scope: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                }],
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let out = store
            .set_ich_enabled("ich:cccccccc-cccc-cccc-cccc-cccccccccccc", true)
            .expect("enable ich");
        assert_eq!(out.get("enabled").and_then(Value::as_bool), Some(true));
        assert_eq!(
            out.get("owner_l2_name").and_then(Value::as_str),
            Some("IO.slack.support@motherbee")
        );
        assert!(store.ilks["ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"].channels[0].enabled);
    }

    #[test]
    fn io_callers_can_enable_only_their_own_ich() {
        let mut store = IdentityStore::default();
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: vec![ChannelRecord {
                    ich_id: "ich:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                    channel_type: "cloud".to_string(),
                    address: "demo".to_string(),
                    owner_l2_name: Some("IO.cloud@motherbee".to_string()),
                    enabled: false,
                    scope: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                }],
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        assert!(authorize_ich_enabled_mutation(
            &store,
            "ich:cccccccc-cccc-cccc-cccc-cccccccccccc",
            Some("IO.cloud@motherbee")
        )
        .is_ok());
        assert!(authorize_ich_enabled_mutation(
            &store,
            "ich:cccccccc-cccc-cccc-cccc-cccccccccccc",
            Some("SY.admin@motherbee")
        )
        .is_ok());
        let denied = authorize_ich_enabled_mutation(
            &store,
            "ich:cccccccc-cccc-cccc-cccc-cccccccccccc",
            Some("IO.other@motherbee"),
        )
        .expect_err("other IO must not toggle this ICH");
        assert_eq!(
            denied.get("error_code").and_then(Value::as_str),
            Some("UNAUTHORIZED")
        );
    }

    #[test]
    fn set_ilk_definition_updates_agent_definition_and_normalizes_hashes() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "fluxbee".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({"node_name":"AI.test@motherbee"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let role_hash = "A".repeat(64);
        let skill_hash = "b".repeat(64);
        let handbook_hash = "C".repeat(64);
        let personality_hash = "D".repeat(64);
        let out = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({
                    "role_hash": role_hash,
                    "skill_hashes": [skill_hash],
                    "handbook_hashes": [handbook_hash],
                    "personality_hash": personality_hash,
                }),
            })
            .expect("set definition");

        let definition = out.get("definition").expect("definition");
        let expected_role_hash = "a".repeat(64);
        let expected_skill_hash = "b".repeat(64);
        let expected_handbook_hash = "c".repeat(64);
        let expected_personality_hash = "d".repeat(64);
        assert_eq!(
            definition.get("role_hash").and_then(Value::as_str),
            Some(expected_role_hash.as_str())
        );
        assert_eq!(
            definition
                .get("skill_hashes")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str),
            Some(expected_skill_hash.as_str())
        );
        assert_eq!(
            definition
                .get("handbook_hashes")
                .and_then(Value::as_array)
                .and_then(|items| items.first())
                .and_then(Value::as_str),
            Some(expected_handbook_hash.as_str())
        );
        assert_eq!(
            definition.get("personality_hash").and_then(Value::as_str),
            Some(expected_personality_hash.as_str())
        );
        assert!(agent_definition_present(
            &store.ilks["ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"].definition
        ));
    }

    #[test]
    fn set_ilk_definition_handles_personality_only_and_clears_it() {
        let mut store = IdentityStore::default();
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let personality_hash = "9".repeat(64);
        let out = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({"personality_hash": personality_hash}),
            })
            .expect("set personality only");
        let definition = out.get("definition").expect("definition");
        assert_eq!(
            definition.get("personality_hash").and_then(Value::as_str),
            Some(personality_hash.as_str())
        );
        assert!(definition.get("role_hash").is_none());

        let cleared = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({}),
            })
            .expect("clear definition");
        assert_eq!(cleared.get("definition"), Some(&json!({})));

        let bad = store.set_ilk_definition(IlkSetDefinitionRequest {
            ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            definition: json!({"personality_hash": "not-a-hash"}),
        });
        assert!(bad.is_err());
    }

    #[test]
    fn set_ilk_definition_accepts_empty_definition_as_clear() {
        let mut store = IdentityStore::default();
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({"role_hash": "a".repeat(64)}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let out = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({}),
            })
            .expect("clear definition");

        assert_eq!(out.get("definition"), Some(&json!({})));
        assert_eq!(
            store.ilks["ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"].definition,
            json!({})
        );
    }

    #[test]
    fn set_ilk_definition_rejects_malformed_definition() {
        let mut store = IdentityStore::default();
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let invalid_hash = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({"role_hash": "not-a-hash"}),
            })
            .expect_err("invalid hash");
        assert_eq!(invalid_hash, "INVALID_DEFINITION_HASH");

        let too_many_skills = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({"skill_hashes": vec!["a".repeat(64); 17]}),
            })
            .expect_err("too many skills");
        assert_eq!(too_many_skills, "DEFINITION_TOO_LARGE");
    }

    #[test]
    fn set_ilk_definition_rejects_non_agent_and_not_found() {
        let mut store = IdentityStore::default();
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let non_agent = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                definition: json!({"role_hash": "a".repeat(64)}),
            })
            .expect_err("non-agent");
        assert_eq!(non_agent, "INVALID_ILK_TYPE");

        let not_found = store
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: "ilk:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                definition: json!({"role_hash": "a".repeat(64)}),
            })
            .expect_err("not found");
        assert_eq!(not_found, "ILK_NOT_FOUND");
    }

    #[test]
    fn delete_marks_then_purge_removes_agent_aliases_and_lookup() {
        let mut store = IdentityStore::default();
        let ilk_id = "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string();
        let tenant_id = "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string();
        store.ilks.insert(
            ilk_id.clone(),
            IlkRecord {
                ilk_id: ilk_id.clone(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: tenant_id.clone(),
                identification: json!({"node_name":"AI.demo@motherbee","source":"orchestrator.run_node"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        store.ich_lookup.insert(
            ("slack".to_string(), "U123".to_string(), tenant_id.clone()),
            ilk_id.clone(),
        );
        store.aliases.insert(
            ilk_id.clone(),
            AliasRecord {
                canonical_ilk_id: "ilk:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:dddddddd-dddd-dddd-dddd-dddddddddddd".to_string(),
            AliasRecord {
                canonical_ilk_id: ilk_id.clone(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee".to_string(),
            AliasRecord {
                canonical_ilk_id: "ilk:ffffffff-ffff-ffff-ffff-ffffffffffff".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );

        // delete = MARK: the row stays (keys reserved), hidden from the lookup, aliases kept.
        let (marked, _) = store
            .delete_ilk(
                IlkDeleteRequest {
                    ilk_id: ilk_id.clone(),
                    tenant_id: None,
                    ilk_type: None,
                    reason: None,
                },
                1_000,
            )
            .expect("delete ok");
        assert_eq!(marked.get("state").and_then(Value::as_str), Some("deleted"));
        assert_eq!(
            store.ilks.get(&ilk_id).and_then(|ilk| ilk.deleted_at_ms),
            Some(1_000)
        );
        assert!(!store.ich_lookup.values().any(|mapped| mapped == &ilk_id));
        assert!(store.aliases.contains_key(&ilk_id));

        // purge = physical: ilk, lookups and aliases referencing it.
        let (ok, changes) = store
            .purge_ilk(IlkDeleteRequest {
                ilk_id: ilk_id.clone(),
                tenant_id: None,
                ilk_type: None,
                reason: None,
            })
            .expect("purge ok");
        assert_eq!(ok.get("status").and_then(Value::as_str), Some("ok"));
        assert_eq!(
            ok.get("removed_alias_count").and_then(Value::as_u64),
            Some(2)
        );
        assert_eq!(changes.purged_ilks, vec![ilk_id.clone()]);
        assert!(!store.ilks.contains_key(&ilk_id));
        assert!(!store.ich_lookup.values().any(|mapped| mapped == &ilk_id));
        assert!(!store.aliases.contains_key(&ilk_id));
        assert!(!store
            .aliases
            .values()
            .any(|alias| alias.canonical_ilk_id == ilk_id));
        assert!(store
            .aliases
            .contains_key("ilk:eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"));
    }

    #[test]
    fn alias_old_ids_referencing_captures_both_directions() {
        let mut store = IdentityStore::default();
        let target = "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string();
        store.aliases.insert(
            target.clone(),
            AliasRecord {
                canonical_ilk_id: "ilk:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:dddddddd-dddd-dddd-dddd-dddddddddddd".to_string(),
            AliasRecord {
                canonical_ilk_id: target.clone(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee".to_string(),
            AliasRecord {
                canonical_ilk_id: "ilk:ffffffff-ffff-ffff-ffff-ffffffffffff".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );

        let mut captured = store.alias_old_ids_referencing(&target);
        captured.sort();
        assert_eq!(
            captured,
            vec![
                "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                "ilk:dddddddd-dddd-dddd-dddd-dddddddddddd".to_string(),
            ]
        );
    }

    #[test]
    fn apply_ilk_delete_delta_removes_aliases_for_replicas() {
        let mut store = IdentityStore::default();
        let ilk_id = "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string();
        store.aliases.insert(
            ilk_id.clone(),
            AliasRecord {
                canonical_ilk_id: "ilk:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:dddddddd-dddd-dddd-dddd-dddddddddddd".to_string(),
            AliasRecord {
                canonical_ilk_id: ilk_id.clone(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );
        store.aliases.insert(
            "ilk:eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee".to_string(),
            AliasRecord {
                canonical_ilk_id: "ilk:ffffffff-ffff-ffff-ffff-ffffffffffff".to_string(),
                expires_at_ms: now_epoch_ms() + 60_000,
            },
        );

        store.apply_delta(IdentityDelta::IlkDelete {
            ilk_id: ilk_id.clone(),
        });

        assert!(!store.aliases.contains_key(&ilk_id));
        assert!(!store
            .aliases
            .values()
            .any(|alias| alias.canonical_ilk_id == ilk_id));
        assert!(store
            .aliases
            .contains_key("ilk:eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee"));
    }

    #[test]
    fn delete_ilk_refuses_well_known_system_ilks() {
        let mut store = IdentityStore::default();
        let ilk_id = "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string();
        store.ilks.insert(
            ilk_id.clone(),
            IlkRecord {
                ilk_id: ilk_id.clone(),
                ilk_type: "system".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: "tnt:00000000-0000-0000-0000-000000000001".to_string(),
                identification: json!({
                    "node_name":"SY.admin@motherbee",
                    "source":"hive.system_nodes"
                }),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let err = store
            .delete_ilk(
                IlkDeleteRequest {
                    ilk_id: ilk_id.clone(),
                    tenant_id: None,
                    ilk_type: None,
                    reason: None,
                },
                1,
            )
            .expect_err("must refuse system ilk");
        assert_eq!(err, "SYSTEM_ILK_PROTECTED");
        assert!(store.ilks.contains_key(&ilk_id));
    }

    #[test]
    fn delete_ilk_not_found_returns_specific_error() {
        let mut store = IdentityStore::default();
        let err = store
            .delete_ilk(
                IlkDeleteRequest {
                    ilk_id: "ilk:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                    tenant_id: None,
                    ilk_type: None,
                    reason: None,
                },
                1,
            )
            .expect_err("not found");
        assert_eq!(err, "ILK_NOT_FOUND");
    }

    #[test]
    fn list_ilks_payload_returns_compact_identity_rows() {
        let mut store = IdentityStore::default();
        store.tenants.insert(
            "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
            TenantRecord {
                deleted_at_ms: None,
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                name: "fluxbee".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
            },
        );
        store.ilks.insert(
            "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
            IlkRecord {
                ilk_id: "ilk:bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".to_string(),
                ilk_type: "human".to_string(),
                registration_status: "temporary".to_string(),
                tenant_id: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                identification: json!({"display_name":"Jane","node_name":"SY.frontdesk.gov@motherbee"}),
                definition: json!({}),
                channels: vec![ChannelRecord {
                    ich_id: "ich:cccccccc-cccc-cccc-cccc-cccccccccccc".to_string(),
                    channel_type: "slack".to_string(),
                    address: "U123".to_string(),
                    owner_l2_name: Some("IO.slack.support@motherbee".to_string()),
                    enabled: false,
                    scope: "tnt:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".to_string(),
                }],
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );

        let payload = store.list_ilks_payload(false, false, &PageAsk::default());
        assert_eq!(payload.get("count").and_then(Value::as_u64), Some(1));
        let rows = payload
            .get("ilks")
            .and_then(Value::as_array)
            .expect("ilks array");
        assert_eq!(
            rows[0].get("tenant_name").and_then(Value::as_str),
            Some("fluxbee")
        );
        assert_eq!(
            rows[0].get("channel_count").and_then(Value::as_u64),
            Some(1)
        );
        assert_eq!(
            rows[0].get("registration_status").and_then(Value::as_str),
            Some("temporary")
        );
    }

    /// FINDINGS A-198: asked for pages, the ILKs come in pages within half a frame, in the order of
    /// their ids; following next_cursor lists every ILK once, as the whole listing does.
    #[test]
    fn the_ilk_listing_pages_within_half_a_frame() {
        let mut store = IdentityStore::with_default_tenant();
        for n in 0..300u32 {
            let ilk_id = format!("ilk:{:08x}-0000-4000-8000-000000000000", n);
            store.ilks.insert(
                ilk_id.clone(),
                IlkRecord {
                    ilk_id,
                    ilk_type: "human".to_string(),
                    registration_status: "complete".to_string(),
                    tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                    identification: json!({ "display_name": "d".repeat(300) }),
                    definition: json!({}),
                    channels: Vec::new(),
                    deleted_at_ms: None,
                    deleted_reason: None,
                    is_virtual: false,
                    works_for: None,
                    work_role: None,
                    document: None,
                    document_hash: None,
                },
            );
        }
        let whole = store.list_ilks_payload(false, false, &PageAsk::default());
        assert_eq!(whole["count"], json!(300));
        assert_eq!(whole["total"], json!(300));
        assert!(whole.get("next_cursor").is_none());

        let mut listed = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let page = store.list_ilks_payload(
                false,
                false,
                &PageAsk {
                    limit: Some(1_000),
                    cursor: cursor.clone(),
                },
            );
            pages += 1;
            assert_eq!(page["total"], json!(300));
            let rows = page["ilks"].as_array().expect("ilks").clone();
            assert_eq!(page["count"], json!(rows.len()));
            let bytes: usize = rows
                .iter()
                .map(|row| mesh_reply::serialized_len(row) + 1)
                .sum();
            assert!(bytes <= mesh_reply::LIST_PAGE_MAX_BYTES, "{bytes} bytes");
            listed.extend(rows);
            match page["next_cursor"].as_str() {
                Some(next) => cursor = Some(next.to_string()),
                None => break,
            }
        }
        assert!(
            pages > 1,
            "300 ILKs of some 400 bytes take more than one page"
        );
        assert_eq!(Value::Array(listed), whole["ilks"]);

        // A limit gives that many, from the cursor on.
        let page = store.list_ilks_payload(
            false,
            false,
            &PageAsk {
                limit: Some(2),
                cursor: Some(format!("ilk:{:08x}-0000-4000-8000-000000000000", 9)),
            },
        );
        let ids: Vec<&str> = page["ilks"]
            .as_array()
            .expect("ilks")
            .iter()
            .filter_map(|row| row["ilk_id"].as_str())
            .collect();
        assert_eq!(
            ids,
            vec![
                "ilk:0000000a-0000-4000-8000-000000000000",
                "ilk:0000000b-0000-4000-8000-000000000000"
            ]
        );
        assert_eq!(
            page["next_cursor"],
            json!("ilk:0000000b-0000-4000-8000-000000000000")
        );
        let tenants = store.list_tenants_payload(
            false,
            false,
            &PageAsk {
                limit: Some(1),
                cursor: None,
            },
        );
        assert_eq!(tenants["count"], json!(1));
        assert_eq!(tenants["total"], json!(1));
        assert!(tenants.get("next_cursor").is_none());
    }

    /// FINDINGS A-198: an answer the frame refuses goes as REPLY_TOO_LARGE in its place, with its
    /// outcome, never left for the caller to wait out.
    #[tokio::test]
    async fn an_identity_answer_past_the_frame_goes_as_reply_too_large() {
        let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
            "SY.identity@motherbee",
            build_identity_rpc_profile().expect("profile"),
        );
        let sender = client.sender_snapshot();
        let request = Message {
            routing: Routing {
                src: Uuid::new_v4().to_string(),
                src_l2_name: Some("SY.admin@motherbee".to_string()),
                dst: Destination::Unicast("SY.identity@motherbee".to_string()),
                ttl: 16,
                trace_id: Uuid::new_v4().to_string(),
            },
            meta: Meta {
                msg_type: SYSTEM_KIND.to_string(),
                msg: Some(MSG_ILK_LIST.to_string()),
                ..Meta::default()
            },
            payload: json!({}),
        };
        let huge = json!({ "status": "ok", "count": 1, "ilks": [{ "blob": "x".repeat(200_000) }] });
        send_system_response(&sender, &request, MSG_ILK_LIST_RESPONSE, huge)
            .await
            .expect("answered");
        let reply = harness
            .next_outgoing_within(Duration::from_secs(1))
            .await
            .expect("a reply");
        assert_eq!(reply.meta.msg.as_deref(), Some(MSG_ILK_LIST_RESPONSE));
        assert_eq!(
            reply.payload["error_code"],
            json!(mesh_reply::REPLY_TOO_LARGE)
        );
        assert_eq!(reply.payload["outcome"], json!({ "status": "ok" }));
        assert!(reply.payload["size"].as_u64() > Some(mesh_reply::MAX_FRAME_SIZE as u64));
        let message = reply.payload["message"].as_str().expect("message");
        assert!(message.contains("limit and cursor"), "{message}");
    }

    /// A canonical ILK id for a readable test label: the store and its authority checks take ids
    /// in their canonical spelling only.
    fn t_ilk(label: &str) -> String {
        format!(
            "ilk:{}",
            Uuid::new_v5(&Uuid::NAMESPACE_OID, label.as_bytes())
        )
    }

    fn ilk_for(node_name: &str, ilk_id: &str) -> IlkRecord {
        let hive = node_name.rsplit_once('@').map(|(_, h)| h).unwrap_or("");
        IlkRecord {
            ilk_id: ilk_id.to_string(),
            // Non-privileged default so per-hive OWNERSHIP tests are not entangled
            // with the system-type authority binding (tested separately). Tests
            // that need a `system` ilk set it explicitly.
            ilk_type: "agent".to_string(),
            registration_status: "complete".to_string(),
            tenant_id: "tnt:00000000-0000-0000-0000-000000000001".to_string(),
            identification: json!({ "node_name": node_name, "hive_id": hive }),
            definition: json!({}),
            channels: vec![],
            deleted_at_ms: None,
            deleted_reason: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document: None,
            document_hash: None,
        }
    }

    #[test]
    fn ilk_owning_hive_uses_node_name_suffix_then_hive_id() {
        assert_eq!(
            ilk_owning_hive(&ilk_for("SY.storage@worker1", &t_ilk("a"))).as_deref(),
            Some("worker1")
        );
        // Fallback to identification.hive_id when node_name carries no `@`.
        let mut ilk = ilk_for("plain", &t_ilk("b"));
        ilk.identification = json!({ "node_name": "plain", "hive_id": "motherbee" });
        assert_eq!(ilk_owning_hive(&ilk).as_deref(), Some("motherbee"));
    }

    // ---- F-01: fail-closed identity.sync.auth ----
    #[test]
    fn auth_mode_required_is_fail_closed() {
        // Absent / empty / whitespace / typo => REQUIRED.
        assert!(auth_mode_required(None));
        assert!(auth_mode_required(Some("")));
        assert!(auth_mode_required(Some("   ")));
        assert!(auth_mode_required(Some("require")));
        assert!(auth_mode_required(Some("requird")));
        assert!(auth_mode_required(Some("enabled")));
        assert!(auth_mode_required(Some("true")));
        // Explicit required (any case / padding) => required.
        assert!(auth_mode_required(Some("required")));
        assert!(auth_mode_required(Some("REQUIRED")));
        assert!(auth_mode_required(Some("  Required  ")));
        // Only the explicit opt-out tokens disable auth.
        assert!(!auth_mode_required(Some("disabled")));
        assert!(!auth_mode_required(Some("off")));
        assert!(!auth_mode_required(Some("none")));
        assert!(!auth_mode_required(Some("  DISABLED ")));
    }

    // ---- G-3: fail-safe SHM ilk_type default ----
    #[test]
    fn parse_ilk_type_for_shm_fails_safe_to_human() {
        assert_eq!(parse_ilk_type_for_shm("human"), SHM_ILK_TYPE_HUMAN);
        assert_eq!(parse_ilk_type_for_shm("agent"), SHM_ILK_TYPE_AGENT);
        assert_eq!(parse_ilk_type_for_shm("system"), SHM_ILK_TYPE_SYSTEM);
        // Unknown / empty / mis-cased must NOT become the privileged system type.
        assert_eq!(parse_ilk_type_for_shm(""), SHM_ILK_TYPE_HUMAN);
        assert_eq!(parse_ilk_type_for_shm("System"), SHM_ILK_TYPE_HUMAN);
        assert_eq!(parse_ilk_type_for_shm("worker"), SHM_ILK_TYPE_HUMAN);
    }

    // ---- F-07: privileged SY roles are same-hive-only; IO/orchestrator cross-hive ----
    #[test]
    fn is_authorized_scopes_privileged_sy_roles_to_own_hive() {
        let hive = test_hive(Some("SY.frontdesk.gov@motherbee"));
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);
        // Same-hive privileged roles allowed.
        assert!(runtime.is_authorized(MSG_TNT_CREATE, Some("SY.admin@motherbee")));
        assert!(runtime.is_authorized("CONFIG_SET", Some("SY.admin@motherbee")));
        assert!(runtime.is_authorized(MSG_ILK_SET_DEFINITION, Some("SY.architect@motherbee")));
        // Cross-hive privileged SY roles REJECTED.
        assert!(!runtime.is_authorized(MSG_TNT_CREATE, Some("SY.admin@worker1")));
        assert!(!runtime.is_authorized("CONFIG_SET", Some("SY.admin@worker1")));
        assert!(!runtime.is_authorized(MSG_ILK_SET_DEFINITION, Some("SY.architect@worker1")));
        assert!(!runtime.is_authorized(MSG_TNT_CREATE, Some("SY.frontdesk.gov@worker1")));
        // IO provisioning stays legitimately cross-hive.
        assert!(runtime.is_authorized(MSG_ILK_PROVISION, Some("IO.api@worker1")));
        // The orchestrator passes the table from any hive; authorize_orchestrator_ilk_scope then
        // holds it to its own hive's nodes.
        assert!(runtime.is_authorized(MSG_ILK_REGISTER, Some("SY.orchestrator@worker1")));
        assert!(runtime.is_authorized(MSG_ILK_DELETE, Some("SY.orchestrator@worker1")));
    }

    // ---- F-08: ILK_REGISTER may not mint 'system' ----
    #[test]
    fn register_ilk_type_rejects_system() {
        assert!(validate_ilk_type("human").is_ok());
        assert!(validate_ilk_type("agent").is_ok());
        assert!(validate_ilk_type("system").is_err());
        assert!(validate_ilk_type("System").is_err());
        assert!(validate_ilk_type(" system ").is_err());
    }

    // ---- lifecycle: mark (reversible, keys reserved) / restore / purge ----

    const LC_TENANT: &str = "tnt:11111111-1111-1111-1111-111111111111";

    fn lc_store_with_tenant() -> IdentityStore {
        let mut store = IdentityStore::with_default_tenant();
        store.tenants.insert(
            LC_TENANT.to_string(),
            TenantRecord {
                tenant_id: LC_TENANT.to_string(),
                name: "Acme".to_string(),
                domain: Some("acme.com".to_string()),
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
                deleted_at_ms: None,
            },
        );
        store
    }

    fn lc_provision(store: &mut IdentityStore, address: &str) -> String {
        let out = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "cloud".to_string(),
                    address: address.to_string(),
                    tenant_id: Some(LC_TENANT.to_string()),
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                None,
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect("provision");
        out.get("ilk_id")
            .and_then(Value::as_str)
            .unwrap()
            .to_string()
    }

    fn lc_ilk(id: &str) -> IlkDeleteRequest {
        IlkDeleteRequest {
            ilk_id: id.to_string(),
            tenant_id: None,
            ilk_type: None,
            reason: None,
        }
    }

    fn lc_tenant(id: &str) -> TntLifecycleRequest {
        TntLifecycleRequest {
            tenant_id: id.to_string(),
        }
    }

    fn lc_code(err: String) -> String {
        err.split_once('|')
            .map(|(code, _)| code.to_string())
            .unwrap_or(err)
    }

    #[test]
    fn lifecycle_marked_ilk_is_hidden_and_its_channel_stays_reserved() {
        let mut store = lc_store_with_tenant();
        let ilk = lc_provision(&mut store, "ana@acme.com");
        store.delete_ilk(lc_ilk(&ilk), 5).expect("mark");

        // hidden: not listed by default, listed with include_deleted
        let listed = store.list_ilks_payload(false, false, &PageAsk::default());
        assert!(!listed.to_string().contains(&ilk));
        assert!(store
            .list_ilks_payload(true, false, &PageAsk::default())
            .to_string()
            .contains(&ilk));

        // reserved: the same channel does not mint a new identity
        let err = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "cloud".to_string(),
                    address: "ana@acme.com".to_string(),
                    tenant_id: Some(LC_TENANT.to_string()),
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                None,
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect_err("reserved");
        assert_eq!(err, "ILK_DELETED");

        // mark is idempotent
        let (again, changes) = store.delete_ilk(lc_ilk(&ilk), 9).expect("idempotent");
        assert_eq!(
            again.get("already_deleted").and_then(Value::as_bool),
            Some(true)
        );
        assert!(changes.ilks.is_empty());
        assert_eq!(store.ilks[&ilk].deleted_at_ms, Some(5));
    }

    #[test]
    fn lifecycle_purge_requires_the_mark_and_restore_brings_the_lookup_back() {
        let mut store = lc_store_with_tenant();
        let ilk = lc_provision(&mut store, "bob@acme.com");
        let err = store
            .purge_ilk(lc_ilk(&ilk))
            .expect_err("active cannot be purged");
        assert_eq!(lc_code(err), "ILK_NOT_DELETED");
        assert_eq!(
            lc_code(store.restore_ilk(lc_ilk(&ilk)).expect_err("not marked")),
            "ILK_NOT_DELETED"
        );

        store.delete_ilk(lc_ilk(&ilk), 5).expect("mark");
        let (restored, changes) = store.restore_ilk(lc_ilk(&ilk)).expect("restore");
        assert_eq!(
            restored.get("state").and_then(Value::as_str),
            Some("active")
        );
        assert_eq!(changes.ilks.len(), 1);
        assert_eq!(store.ilks[&ilk].deleted_at_ms, None);
        assert!(store.ich_lookup.values().any(|mapped| mapped == &ilk));
    }

    #[test]
    fn lifecycle_reserved_node_name_blocks_register() {
        let mut store = lc_store_with_tenant();
        let ilk = "ilk:22222222-2222-2222-2222-222222222222".to_string();
        store.ilks.insert(
            ilk.clone(),
            IlkRecord {
                ilk_id: ilk.clone(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: LC_TENANT.to_string(),
                identification: json!({"node_name": "AI.bot@motherbee"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: Some(7),
                deleted_reason: Some(DELETED_REASON_DIRECT.to_string()),
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        let err = store
            .register_ilk(
                IlkRegisterRequest {
                    ilk_id: "ilk:33333333-3333-3333-3333-333333333333".to_string(),
                    ilk_type: "agent".to_string(),
                    tenant_id: LC_TENANT.to_string(),
                    identification: json!({"node_name": "AI.bot@motherbee"}),
                },
                MERGE_TTL_SECS,
            )
            .expect_err("node_name reserved");
        assert_eq!(err, "ILK_DELETED");
    }

    #[test]
    fn deleting_a_tenant_marks_no_one_and_restoring_brings_it_back() {
        let mut store = lc_store_with_tenant();
        let gone = lc_provision(&mut store, "gone@acme.com");
        let kept = lc_provision(&mut store, "kept@acme.com");
        store.delete_ilk(lc_ilk(&gone), 3).expect("direct mark");

        let (out, changes) = store
            .delete_tenant(lc_tenant(LC_TENANT), 10)
            .expect("tenant mark");
        assert_eq!(out["people_charged"], 1);
        assert!(changes.ilks.is_empty(), "no ILK is marked");
        assert_eq!(changes.tenants.len(), 1);
        assert_eq!(store.ilks[&kept].deleted_at_ms, None);
        assert!(store.ich_lookup.values().any(|mapped| mapped == &kept));
        // A person deleted on their own comes back while the tenant is marked, still charged to it.
        store
            .restore_ilk(lc_ilk(&gone))
            .expect("a person is never stranded");
        assert_eq!(store.ilks[&gone].tenant_id, LC_TENANT);
        // Its name stays reserved.
        let err = store
            .create_tenant(TntCreateRequest {
                name: "Acme".to_string(),
                domain: None,
                status: None,
                settings: None,
                sponsor_tenant_id: None,
            })
            .expect_err("name reserved");
        assert_eq!(err, "TENANT_DELETED");

        let (restored, changes) = store.restore_tenant(lc_tenant(LC_TENANT)).expect("restore");
        assert_eq!(restored["people_charged"], 2);
        assert!(changes.ilks.is_empty());
        assert_eq!(store.tenants[LC_TENANT].deleted_at_ms, None);
    }

    #[test]
    fn lifecycle_tenant_guards_root_nodes_and_children() {
        let mut store = lc_store_with_tenant();
        assert_eq!(
            lc_code(
                store
                    .delete_tenant(lc_tenant(DEFAULT_ROOT_TENANT_ID), 1)
                    .expect_err("root")
            ),
            "TENANT_ROOT_PROTECTED"
        );
        let node = "ilk:44444444-4444-4444-4444-444444444444".to_string();
        store.ilks.insert(
            node.clone(),
            IlkRecord {
                ilk_id: node.clone(),
                ilk_type: "agent".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: LC_TENANT.to_string(),
                identification: json!({"node_name": "AI.acme@motherbee"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        let err = store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect_err("has nodes");
        assert!(
            err.starts_with("TENANT_HAS_NODES|") && err.contains("AI.acme@motherbee"),
            "{err}"
        );
        assert!(store.tenants[LC_TENANT].deleted_at_ms.is_none());
        store.ilks.remove(&node);

        let child = "tnt:55555555-5555-5555-5555-555555555555".to_string();
        store.tenants.insert(
            child.clone(),
            TenantRecord {
                tenant_id: child.clone(),
                name: "Acme Child".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: Some(LC_TENANT.to_string()),
                deleted_at_ms: None,
            },
        );
        assert_eq!(
            lc_code(
                store
                    .delete_tenant(lc_tenant(LC_TENANT), 1)
                    .expect_err("children")
            ),
            "TENANT_HAS_CHILDREN"
        );
    }

    #[test]
    fn purging_a_tenant_waits_for_its_people_and_takes_the_marked_ones() {
        let mut store = sc_store();
        let zoe = lc_provision(&mut store, "zoe@acme.com");
        let gone = lc_provision(&mut store, "gone@acme.com");
        store.delete_ilk(lc_ilk(&gone), 3).expect("direct mark");
        assert_eq!(
            lc_code(
                store
                    .purge_tenant(lc_tenant(LC_TENANT))
                    .expect_err("not marked")
            ),
            "TENANT_NOT_DELETED"
        );
        store.delete_tenant(lc_tenant(LC_TENANT), 10).expect("mark");
        let err = store
            .purge_tenant(lc_tenant(LC_TENANT))
            .expect_err("zoe is charged");
        assert!(
            err.starts_with("TENANT_HAS_PEOPLE|") && err.contains(&zoe),
            "{err}"
        );
        assert!(
            !err.contains(&gone),
            "a marked person does not block: {err}"
        );
        assert!(store.tenants.contains_key(LC_TENANT));

        store
            .set_ilk_tenant(&sc_set_tenant(&zoe, SC_OTHER), "x")
            .expect("charged elsewhere");
        let (out, changes) = store.purge_tenant(lc_tenant(LC_TENANT)).expect("purge");
        assert_eq!(out["purged_ilks"], 1);
        assert_eq!(changes.purged_tenants, vec![LC_TENANT.to_string()]);
        assert!(
            !store.ilks.contains_key(&gone),
            "the marked person goes with the tenant"
        );
        assert_eq!(store.ilks[&zoe].tenant_id, SC_OTHER);
        assert!(!store.tenants.contains_key(LC_TENANT));
        // After the purge the name is free again.
        let created = store
            .create_tenant(TntCreateRequest {
                name: "Acme".to_string(),
                domain: None,
                status: Some("active".to_string()),
                settings: None,
                sponsor_tenant_id: None,
            })
            .expect("name free after purge");
        assert_eq!(created.get("created").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn lifecycle_ilk_ops_respect_the_expected_tenant_scope() {
        let mut store = lc_store_with_tenant();
        let ilk = lc_provision(&mut store, "scope@acme.com");
        let foreign = IlkDeleteRequest {
            ilk_id: ilk.clone(),
            tenant_id: Some("tnt:99999999-9999-9999-9999-999999999999".to_string()),
            ilk_type: None,
            reason: None,
        };
        assert_eq!(
            store.delete_ilk(foreign, 1).expect_err("other tenant"),
            "ILK_TENANT_MISMATCH"
        );
        assert!(store.ilks[&ilk].deleted_at_ms.is_none());
        let own = IlkDeleteRequest {
            ilk_id: ilk.clone(),
            tenant_id: Some(LC_TENANT.to_string()),
            ilk_type: None,
            reason: None,
        };
        store.delete_ilk(own, 1).expect("own tenant");
        assert!(store.ilks[&ilk].deleted_at_ms.is_some());
    }

    #[test]
    fn lifecycle_tenant_delete_delta_applies_on_replicas() {
        let mut store = lc_store_with_tenant();
        let delta = IdentityDelta::TenantDelete {
            tenant_id: LC_TENANT.to_string(),
        };
        store.apply_delta(delta);
        assert!(!store.tenants.contains_key(LC_TENANT));
    }

    // ---- ILK_REGISTER: active tenants only, and merge by email (operator, 2026-10-02) ----

    const MERGE_TTL_SECS: u64 = 3600;
    const OTHER_TENANT: &str = "tnt:22222222-2222-2222-2222-222222222222";

    fn rg_store() -> IdentityStore {
        let mut store = lc_store_with_tenant();
        store.tenants.insert(
            OTHER_TENANT.to_string(),
            TenantRecord {
                tenant_id: OTHER_TENANT.to_string(),
                name: "Other".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
                deleted_at_ms: None,
            },
        );
        store
    }

    fn rg_provision(
        store: &mut IdentityStore,
        tenant_id: &str,
        channel: &str,
        address: &str,
    ) -> String {
        let out = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: channel.to_string(),
                    address: address.to_string(),
                    tenant_id: Some(tenant_id.to_string()),
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                None,
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect("provision");
        out["ilk_id"].as_str().expect("ilk_id").to_string()
    }

    fn rg_register(
        store: &mut IdentityStore,
        ilk_id: &str,
        tenant_id: &str,
        identification: Value,
    ) -> Result<Value, String> {
        store.register_ilk(
            IlkRegisterRequest {
                ilk_id: ilk_id.to_string(),
                ilk_type: "human".to_string(),
                tenant_id: tenant_id.to_string(),
                identification,
            },
            MERGE_TTL_SECS,
        )
    }

    /// Ana, registered through the cloud channel of LC_TENANT.
    fn rg_with_ana(store: &mut IdentityStore) -> String {
        let ana = rg_provision(store, LC_TENANT, "cloud", "ana@acme.com");
        let reply = rg_register(
            store,
            &ana,
            LC_TENANT,
            json!({"display_name": "Ana Perez", "email": "ana@acme.com", "phone": "",
                   "attributes": {"crm_id": "c-1"}}),
        )
        .expect("first registration");
        assert_eq!(reply["merged"], false);
        ana
    }

    #[test]
    fn register_refuses_a_tenant_that_is_not_active() {
        for (status, code) in [
            ("pending", "TENANT_PENDING"),
            ("suspended", "TENANT_SUSPENDED"),
        ] {
            let mut store = rg_store();
            let temp = rg_provision(&mut store, LC_TENANT, "slack", "U1");
            store.tenants.get_mut(LC_TENANT).unwrap().status = status.to_string();
            let err = rg_register(&mut store, &temp, LC_TENANT, json!({"email": "a@acme.com"}))
                .expect_err(status);
            assert_eq!(err, code);
            assert_eq!(store.ilks[&temp].registration_status, "temporary");
        }
        let mut store = rg_store();
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U1");
        store.tenants.get_mut(LC_TENANT).unwrap().deleted_at_ms = Some(1);
        let err = rg_register(&mut store, &temp, LC_TENANT, json!({"email": "a@acme.com"}))
            .expect_err("deleted");
        assert_eq!(err, "TENANT_DELETED");
    }

    #[test]
    fn nobody_registers_a_person_into_the_root_tenant() {
        let mut store = rg_store();
        // A root-tenant IO node still provisions whoever writes in: a temporary of the root
        // tenant, which is also where a provision without a tenant lands.
        let temp = rg_provision(&mut store, DEFAULT_ROOT_TENANT_ID, "slack", "UROOT");
        let defaulted = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "whatsapp".to_string(),
                    address: "+5491100000009".to_string(),
                    tenant_id: None,
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                None,
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect("provision without a tenant");
        let defaulted = defaulted["ilk_id"].as_str().expect("ilk_id").to_string();
        assert_eq!(store.ilks[&defaulted].tenant_id, DEFAULT_ROOT_TENANT_ID);
        // A person registered in the root tenant before the rule.
        let legacy = "ilk:66666666-6666-4666-8666-666666666666";
        store.ilks.insert(
            legacy.to_string(),
            IlkRecord {
                ilk_id: legacy.to_string(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                identification: json!({"display_name": "Legacy", "email": "legacy@acme.com"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        let new_ilk = "ilk:77777777-7777-4777-8777-777777777777";
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();

        for (ilk_id, ilk_type, email) in [
            // The temporary of a root-tenant IO node, and one provisioned without a tenant.
            (temp.as_str(), "human", "uroot@acme.com"),
            (defaulted.as_str(), "human", "wa@acme.com"),
            // A person's temporary registered as an agent is still a person.
            (temp.as_str(), "agent", "uroot@acme.com"),
            (new_ilk, "human", "new@acme.com"),
            // A merge into the person already there, and an update of that person.
            (temp.as_str(), "human", "legacy@acme.com"),
            (legacy, "human", "legacy@acme.com"),
        ] {
            let err = store
                .register_ilk(
                    IlkRegisterRequest {
                        ilk_id: ilk_id.to_string(),
                        ilk_type: ilk_type.to_string(),
                        tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                        identification: json!({"display_name": "Root", "email": email}),
                    },
                    MERGE_TTL_SECS,
                )
                .expect_err("refused");
            assert_eq!(err, "TENANT_ROOT_NOT_REGISTRABLE", "{ilk_id} as {ilk_type}");
        }
        // Nothing changed: the temporaries stay temporary, and nothing merged.
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        assert!(store.aliases.is_empty());
        assert_eq!(store.ilks[&temp].registration_status, "temporary");
    }

    #[test]
    fn nodes_still_register_into_the_root_tenant() {
        let mut store = rg_store();
        let node = "ilk:88888888-8888-4888-8888-888888888888";
        let request = |ilk_id: &str| IlkRegisterRequest {
            ilk_id: ilk_id.to_string(),
            ilk_type: "agent".to_string(),
            tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
            identification: json!({"display_name": "IO.api@motherbee", "node_name": "IO.api@motherbee"}),
        };
        let first = store
            .register_ilk(request(node), MERGE_TTL_SECS)
            .expect("base node");
        assert_eq!(first["ilk_id"], node);
        assert_eq!(first["tenant_id"], DEFAULT_ROOT_TENANT_ID);
        assert_eq!(first["registration_status"], "complete");
        // Its respawn keeps the node's ilk.
        let again = store
            .register_ilk(
                request("ilk:99999999-9999-4999-8999-999999999990"),
                MERGE_TTL_SECS,
            )
            .expect("respawn");
        assert_eq!(again["ilk_id"], node);
        // An agent a root-tenant IO node provisioned registers there too.
        let bot = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "slack".to_string(),
                    address: "UBOT".to_string(),
                    tenant_id: None,
                    ilk_type: Some("agent".to_string()),
                    scope: None,
                    phone: None,
                },
                None,
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect("provision an agent");
        let bot = bot["ilk_id"].as_str().expect("ilk_id").to_string();
        let registered = store
            .register_ilk(
                IlkRegisterRequest {
                    ilk_id: bot.clone(),
                    ilk_type: "agent".to_string(),
                    tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                    identification: json!({"display_name": "Bot"}),
                },
                MERGE_TTL_SECS,
            )
            .expect("agent");
        assert_eq!(registered["ilk_id"], bot.as_str());
        assert_eq!(store.ilks[&bot].registration_status, "complete");
    }

    #[test]
    fn register_with_a_registered_email_merges_into_that_ilk() {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        // Ana writes from WhatsApp: a new temporary ilk, registered with the same email.
        let temp = rg_provision(&mut store, LC_TENANT, "whatsapp", "+5491100000001");
        let reply = rg_register(
            &mut store,
            &temp,
            LC_TENANT,
            json!({"display_name": "Ana P", "email": "ana@acme.com", "phone": "+5491100000001",
                   "company_name": "Acme", "attributes": {"crm_id": "c-2", "plan": "pro"}}),
        )
        .expect("merge");
        assert_eq!(reply["status"], "ok");
        assert_eq!(reply["ilk_id"], ana.as_str());
        assert_eq!(reply["tenant_id"], LC_TENANT);
        assert_eq!(reply["registration_status"], "complete");
        assert_eq!(reply["merged"], true);
        assert_eq!(reply["merged_from_ilk_id"], temp.as_str());

        // The registered ilk keeps its id and its data, and only gains what it lacked.
        let registered = &store.ilks[&ana];
        assert_eq!(registered.registration_status, "complete");
        assert_eq!(registered.identification["display_name"], "Ana Perez");
        // Its phone is a channel of the person, never their identification (layer 3's §14, step
        // 2's contract, point 1).
        assert!(registered.identification.get("phone").is_none());
        assert!(registered
            .channels
            .iter()
            .any(|ch| ch.channel_type == PHONE_CHANNEL
                && ch.address == "+5491100000001"
                && ch.scope == LC_TENANT));
        assert_eq!(registered.identification["company_name"], "Acme");
        assert_eq!(
            registered.identification["attributes"],
            json!({"crm_id": "c-1", "plan": "pro"})
        );
        // The WhatsApp channel moved to her and resolves to her.
        assert!(registered
            .channels
            .iter()
            .any(|ch| ch.address == "+5491100000001"));
        assert!(store.ilks[&temp].channels.is_empty());
        let key = canonical_ich_key("whatsapp", "+5491100000001", LC_TENANT);
        assert_eq!(store.ich_lookup[&key], ana);
        // The temporary ilk stays, empty, as an alias of hers until the alias GC.
        assert_eq!(store.ilks[&temp].registration_status, "temporary");
        assert_eq!(store.ilks[&temp].identification, json!({}));
        assert_eq!(store.aliases[&temp].canonical_ilk_id, ana);
    }

    #[test]
    fn a_merge_reaches_replicas_and_full_syncs_with_the_channel_on_the_registered_ilk() {
        let mut primary = rg_store();
        let ana = rg_with_ana(&mut primary);
        let temp = rg_provision(&mut primary, LC_TENANT, "slack", "U777");
        let mut replica = primary.clone();
        rg_register(
            &mut primary,
            &temp,
            LC_TENANT,
            json!({"email": "ana@acme.com"}),
        )
        .expect("merge");

        // What the ILK_REGISTER handler replicates: both ilks, then the alias.
        for delta in [
            IdentityDelta::IlkUpsert {
                ilk: primary.ilks[&ana].clone(),
            },
            IdentityDelta::IlkUpsert {
                ilk: primary.ilks[&temp].clone(),
            },
            IdentityDelta::AliasUpsert {
                alias: primary.alias_snapshot(&temp).expect("alias"),
            },
        ] {
            replica.apply_delta(delta);
        }
        let key = canonical_ich_key("slack", "U777", LC_TENANT);
        assert_eq!(replica.ich_lookup[&key], ana);
        assert_eq!(replica.aliases[&temp].canonical_ilk_id, ana);

        // A cold replica rebuilds its lookup from the ilks: only Ana holds the channel.
        let rebuilt = IdentityStore::from_full_sync_chunks(
            &primary.build_full_sync_chunks(2, IDENTITY_FULL_SYNC_CHUNK_BYTES),
        )
        .expect("full sync");
        assert_eq!(rebuilt.ich_lookup[&key], ana);
        let holders = rebuilt
            .ilks
            .values()
            .filter(|ilk| ilk.channels.iter().any(|ch| ch.address == "U777"))
            .count();
        assert_eq!(holders, 1);
    }

    #[test]
    fn a_registered_email_that_cannot_merge_is_a_duplicate_and_changes_nothing() {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        // A complete ilk does not give up its channels.
        let bob = rg_provision(&mut store, LC_TENANT, "slack", "UBOB");
        rg_register(
            &mut store,
            &bob,
            LC_TENANT,
            json!({"email": "bob@acme.com"}),
        )
        .expect("bob");
        // A merge never moves a channel to another tenant.
        let foreign = rg_provision(&mut store, OTHER_TENANT, "slack", "UFOREIGN");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();

        for (ilk_id, why) in [
            (bob.as_str(), "complete ilk"),
            (foreign.as_str(), "temporary ilk of another tenant"),
            ("ilk:99999999-9999-4999-8999-999999999999", "new ilk"),
        ] {
            let err = rg_register(
                &mut store,
                ilk_id,
                LC_TENANT,
                json!({"email": "ana@acme.com"}),
            )
            .expect_err(why);
            assert_eq!(err, "DUPLICATE_EMAIL", "{why}");
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        assert!(store.aliases.is_empty());
        assert_eq!(store.ilks[&ana].channels.len(), 1);
    }

    #[test]
    fn the_same_email_in_another_tenant_is_another_person() {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        let other = rg_provision(&mut store, OTHER_TENANT, "slack", "U2");
        let reply = rg_register(
            &mut store,
            &other,
            OTHER_TENANT,
            json!({"email": "ana@acme.com"}),
        )
        .expect("other tenant");
        assert_eq!(reply["ilk_id"], other.as_str());
        assert_eq!(reply["merged"], false);
        assert_eq!(store.ilks[&other].registration_status, "complete");
        assert_eq!(store.ilks[&ana].channels.len(), 1);
    }

    #[test]
    fn a_marked_ilk_reserves_its_email_only_in_its_tenant() {
        let mut store = rg_store();
        let gone = rg_provision(&mut store, OTHER_TENANT, "slack", "UGONE");
        rg_register(
            &mut store,
            &gone,
            OTHER_TENANT,
            json!({"email": "zoe@acme.com"}),
        )
        .expect("register");
        store.delete_ilk(lc_ilk(&gone), 5).expect("mark");

        // Reserved in its own tenant...
        let again = rg_provision(&mut store, OTHER_TENANT, "slack", "UAGAIN");
        let err = rg_register(
            &mut store,
            &again,
            OTHER_TENANT,
            json!({"email": "zoe@acme.com"}),
        )
        .expect_err("reserved");
        assert_eq!(err, "ILK_DELETED");
        // ...and free in any other.
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "UZOE");
        let reply = rg_register(
            &mut store,
            &temp,
            LC_TENANT,
            json!({"email": "zoe@acme.com"}),
        )
        .expect("free in another tenant");
        assert_eq!(reply["ilk_id"], temp.as_str());
    }

    #[test]
    fn registering_the_ilk_itself_replaces_its_identification() {
        // The explicit update: last write wins, unlike the merge, which only fills gaps.
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        let reply = rg_register(
            &mut store,
            &ana,
            LC_TENANT,
            json!({"display_name": "Ana Maria", "email": "ana@acme.com"}),
        )
        .expect("update");
        assert_eq!(reply["ilk_id"], ana.as_str());
        assert_eq!(reply["merged"], false);
        assert_eq!(
            store.ilks[&ana].identification,
            json!({"display_name": "Ana Maria", "email": "ana@acme.com"})
        );
    }

    #[test]
    fn node_registration_is_untouched_by_the_email_merge() {
        let mut store = rg_store();
        let node = "ilk:33333333-3333-4333-8333-333333333333";
        let request = |ilk_id: &str| IlkRegisterRequest {
            ilk_id: ilk_id.to_string(),
            ilk_type: "agent".to_string(),
            tenant_id: LC_TENANT.to_string(),
            identification: json!({"display_name": "AI.bot@motherbee", "node_name": "AI.bot@motherbee"}),
        };
        let first = store
            .register_ilk(request(node), MERGE_TTL_SECS)
            .expect("node");
        assert_eq!(first["ilk_id"], node);
        assert_eq!(first["merged"], false);
        // A respawn under another requested id keeps the node's ilk (node_name match).
        let again = store
            .register_ilk(
                request("ilk:44444444-4444-4444-8444-444444444444"),
                MERGE_TTL_SECS,
            )
            .expect("respawn");
        assert_eq!(again["ilk_id"], node);
        assert_eq!(again["merged"], false);
        assert!(store.aliases.is_empty());
    }

    #[test]
    fn add_channel_merge_moves_the_channels_and_validates_before_it_mutates() {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U9");
        let request = |merge_from: &str| IlkAddChannelRequest {
            ilk_id: ana.clone(),
            channel: ChannelInput {
                ich_id: "ich:55555555-5555-4555-8555-555555555555".to_string(),
                channel_type: "email".to_string(),
                address: "ana@mail.com".to_string(),
                scope: None,
            },
            merge_from_ilk_id: Some(merge_from.to_string()),
            change_reason: None,
        };

        // A bad merge source leaves everything as it was.
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        let err = store
            .add_channel(request(&ana), None, MERGE_TTL_SECS, TEST_CLOUD_RELAY)
            .expect_err("an ilk cannot merge into itself");
        assert_eq!(err, "INVALID_MERGE_SOURCE");
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        // A good one moves the temporary ilk's channels.
        store
            .add_channel(request(&temp), None, MERGE_TTL_SECS, TEST_CLOUD_RELAY)
            .expect("merge");
        assert!(store.ilks[&temp].channels.is_empty());
        let channels = &store.ilks[&ana].channels;
        assert!(channels.iter().any(|ch| ch.address == "U9"));
        assert!(channels.iter().any(|ch| ch.address == "ana@mail.com"));
        assert_eq!(store.aliases[&temp].canonical_ilk_id, ana);
    }

    #[test]
    fn a_registrations_phone_is_a_channel_of_the_person() {
        let mut store = rg_store();
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U7");
        rg_register(
            &mut store,
            &temp,
            LC_TENANT,
            json!({"display_name": "Eva", "email": "eva@acme.com", "phone": "+54 11 4444-0001"}),
        )
        .expect("registered");
        let eva = &store.ilks[&temp];
        assert!(eva.identification.get("phone").is_none());
        assert_eq!(person_phones(eva), vec!["+541144440001".to_string()]);
        let key = canonical_ich_key(PHONE_CHANNEL, "+541144440001", LC_TENANT);
        assert_eq!(store.ich_lookup.get(&key), Some(&temp));
        // Registered again with another phone: it is added, and none is removed.
        rg_register(
            &mut store,
            &temp,
            LC_TENANT,
            json!({"display_name": "Eva", "email": "eva@acme.com", "phone": "+54 11 4444-0002"}),
        )
        .expect("registered again");
        assert_eq!(
            person_phones(&store.ilks[&temp]),
            vec!["+541144440001".to_string(), "+541144440002".to_string()]
        );
        // Another person's phone, or no phone, refuses the registration before anything changes.
        let other = rg_provision(&mut store, LC_TENANT, "slack", "U8");
        let taken = rg_register(
            &mut store,
            &other,
            LC_TENANT,
            json!({"display_name": "Leo", "email": "leo@acme.com", "phone": "+541144440001"}),
        )
        .unwrap_err();
        assert!(taken.contains(ADDRESS_TAKEN), "{taken}");
        assert_eq!(store.ilks[&other].registration_status, "temporary");
        let bad = rg_register(
            &mut store,
            &other,
            LC_TENANT,
            json!({"display_name": "Leo", "email": "leo@acme.com", "phone": "anytime"}),
        )
        .unwrap_err();
        assert!(bad.contains("INVALID_IDENTIFICATION"), "{bad}");
        assert_eq!(store.ilks[&other].registration_status, "temporary");
    }

    /// FINDINGS A-495: a Fluxbee Cloud account's provision carries the registration's phone, and a
    /// phone another person of the tenant holds refuses the account (ADDRESS_TAKEN) before anything
    /// is created; one that is no phone, too (INVALID_REQUEST). The person the email already names
    /// may hold it. Nothing writes it here: the registration does.
    #[test]
    fn a_cloud_accounts_provision_refuses_a_taken_phone_before_anything_is_created() {
        let mut store = rg_store();
        let eva = rg_provision(&mut store, LC_TENANT, "slack", "U7");
        rg_register(
            &mut store,
            &eva,
            LC_TENANT,
            json!({"display_name": "Eva", "email": "eva@acme.com", "phone": "+54 11 4444-0001"}),
        )
        .expect("registered");
        let account = |address: &str, phone: &str| IlkProvisionRequest {
            ich_id: format!("ich:{}", Uuid::new_v4()),
            channel_type: "cloud".to_string(),
            address: address.to_string(),
            tenant_id: Some(LC_TENANT.to_string()),
            ilk_type: None,
            scope: Some(INSTALLATION_SCOPE.to_string()),
            phone: Some(phone.to_string()),
        };
        let before = store.ilks.len();
        let taken = store
            .provision_temporary_ilk(
                account("leo@acme.com", "+54 11 4444 0001"),
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .unwrap_err();
        assert!(taken.starts_with(&format!("{ADDRESS_TAKEN}|")), "{taken}");
        let bad = store
            .provision_temporary_ilk(
                account("leo@acme.com", "anytime"),
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .unwrap_err();
        assert!(
            bad.starts_with("INVALID_REQUEST|phone is no phone"),
            "{bad}"
        );
        assert_eq!(store.ilks.len(), before, "nothing created");
        // Eva's own email, with her own phone: her account is provisioned.
        let (ok, _) = store
            .provision_temporary_ilk(
                account("eva@acme.com", "+541144440001"),
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .expect("her own phone");
        assert_eq!(ok["status"], "ok");
        // A free phone: provisioned, and not written.
        let (leo, _) = store
            .provision_temporary_ilk(
                account("leo@acme.com", "+541144440009"),
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .expect("a free phone");
        let leo = leo["ilk_id"].as_str().expect("ilk").to_string();
        assert!(person_phones(&store.ilks[&leo]).is_empty());
        // Only a Fluxbee Cloud account's provision carries a phone.
        let mut io = account("U9", "+541144440010");
        io.channel_type = "slack".to_string();
        io.scope = None;
        let refused = store
            .provision_temporary_ilk(io, None, TEST_CLOUD_RELAY)
            .unwrap_err();
        assert!(refused.starts_with("INVALID_REQUEST|"), "{refused}");
    }

    #[test]
    fn fill_missing_identification_never_overwrites_a_value() {
        let mut target = json!({"display_name": "Ana", "phone": null, "company_name": "  ",
                                "attributes": {"crm_id": "c-1"}, "tags": []});
        fill_missing_identification(
            &mut target,
            &json!({"display_name": "Other", "phone": "+54", "company_name": "Acme",
                    "attributes": {"crm_id": "c-2", "plan": "pro"}, "tags": ["vip"], "email": ""}),
        );
        assert_eq!(
            target,
            json!({"display_name": "Ana", "phone": "+54", "company_name": "Acme",
                   "attributes": {"crm_id": "c-1", "plan": "pro"}, "tags": ["vip"]})
        );
        let mut empty = Value::Null;
        fill_missing_identification(&mut empty, &json!({"email": "ana@acme.com"}));
        assert_eq!(empty, json!({"email": "ana@acme.com"}));
    }

    // ---- an orchestrator acts only on its own hive's nodes (control-path hardening §4) ----

    const OS_W1_NODE: &str = "ilk:a1a1a1a1-a1a1-4a1a-8a1a-a1a1a1a1a1a1";
    const OS_W2_NODE: &str = "ilk:a2a2a2a2-a2a2-4a2a-8a2a-a2a2a2a2a2a2";
    const OS_NEW_ILK: &str = "ilk:a3a3a3a3-a3a3-4a3a-8a3a-a3a3a3a3a3a3";
    const OS_WORKER1: &str = "SY.orchestrator@worker1";

    /// The ILK_REGISTER an orchestrator sends for a node it runs (`ensure_node_identity_registered`).
    fn os_node_request(ilk_id: &str, node_name: &str) -> IlkRegisterRequest {
        IlkRegisterRequest {
            ilk_id: ilk_id.to_string(),
            ilk_type: "agent".to_string(),
            tenant_id: LC_TENANT.to_string(),
            identification: json!({"display_name": node_name, "node_name": node_name,
                                   "runtime": "ai.generic", "runtime_version": "1.0.0"}),
        }
    }

    /// Ana (a person of LC_TENANT), and the node `AI.bot` on worker1 and on worker2.
    fn os_store() -> (IdentityStore, String) {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        for (ilk_id, node_name) in [
            (OS_W1_NODE, "AI.bot@worker1"),
            (OS_W2_NODE, "AI.bot@worker2"),
        ] {
            store
                .register_ilk(os_node_request(ilk_id, node_name), MERGE_TTL_SECS)
                .expect("node");
        }
        (store, ana)
    }

    fn os_register(ilk_id: &str, ilk_type: &str, identification: Value) -> Value {
        json!({"ilk_id": ilk_id, "ilk_type": ilk_type, "tenant_id": LC_TENANT,
               "identification": identification})
    }

    fn os_check(
        store: &IdentityStore,
        action: &str,
        payload: &Value,
        caller: &str,
    ) -> Result<(), Value> {
        authorize_orchestrator_ilk_scope(store, action, payload, Some(caller))
    }

    #[test]
    fn an_orchestrator_registers_only_its_own_hive_nodes() {
        let (store, ana) = os_store();
        // A new node of its hive, its respawn, and a requested id its node name overrides: the
        // registration lands on the name's holder, worker1's node.
        for payload in [
            os_register(OS_NEW_ILK, "agent", json!({"node_name": "AI.new@worker1"})),
            os_register(OS_NEW_ILK, "agent", json!({"node_name": "AI.bot@worker1"})),
            os_register(OS_W2_NODE, "agent", json!({"node_name": "AI.bot@worker1"})),
        ] {
            assert!(
                os_check(&store, MSG_ILK_REGISTER, &payload, OS_WORKER1).is_ok(),
                "{payload}"
            );
        }
        let mut written = store.clone();
        let reply = written
            .register_ilk(
                os_node_request(OS_W2_NODE, "AI.bot@worker1"),
                MERGE_TTL_SECS,
            )
            .expect("respawn");
        assert_eq!(reply["ilk_id"], OS_W1_NODE);
        assert_eq!(written.ilks[OS_W2_NODE], store.ilks[OS_W2_NODE]);

        for (payload, why) in [
            (
                os_register(OS_NEW_ILK, "agent", json!({"node_name": "AI.new@worker2"})),
                "another hive's node",
            ),
            (
                os_register(OS_NEW_ILK, "agent", json!({"node_name": "AI.new@worker10"})),
                "a hive whose name only starts like its own",
            ),
            (
                os_register(OS_NEW_ILK, "agent", json!({"node_name": "AI.new"})),
                "a node name without a hive",
            ),
            (
                os_register(
                    OS_NEW_ILK,
                    "agent",
                    json!({"display_name": "AI.new@worker1"}),
                ),
                "no node name",
            ),
            (
                os_register(OS_NEW_ILK, "human", json!({"node_name": "AI.new@worker1"})),
                "a person's type",
            ),
            (
                os_register(&ana, "agent", json!({"node_name": "AI.taken@worker1"})),
                "a person's ILK",
            ),
            (
                os_register(
                    OS_W2_NODE,
                    "agent",
                    json!({"node_name": "AI.taken@worker1"}),
                ),
                "another hive's node ILK",
            ),
        ] {
            let err = os_check(&store, MSG_ILK_REGISTER, &payload, OS_WORKER1).expect_err(why);
            assert_eq!(err["error_code"], "UNAUTHORIZED", "{why}");
        }
        // What the check stops: on its own, register_ilk writes over the ILK it is given.
        let mut unchecked = store.clone();
        unchecked
            .register_ilk(os_node_request(&ana, "AI.taken@worker1"), MERGE_TTL_SECS)
            .expect("the store alone takes the person's ILK");
        assert_eq!(unchecked.ilks[&ana].ilk_type, "agent");

        // Every other caller passes: the table decides for them.
        let person = os_register(&ana, "human", json!({"email": "ana@acme.com"}));
        for caller in ["SY.frontdesk.gov@motherbee", "SY.identity@motherbee"] {
            assert!(
                os_check(&store, MSG_ILK_REGISTER, &person, caller).is_ok(),
                "{caller}"
            );
        }
    }

    #[test]
    fn an_orchestrator_updates_deletes_and_purges_only_its_own_hive_nodes() {
        let (mut store, ana) = os_store();
        store
            .register_ilk(
                os_node_request(OS_NEW_ILK, "AI.gone@worker1"),
                MERGE_TTL_SECS,
            )
            .expect("node");
        store.delete_ilk(lc_ilk(OS_NEW_ILK), 5).expect("mark");
        let missing = "ilk:a4a4a4a4-a4a4-4a4a-8a4a-a4a4a4a4a4a4";

        for action in [MSG_ILK_UPDATE, MSG_ILK_DELETE, MSG_ILK_PURGE] {
            let check = |ilk_id: &str, caller: &str| {
                os_check(&store, action, &json!({"ilk_id": ilk_id}), caller)
            };
            // Its own nodes, marked or not. An ILK that does not exist goes on to its handler.
            for ilk_id in [OS_W1_NODE, OS_NEW_ILK, missing] {
                assert!(check(ilk_id, OS_WORKER1).is_ok(), "{action} {ilk_id}");
            }
            for ilk_id in [OS_W2_NODE, ana.as_str()] {
                let err = check(ilk_id, OS_WORKER1).expect_err(action);
                assert_eq!(err["error_code"], "UNAUTHORIZED", "{action} {ilk_id}");
            }
            assert!(
                check(OS_W2_NODE, "SY.orchestrator@worker2").is_ok(),
                "{action}"
            );
            // SY.admin keeps its reach: the operator's and Fluxbee Cloud's actions.
            for ilk_id in [OS_W2_NODE, ana.as_str()] {
                assert!(
                    check(ilk_id, "SY.admin@motherbee").is_ok(),
                    "{action} {ilk_id}"
                );
            }
        }
        // Not found answers as before.
        let update = IlkUpdateRequest {
            ilk_id: missing.to_string(),
            add_channels: Vec::new(),
            change_reason: None,
        };
        assert_eq!(
            store.update_ilk(update).expect_err("missing"),
            "ILK_NOT_FOUND"
        );
        assert_eq!(
            store.delete_ilk(lc_ilk(missing), 6).expect_err("missing"),
            "ILK_NOT_FOUND"
        );
        assert_eq!(
            lc_code(store.purge_ilk(lc_ilk(missing)).expect_err("missing")),
            "ILK_NOT_FOUND"
        );
    }

    /// The orchestrator's own calls for a node it launches on its hive, as it sends them
    /// (`ensure_node_identity_registered`, `apply_node_identity_update`, then the spawn rollback
    /// `delete_node_ilk_for_spawn_rollback`), pass the check and apply.
    #[test]
    fn an_orchestrators_spawn_and_its_rollback_on_its_own_hive_pass() {
        let mut store = rg_store();
        let register = json!({
            "ilk_id": OS_NEW_ILK, "ilk_type": "agent", "tenant_id": LC_TENANT,
            "identification": {"display_name": "AI.support@worker1",
                               "node_name": "AI.support@worker1",
                               "runtime": "ai.generic", "runtime_version": "1.0.0"}
        });
        assert!(os_check(&store, MSG_ILK_REGISTER, &register, OS_WORKER1).is_ok());
        let registered = store
            .register_ilk(
                serde_json::from_value(register).expect("request"),
                MERGE_TTL_SECS,
            )
            .expect("register");
        let ilk_id = registered["ilk_id"].as_str().expect("ilk_id").to_string();

        let update = json!({
            "ilk_id": ilk_id,
            "add_channels": [{"ich_id": format!("ich:{}", Uuid::new_v4()), "type": "slack",
                              "address": "UBOT"}],
            "change_reason": "spawn"
        });
        assert!(os_check(&store, MSG_ILK_UPDATE, &update, OS_WORKER1).is_ok());
        store
            .update_ilk(serde_json::from_value(update).expect("request"))
            .expect("update");

        let target = json!({"ilk_id": ilk_id});
        assert!(os_check(&store, MSG_ILK_DELETE, &target, OS_WORKER1).is_ok());
        store
            .delete_ilk(serde_json::from_value(target.clone()).expect("request"), 7)
            .expect("mark");
        assert!(os_check(&store, MSG_ILK_PURGE, &target, OS_WORKER1).is_ok());
        store
            .purge_ilk(serde_json::from_value(target).expect("request"))
            .expect("purge");
        assert!(!store.ilks.contains_key(&ilk_id));
    }

    // ---- only an email the channel vouches for identifies a person (hardening §7, A-42) ----

    #[test]
    fn a_claimed_email_completes_without_merging_into_the_person_who_holds_it() {
        let mut store = rg_store();
        let ana = rg_with_ana(&mut store);
        let ana_before = store.ilks[&ana].clone();
        // Someone writes from WhatsApp and types Ana's email: the frontdesk sends it as claimed.
        let temp = rg_provision(&mut store, LC_TENANT, "whatsapp", "+5491100000002");
        let reply = rg_register(
            &mut store,
            &temp,
            LC_TENANT,
            json!({"display_name": "Not Ana", "email": null, "claimed_email": "ana@acme.com"}),
        )
        .expect("a claimed email completes");
        assert_eq!(reply["ilk_id"], temp.as_str());
        assert_eq!(reply["merged"], false);
        assert_eq!(reply["registration_status"], "complete");
        assert!(reply.get("merged_from_ilk_id").is_none());

        // Ana is untouched, and the email is still hers alone.
        assert_eq!(store.ilks[&ana], ana_before);
        assert!(store.aliases.is_empty());
        assert_eq!(
            store.ilk_holding_email(LC_TENANT, "ana@acme.com", false),
            Some(ana)
        );
        // The WhatsApp channel stays with the new person, whose claim is stored and returned.
        let key = canonical_ich_key("whatsapp", "+5491100000002", LC_TENANT);
        assert_eq!(store.ich_lookup[&key], temp);
        let read = store.get_ilk_payload(&temp, None).expect("read");
        assert_eq!(read["ilk"]["registration_status"], "complete");
        assert_eq!(
            read["ilk"]["identification"]["claimed_email"],
            "ana@acme.com"
        );
    }

    #[test]
    fn a_claimed_email_gets_the_same_answer_whether_or_not_someone_holds_it() {
        let mut store = rg_store();
        rg_with_ana(&mut store);
        let known = rg_provision(&mut store, LC_TENANT, "slack", "UKNOWN");
        let unknown = rg_provision(&mut store, LC_TENANT, "slack", "UUNKNOWN");
        let mut answer = |ilk_id: &str, claimed: &str| {
            let mut reply = rg_register(
                &mut store,
                ilk_id,
                LC_TENANT,
                json!({"display_name": "Someone", "claimed_email": claimed}),
            )
            .expect("completes");
            assert_eq!(reply["ilk_id"], ilk_id);
            reply["ilk_id"] = Value::Null;
            reply
        };
        let held = answer(&known, "ana@acme.com");
        let free = answer(&unknown, "nobody@acme.com");
        assert_eq!(held, free);
    }

    #[test]
    fn a_claimed_email_is_neither_unique_nor_reserved() {
        let mut store = rg_store();
        // A marked person keeps their vouched email reserved in the tenant...
        let gone = rg_provision(&mut store, LC_TENANT, "slack", "UGONE");
        rg_register(
            &mut store,
            &gone,
            LC_TENANT,
            json!({"email": "zoe@acme.com"}),
        )
        .expect("register");
        store.delete_ilk(lc_ilk(&gone), 5).expect("mark");
        // ...which no claim of it runs into, and two people may claim one email.
        let mut claimants = Vec::new();
        for address in ["U1", "U2"] {
            let temp = rg_provision(&mut store, LC_TENANT, "slack", address);
            rg_register(
                &mut store,
                &temp,
                LC_TENANT,
                json!({"display_name": address, "claimed_email": "zoe@acme.com"}),
            )
            .expect("a claim is never reserved or a duplicate");
            claimants.push(temp);
        }
        // Nor is a claimant held back from a tenant where someone holds the email, or a restore.
        let bob = rg_provision(&mut store, OTHER_TENANT, "slack", "UBOB");
        rg_register(
            &mut store,
            &bob,
            OTHER_TENANT,
            json!({"email": "zoe@acme.com"}),
        )
        .expect("bob");
        let request = IlkSetTenantRequest {
            ilk_id: claimants[0].clone(),
            tenant_id: OTHER_TENANT.to_string(),
            on_behalf_of: None,
        };
        store
            .set_ilk_tenant(&request, "operator")
            .expect("a claim does not collide");
        store.delete_ilk(lc_ilk(&claimants[1]), 6).expect("mark");
        store.restore_ilk(lc_ilk(&claimants[1])).expect("restore");
    }

    // ---- every id in its one canonical spelling ----

    /// Other spellings of a canonical id that `Uuid::parse_str` would accept, or that differ only
    /// around it. The database stores each one as the same uuid.
    fn other_spellings(canonical: &str) -> Vec<String> {
        let (prefix, uuid) = canonical.split_once(':').expect("prefixed id");
        [
            format!("{prefix}:{}", uuid.to_uppercase()),
            format!("{prefix}:{}", uuid.replace('-', "")),
            format!("{prefix}:{{{uuid}}}"),
            format!("{prefix}:urn:uuid:{uuid}"),
            format!(" {canonical}"),
            format!("{}:{uuid}", prefix.to_uppercase()),
        ]
        .into_iter()
        .filter(|spelling| spelling != canonical)
        .collect()
    }

    #[test]
    fn an_id_in_another_spelling_names_no_record() {
        let (mut store, ana) = os_store();
        let before = store.ilks.clone();
        // A person, and another hive's node: what such an id would have overwritten in the
        // database (its upsert normalizes the uuid).
        for victim in [ana.as_str(), OS_W2_NODE] {
            for spelling in other_spellings(victim) {
                assert!(parse_prefixed_uuid(&spelling, "ilk").is_err(), "{spelling}");
                let err = store
                    .register_ilk(os_node_request(&spelling, "AI.x@worker1"), MERGE_TTL_SECS)
                    .expect_err(&spelling);
                assert_eq!(err, "INVALID_REQUEST", "{spelling}");
                let update = IlkUpdateRequest {
                    ilk_id: spelling.clone(),
                    add_channels: Vec::new(),
                    change_reason: None,
                };
                assert_eq!(
                    store.update_ilk(update).expect_err(&spelling),
                    "INVALID_REQUEST"
                );
                for err in [
                    store.delete_ilk(lc_ilk(&spelling), 1).map(|_| ()),
                    store.purge_ilk(lc_ilk(&spelling)).map(|_| ()),
                ] {
                    assert_eq!(lc_code(err.expect_err(&spelling)), "INVALID_REQUEST");
                }
                // A merge source too.
                let merge = IlkAddChannelRequest {
                    ilk_id: ana.clone(),
                    channel: ChannelInput {
                        ich_id: format!("ich:{}", Uuid::new_v4()),
                        channel_type: "slack".to_string(),
                        address: format!("U-{spelling}"),
                        scope: None,
                    },
                    merge_from_ilk_id: Some(spelling.clone()),
                    change_reason: None,
                };
                assert_eq!(
                    store
                        .add_channel(merge, None, MERGE_TTL_SECS, TEST_CLOUD_RELAY)
                        .expect_err(&spelling),
                    "INVALID_REQUEST"
                );
                // The orchestrator's gate refuses it before any handler does.
                let payload = os_register(&spelling, "agent", json!({"node_name": "AI.x@worker1"}));
                let err =
                    os_check(&store, MSG_ILK_REGISTER, &payload, OS_WORKER1).expect_err(&spelling);
                assert_eq!(err["error_code"], "UNAUTHORIZED", "{spelling}");
            }
        }
        assert_eq!(store.ilks, before);

        // A tenant or a channel id in another spelling as well.
        let tenant = LC_TENANT.replace('-', "");
        let register = IlkRegisterRequest {
            tenant_id: tenant.clone(),
            ..os_node_request(OS_NEW_ILK, "AI.y@worker1")
        };
        assert_eq!(
            store
                .register_ilk(register, MERGE_TTL_SECS)
                .expect_err("tenant"),
            "INVALID_REQUEST"
        );
        let canonical_ich = format!("ich:{}", Uuid::new_v4());
        for (tenant_id, ich_id) in [
            (tenant, canonical_ich.clone()),
            (LC_TENANT.to_string(), canonical_ich.to_uppercase()),
        ] {
            let provision = IlkProvisionRequest {
                ich_id,
                channel_type: "slack".to_string(),
                address: "USPELL".to_string(),
                tenant_id: Some(tenant_id),
                ilk_type: None,
                scope: None,
                phone: None,
            };
            let err = store
                .provision_temporary_ilk(provision, None, TEST_CLOUD_RELAY)
                .expect_err("spelling");
            assert_eq!(err, "INVALID_REQUEST");
        }
        assert_eq!(store.ilks, before);
    }

    // ---- a channel names one ILK: nothing takes it over ----

    /// A complete person of LC_TENANT holding (slack, `address`).
    fn ic_person(store: &mut IdentityStore, address: &str) -> String {
        let ilk = rg_provision(store, LC_TENANT, "slack", address);
        rg_register(store, &ilk, LC_TENANT, json!({"display_name": address})).expect("person");
        ilk
    }

    fn ic_add(ilk_id: &str, address: &str) -> IlkUpdateRequest {
        IlkUpdateRequest {
            ilk_id: ilk_id.to_string(),
            add_channels: vec![ChannelInput {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: "slack".to_string(),
                address: address.to_string(),
                scope: None,
            }],
            change_reason: None,
        }
    }

    #[test]
    fn nothing_takes_over_a_channel_another_ilk_holds() {
        let (mut store, _) = os_store();
        let ana = ic_person(&mut store, "U_ANA");
        let key = canonical_ich_key("slack", "U_ANA", LC_TENANT);
        let bob = ic_person(&mut store, "U_BOB");

        // An orchestrator's node (spawned in Ana's tenant) adds her Slack id, in any letter case.
        for address in ["U_ANA", "u_ana"] {
            let err = store
                .update_ilk(ic_add(OS_W1_NODE, address))
                .expect_err(address);
            assert_eq!(err, "ICH_CONFLICT");
        }
        // An IO node names it for another person.
        let add = IlkAddChannelRequest {
            ilk_id: bob.clone(),
            channel: ChannelInput {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: "slack".to_string(),
                address: "U_ANA".to_string(),
                scope: None,
            },
            merge_from_ilk_id: None,
            change_reason: None,
        };
        let err = store
            .add_channel(
                add,
                Some("IO.slack@worker1"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("held");
        assert_eq!(err, "ICH_CONFLICT");
        // Provisioning finds the holder, as always.
        let found = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "slack".to_string(),
                    address: "U_ANA".to_string(),
                    tenant_id: Some(LC_TENANT.to_string()),
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                Some("IO.slack@worker1"),
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok)
            .expect("provision");
        assert_eq!(found["ilk_id"], ana.as_str());
        assert_eq!(found["created"], false);
        assert_eq!(store.ich_lookup[&key], ana);

        // What still works: a node's own new channel, and adding it again.
        store
            .update_ilk(ic_add(OS_W1_NODE, "UBOT"))
            .expect("its own");
        let again = IlkUpdateRequest {
            ilk_id: OS_W1_NODE.to_string(),
            add_channels: store.ilks[OS_W1_NODE]
                .channels
                .iter()
                .map(|held| ChannelInput {
                    ich_id: held.ich_id.clone(),
                    channel_type: held.channel_type.clone(),
                    address: held.address.clone(),
                    scope: None,
                })
                .collect(),
            change_reason: None,
        };
        store.update_ilk(again).expect("again");
        // The merge of a temporary into a person: the channel the temporary holds moves.
        let temp = rg_provision(&mut store, LC_TENANT, "whatsapp", "+5491100000003");
        let held = store.ilks[&temp].channels[0].clone();
        let merge = IlkAddChannelRequest {
            ilk_id: ana.clone(),
            channel: ChannelInput {
                ich_id: held.ich_id.clone(),
                channel_type: held.channel_type.clone(),
                address: held.address.clone(),
                scope: None,
            },
            merge_from_ilk_id: Some(temp.clone()),
            change_reason: None,
        };
        store
            .add_channel(
                merge,
                Some("IO.wapp@worker1"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect("merge");
        let moved = canonical_ich_key("whatsapp", "+5491100000003", LC_TENANT);
        assert_eq!(store.ich_lookup[&moved], ana);
        assert_eq!(store.ich_lookup[&key], ana);
    }

    #[test]
    fn a_marked_ilk_keeps_its_channel_until_purged_and_a_respawn_takes_it_back() {
        let mut store = rg_store();
        let first = "ilk:b1b1b1b1-b1b1-4b1b-8b1b-b1b1b1b1b1b1";
        let respawn = "ilk:b2b2b2b2-b2b2-4b2b-8b2b-b2b2b2b2b2b2";
        let other = "ilk:b3b3b3b3-b3b3-4b3b-8b3b-b3b3b3b3b3b3";
        for (ilk_id, node_name) in [(first, "AI.relay@worker1"), (other, "AI.other@worker1")] {
            store
                .register_ilk(os_node_request(ilk_id, node_name), MERGE_TTL_SECS)
                .expect("node");
        }
        store
            .update_ilk(ic_add(first, "URELAY"))
            .expect("its channel");
        store.delete_ilk(lc_ilk(first), 5).expect("mark");
        // Reserved while marked: nobody else takes it.
        let err = store
            .update_ilk(ic_add(other, "URELAY"))
            .expect_err("reserved");
        assert_eq!(err, "ILK_DELETED");
        // Purged, the node respawns under a new ILK and takes its channel again.
        store.purge_ilk(lc_ilk(first)).expect("purge");
        store
            .register_ilk(os_node_request(respawn, "AI.relay@worker1"), MERGE_TTL_SECS)
            .expect("respawn");
        store
            .update_ilk(ic_add(respawn, "URELAY"))
            .expect("the respawn takes it");
        let key = canonical_ich_key("slack", "URELAY", LC_TENANT);
        assert_eq!(store.ich_lookup[&key], respawn);
    }

    // ---- only a person has an email ----

    #[test]
    fn only_a_persons_registration_carries_an_email() {
        let mut store = rg_store();
        for key in ["email", "claimed_email"] {
            let mut request = os_node_request(OS_NEW_ILK, "AI.squat@worker1");
            request.identification[key] = json!("ana@acme.com");
            let err = store.register_ilk(request, MERGE_TTL_SECS).expect_err(key);
            assert_eq!(lc_code(err.clone()), "INVALID_IDENTIFICATION", "{key}");
            let reply = op_error_payload(&err, "failed to register ilk");
            assert_eq!(reply["error_code"], "INVALID_IDENTIFICATION");
        }
        assert!(!store.ilks.contains_key(OS_NEW_ILK));
        // An empty value carries no email, and a person still registers with one.
        let mut request = os_node_request(OS_NEW_ILK, "AI.fine@worker1");
        request.identification["email"] = Value::Null;
        request.identification["claimed_email"] = json!("  ");
        store
            .register_ilk(request, MERGE_TTL_SECS)
            .expect("no email");
        let ana = rg_provision(&mut store, LC_TENANT, "slack", "U1");
        rg_register(
            &mut store,
            &ana,
            LC_TENANT,
            json!({"email": "ana@acme.com"}),
        )
        .expect("a person");
    }

    type SyncHalves = (
        BufReader<tokio::net::tcp::OwnedReadHalf>,
        tokio::net::tcp::OwnedWriteHalf,
    );

    /// A connected loopback pair: (the primary's end, the replica's end).
    async fn sync_link() -> (SyncHalves, SyncHalves) {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let (replica, primary) = tokio::join!(TcpStream::connect(addr), listener.accept());
        let (p_read, p_write) = primary.expect("accept").0.into_split();
        let (r_read, r_write) = replica.expect("connect").into_split();
        (
            (BufReader::new(p_read), p_write),
            (BufReader::new(r_read), r_write),
        )
    }

    fn ilk_delete_envelope(seq: u64) -> IdentityDeltaEnvelope {
        IdentityDeltaEnvelope {
            version: IDENTITY_SYNC_VERSION,
            operation: SYNC_OP_DELTA.to_string(),
            seq,
            delta: IdentityDelta::IlkDelete {
                ilk_id: "ilk:00000000-0000-0000-0000-0000000000aa".to_string(),
            },
        }
    }

    async fn next_frame(reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Value {
        let mut line = String::new();
        let n = time::timeout(
            Duration::from_secs(5),
            read_capped_line(reader, &mut line, MAX_SYNC_LINE_BYTES),
        )
        .await
        .expect("a frame within 5 s")
        .expect("read a frame");
        assert!(n > 0, "the stream closed");
        serde_json::from_str(line.trim()).expect("a JSON frame")
    }

    #[test]
    fn registering_a_subscriber_drops_the_ones_whose_stream_ended() {
        let mut subscribers = Vec::new();
        let (live, _live_rx) = mpsc::channel(1);
        let (dead, dead_rx) = mpsc::channel(1);
        subscribers.push(live);
        subscribers.push(dead);
        drop(dead_rx);
        let (new, _new_rx) = mpsc::channel(1);
        register_delta_subscriber(&mut subscribers, new);
        assert_eq!(subscribers.len(), 2);
        assert!(subscribers.iter().all(|tx| !tx.is_closed()));
    }

    #[tokio::test]
    async fn primary_heartbeats_a_quiet_subscription_and_still_delivers_deltas() {
        let ((p_reader, p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
        let (tx, rx) = mpsc::channel(4);
        let primary = tokio::spawn(serve_delta_subscriber(
            p_reader,
            p_writer,
            rx,
            Duration::from_millis(50),
        ));

        assert_eq!(
            next_frame(&mut r_reader).await,
            json!({ "operation": SYNC_OP_HEARTBEAT })
        );

        tx.send(ilk_delete_envelope(1))
            .await
            .expect("queue a delta");
        let delta = loop {
            let frame = next_frame(&mut r_reader).await;
            if frame["operation"] != SYNC_OP_HEARTBEAT {
                break frame;
            }
        };
        assert_eq!(delta["operation"], SYNC_OP_DELTA);
        assert_eq!(delta["seq"], 1);
        send_delta_ack(&mut r_writer, 1).await.expect("ack");

        // Acked: the stream stays up and keeps beating.
        assert_eq!(
            next_frame(&mut r_reader).await["operation"],
            SYNC_OP_HEARTBEAT
        );
        assert!(!primary.is_finished());
        drop(tx);
        time::timeout(Duration::from_secs(5), primary)
            .await
            .expect("the subscriber ends with its channel")
            .expect("no panic");
    }

    #[tokio::test]
    async fn replica_drops_a_subscription_that_goes_silent() {
        // The primary's end stays open and writes nothing: what a replica sees
        // when a firewall drops the stream's packets and its FIN (P7-1).
        let ((_p_reader, _p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
        let (sink, _events) = mpsc::unbounded_channel();
        let started = Instant::now();
        let err = time::timeout(
            Duration::from_secs(5),
            read_delta_stream(
                &mut r_reader,
                &mut r_writer,
                &sink,
                Duration::from_millis(200),
            ),
        )
        .await
        .expect("returns on its own idle deadline")
        .expect_err("silence is an error, so the caller resubscribes");
        assert!(
            err.to_string().contains("no frame from the primary"),
            "{err}"
        );
        assert!(started.elapsed() >= Duration::from_millis(200));
    }

    #[tokio::test]
    async fn heartbeats_keep_a_quiet_replica_subscribed() {
        let ((p_reader, p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
        let (tx, rx) = mpsc::channel(4);
        tokio::spawn(serve_delta_subscriber(
            p_reader,
            p_writer,
            rx,
            Duration::from_millis(50),
        ));
        let (sink, mut events) = mpsc::unbounded_channel();
        let replica = tokio::spawn(async move {
            read_delta_stream(
                &mut r_reader,
                &mut r_writer,
                &sink,
                Duration::from_millis(500),
            )
            .await
        });

        // Quiet for three idle deadlines: only the heartbeats keep it subscribed.
        time::sleep(Duration::from_millis(1_500)).await;
        assert!(
            !replica.is_finished(),
            "a quiet but live stream must stay subscribed"
        );

        tx.send(ilk_delete_envelope(1))
            .await
            .expect("queue a delta");
        match time::timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("a delta within 5 s")
        {
            Some(ReplicaSyncEvent::Delta(envelope)) => assert_eq!(envelope.seq, 1),
            _ => panic!("expected the delta"),
        }

        // The primary dropping the subscriber closes the stream cleanly.
        drop(tx);
        let ended = time::timeout(Duration::from_secs(5), replica)
            .await
            .expect("ends after the close")
            .expect("no panic");
        assert!(ended.is_ok(), "a closed stream is not an error: {ended:?}");
    }
    // ---- The channel scope and the tenant as a cost center (docs/ilk-tenant-model-v1.md §2.1) ----

    const SC_OTHER: &str = "tnt:22222222-2222-4222-8222-222222222222";
    const SC_SUSPENDED: &str = "tnt:33333333-3333-4333-8333-333333333333";

    fn sc_store() -> IdentityStore {
        let mut store = lc_store_with_tenant();
        for (tenant_id, name, status) in [
            (SC_OTHER, "Globex", "active"),
            (SC_SUSPENDED, "Initech", "suspended"),
        ] {
            store.tenants.insert(
                tenant_id.to_string(),
                TenantRecord {
                    tenant_id: tenant_id.to_string(),
                    name: name.to_string(),
                    domain: None,
                    status: status.to_string(),
                    settings: json!({}),
                    sponsor_tenant_id: None,
                    deleted_at_ms: None,
                },
            );
        }
        store
    }

    fn sc_provision(
        store: &mut IdentityStore,
        caller: Option<&str>,
        channel: &str,
        address: &str,
        tenant_id: &str,
        scope: Option<&str>,
    ) -> Result<(Value, Option<TenantChange>), String> {
        store.provision_temporary_ilk(
            IlkProvisionRequest {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: channel.to_string(),
                address: address.to_string(),
                tenant_id: Some(tenant_id.to_string()),
                ilk_type: Some("human".to_string()),
                scope: scope.map(str::to_string),
                phone: None,
            },
            caller,
            TEST_CLOUD_RELAY,
        )
    }

    /// What SY.cloud does for a Cloud account: the `cloud` channel in the installation-wide
    /// scope, the person charged to `tenant_id`.
    fn sc_account_provision(
        store: &mut IdentityStore,
        tenant_id: &str,
        email: &str,
    ) -> Result<(Value, Option<TenantChange>), String> {
        sc_provision(
            store,
            Some(TEST_CLOUD_RELAY),
            "cloud",
            email,
            tenant_id,
            Some(INSTALLATION_SCOPE),
        )
    }

    fn sc_account(store: &mut IdentityStore, tenant_id: &str, email: &str) -> String {
        let (ok, _) = sc_account_provision(store, tenant_id, email).expect("provision the account");
        let ilk = ok["ilk_id"].as_str().expect("ilk_id").to_string();
        rg_register(
            store,
            &ilk,
            tenant_id,
            json!({"display_name": "Someone", "email": email}),
        )
        .expect("register the account");
        ilk
    }

    fn sc_keys_of(store: &IdentityStore, ilk_id: &str) -> Vec<(String, String, String)> {
        let mut keys: Vec<(String, String, String)> = store
            .ich_lookup
            .iter()
            .filter(|(_, holder)| holder.as_str() == ilk_id)
            .map(|(key, _)| key.clone())
            .collect();
        keys.sort();
        keys
    }

    fn sc_set_tenant(ilk_id: &str, tenant_id: &str) -> IlkSetTenantRequest {
        IlkSetTenantRequest {
            ilk_id: ilk_id.to_string(),
            tenant_id: tenant_id.to_string(),
            on_behalf_of: None,
        }
    }

    #[test]
    fn only_the_cloud_relay_writes_an_account_or_the_installation_scope() {
        let mut store = sc_store();
        // Another IO node writes no `cloud` channel at all: an account's email is not its to take.
        let err = sc_provision(
            &mut store,
            Some("IO.slack@motherbee"),
            "cloud",
            "ana@acme.com",
            LC_TENANT,
            None,
        )
        .expect_err("not the relay");
        assert_eq!(err, "CLOUD_CHANNEL_RESERVED");
        // The installation-wide scope is for the `cloud` channel, and the relay's only.
        for (caller, channel) in [
            (Some(TEST_CLOUD_RELAY), "slack"),
            (Some("IO.slack@motherbee"), "slack"),
        ] {
            let err = sc_provision(
                &mut store,
                caller,
                channel,
                "U1",
                LC_TENANT,
                Some(INSTALLATION_SCOPE),
            )
            .expect_err("not this scope");
            assert_eq!(err, "INVALID_SCOPE", "{caller:?} {channel}");
        }
        // Naming the default scope is fine.
        let (ok, _) = sc_provision(
            &mut store,
            Some("IO.slack@motherbee"),
            "slack",
            "U1",
            LC_TENANT,
            Some(LC_TENANT),
        )
        .expect("the default scope");
        assert_eq!(ok["created"], true);
        // The relay's account: the channel in the installation-wide scope, the person charged to
        // the tenant that asked.
        let (ok, change) =
            sc_account_provision(&mut store, LC_TENANT, "Ana@Acme.com").expect("account");
        assert_eq!(
            (ok["created"].clone(), ok["tenant_id"].clone()),
            (json!(true), json!(LC_TENANT))
        );
        assert!(change.is_none());
        let ilk = ok["ilk_id"].as_str().unwrap().to_string();
        assert_eq!(store.ilks[&ilk].tenant_id, LC_TENANT);
        assert_eq!(store.ilks[&ilk].channels[0].scope, INSTALLATION_SCOPE);
        assert_eq!(
            store.ich_lookup.get(&canonical_ich_key(
                "cloud",
                "ana@acme.com",
                INSTALLATION_SCOPE
            )),
            Some(&ilk)
        );
    }

    #[test]
    fn one_email_is_one_account_whatever_tenant_asks() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        let (ok, change) =
            sc_account_provision(&mut store, SC_OTHER, " ANA@acme.com ").expect("the same account");
        assert_eq!(ok["ilk_id"], ana.as_str());
        assert_eq!(ok["created"], false);
        assert_eq!(ok["registration_status"], "complete");
        // Still charged where it was: charging it elsewhere is ILK_SET_TENANT.
        assert_eq!(ok["tenant_id"], LC_TENANT);
        assert!(change.is_none());
        let people = store
            .ilks
            .values()
            .filter(|ilk| ilk.ilk_type == "human")
            .count();
        assert_eq!(people, 1);
    }

    #[test]
    fn an_abandoned_signup_follows_the_tenant_that_asks_again() {
        let mut store = sc_store();
        let (ok, _) = sc_account_provision(&mut store, LC_TENANT, "bob@acme.com").expect("signup");
        let temp = ok["ilk_id"].as_str().unwrap().to_string();
        // Never registered; another tenant signs the same email up.
        let (ok, change) =
            sc_account_provision(&mut store, SC_OTHER, "bob@acme.com").expect("again");
        assert_eq!(ok["ilk_id"], temp.as_str());
        assert_eq!(ok["created"], false);
        assert_eq!(ok["tenant_id"], SC_OTHER);
        let change = change.expect("a history row");
        assert_eq!(
            (
                change.from_tenant_id.as_str(),
                change.to_tenant_id.as_str(),
                change.changed_by.as_str()
            ),
            (LC_TENANT, SC_OTHER, TEST_CLOUD_RELAY)
        );
        assert_eq!(store.ilks[&temp].channels[0].scope, INSTALLATION_SCOPE);
        // It registers into the tenant that asked.
        rg_register(
            &mut store,
            &temp,
            SC_OTHER,
            json!({"display_name": "Bob", "email": "bob@acme.com"}),
        )
        .expect("register");
    }

    #[test]
    fn an_ambiguous_account_email_is_refused_until_resolved() {
        let mut store = sc_store();
        store
            .ambiguous_account_emails
            .insert("carl@acme.com".to_string());
        let err =
            sc_account_provision(&mut store, LC_TENANT, " Carl@Acme.com ").expect_err("ambiguous");
        assert_eq!(err, "ACCOUNT_AMBIGUOUS");
        // Another email is not affected.
        assert!(sc_account_provision(&mut store, LC_TENANT, "dora@acme.com").is_ok());
    }

    #[test]
    fn report_account_scopes_finds_the_emails_several_people_hold() {
        let mut store = sc_store();
        // Two people with the same account email in two tenants (per-tenant scopes, before v3).
        for tenant_id in [LC_TENANT, SC_OTHER] {
            let ilk = rg_provision(&mut store, tenant_id, "cloud", "dup@acme.com");
            rg_register(
                &mut store,
                &ilk,
                tenant_id,
                json!({"display_name": "Dup", "email": "dup@acme.com"}),
            )
            .expect("register");
        }
        // One person alone, and a temporary that does not count.
        let one = rg_provision(&mut store, LC_TENANT, "cloud", "one@acme.com");
        rg_register(
            &mut store,
            &one,
            LC_TENANT,
            json!({"display_name": "One", "email": "one@acme.com"}),
        )
        .expect("register");
        rg_provision(&mut store, SC_OTHER, "cloud", "one@acme.com");
        report_account_scopes(&mut store);
        assert_eq!(
            store.ambiguous_account_emails,
            HashSet::from(["dup@acme.com".to_string()])
        );
    }

    #[test]
    fn set_ilk_tenant_moves_the_cost_center_and_no_key() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        // Ana also writes from a Slack workspace of her tenant: that channel lives in its scope.
        store
            .add_channel(
                IlkAddChannelRequest {
                    ilk_id: ana.clone(),
                    channel: ChannelInput {
                        ich_id: format!("ich:{}", Uuid::new_v4()),
                        channel_type: "slack".to_string(),
                        address: "U42".to_string(),
                        scope: None,
                    },
                    merge_from_ilk_id: None,
                    change_reason: None,
                },
                Some("IO.slack@motherbee"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect("slack channel");
        let keys_before = sc_keys_of(&store, &ana);
        assert_eq!(keys_before.len(), 2);

        let (ok, change) = store
            .set_ilk_tenant(
                &sc_set_tenant(&ana, SC_OTHER),
                "SY.admin@motherbee for operator",
            )
            .expect("reassign");
        assert_eq!(
            (ok["changed"].clone(), ok["previous_tenant_id"].clone()),
            (json!(true), json!(LC_TENANT))
        );
        assert_eq!(store.ilks[&ana].tenant_id, SC_OTHER);
        assert_eq!(
            change.expect("history").changed_by,
            "SY.admin@motherbee for operator"
        );
        // Not one key moved: her account and her Slack identity still resolve.
        assert_eq!(sc_keys_of(&store, &ana), keys_before);

        // Already there: nothing changes, no history row.
        let (ok, change) = store
            .set_ilk_tenant(&sc_set_tenant(&ana, SC_OTHER), "x")
            .expect("again");
        assert_eq!(ok["changed"], false);
        assert!(change.is_none());
    }

    #[test]
    fn set_ilk_tenant_refuses_before_changing_anything() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        for (tenant_id, code) in [
            (DEFAULT_ROOT_TENANT_ID, "TENANT_ROOT_PROTECTED"),
            (SC_SUSPENDED, "TENANT_NOT_ACTIVE"),
            (
                "tnt:44444444-4444-4444-8444-444444444444",
                "TENANT_NOT_FOUND",
            ),
        ] {
            assert_eq!(
                store
                    .set_ilk_tenant(&sc_set_tenant(&ana, tenant_id), "x")
                    .unwrap_err(),
                code
            );
        }
        // Another person in the target already holds her email.
        let other = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        rg_register(
            &mut store,
            &other,
            SC_OTHER,
            json!({"display_name": "Ana 2", "email": "ana@acme.com"}),
        )
        .expect("register");
        assert_eq!(
            store
                .set_ilk_tenant(&sc_set_tenant(&ana, SC_OTHER), "x")
                .unwrap_err(),
            "DUPLICATE_EMAIL"
        );
        assert_eq!(store.ilks[&ana].tenant_id, LC_TENANT);
        // A temporary of an active tenant stays: its frontdesk registers it in that tenant's case.
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U6");
        let err = store
            .set_ilk_tenant(&sc_set_tenant(&temp, SC_OTHER), "x")
            .unwrap_err();
        assert!(err.starts_with("INVALID_TENANT_TRANSITION|"), "{err}");
        assert_eq!(store.ilks[&temp].tenant_id, LC_TENANT);
        // A node never is (D6).
        let mut node = ilk_for(
            "IO.slack@motherbee",
            "ilk:55555555-5555-4555-8555-555555555555",
        );
        node.tenant_id = LC_TENANT.to_string();
        store.ilks.insert(node.ilk_id.clone(), node.clone());
        assert_eq!(
            store
                .set_ilk_tenant(&sc_set_tenant(&node.ilk_id, SC_OTHER), "x")
                .unwrap_err(),
            "ILK_TYPE_MISMATCH"
        );
    }

    /// Stage 4 (§2.4): what Fluxbee Cloud reads of a tenant: how many people and node identities
    /// are charged to it, and every tenant but the genesis one.
    #[test]
    fn a_tenant_read_counts_its_people_and_nodes() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        rg_provision(&mut store, LC_TENANT, "slack", "U11");
        let mut node = ilk_for(
            "IO.slack.acme@motherbee",
            "ilk:88888888-8888-4888-8888-888888888888",
        );
        node.tenant_id = LC_TENANT.to_string();
        store.ilks.insert(node.ilk_id.clone(), node);
        store
            .delete_ilk(lc_ilk(&ana), 1)
            .expect("a deleted person is not counted");
        let summary = store.tenant_summary_value(&store.tenants[LC_TENANT].clone());
        assert_eq!(
            (
                summary["people_count"].clone(),
                summary["node_count"].clone()
            ),
            (json!(1), json!(1))
        );
        let got = store.get_tenant_payload(LC_TENANT).expect("get");
        assert_eq!(
            (got["people_count"].clone(), got["node_count"].clone()),
            (json!(1), json!(1))
        );
        let ids = |payload: Value| -> Vec<String> {
            payload["tenants"]
                .as_array()
                .unwrap()
                .iter()
                .map(|tenant| tenant["tenant_id"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(
            ids(store.list_tenants_payload(false, false, &PageAsk::default()))
                .contains(&DEFAULT_ROOT_TENANT_ID.to_string())
        );
        let without_root = ids(store.list_tenants_payload(false, true, &PageAsk::default()));
        assert!(!without_root.contains(&DEFAULT_ROOT_TENANT_ID.to_string()));
        assert!(without_root.contains(&LC_TENANT.to_string()));
    }

    /// An op's `CODE|detail` reaches the caller as the code alone, with the detail as its message
    /// (live on 0.1.67: set_ilk_tenant answered `INVALID_TENANT_TRANSITION|…` as the code).
    #[test]
    fn an_op_error_answers_its_code_alone() {
        let split = op_error_payload("INVALID_TENANT_TRANSITION|why it is refused", "fallback");
        assert_eq!(split["error_code"], "INVALID_TENANT_TRANSITION");
        assert_eq!(split["message"], "why it is refused");
        let plain = op_error_payload("TENANT_NOT_ACTIVE", "failed to change the ilk's tenant");
        assert_eq!(plain["error_code"], "TENANT_NOT_ACTIVE");
        assert_eq!(plain["message"], "failed to change the ilk's tenant");
    }

    /// Stage 3: a temporary is charged elsewhere only out of a deleted tenant, to empty it before
    /// its purge; its channel keeps its scope.
    #[test]
    fn a_temporary_moves_only_out_of_a_deleted_tenant() {
        let mut store = sc_store();
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U8");
        assert!(store
            .set_ilk_tenant(&sc_set_tenant(&temp, SC_OTHER), "x")
            .unwrap_err()
            .starts_with("INVALID_TENANT_TRANSITION|"));
        store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect("delete");
        let (ok, change) = store
            .set_ilk_tenant(&sc_set_tenant(&temp, SC_OTHER), "x")
            .expect("out of a deleted tenant");
        assert_eq!(
            (ok["changed"].clone(), change.is_some()),
            (json!(true), true)
        );
        assert_eq!(
            store
                .ich_lookup
                .get(&canonical_ich_key("slack", "U8", LC_TENANT)),
            Some(&temp)
        );
    }

    /// A temporary merged into another ILK is an alias, not a person: it neither counts nor blocks
    /// its tenant's purge.
    #[test]
    fn a_merged_temporary_is_not_one_of_the_tenants_people() {
        let mut store = sc_store();
        let shell = rg_provision(&mut store, LC_TENANT, "slack", "U10");
        store.aliases.insert(
            shell.clone(),
            AliasRecord {
                canonical_ilk_id: "ilk:77777777-7777-4777-8777-777777777777".to_string(),
                expires_at_ms: u64::MAX,
            },
        );
        assert!(store.tenant_people(LC_TENANT).is_empty());
        store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect("delete");
        let (ok, _) = store.purge_tenant(lc_tenant(LC_TENANT)).expect("purge");
        assert_eq!(ok["purged_ilks"], 1);
    }

    #[test]
    fn a_person_never_changes_tenant_through_a_registration() {
        let mut store = sc_store();
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U7");
        assert_eq!(
            rg_register(&mut store, &temp, SC_OTHER, json!({"display_name": "Dan"})).unwrap_err(),
            "INVALID_TENANT_TRANSITION"
        );
        assert_eq!(store.ilks[&temp].tenant_id, LC_TENANT);
    }

    #[test]
    fn a_merge_stays_within_one_tenant() {
        let mut store = sc_store();
        let ana = rg_with_ana(&mut store);
        let temp = rg_provision(&mut store, SC_OTHER, "slack", "U8");
        let err = store
            .add_channel(
                IlkAddChannelRequest {
                    ilk_id: ana.clone(),
                    channel: ChannelInput {
                        ich_id: format!("ich:{}", Uuid::new_v4()),
                        channel_type: "email".to_string(),
                        address: "ana@mail.com".to_string(),
                        scope: None,
                    },
                    merge_from_ilk_id: Some(temp.clone()),
                    change_reason: None,
                },
                None,
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("another tenant");
        assert_eq!(err, "ILK_TENANT_MISMATCH");
        // Checked before anything changed.
        assert_eq!(store.ilks[&temp].channels.len(), 1);
        assert!(!store.ilks[&ana]
            .channels
            .iter()
            .any(|c| c.address == "ana@mail.com"));
    }

    #[test]
    fn cloud_deletes_and_restores_people_only() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        let mut node = ilk_for(
            "IO.slack@motherbee",
            "ilk:66666666-6666-4666-8666-666666666666",
        );
        node.tenant_id = LC_TENANT.to_string();
        store.ilks.insert(node.ilk_id.clone(), node.clone());
        let people_only = |ilk_id: &str| IlkDeleteRequest {
            ilk_id: ilk_id.to_string(),
            tenant_id: None,
            ilk_type: Some("human".to_string()),
            reason: None,
        };
        assert_eq!(
            store.delete_ilk(people_only(&node.ilk_id), 1).unwrap_err(),
            "ILK_TYPE_MISMATCH"
        );
        assert!(store.ilks[&node.ilk_id].deleted_at_ms.is_none());
        store.delete_ilk(people_only(&ana), 1).expect("a person");
        store
            .restore_ilk(people_only(&ana))
            .expect("restore a person");
    }

    #[test]
    fn deleting_a_tenant_leaves_its_people_usable() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        let contact = rg_provision(&mut store, LC_TENANT, "slack", "U9");
        let (ok, changes) = store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect("people do not block a delete");
        assert_eq!(ok["people_charged"], 2);
        assert!(changes.ilks.is_empty());
        for person in [&ana, &contact] {
            assert!(store.ilks[person].deleted_at_ms.is_none());
        }
        // Both still resolve: the account by its installation-wide key, the contact in the scope.
        assert_eq!(
            store.ich_lookup.get(&canonical_ich_key(
                "cloud",
                "ana@acme.com",
                INSTALLATION_SCOPE
            )),
            Some(&ana)
        );
        assert_eq!(
            store
                .ich_lookup
                .get(&canonical_ich_key("slack", "U9", LC_TENANT)),
            Some(&contact)
        );
        // Charged elsewhere out of the deleted tenant, the purge goes and takes the scope's keys.
        for person in [&ana, &contact] {
            store
                .set_ilk_tenant(&sc_set_tenant(person, SC_OTHER), "x")
                .expect("move out");
        }
        let (ok, _) = store.purge_tenant(lc_tenant(LC_TENANT)).expect("purge");
        assert_eq!(
            (ok["purged_ilks"].clone(), ok["dropped_channels"].clone()),
            (json!(0), json!(1))
        );
        assert_eq!(
            store.ich_lookup.get(&canonical_ich_key(
                "cloud",
                "ana@acme.com",
                INSTALLATION_SCOPE
            )),
            Some(&ana)
        );
    }

    #[test]
    fn restoring_minds_the_email_only_in_the_persons_own_tenant() {
        let mut store = sc_store();
        let kim = rg_provision(&mut store, LC_TENANT, "slack", "U-KIM");
        rg_register(
            &mut store,
            &kim,
            LC_TENANT,
            json!({"display_name": "Kim", "email": "kim@acme.com"}),
        )
        .expect("register");
        store.delete_ilk(lc_ilk(&kim), 1).expect("mark");
        // Emails are unique per tenant, so another tenant may hold the same one meanwhile.
        let other = rg_provision(&mut store, SC_OTHER, "slack", "U-KIM-GLOBEX");
        rg_register(
            &mut store,
            &other,
            SC_OTHER,
            json!({"display_name": "Kim", "email": "kim@acme.com"}),
        )
        .expect("another tenant holds the same email");
        store.restore_ilk(lc_ilk(&kim)).expect("restore");

        // In the person's own tenant an active holder still blocks it: data from before the
        // reservation, which a marked person's keys have now.
        store.delete_ilk(lc_ilk(&kim), 2).expect("mark again");
        let holder = "ilk:99999999-9999-4999-8999-999999999999".to_string();
        store.ilks.insert(
            holder.clone(),
            IlkRecord {
                ilk_id: holder.clone(),
                ilk_type: "human".to_string(),
                registration_status: "complete".to_string(),
                tenant_id: LC_TENANT.to_string(),
                identification: json!({"email": "kim@acme.com"}),
                definition: json!({}),
                channels: Vec::new(),
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
        let err = store
            .restore_ilk(lc_ilk(&kim))
            .expect_err("held in its own tenant");
        assert_eq!(lc_code(err), "ILK_KEY_CONFLICT");
    }

    #[test]
    fn restoring_never_brings_back_a_second_account() {
        let mut store = sc_store();
        // An account from before the scope: its `cloud` channel in its tenant's scope, then marked.
        let old = rg_provision(&mut store, LC_TENANT, "cloud", "eve@acme.com");
        rg_register(
            &mut store,
            &old,
            LC_TENANT,
            json!({"display_name": "Eve", "email": "eve@acme.com"}),
        )
        .expect("register");
        store.delete_ilk(lc_ilk(&old), 1).expect("mark");
        // Her account now, in the installation-wide scope.
        sc_account(&mut store, SC_OTHER, "eve@acme.com");
        let err = store
            .restore_ilk(lc_ilk(&old))
            .expect_err("a second account");
        assert_eq!(lc_code(err), "ILK_KEY_CONFLICT");
    }

    /// Every record carries its channels' scopes: one without them is refused by the parser, and
    /// is never given its ILK's current tenant.
    #[test]
    fn a_record_without_a_channel_scope_is_refused() {
        let ilk_id = "ilk:77777777-7777-4777-8777-777777777777".to_string();
        let record = IlkRecord {
            ilk_id: ilk_id.clone(),
            ilk_type: "human".to_string(),
            registration_status: "complete".to_string(),
            tenant_id: LC_TENANT.to_string(),
            identification: json!({"display_name": "Ana"}),
            definition: json!({}),
            channels: vec![ChannelRecord {
                ich_id: "ich:88888888-8888-4888-8888-888888888888".to_string(),
                channel_type: "slack".to_string(),
                address: "U1".to_string(),
                owner_l2_name: None,
                enabled: false,
                scope: LC_TENANT.to_string(),
            }],
            deleted_at_ms: None,
            deleted_reason: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document: None,
            document_hash: None,
        };
        let mut delta =
            serde_json::to_value(IdentityDelta::IlkUpsert { ilk: record }).expect("serialize");
        assert!(serde_json::from_value::<IdentityDelta>(delta.clone()).is_ok());
        delta["ilk"]["channels"][0]
            .as_object_mut()
            .expect("a channel")
            .remove("scope");
        assert!(serde_json::from_value::<IdentityDelta>(delta).is_err());
    }

    #[test]
    fn shm_channel_entries_carry_the_scope_and_the_ilk_its_tenant() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        store
            .set_ilk_tenant(&sc_set_tenant(&ana, SC_OTHER), "x")
            .expect("reassign");
        let ilk = store.ilks[&ana].clone();
        let entries = ich_entries_from_ilk_record(&ilk).expect("entries");
        assert_eq!(entries.len(), 1);
        let installation = parse_prefixed_uuid(INSTALLATION_SCOPE, "tnt").unwrap();
        assert_eq!(entries[0].0.tenant_id, *installation.as_bytes());
        let charged = parse_prefixed_uuid(SC_OTHER, "tnt").unwrap();
        assert_eq!(
            ilk_entry_from_record(&ilk).expect("ilk entry").tenant_id,
            *charged.as_bytes()
        );
    }

    fn sc_channel(ich_id: &str, channel_type: &str, address: &str, scope: &str) -> ChannelRecord {
        ChannelRecord {
            ich_id: ich_id.to_string(),
            channel_type: channel_type.to_string(),
            address: address.to_string(),
            owner_l2_name: None,
            enabled: false,
            scope: scope.to_string(),
        }
    }

    fn sc_slack_channel(address: &str) -> ChannelInput {
        ChannelInput {
            ich_id: format!("ich:{}", Uuid::new_v4()),
            channel_type: "slack".to_string(),
            address: address.to_string(),
            scope: None,
        }
    }

    #[test]
    fn purging_a_tenant_drops_the_channels_left_in_its_scope() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        store
            .add_channel(
                IlkAddChannelRequest {
                    ilk_id: ana.clone(),
                    channel: sc_slack_channel("U42"),
                    merge_from_ilk_id: None,
                    change_reason: None,
                },
                Some("IO.slack@motherbee"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect("slack channel");
        // She moves to another tenant: her Slack key stays in the one she left.
        store
            .set_ilk_tenant(&sc_set_tenant(&ana, SC_OTHER), "x")
            .expect("reassign");
        store.delete_tenant(lc_tenant(LC_TENANT), 1).expect("mark");
        let (ok, changes) = store.purge_tenant(lc_tenant(LC_TENANT)).expect("purge");
        assert_eq!(ok["dropped_channels"], 1);
        // The Slack key went with the tenant; her account and her ILK stay.
        assert_eq!(
            sc_keys_of(&store, &ana),
            vec![canonical_ich_key(
                "cloud",
                "ana@acme.com",
                INSTALLATION_SCOPE
            )]
        );
        assert_eq!(store.ilks[&ana].channels.len(), 1);
        assert_eq!(changes.trimmed_ilks.len(), 1);
        assert_eq!(changes.trimmed_ilks[0], store.ilks[&ana]);
        assert_eq!(changes.purged_tenants, vec![LC_TENANT.to_string()]);
    }

    #[test]
    fn ilk_update_takes_no_account_and_no_one_elses_ich_id() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        let anas_ich = store.ilks[&ana].channels[0].ich_id.clone();
        let mut node = ilk_for(
            "IO.slack@motherbee",
            "ilk:eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee",
        );
        node.tenant_id = LC_TENANT.to_string();
        store.ilks.insert(node.ilk_id.clone(), node.clone());
        let update = |channel_type: &str, address: &str, ich_id: &str| IlkUpdateRequest {
            ilk_id: node.ilk_id.clone(),
            add_channels: vec![ChannelInput {
                ich_id: ich_id.to_string(),
                channel_type: channel_type.to_string(),
                address: address.to_string(),
                scope: None,
            }],
            change_reason: None,
        };
        let fresh = format!("ich:{}", Uuid::new_v4());
        assert_eq!(
            store
                .update_ilk(update("cloud", "x@acme.com", &fresh))
                .unwrap_err(),
            "CLOUD_CHANNEL_RESERVED"
        );
        assert_eq!(
            store
                .update_ilk(update("slack", "ws-3", &anas_ich))
                .unwrap_err(),
            "ICH_ID_CONFLICT"
        );
        assert_eq!(store.ilks[&node.ilk_id], node);
        assert_eq!(store.ilks[&ana].channels.len(), 1);
        store
            .update_ilk(update("slack", "ws-3", &fresh))
            .expect("the node's own channel");
    }

    #[test]
    fn a_tenants_io_node_never_merges_an_account_away() {
        let mut store = sc_store();
        // A signup nobody finished, charged to the tenant, and a person of that tenant.
        let (ok, _) = sc_account_provision(&mut store, LC_TENANT, "zoe@acme.com").expect("signup");
        let signup = ok["ilk_id"].as_str().unwrap().to_string();
        let person = rg_provision(&mut store, LC_TENANT, "slack", "U10");
        rg_register(
            &mut store,
            &person,
            LC_TENANT,
            json!({"display_name": "Mal"}),
        )
        .expect("register");
        let account = canonical_ich_key("cloud", "zoe@acme.com", INSTALLATION_SCOPE);
        let merge = |store: &mut IdentityStore, caller: &str| {
            store.add_channel(
                IlkAddChannelRequest {
                    ilk_id: person.clone(),
                    channel: sc_slack_channel("U11"),
                    merge_from_ilk_id: Some(signup.clone()),
                    change_reason: None,
                },
                Some(caller),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
        };
        assert_eq!(
            merge(&mut store, "IO.slack@motherbee").unwrap_err(),
            "CLOUD_CHANNEL_RESERVED"
        );
        assert_eq!(store.ich_lookup.get(&account), Some(&signup));
        // A frontdesk joins a signup into the person it belongs to.
        merge(&mut store, "SY.frontdesk.gov@motherbee").expect("frontdesk");
        assert_eq!(store.ich_lookup.get(&account), Some(&person));
    }

    #[test]
    fn only_the_relays_signup_recharges_and_a_node_key_answers_no_signup() {
        let mut store = sc_store();
        // A Slack temporary charged elsewhere: the tenant's own IO node asking again moves
        // nothing (only the installation-wide scope is shared across tenants).
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U12");
        store.ilks.get_mut(&temp).unwrap().tenant_id = SC_OTHER.to_string();
        let (ok, change) = sc_provision(
            &mut store,
            Some("IO.slack@motherbee"),
            "slack",
            "U12",
            LC_TENANT,
            None,
        )
        .expect("hit");
        assert_eq!(ok["ilk_id"], temp.as_str());
        assert_eq!(ok["tenant_id"], SC_OTHER);
        assert!(change.is_none());
        // IO.cloud's own `cloud` channel: no person's signup lands on it; its own provisioning
        // still does.
        let mut relay = ilk_for(TEST_CLOUD_RELAY, "ilk:f0f0f0f0-f0f0-4f0f-8f0f-f0f0f0f0f0f0");
        relay.channels = vec![sc_channel(
            "ich:f1f1f1f1-f1f1-4f1f-8f1f-f1f1f1f1f1f1",
            "cloud",
            "demo",
            INSTALLATION_SCOPE,
        )];
        store.apply_delta(IdentityDelta::IlkUpsert { ilk: relay.clone() });
        assert_eq!(
            sc_account_provision(&mut store, LC_TENANT, "demo").unwrap_err(),
            "CLOUD_CHANNEL_RESERVED"
        );
        let (ok, change) = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "cloud".to_string(),
                    address: "demo".to_string(),
                    tenant_id: Some(DEFAULT_ROOT_TENANT_ID.to_string()),
                    ilk_type: Some("agent".to_string()),
                    scope: None,
                    phone: None,
                },
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .expect("its own");
        assert_eq!(ok["ilk_id"], relay.ilk_id.as_str());
        assert!(change.is_none());
    }

    #[test]
    fn provisioning_never_reuses_another_channels_ich_id() {
        let mut store = sc_store();
        let ana = sc_account(&mut store, LC_TENANT, "ana@acme.com");
        let anas_ich = store.ilks[&ana].channels[0].ich_id.clone();
        // What an older IO.cloud sends after the migration: her old scope, her channel's id.
        let err = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: anas_ich,
                    channel_type: "cloud".to_string(),
                    address: "ana@acme.com".to_string(),
                    tenant_id: Some(LC_TENANT.to_string()),
                    ilk_type: None,
                    scope: None,
                    phone: None,
                },
                Some(TEST_CLOUD_RELAY),
                TEST_CLOUD_RELAY,
            )
            .expect_err("taken");
        assert_eq!(err, "ICH_ID_CONFLICT");
        let people = store
            .ilks
            .values()
            .filter(|ilk| ilk.ilk_type == "human")
            .count();
        assert_eq!(people, 1);
    }

    #[test]
    fn an_email_another_ilk_holds_installation_wide_is_ambiguous() {
        let mut store = sc_store();
        // Before the migration: Fay's account in her tenant's scope.
        let fay = rg_provision(&mut store, LC_TENANT, "cloud", "fay@acme.com");
        rg_register(
            &mut store,
            &fay,
            LC_TENANT,
            json!({"display_name": "Fay", "email": "fay@acme.com"}),
        )
        .expect("register");
        // A signup of the same email already waits in the installation-wide scope.
        sc_account_provision(&mut store, SC_OTHER, "fay@acme.com").expect("signup");
        report_account_scopes(&mut store);
        assert_eq!(
            store.ambiguous_account_emails,
            HashSet::from(["fay@acme.com".to_string()])
        );
        // Until the operator resolves it, no signup of that email lands on either.
        assert_eq!(
            sc_account_provision(&mut store, SC_OTHER, "fay@acme.com").unwrap_err(),
            "ACCOUNT_AMBIGUOUS"
        );
    }

    #[test]
    fn a_restored_account_comes_back_installation_wide_when_its_key_is_free() {
        let mut store = sc_store();
        let legacy_account = |store: &mut IdentityStore, email: &str| {
            let ilk = rg_provision(store, LC_TENANT, "cloud", email);
            rg_register(
                store,
                &ilk,
                LC_TENANT,
                json!({"display_name": "Old", "email": email}),
            )
            .expect("register");
            store.delete_ilk(lc_ilk(&ilk), 1).expect("mark");
            ilk
        };
        // Marked before the migration, with the account in her tenant's scope.
        let gil = legacy_account(&mut store, "gil@acme.com");
        let (_, changes) = store.restore_ilk(lc_ilk(&gil)).expect("restore");
        assert_eq!(
            changes.rescoped_ichs,
            vec![store.ilks[&gil].channels[0].ich_id.clone()]
        );
        assert_eq!(changes.ilks[0].channels[0].scope, INSTALLATION_SCOPE);
        assert_eq!(
            sc_keys_of(&store, &gil),
            vec![canonical_ich_key(
                "cloud",
                "gil@acme.com",
                INSTALLATION_SCOPE
            )]
        );
        let (ok, _) =
            sc_account_provision(&mut store, SC_OTHER, "gil@acme.com").expect("her account");
        assert_eq!(ok["ilk_id"], gil.as_str());
        // A marked ILK holds that key: she comes back where she was.
        let hal = legacy_account(&mut store, "hal@acme.com");
        let (ok, _) = sc_account_provision(&mut store, SC_OTHER, "hal@acme.com").expect("signup");
        let signup = ok["ilk_id"].as_str().unwrap().to_string();
        store
            .delete_ilk(lc_ilk(&signup), 1)
            .expect("mark the signup");
        let (_, changes) = store.restore_ilk(lc_ilk(&hal)).expect("restore");
        assert!(changes.rescoped_ichs.is_empty());
        assert_eq!(store.ilks[&hal].channels[0].scope, LC_TENANT);
    }

    #[test]
    fn deleting_a_tenant_leaves_a_pending_signup_pending() {
        let mut store = sc_store();
        let signup = |store: &mut IdentityStore, email: &str| {
            let (ok, _) = sc_account_provision(store, LC_TENANT, email).expect("signup");
            ok["ilk_id"].as_str().unwrap().to_string()
        };
        let ivy = signup(&mut store, "ivy@acme.com");
        let jon = signup(&mut store, "jon@acme.com");
        let (ok, changes) = store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect("delete");
        assert_eq!(ok["people_charged"], 2);
        assert!(changes.ilks.is_empty());
        assert!(store.ilks[&ivy].deleted_at_ms.is_none());
        // Another tenant signs Ivy up: she is charged there now.
        let (ok, change) =
            sc_account_provision(&mut store, SC_OTHER, "ivy@acme.com").expect("again");
        assert_eq!(ok["ilk_id"], ivy.as_str());
        assert_eq!(ok["tenant_id"], SC_OTHER);
        assert!(change.is_some());
        // Jon is still charged there: the purge waits for him like for anyone.
        let err = store.purge_tenant(lc_tenant(LC_TENANT)).expect_err("jon");
        assert!(
            err.starts_with("TENANT_HAS_PEOPLE|") && err.contains(&jon),
            "{err}"
        );
        store
            .set_ilk_tenant(&sc_set_tenant(&jon, SC_OTHER), "x")
            .expect("a pending signup moves");
        let (ok, _) = store.purge_tenant(lc_tenant(LC_TENANT)).expect("purge");
        assert_eq!(ok["purged_ilks"], 0);
        assert!(store.ilks.contains_key(&jon) && store.ilks.contains_key(&ivy));
    }

    #[test]
    fn pending_signups_are_readable_wherever_they_are_charged() {
        let mut store = sc_store();
        let (ok, _) = sc_account_provision(&mut store, LC_TENANT, "kim@acme.com").expect("signup");
        let kim = ok["ilk_id"].as_str().unwrap().to_string();
        let lee = sc_account(&mut store, SC_OTHER, "lee@acme.com");
        let slack = rg_provision(&mut store, LC_TENANT, "slack", "U20");
        let listed = |store: &IdentityStore| -> Vec<(String, bool)> {
            store.list_ilks_payload(false, false, &PageAsk::default())["ilks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    (
                        row["ilk_id"].as_str().unwrap().to_string(),
                        row["pending_signup"].as_bool().unwrap(),
                    )
                })
                .collect()
        };
        let rows = listed(&store);
        for (ilk, pending) in [(&kim, true), (&lee, false), (&slack, false)] {
            assert!(rows.contains(&(ilk.clone(), pending)), "{ilk} {pending}");
        }
        // The filter keeps only the pending ones; the channel shows where its address lives.
        let only = store.list_ilks_payload(false, true, &PageAsk::default());
        assert_eq!(only["count"], 1);
        assert_eq!(only["ilks"][0]["ilk_id"], kim.as_str());
        assert_eq!(only["ilks"][0]["channels"][0]["scope"], INSTALLATION_SCOPE);
        assert_eq!(
            store.get_ilk_payload(&kim, None).unwrap()["pending_signup"],
            true
        );
        // Its tenant deleted, it stays pending and listed.
        store
            .delete_tenant(lc_tenant(LC_TENANT), 1)
            .expect("delete the tenant");
        assert_eq!(
            store.list_ilks_payload(false, true, &PageAsk::default())["count"],
            1
        );
        // Marked, it is no longer pending.
        store.delete_ilk(lc_ilk(&kim), 2).expect("mark the signup");
        assert_eq!(
            store.list_ilks_payload(true, true, &PageAsk::default())["count"],
            0
        );
    }

    #[test]
    fn a_node_is_born_and_dies_in_its_tenant() {
        let mut store = sc_store();
        // A node's temporary is registered into its own tenant, never another.
        let temp = store
            .provision_temporary_ilk(
                IlkProvisionRequest {
                    ich_id: format!("ich:{}", Uuid::new_v4()),
                    channel_type: "api".to_string(),
                    address: "bot-1".to_string(),
                    tenant_id: Some(LC_TENANT.to_string()),
                    ilk_type: Some("agent".to_string()),
                    scope: None,
                    phone: None,
                },
                Some("IO.api@motherbee"),
                TEST_CLOUD_RELAY,
            )
            .map(|(ok, _)| ok["ilk_id"].as_str().unwrap().to_string())
            .expect("provision an agent");
        let register = |store: &mut IdentityStore, tenant_id: &str| {
            store.register_ilk(
                IlkRegisterRequest {
                    ilk_id: temp.clone(),
                    ilk_type: "agent".to_string(),
                    tenant_id: tenant_id.to_string(),
                    identification: json!({"node_name": "IO.api.bot@motherbee"}),
                },
                MERGE_TTL_SECS,
            )
        };
        assert_eq!(
            register(&mut store, SC_OTHER).unwrap_err(),
            "INVALID_TENANT_TRANSITION"
        );
        assert_eq!(store.ilks[&temp].tenant_id, LC_TENANT);
        register(&mut store, LC_TENANT).expect("its own tenant");
    }

    // ---- FINDINGS A-191: a removed hive's and a retired node's system ILKs are retired ----

    fn rt_hive(hive_id: &str, role: &str) -> HiveFile {
        HiveFile {
            hive_id: hive_id.to_string(),
            role: Some(role.to_string()),
            government: None,
            identity: None,
            blob: None,
        }
    }

    /// The deterministic id of the system ILK of `node_name`.
    fn rt_id(node_name: &str) -> String {
        deterministic_system_ilk_id(node_name)
    }

    /// A system ILK as a release seeded it for `node` on `hive_id`.
    fn rt_seeded(node: &str, hive_id: &str) -> IlkRecord {
        let node_name = format!("{node}@{hive_id}");
        IlkRecord {
            ilk_id: rt_id(&node_name),
            ilk_type: "system".to_string(),
            registration_status: "complete".to_string(),
            tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
            identification: json!({
                "node_name": node_name,
                "system_node": node,
                "service": name_to_service(node),
                "hive_id": hive_id,
                "source": SYSTEM_ILK_SOURCE,
            }),
            definition: json!({}),
            channels: Vec::new(),
            deleted_at_ms: None,
            deleted_reason: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document: None,
            document_hash: None,
        }
    }

    /// The motherbee's store as 8.x holds it: the system ILKs this release seeds for the motherbee
    /// and worker1, the SY.policy ILKs of both (0.1.79 retired the node), worker2's seven (removed
    /// on 2026-10-06, SY.policy among them), gate0217's six (a throwaway worker removed on
    /// 2026-11-08), an agent of worker1 and a person.
    fn rt_prod_store() -> IdentityStore {
        let mut store = IdentityStore::with_default_tenant();
        let motherbee_nodes = HiveRole::Motherbee.settings().system_nodes.nodes;
        let worker_nodes = HiveRole::Worker.settings().system_nodes.nodes;
        let with_policy = |nodes: &[&'static str]| {
            let mut nodes = nodes.to_vec();
            nodes.push("SY.policy");
            nodes
        };
        for (hive_id, nodes) in [
            ("motherbee", with_policy(motherbee_nodes)),
            ("worker1", with_policy(worker_nodes)),
            ("worker2", with_policy(worker_nodes)),
            ("gate0217", worker_nodes.to_vec()),
        ] {
            for node in nodes {
                let ilk = rt_seeded(node, hive_id);
                store.ilks.insert(ilk.ilk_id.clone(), ilk);
            }
        }
        let agent = ilk_for("AI.pruebas@worker1", &t_ilk("pruebas"));
        store.ilks.insert(agent.ilk_id.clone(), agent);
        let person = IlkRecord {
            ilk_id: t_ilk("ana"),
            ilk_type: "human".to_string(),
            registration_status: "complete".to_string(),
            tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
            identification: json!({ "display_name": "Ana" }),
            definition: json!({}),
            channels: Vec::new(),
            deleted_at_ms: None,
            deleted_reason: None,
            is_virtual: false,
            works_for: None,
            work_role: None,
            document: None,
            document_hash: None,
        };
        store.ilks.insert(person.ilk_id.clone(), person);
        store
    }

    /// Whether the identity SHM `store` writes holds the ILK `ilk_id`.
    fn rt_in_shm(store: &IdentityStore, ilk_id: &str) -> bool {
        let uuid = *parse_prefixed_uuid(ilk_id, "ilk")
            .expect("an ilk id")
            .as_bytes();
        identity_shm_entries(store)
            .expect("the SHM entries")
            .ilks
            .iter()
            .any(|entry| entry.ilk_id == uuid)
    }

    #[test]
    fn every_retire_reason_starts_with_the_prefix_and_fits_its_column() {
        for reason in [RETIRED_REASON_NODE, RETIRED_REASON_HIVE] {
            assert!(reason.starts_with(RETIRED_REASON_PREFIX), "{reason}");
            assert!(reason.len() <= DELETED_REASON_MAX_LEN, "{reason}");
        }
        assert!(!DELETED_REASON_DIRECT.starts_with(RETIRED_REASON_PREFIX));
    }

    /// The primary's start on 8.x: SY.policy@motherbee, which this release does not run, is marked
    /// retired and handed back for the database; every ILK of the release's motherbee nodes, and
    /// every other hive's ILK (worker1's SY.policy included), stays as it was. The marked one
    /// leaves the identity SHM and keeps its row; a second start changes nothing.
    #[test]
    fn the_primary_retires_the_ilks_of_the_nodes_its_release_no_longer_runs() {
        let mut store = rt_prod_store();
        let before = store.ilks.clone();
        let motherbee = rt_hive("motherbee", "motherbee");
        let policy = rt_id("SY.policy@motherbee");
        assert!(rt_in_shm(&store, &policy));

        let changed = store.ensure_system_ilks_from_hive(&motherbee);
        let ids: Vec<&str> = changed.iter().map(|ilk| ilk.ilk_id.as_str()).collect();
        assert_eq!(ids, vec![policy.as_str()]);
        let marked = &store.ilks[&policy];
        assert!(marked.deleted_at_ms.is_some());
        assert_eq!(marked.deleted_reason.as_deref(), Some(RETIRED_REASON_NODE));
        assert_eq!(&changed[0], marked);
        assert_eq!(
            marked.identification, before[&policy].identification,
            "its row stays whole"
        );
        for (ilk_id, ilk) in &before {
            if *ilk_id != policy {
                assert_eq!(&store.ilks[ilk_id], ilk, "{ilk_id}");
            }
        }
        assert!(!rt_in_shm(&store, &policy));
        assert!(rt_in_shm(&store, &rt_id("SY.identity@motherbee")));
        assert!(rt_in_shm(&store, &rt_id("SY.policy@worker1")));

        assert!(store.ensure_system_ilks_from_hive(&motherbee).is_empty());
    }

    /// A release that runs a node again un-marks its ILK at the next start: the seed upserts a
    /// marked ILK of a node it runs.
    #[test]
    fn a_release_that_runs_the_node_again_unmarks_its_ilk() {
        let mut store = rt_prod_store();
        let timer = rt_id("SY.timer@motherbee");
        store
            .mark_ilk_unchecked(&timer, RETIRED_REASON_NODE, 5)
            .expect("as a release that dropped SY.timer left it");
        assert!(!rt_in_shm(&store, &timer));

        let changed = store.ensure_system_ilks_from_hive(&rt_hive("motherbee", "motherbee"));
        let back = changed
            .iter()
            .find(|ilk| ilk.ilk_id == timer)
            .expect("handed back for the database");
        assert!(back.deleted_at_ms.is_none() && back.deleted_reason.is_none());
        assert_eq!(&store.ilks[&timer], back);
        assert!(rt_in_shm(&store, &timer));
    }

    /// The guard: a list of SY nodes that is empty, or lacks SY.identity, is no list of this
    /// release for a hive SY.identity runs on, and retires nothing. A list with it retires what it
    /// lacks, of that hive only.
    #[test]
    fn a_list_without_sy_identity_retires_nothing() {
        let mut store = rt_prod_store();
        let before = store.ilks.clone();
        let names = |nodes: &[&str]| {
            nodes
                .iter()
                .map(|node| node.to_string())
                .collect::<Vec<_>>()
        };
        assert!(store
            .retire_dropped_system_ilks("motherbee", &[], 1)
            .is_empty());
        assert!(store
            .retire_dropped_system_ilks("motherbee", &names(&["SY.admin", "SY.vault"]), 1)
            .is_empty());
        assert_eq!(store.ilks, before);

        let marked = store.retire_dropped_system_ilks("motherbee", &names(&["SY.identity"]), 1);
        assert_eq!(
            marked.len(),
            HiveRole::Motherbee.settings().system_nodes.nodes.len(),
            "every motherbee node but SY.identity, and SY.policy"
        );
        assert!(marked
            .iter()
            .all(|ilk| ilk_owning_hive(ilk).as_deref() == Some("motherbee")));
        assert!(store.ilks[&rt_id("SY.identity@motherbee")]
            .deleted_at_ms
            .is_none());
        assert!(store.ilks[&rt_id("SY.policy@worker1")]
            .deleted_at_ms
            .is_none());
    }

    /// A replica's start retires its own hive's dropped nodes only, never another hive's, and the
    /// primary takes the mark from its frame, the one change in it. A frame that carries another
    /// hive's ILK marked is refused whole: its own hive's mark is not taken either.
    #[test]
    fn a_replica_retires_its_own_hive_s_only_and_the_primary_takes_the_mark() {
        let mut primary = rt_prod_store();
        let before = primary.clone();
        let mut replica = primary.clone();
        let worker1 = rt_hive("worker1", "worker");
        let policy = rt_id("SY.policy@worker1");
        let registry = rt_registry(&["worker1", "worker2"]);

        let changed = replica.ensure_system_ilks_from_hive(&worker1);
        let ids: Vec<&str> = changed.iter().map(|ilk| ilk.ilk_id.as_str()).collect();
        assert_eq!(ids, vec![policy.as_str()]);
        for other in [
            "SY.policy@motherbee",
            "SY.policy@worker2",
            "SY.timer@gate0217",
        ] {
            assert!(
                replica.ilks[&rt_id(other)].deleted_at_ms.is_none(),
                "{other}"
            );
        }

        let taken = rt_take(
            &mut primary,
            "worker1",
            replica.seeded_system_ilks("worker1"),
            &registry,
        );
        assert_eq!(taken, vec![replica.ilks[&policy].clone()], "the mark only");
        assert_eq!(primary.ilks[&policy], replica.ilks[&policy]);

        let mut primary = before;
        let mut forged = primary.ilks[&rt_id("SY.policy@worker2")].clone();
        forged.deleted_at_ms = Some(1);
        forged.deleted_reason = Some(RETIRED_REASON_NODE.to_string());
        let mut frame = replica.seeded_system_ilks("worker1");
        frame.push(forged);
        let unchanged = primary.ilks.clone();
        assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
        assert_eq!(primary.ilks, unchanged);
        let _ = fs::remove_dir_all(registry.root());
    }

    /// ILK_RETIRE_HIVE marks exactly the removed hive's system ILKs, gate0217's six and worker2's
    /// seven, with the hive's reason, and nothing else; again, it marks none. Never the primary's
    /// own hive, nor a name that is no hive id.
    #[test]
    fn ilk_retire_hive_marks_exactly_the_removed_hive_s_system_ilks() {
        let mut store = rt_prod_store();
        let before = store.ilks.clone();
        let worker_nodes = HiveRole::Worker.settings().system_nodes.nodes;
        let mut gate: Vec<String> = worker_nodes
            .iter()
            .map(|node| rt_id(&format!("{node}@gate0217")))
            .collect();
        gate.sort_unstable();

        let (ok, changes) = store
            .retire_hive_system_ilks("gate0217", "motherbee", 7)
            .expect("gate0217");
        assert_eq!(ok["count"], json!(6));
        assert_eq!(ok["ilk_ids"], json!(gate));
        assert_eq!(ok["already_retired"], json!(0));
        assert_eq!(ok["hive_id"], json!("gate0217"));
        assert_eq!(changes.ilks.len(), 6);
        assert!(changes.purged_ilks.is_empty());
        for ilk in &changes.ilks {
            assert_eq!(ilk.deleted_at_ms, Some(7));
            assert_eq!(ilk.deleted_reason.as_deref(), Some(RETIRED_REASON_HIVE));
            assert_eq!(&store.ilks[&ilk.ilk_id], ilk);
            assert!(!rt_in_shm(&store, &ilk.ilk_id));
        }
        for (ilk_id, ilk) in &before {
            if !gate.contains(ilk_id) {
                assert_eq!(&store.ilks[ilk_id], ilk, "{ilk_id}");
            }
        }

        let (ok, _) = store
            .retire_hive_system_ilks("worker2", "motherbee", 8)
            .expect("worker2");
        assert_eq!(ok["count"], json!(7));
        assert!(store.ilks[&rt_id("SY.policy@worker2")]
            .deleted_at_ms
            .is_some());

        let (ok, changes) = store
            .retire_hive_system_ilks("gate0217", "motherbee", 9)
            .expect("again");
        assert_eq!(ok["count"], json!(0));
        assert_eq!(ok["already_retired"], json!(6));
        assert!(changes.ilks.is_empty());

        let err = store
            .retire_hive_system_ilks("motherbee", "motherbee", 1)
            .expect_err("the primary's own hive");
        assert_eq!(lc_code(err), "HIVE_NOT_REMOVED");
        for bad in ["", "../etc", "worker 1", "gate/0217"] {
            let err = store
                .retire_hive_system_ilks(bad, "motherbee", 1)
                .expect_err(bad);
            assert_eq!(lc_code(err), "INVALID_REQUEST", "{bad}");
        }
        assert!(store.ilks[&rt_id("SY.identity@motherbee")]
            .deleted_at_ms
            .is_none());
    }

    /// ILK_RETIRE_HIVE is the motherbee's SY.admin's alone, on the primary only: any other caller
    /// is refused before anything else, a replica answers NOT_PRIMARY, and the primary rebuilds its
    /// SHM from the store once it marked them, as for any lifecycle change.
    #[tokio::test]
    async fn ilk_retire_hive_is_the_motherbee_s_sy_admin_s_on_the_primary() {
        let primary = IdentityRuntime::new(&test_hive(None), PathBuf::from("/tmp"), true, None);
        assert!(primary.is_authorized(MSG_ILK_RETIRE_HIVE, Some("SY.admin@motherbee")));
        for caller in [
            None,
            Some("SY.admin@worker1"),
            Some("SY.architect@motherbee"),
            Some("SY.orchestrator@motherbee"),
            Some("SY.identity@motherbee"),
            Some("SY.cloud@motherbee"),
        ] {
            assert!(
                !primary.is_authorized(MSG_ILK_RETIRE_HIVE, caller),
                "{caller:?}"
            );
        }
        assert!(action_requires_primary(MSG_ILK_RETIRE_HIVE));
        assert!(is_lifecycle_action(MSG_ILK_RETIRE_HIVE));
        assert_eq!(
            response_name(MSG_ILK_RETIRE_HIVE),
            MSG_ILK_RETIRE_HIVE_RESPONSE
        );

        let answer = |hive_id: &str, is_primary: bool, caller: &str| {
            let hive = rt_hive(hive_id, if is_primary { "motherbee" } else { "worker" });
            let caller = caller.to_string();
            let identity = format!("SY.identity@{hive_id}");
            async move {
                let mut runtime =
                    IdentityRuntime::new(&hive, PathBuf::from("/tmp"), is_primary, None);
                let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
                    &identity,
                    build_identity_rpc_profile().expect("profile"),
                );
                let request = Message {
                    routing: Routing {
                        src: Uuid::new_v4().to_string(),
                        src_l2_name: Some(caller),
                        dst: Destination::Unicast(identity.clone()),
                        ttl: 16,
                        trace_id: Uuid::new_v4().to_string(),
                    },
                    meta: Meta {
                        msg_type: SYSTEM_KIND.to_string(),
                        msg: Some(MSG_ILK_RETIRE_HIVE.to_string()),
                        ..Meta::default()
                    },
                    payload: json!({ "hive_id": "gate0217" }),
                };
                let mut control = IdentityControlState {
                    schema_version: IDENTITY_CONFIG_SCHEMA_VERSION,
                    config_version: 0,
                    secret_source: IdentityDbSecretSource::Missing,
                    db_ready: false,
                    last_error: None,
                };
                let deltas = runtime
                    .process_system_message(
                        &client.sender_snapshot(),
                        &request,
                        None,
                        &mut control,
                        &identity,
                    )
                    .await
                    .expect("handled");
                assert!(deltas.is_empty());
                let reply = harness
                    .next_outgoing_within(Duration::from_secs(1))
                    .await
                    .expect("an answer");
                assert_eq!(
                    reply.meta.msg.as_deref(),
                    Some(MSG_ILK_RETIRE_HIVE_RESPONSE)
                );
                reply.payload["error_code"].clone()
            }
        };
        assert_eq!(
            answer("motherbee", true, "SY.orchestrator@motherbee").await,
            json!("UNAUTHORIZED_REGISTRAR")
        );
        assert_eq!(
            answer("worker1", false, "SY.admin@motherbee").await,
            json!("NOT_PRIMARY")
        );
        // Past both checks: a primary without its database writes nothing.
        assert_eq!(
            answer("motherbee", true, "SY.admin@motherbee").await,
            json!("DB_NOT_READY")
        );
    }

    /// Only a retired system ILK is purged, and only by the operator through SY.admin: an
    /// unmarked one, or one marked for another reason, stays SYSTEM_ILK_PROTECTED, and so do an
    /// admin's delete and restore of a system ILK, retired or not. An orchestrator's purge of one,
    /// even of its own hive, is refused before the purge runs.
    #[test]
    fn only_a_retired_system_ilk_is_purged_and_only_by_the_operator() {
        let mut store = rt_prod_store();
        store
            .retire_hive_system_ilks("gate0217", "motherbee", 7)
            .expect("retire");
        let retired = rt_id("SY.timer@gate0217");
        let active = rt_id("SY.timer@worker1");
        let direct = rt_id("SY.cognition@worker1");
        store
            .mark_ilk_unchecked(&direct, DELETED_REASON_DIRECT, 3)
            .expect("marked without the prefix");

        assert_eq!(
            store.restore_ilk(lc_ilk(&retired)).expect_err("restore"),
            "SYSTEM_ILK_PROTECTED"
        );
        assert_eq!(
            store.delete_ilk(lc_ilk(&active), 1).expect_err("delete"),
            "SYSTEM_ILK_PROTECTED"
        );
        for refused in [&active, &direct] {
            assert_eq!(
                store.purge_ilk(lc_ilk(refused)).expect_err(refused),
                "SYSTEM_ILK_PROTECTED"
            );
        }
        for caller in [
            Some("SY.orchestrator@gate0217"),
            Some("SY.orchestrator@motherbee"),
            None,
        ] {
            let refusal = refuse_system_ilk_purge(&store, &retired, caller).expect("refused");
            assert_eq!(refusal["error_code"], json!("SYSTEM_ILK_PROTECTED"));
        }
        assert!(refuse_system_ilk_purge(&store, &retired, Some("SY.admin@motherbee")).is_none());
        assert!(
            refuse_system_ilk_purge(&store, &t_ilk("pruebas"), Some("SY.orchestrator@worker1"))
                .is_none(),
            "a node's own ILK goes on to the purge's checks"
        );

        let (ok, changes) = store.purge_ilk(lc_ilk(&retired)).expect("a retired one");
        assert_eq!(ok["state"], json!("purged"));
        assert_eq!(changes.purged_ilks, vec![retired.clone()]);
        assert!(!store.ilks.contains_key(&retired));
        assert!(store.ilks.contains_key(&rt_id("SY.identity@gate0217")));
    }

    /// The purge reaches every replica: its IlkDelete drops the replica's copy of a retired system
    /// ILK. An unmarked one stays, and so does one marked without the retire prefix.
    #[test]
    fn a_replica_drops_a_retired_system_ilk_on_the_purge_s_delta() {
        let mut replica = rt_prod_store();
        replica
            .retire_hive_system_ilks("gate0217", "motherbee", 7)
            .expect("the primary's marks, as their upserts left them");
        let retired = rt_id("SY.timer@gate0217");
        replica.apply_delta(IdentityDelta::IlkDelete {
            ilk_id: retired.clone(),
        });
        assert!(!replica.ilks.contains_key(&retired));
        assert!(!rt_in_shm(&replica, &retired));

        let unmarked = rt_id("SY.identity@worker1");
        replica.apply_delta(IdentityDelta::IlkDelete {
            ilk_id: unmarked.clone(),
        });
        assert!(replica.ilks.contains_key(&unmarked));
        let direct = rt_id("SY.cognition@worker2");
        replica
            .mark_ilk_unchecked(&direct, DELETED_REASON_DIRECT, 1)
            .expect("marked");
        replica.apply_delta(IdentityDelta::IlkDelete {
            ilk_id: direct.clone(),
        });
        assert!(replica.ilks.contains_key(&direct));
    }

    /// A replica cut off while the operator purged its retired ILK: its stale frame does not bring
    /// it back on the primary, nor keeps the rest of the frame from being taken, and its next sync
    /// with the primary (a full snapshot and the seed on top, as every subscription starts) drops
    /// it.
    #[test]
    fn a_replica_that_missed_the_purge_drops_it_at_its_next_sync() {
        let worker1 = rt_hive("worker1", "worker");
        let registry = rt_registry(&["worker1"]);
        let mut primary = rt_prod_store();
        let mut replica = primary.clone();
        replica.ensure_system_ilks_from_hive(&worker1);
        rt_take(
            &mut primary,
            "worker1",
            replica.seeded_system_ilks("worker1"),
            &registry,
        );
        let policy = rt_id("SY.policy@worker1");
        assert_eq!(primary.ilks[&policy], replica.ilks[&policy]);

        primary
            .purge_ilk(lc_ilk(&policy))
            .expect("the operator's purge");

        // The primary holds SY.timer in another shape than the seed's (another service name, as
        // no release writes it): the same frame takes it, and leaves the purged one out alone.
        let timer = rt_id("SY.timer@worker1");
        primary
            .ilks
            .get_mut(&timer)
            .expect("worker1's timer")
            .identification["service"] = json!("sy-timer-old");
        let stale = replica.seeded_system_ilks("worker1");
        assert!(stale.iter().any(|ilk| ilk.ilk_id == policy));
        let taken = rt_take(&mut primary, "worker1", stale, &registry);
        assert_eq!(taken, vec![replica.ilks[&timer].clone()]);
        assert!(!primary.ilks.contains_key(&policy));

        let mut synced = IdentityStore::from_full_sync_chunks(
            &primary.build_full_sync_chunks(8, IDENTITY_FULL_SYNC_CHUNK_BYTES),
        )
        .expect("the full sync");
        synced.ensure_system_ilks_from_hive(&worker1);
        assert!(!synced.ilks.contains_key(&policy));
        assert!(!rt_in_shm(&synced, &policy));
        assert!(synced.ilks.contains_key(&timer));
        assert!(synced
            .seeded_system_ilks("worker1")
            .iter()
            .all(|ilk| ilk.ilk_id != policy));
        let _ = fs::remove_dir_all(registry.root());
    }

    /// The primary's mark on a node this replica runs (a retirement of its hive that crossed a join
    /// again under its name) comes off at once: the replica seeds again after the delta, and its
    /// frame takes the mark off on the primary too.
    #[test]
    fn a_replica_takes_the_primary_s_mark_off_a_node_it_runs() {
        let worker1 = rt_hive("worker1", "worker");
        let registry = rt_registry(&["worker1"]);
        let mut primary = rt_prod_store();
        primary.ensure_system_ilks_from_hive(&worker1);
        let mut replica = primary.clone();
        primary
            .retire_hive_system_ilks("worker1", "motherbee", 9)
            .expect("the crossed retirement");
        let timer = rt_id("SY.timer@worker1");
        let marked = primary.ilks[&timer].clone();
        assert!(marked.deleted_at_ms.is_some());

        let changed =
            replica.apply_primary_delta(IdentityDelta::IlkUpsert { ilk: marked }, &worker1);
        assert!(changed.iter().any(|ilk| ilk.ilk_id == timer));
        assert!(replica.ilks[&timer].deleted_at_ms.is_none());
        assert!(rt_in_shm(&replica, &timer));

        let taken = rt_take(
            &mut primary,
            "worker1",
            replica.seeded_system_ilks("worker1"),
            &registry,
        );
        assert!(taken.iter().any(|ilk| ilk.ilk_id == timer));
        assert!(primary.ilks[&timer].deleted_at_ms.is_none());
        assert!(rt_in_shm(&primary, &timer));
        // Its retired SY.policy stays retired.
        assert!(replica.ilks[&rt_id("SY.policy@worker1")]
            .deleted_at_ms
            .is_some());
        let _ = fs::remove_dir_all(registry.root());
    }

    /// A hive registry in a temporary directory that lists `hives`, one directory each, as the
    /// motherbee's orchestrator keeps it.
    fn rt_registry(hives: &[&str]) -> HiveRegistry {
        let root = std::env::temp_dir().join(format!("fluxbee-identity-hives-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("the registry");
        for hive in hives {
            fs::create_dir_all(root.join(hive)).expect("a joined hive");
        }
        HiveRegistry::new(root)
    }

    /// The primary takes a frame of `hive`'s system ILKs as its main loop does, with no database:
    /// what `replica_system_ilks_to_take` answers, each record applied. The records it took.
    fn rt_take(
        primary: &mut IdentityStore,
        hive: &str,
        ilks: Vec<IlkRecord>,
        registry: &HiveRegistry,
    ) -> Vec<IlkRecord> {
        let frame = SystemIlksFrame {
            publisher_hive: hive.to_string(),
            ilks,
        };
        let taken = replica_system_ilks_to_take(primary, frame, "motherbee", registry);
        for ilk in &taken {
            primary.apply_delta(IdentityDelta::IlkUpsert { ilk: ilk.clone() });
        }
        taken
    }

    /// A removed hive's SY.identity, still up after the removal (its cleanup has not stopped it
    /// yet, or never reached it and its key survived), cannot undo ILK_RETIRE_HIVE: the primary's
    /// marks reach it as deltas and it seeds its six again, but the primary drops its frames whole,
    /// an empty one included, since the registry no longer lists its hive, and its nodes' ILKs stay
    /// as the primary holds them. A listed hive's frame goes on as before, a publish as the
    /// primary's own hive stays refused, and the hive joined again under the same name takes the
    /// marks off from the moment the registry lists it.
    #[test]
    fn a_removed_hive_s_identity_cannot_undo_its_retirement() {
        let gate = rt_hive("gate0217", "worker");
        let mut primary = rt_prod_store();
        let agent = ilk_for("AI.gate@gate0217", &t_ilk("gate0217-agent"));
        primary.ilks.insert(agent.ilk_id.clone(), agent.clone());
        // The removed hive's replica holds the primary's state, as its last sync left it.
        let mut replica = primary.clone();
        let registry = rt_registry(&["worker1"]);

        let (_, retired) = primary
            .retire_hive_system_ilks("gate0217", "motherbee", 7)
            .expect("the removal's retire");
        assert_eq!(retired.ilks.len(), 6);
        for ilk in &retired.ilks {
            replica.apply_primary_delta(IdentityDelta::IlkUpsert { ilk: ilk.clone() }, &gate);
            assert!(
                replica.ilks[&ilk.ilk_id].deleted_at_ms.is_none(),
                "seeded again: {}",
                ilk.ilk_id
            );
        }
        let after_retire = primary.ilks.clone();
        for frame in [replica.seeded_system_ilks("gate0217"), Vec::new()] {
            assert!(rt_take(&mut primary, "gate0217", frame, &registry).is_empty());
        }
        assert_eq!(primary.ilks, after_retire);
        assert!(retired
            .ilks
            .iter()
            .all(|ilk| !rt_in_shm(&primary, &ilk.ilk_id)));

        // worker1 is listed: its frame goes on, the mark of its retired SY.policy included.
        let mut worker1 = primary.clone();
        worker1.ensure_system_ilks_from_hive(&rt_hive("worker1", "worker"));
        let taken = rt_take(
            &mut primary,
            "worker1",
            worker1.seeded_system_ilks("worker1"),
            &registry,
        );
        assert_eq!(taken.len(), 1, "{taken:?}");
        assert!(primary.ilks[&rt_id("SY.policy@worker1")]
            .deleted_at_ms
            .is_some());
        let before = primary.ilks.clone();
        let mut forged = rt_seeded("SY.timer", "motherbee");
        forged.deleted_at_ms = Some(9);
        forged.deleted_reason = Some(RETIRED_REASON_NODE.to_string());
        assert!(rt_take(&mut primary, "motherbee", vec![forged], &registry).is_empty());
        assert_eq!(primary.ilks, before);

        // gate0217 joined again: listed from its join's accept, before its SY.identity starts.
        fs::create_dir_all(registry.root().join("gate0217")).expect("joined again");
        let taken = rt_take(
            &mut primary,
            "gate0217",
            replica.seeded_system_ilks("gate0217"),
            &registry,
        );
        assert_eq!(taken.len(), 6, "{taken:?}");
        for ilk in &retired.ilks {
            assert!(primary.ilks[&ilk.ilk_id].deleted_at_ms.is_none());
            assert!(rt_in_shm(&primary, &ilk.ilk_id));
        }
        assert_eq!(primary.ilks[&agent.ilk_id], agent);
        let _ = fs::remove_dir_all(registry.root());
    }

    // ---- FINDINGS A-277: the primary admits on :9100 only a hive the registry lists ----

    type AdKey = json_router::mesh_hmac::MeshHmacKey;

    /// The primary's admission in a test: a registry that lists `listed` (`rt_registry`), a keys
    /// directory with a key of its own for each of `keyed`, and a recheck of 20 ms. The keys come
    /// back by hive.
    fn ad_admission(listed: &[&str], keyed: &[&str]) -> (SyncAdmission, HashMap<String, AdKey>) {
        let admission = SyncAdmission {
            registry: rt_registry(listed),
            keys_dir: std::env::temp_dir()
                .join(format!("fluxbee-identity-keys-{}", Uuid::new_v4())),
            recheck: Duration::from_millis(20),
        };
        let keys = keyed
            .iter()
            .map(|hive| {
                let key = AdKey::generate();
                key.write_to_file(&admission.key_path(hive))
                    .expect("a hive's key");
                (hive.to_string(), key)
            })
            .collect();
        (admission, keys)
    }

    fn ad_cleanup(admission: &SyncAdmission) {
        let _ = fs::remove_dir_all(admission.registry.root());
        let _ = fs::remove_dir_all(&admission.keys_dir);
    }

    /// One handshake over loopback as `hive` with `key`: the primary's outcome and the replica's.
    async fn ad_handshake(
        admission: &SyncAdmission,
        hive: &str,
        key: &AdKey,
    ) -> (Result<String, IdentityError>, Result<(), IdentityError>) {
        let ((mut p_reader, mut p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
        tokio::join!(
            server_auth_handshake(&mut p_reader, &mut p_writer, admission),
            client_auth_handshake(&mut r_reader, &mut r_writer, key, hive),
        )
    }

    /// What the primary answers a HELLO as `hive` on the wire, and the reason it logs, for a hive
    /// it refuses at the HELLO. The replica then hangs up.
    async fn ad_refusal(admission: &SyncAdmission, hive: &str) -> (String, String) {
        let ((mut p_reader, mut p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
        let hello = AuthHello {
            operation: AUTH_OP_HELLO.to_string(),
            hive: hive.to_string(),
            nonce: json_router::mesh_hmac::random_nonce(),
        };
        auth_write_line(&mut r_writer, &hello)
            .await
            .expect("a hello");
        let (server, answer) = tokio::join!(
            server_auth_handshake(&mut p_reader, &mut p_writer, admission),
            async move {
                let answer = auth_read_line(&mut r_reader).await;
                drop((r_reader, r_writer));
                answer
            },
        );
        let reason = server.expect_err(hive).to_string();
        (answer.expect("an answer"), reason)
    }

    /// A hive the registry does not list is refused although its key file exists: a removed hive
    /// whose key the removal could not delete (`identity_key_cleanup: delete_failed`). Its answer
    /// is every refusal's, byte for byte: a hive with no key, listed or not, and an id that is not
    /// a hive's get the same; only the primary's log says which.
    #[tokio::test]
    async fn a_hive_the_registry_does_not_list_is_refused_although_its_key_exists() {
        let (admission, keys) = ad_admission(&["worker1", "worker3"], &["worker1", "gate0217"]);

        let (server, client) = ad_handshake(&admission, "gate0217", &keys["gate0217"]).await;
        let reason = server.expect_err("a removed hive").to_string();
        assert!(reason.contains("not in the hive registry"), "{reason}");
        assert!(client.is_err(), "the replica is refused");

        let uniform = serde_json::to_string(&AuthErrorMsg {
            operation: AUTH_OP_ERROR.to_string(),
            message: "authentication failed".to_string(),
        })
        .expect("the refusal");
        for (hive, why) in [
            ("gate0217", "not in the hive registry"),
            ("worker2", "not in the hive registry"),
            ("worker3", "no key for hive"),
            ("../worker1", "invalid hive id"),
        ] {
            let (answer, reason) = ad_refusal(&admission, hive).await;
            assert_eq!(answer, uniform, "{hive}");
            assert!(reason.contains(why), "{hive}: {reason}");
        }
        ad_cleanup(&admission);
    }

    /// A hive the registry lists is accepted with its key, as before; the registry does not stand
    /// in for the key: with another hive's, a listed hive is refused.
    #[tokio::test]
    async fn a_listed_hive_with_its_key_is_accepted() {
        let (admission, keys) = ad_admission(&["worker1"], &["worker1", "gate0217"]);

        let (server, client) = ad_handshake(&admission, "worker1", &keys["worker1"]).await;
        assert_eq!(server.expect("a listed hive"), "worker1");
        client.expect("the replica took the primary's proof");

        let (server, client) = ad_handshake(&admission, "worker1", &keys["gate0217"]).await;
        let reason = server.expect_err("another hive's key").to_string();
        assert!(reason.contains("HMAC verification failed"), "{reason}");
        assert!(client.is_err());
        ad_cleanup(&admission);
    }

    /// A join's first handshake is accepted, a throwaway worker's included: the orchestrator lists
    /// the hive when it accepts the join (`add_hive`: `hives/<id>/`, then its `info.yaml`, joining,
    /// phase accepted), and only then does the join's bootstrap create the key
    /// (`ensure_local_identity_key`), copy it to the box and start the worker's SY.identity; that
    /// order is the orchestrator's, pinned by `the_orchestrator_lists_a_join_before_its_key_exists`.
    /// The admission takes the loose reading (`HiveRegistry::lists`, the directory), so every state
    /// the join writes keeps it admitted: waiting for its host, running, pending, failed,
    /// interrupted (a join to resume) or connected. The strict reading (`HiveRegistry::role`) would
    /// refuse every handshake before the join is done, its bootstrap's included.
    ///
    /// A hive joined again whose key survived its removal (`identity_key_cleanup:
    /// delete_failed`) is refused until the new join's accept lists it. From then on the primary
    /// admits the key the file holds at each handshake: once the new join writes a key of its own,
    /// the surviving one is refused. The orchestrator's bootstrap keeps a key it finds instead
    /// (`ensure_local_identity_key`), so a removed box whose key survived is admitted again from
    /// the new join's accept: a residual of A-277 the orchestrator must close (a fresh join replaces
    /// a key that survived a removal), not a design.
    #[tokio::test]
    async fn a_join_s_first_handshake_is_accepted() {
        let (admission, mut keys) = ad_admission(&["worker1"], &["worker1", "gate0217"]);
        let accept = |hive: &str| {
            let entry = admission.registry.root().join(hive);
            fs::create_dir_all(&entry).expect("the accept's entry");
            let info = format!("hive_id: {hive}\nstatus: joining\njoin:\n  phase: accepted\n");
            fs::write(entry.join("info.yaml"), info).expect("the accept's info.yaml");
        };

        // A fresh throwaway worker: listed at the accept, its key from the bootstrap.
        let fresh = "gate0230";
        accept(fresh);
        assert!(
            !admission.key_path(fresh).exists(),
            "no key before the bootstrap"
        );
        let key = AdKey::generate();
        key.write_to_file(&admission.key_path(fresh))
            .expect("the bootstrap's key");
        let (server, client) = ad_handshake(&admission, fresh, &key).await;
        assert_eq!(server.expect("the join's first handshake"), fresh);
        client.expect("admitted");
        for state in [
            "status: joining\njoin:\n  phase: waiting_for_host\n",
            "status: joining\njoin:\n  phase: running\n",
            "status: pending\njoin:\n  phase: done\n",
            "status: failed\njoin:\n  phase: done\n  error_code: FINALIZE_FAILED\n",
            "status: interrupted\njoin:\n  phase: done\n  error_code: JOIN_INTERRUPTED\n",
            "status: connected\nrole: worker\njoin:\n  phase: done\n",
        ] {
            let entry = admission.registry.root().join(fresh);
            fs::write(
                entry.join("info.yaml"),
                format!("hive_id: {fresh}\n{state}"),
            )
            .expect("the join's state");
            let (server, client) = ad_handshake(&admission, fresh, &key).await;
            assert_eq!(server.expect(state), fresh);
            client.expect(state);
        }

        // Removed with its key left behind, then joined again under its name with a key of its
        // own (not today's bootstrap, which keeps the surviving one: see above).
        let again = "gate0217";
        let surviving = keys.remove(again).expect("the surviving key");
        let (server, client) = ad_handshake(&admission, again, &surviving).await;
        let reason = server.expect_err("removed").to_string();
        assert!(reason.contains("not in the hive registry"), "{reason}");
        assert!(client.is_err(), "refused although its key exists");
        accept(again);
        let new = AdKey::generate();
        new.write_to_file(&admission.key_path(again))
            .expect("the new join's key");
        let (server, client) = ad_handshake(&admission, again, &new).await;
        assert_eq!(server.expect("joined again"), again);
        client.expect("admitted");
        let (server, client) = ad_handshake(&admission, again, &surviving).await;
        let reason = server.expect_err("the surviving key").to_string();
        assert!(reason.contains("HMAC verification failed"), "{reason}");
        assert!(client.is_err(), "the removed box stays out");
        ad_cleanup(&admission);
    }

    /// Contract with the orchestrator (FINDINGS A-277): a join is listed before its first
    /// handshake. `accept_add_hive` creates the hive's directory before it starts the join, and a
    /// join's flow creates it again (after cleaning a stale one) before it copies the hive's key to
    /// the box (`distribute_hive_identity_key_inner`): the worker's SY.identity dials :9100 only
    /// with that key. An orchestrator that copied the key, or started the join, before the entry
    /// would have a join's first handshakes refused, which the handshake tests above cannot see.
    #[test]
    fn the_orchestrator_lists_a_join_before_its_key_exists() {
        let src = include_str!("sy_orchestrator.rs");
        // A top-level function, from its signature to its closing brace at column 0.
        let function = |signature: &str| {
            let start = src.find(signature).unwrap_or_else(|| panic!("{signature}"));
            let rest = &src[start..];
            &rest[..rest
                .find("\n}\n")
                .unwrap_or_else(|| panic!("{signature}: its end"))]
        };
        let before = |body: &str, first: &str, then: &str| {
            let first_at = body.find(first).unwrap_or_else(|| panic!("{first}"));
            let then_at = body.find(then).unwrap_or_else(|| panic!("{then}"));
            assert!(first_at < then_at, "{first} before {then}");
        };

        before(
            function("async fn accept_add_hive("),
            "fs::create_dir_all(root.join(&hive_id))",
            "spawn_background_join(",
        );
        let mut distributing = 0;
        for flow in [
            "async fn add_hive_flow(",
            "async fn add_ingress_hive_flow(",
            "async fn add_egress_hive_flow(",
        ] {
            let body = function(flow);
            if body.contains("distribute_hive_identity_key_inner(") {
                before(
                    body,
                    "fs::create_dir_all(&hive_dir)",
                    "distribute_hive_identity_key_inner(",
                );
                distributing += 1;
            }
        }
        assert!(distributing > 0, "a worker's join copies its key");
    }

    /// A replica's session opened as `hive`, `request` answered with `answered`.
    async fn ad_session(
        upstream: &str,
        hive: &str,
        key: &AdKey,
        request: IdentitySyncRequest,
        answered: &str,
    ) -> SyncHalves {
        let (mut reader, mut writer) = connect_and_auth(upstream, Some(key), hive)
            .await
            .expect("admitted");
        auth_write_line(&mut writer, &request)
            .await
            .expect("the request");
        assert_eq!(next_frame(&mut reader).await["operation"], answered);
        (reader, writer)
    }

    /// The subscription still delivers: a delta queued on its channel reaches the replica, which
    /// acks it.
    async fn ad_delivers(
        sub: &mut SyncHalves,
        channel: &mpsc::Sender<IdentityDeltaEnvelope>,
        seq: u64,
    ) {
        channel
            .send(ilk_delete_envelope(seq))
            .await
            .expect("the subscription's channel");
        assert_eq!(next_frame(&mut sub.0).await["seq"], seq);
        send_delta_ack(&mut sub.1, seq).await.expect("the ack");
    }

    /// The publish stream still takes a frame: the primary queues it as `hive`'s and acks it.
    async fn ad_takes(
        publish: &mut SyncHalves,
        ingest: &mut mpsc::Receiver<SystemIlksFrame>,
        hive: &str,
        seq: u64,
    ) {
        let frame = serde_json::to_string(&IdentityPublishSystemIlks {
            operation: SYNC_OP_PUBLISH_SYSTEM_ILKS.to_string(),
            seq,
            ilks: vec![rt_seeded("SY.timer", hive)],
        })
        .expect("a frame");
        publish
            .1
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .expect("the frame");
        match time::timeout(Duration::from_secs(5), ingest.recv()).await {
            Ok(Some(SystemIlksFrame {
                publisher_hive,
                ilks,
            })) => {
                assert_eq!(publisher_hive, hive);
                assert_eq!(ilks, vec![rt_seeded("SY.timer", hive)]);
            }
            _ => panic!("{hive}: the frame was not queued"),
        }
        let ack = next_frame(&mut publish.0).await;
        assert_eq!(ack["operation"], SYNC_OP_DELTA_ACK);
        assert_eq!(ack["seq"], seq);
    }

    /// The primary ended the session: the replica reads the end of the stream (or a reset).
    async fn ad_ended(session: &mut SyncHalves, what: &str) {
        let mut line = String::new();
        match time::timeout(
            Duration::from_secs(5),
            read_capped_line(&mut session.0, &mut line, MAX_SYNC_LINE_BYTES),
        )
        .await
        {
            Ok(Ok(0)) | Ok(Err(_)) => {}
            Ok(Ok(_)) => panic!("{what}: a frame instead of the end: {line}"),
            Err(_) => panic!("{what}: still open 5 s after the removal"),
        }
    }

    /// A primary's :9100 listener on loopback, each connection handled as `main` handles it, with
    /// auth required: where a replica dials it, and what its connections hand the main loop.
    struct AdPrimary {
        upstream: String,
        /// Full-sync snapshot requests; none is answered.
        snapshots: mpsc::UnboundedReceiver<oneshot::Sender<Arc<Vec<IdentityFullSyncChunk>>>>,
        /// Delta subscribers to register.
        subscribers: mpsc::UnboundedReceiver<mpsc::Sender<IdentityDeltaEnvelope>>,
        /// Published frames.
        ingest: mpsc::Receiver<SystemIlksFrame>,
    }

    async fn ad_primary(admission: &SyncAdmission) -> AdPrimary {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let upstream = listener.local_addr().expect("local addr").to_string();
        let (chunks_req_tx, snapshots) = mpsc::unbounded_channel();
        let (new_sub_tx, subscribers) = mpsc::unbounded_channel();
        let (ingest_tx, ingest) = mpsc::channel(16);
        let admission = admission.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(handle_sync_connection(
                    stream,
                    chunks_req_tx.clone(),
                    new_sub_tx.clone(),
                    ingest_tx.clone(),
                    true,
                    admission.clone(),
                ));
            }
        });
        AdPrimary {
            upstream,
            snapshots,
            subscribers,
            ingest,
        }
    }

    /// A hive's open sessions end when its hive leaves the registry, within a recheck: its delta
    /// subscription, whose channel closes with it so the main loop drops it, and its publish
    /// stream; its next handshake is refused. While listed they go on past many rechecks, and
    /// another hive's go on after the removal.
    #[tokio::test]
    async fn a_hive_s_open_sessions_end_when_it_leaves_the_registry() {
        let (admission, keys) = ad_admission(&["worker1", "worker2"], &["worker1", "worker2"]);
        let AdPrimary {
            upstream,
            snapshots: _snapshots,
            subscribers: mut new_sub_rx,
            ingest: mut ingest_rx,
        } = ad_primary(&admission).await;
        let subscribe = || IdentitySyncRequest {
            operation: SYNC_OP_DELTA_SUBSCRIBE.to_string(),
            hive_id: None,
        };
        let publish = |hive: &str| IdentitySyncRequest {
            operation: SYNC_OP_PUBLISH.to_string(),
            hive_id: Some(hive.to_string()),
        };

        let mut sub1 = ad_session(
            &upstream,
            "worker1",
            &keys["worker1"],
            subscribe(),
            SYNC_OP_DELTA_SUBSCRIBED,
        )
        .await;
        let channel1 = new_sub_rx.recv().await.expect("worker1's subscriber");
        let mut sub2 = ad_session(
            &upstream,
            "worker2",
            &keys["worker2"],
            subscribe(),
            SYNC_OP_DELTA_SUBSCRIBED,
        )
        .await;
        let channel2 = new_sub_rx.recv().await.expect("worker2's subscriber");
        let mut pub1 = ad_session(
            &upstream,
            "worker1",
            &keys["worker1"],
            publish("worker1"),
            SYNC_OP_PUBLISH_OK,
        )
        .await;
        let mut pub2 = ad_session(
            &upstream,
            "worker2",
            &keys["worker2"],
            publish("worker2"),
            SYNC_OP_PUBLISH_OK,
        )
        .await;

        time::sleep(Duration::from_millis(150)).await;
        ad_delivers(&mut sub1, &channel1, 1).await;
        ad_delivers(&mut sub2, &channel2, 1).await;
        ad_takes(&mut pub1, &mut ingest_rx, "worker1", 1).await;
        ad_takes(&mut pub2, &mut ingest_rx, "worker2", 1).await;

        fs::remove_dir_all(admission.registry.root().join("worker1")).expect("the removal");
        ad_ended(&mut sub1, "worker1's subscription").await;
        ad_ended(&mut pub1, "worker1's publish stream").await;
        time::timeout(Duration::from_secs(5), channel1.closed())
            .await
            .expect("worker1's subscriber channel closes");
        assert!(
            connect_and_auth(&upstream, Some(&keys["worker1"]), "worker1")
                .await
                .is_err(),
            "worker1 cannot come back"
        );

        time::sleep(Duration::from_millis(150)).await;
        ad_delivers(&mut sub2, &channel2, 2).await;
        ad_takes(&mut pub2, &mut ingest_rx, "worker2", 2).await;
        ad_cleanup(&admission);
    }

    /// A hive removed between its handshake and its request is served nothing, although its
    /// sessions would not be rechecked for an hour: no snapshot is built for its full sync, no
    /// subscriber registered, no publish stream opened. Each connection closes unanswered, and its
    /// next handshake is refused.
    #[tokio::test]
    async fn a_hive_removed_between_its_handshake_and_its_request_is_served_nothing() {
        let (mut admission, keys) = ad_admission(&["worker1"], &["worker1"]);
        admission.recheck = Duration::from_secs(3600);
        let mut primary = ad_primary(&admission).await;
        let entry = admission.registry.root().join("worker1");
        for (operation, hive_id) in [
            (SYNC_OP_FULL_SYNC_REQUEST, None),
            (SYNC_OP_DELTA_SUBSCRIBE, None),
            (SYNC_OP_PUBLISH, Some("worker1".to_string())),
        ] {
            fs::create_dir_all(&entry).expect("listed at the handshake");
            let mut session =
                connect_and_auth(&primary.upstream, Some(&keys["worker1"]), "worker1")
                    .await
                    .expect("admitted");
            fs::remove_dir_all(&entry).expect("the removal");
            let request = IdentitySyncRequest {
                operation: operation.to_string(),
                hive_id,
            };
            auth_write_line(&mut session.1, &request)
                .await
                .expect("the request");
            ad_ended(&mut session, operation).await;
        }
        assert!(primary.snapshots.try_recv().is_err(), "no snapshot asked");
        assert!(
            primary.subscribers.try_recv().is_err(),
            "no subscriber registered"
        );
        assert!(primary.ingest.try_recv().is_err(), "no frame taken");
        assert!(
            connect_and_auth(&primary.upstream, Some(&keys["worker1"]), "worker1")
                .await
                .is_err(),
            "its next handshake is refused"
        );
        ad_cleanup(&admission);
    }

    /// A session of a hive the registry no longer lists never starts: the check comes before it,
    /// not one recheck later. A listed hive's runs, and so does one with no authenticated hive
    /// (`identity.sync.auth` off).
    #[tokio::test]
    async fn a_session_of_a_hive_no_longer_listed_never_starts() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (mut admission, _) = ad_admission(&["worker1"], &[]);
        admission.recheck = Duration::from_secs(3600);
        let started = AtomicBool::new(false);
        let session = || async { started.store(true, Ordering::SeqCst) };

        time::timeout(
            Duration::from_secs(5),
            admission.while_listed(Some("gate0217"), "publish", session()),
        )
        .await
        .expect("over at once, not a recheck later");
        assert!(
            !started.load(Ordering::SeqCst),
            "a removed hive's never ran"
        );
        admission
            .while_listed(Some("worker1"), "publish", session())
            .await;
        assert!(started.swap(false, Ordering::SeqCst), "a listed hive's ran");
        admission.while_listed(None, "publish", session()).await;
        assert!(started.load(Ordering::SeqCst), "with auth off it ran");
        ad_cleanup(&admission);
    }

    /// The primary's admission reads what the orchestrator writes: its hive registry, and the keys
    /// `add_hive` creates where `mesh_hmac::key_path` puts them; it rechecks an open session as
    /// often as the router rechecks a WAN link.
    #[test]
    fn the_primary_s_admission_reads_the_orchestrator_s_registry_and_keys() {
        let admission = SyncAdmission::motherbee();
        assert_eq!(admission.registry.root(), HiveRegistry::motherbee().root());
        for hive in ["worker1", "gate0217"] {
            assert_eq!(admission.key_path(hive), identity_hmac_key_path(hive));
        }
        assert_eq!(admission.recheck, Duration::from_secs(10));
    }

    /// FINDINGS A-232: a listing's refusal of a cursor names the field and what it takes, never
    /// the value: a link's key pasted there by mistake does not go back.
    #[test]
    fn a_listing_s_cursor_refusal_never_repeats_the_cursor() {
        let key = "3f1c0e9a8b7d6c5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b9c8d7e6f5a4b3c2d1e";
        for (prefix, cursor) in [
            ("ilk", key.to_string()),
            ("ilk", format!("tnt:{}", Uuid::new_v4())),
            ("tnt", format!("ilk:{}", Uuid::new_v4())),
            ("ilk", format!("ilk:{}", Uuid::new_v4()).to_uppercase()),
        ] {
            let refusal =
                list_page_ask(&json!({ "limit": 5, "cursor": cursor }), prefix).expect_err(&cursor);
            assert_eq!(refusal["error_code"], json!(mesh_reply::INVALID_CURSOR));
            let text = refusal.to_string();
            assert!(!text.contains(&cursor), "{text}");
            assert!(text.contains(&format!("{prefix}:<uuid>")), "{text}");
        }
        let own = format!("ilk:{}", Uuid::new_v4());
        let page = list_page_ask(&json!({ "limit": 5, "cursor": own }), "ilk").expect("its own");
        assert_eq!(page.cursor.as_deref(), Some(own.as_str()));
    }

    // ---- The Digital Executive's stage 1: the virtual person (docs/digital-executive-v1-stage-1.md) ----

    fn ed_create(
        store: &mut IdentityStore,
        tenant_id: &str,
        display_name: &str,
        company_name: Option<&str>,
    ) -> Result<Value, String> {
        store
            .create_virtual_person(IlkCreateVirtualRequest {
                tenant_id: tenant_id.to_string(),
                display_name: display_name.to_string(),
                company_name: company_name.map(str::to_string),
                ilk_id: None,
                email: None,
            })
            .map(|(ok, created)| {
                assert!(created, "a person created without an id is always new");
                ok
            })
    }

    /// Laura, a Digital Executive of Acme (LC_TENANT).
    fn ed_laura(store: &mut IdentityStore) -> String {
        let ok = ed_create(store, LC_TENANT, "Laura", Some("Acme")).expect("Laura is born");
        ok["ilk_id"].as_str().expect("ilk_id").to_string()
    }

    /// The code of a refusal and its detail, as the caller reads them.
    fn ed_refusal(err: String) -> (String, String) {
        let payload = op_error_payload(&err, "fallback");
        (
            payload["error_code"].as_str().unwrap_or("").to_string(),
            payload["message"].as_str().unwrap_or("").to_string(),
        )
    }

    fn ed_assert_virtual_refusal(err: String, action: &str) {
        let (code, detail) = ed_refusal(err);
        assert_eq!(code, ILK_VIRTUAL);
        assert!(detail.contains(action), "{detail}");
    }

    #[test]
    fn the_virtual_person_migration_adds_its_column_and_stamps_v6() {
        let sql = MIGRATION_V6_VIRTUAL_PERSON;
        assert!(sql.contains(
            "ALTER TABLE identity_ilks ADD COLUMN IF NOT EXISTS is_virtual BOOLEAN NOT NULL DEFAULT false;"
        ));
        assert!(sql.contains(
            "INSERT INTO identity_schema_migrations (version, name) VALUES (6, 'virtual_person') \
             ON CONFLICT (version) DO NOTHING;"
        ));
        // The two statements, and nothing that rewrites a row.
        assert_eq!(sql.matches(';').count(), 2);
        assert!(!sql.contains("UPDATE"));
    }

    #[test]
    fn create_virtual_person_makes_a_complete_person_with_the_flag_and_no_channel() {
        let mut store = lc_store_with_tenant();
        let ok = ed_create(&mut store, LC_TENANT, "  Laura  ", Some(" Acme ")).expect("created");
        let laura = ok["ilk_id"].as_str().expect("ilk_id").to_string();
        assert!(is_canonical_id(&laura, "ilk"));
        assert_eq!(
            ok,
            json!({"status": "ok", "ilk_id": laura, "tenant_id": LC_TENANT, "virtual": true})
        );
        let record = &store.ilks[&laura];
        assert_eq!(record.ilk_type, "human");
        assert_eq!(record.registration_status, "complete");
        assert_eq!(record.tenant_id, LC_TENANT);
        assert!(record.is_virtual);
        assert_eq!(
            record.identification,
            json!({"display_name": "Laura", "company_name": "Acme"})
        );
        assert!(record.channels.is_empty());
        assert_eq!(record.definition, json!({}));
        assert!(record.deleted_at_ms.is_none());
        // It is one of the tenant's people.
        assert!(store.tenant_people(LC_TENANT).contains(&laura));

        // Without a company, the name alone; a blank company is no company.
        for company in [None, Some("   ")] {
            let ok = ed_create(&mut store, LC_TENANT, "Pablo", company).expect("created");
            let pablo = ok["ilk_id"].as_str().unwrap();
            assert_eq!(
                store.ilks[pablo].identification,
                json!({"display_name": "Pablo"})
            );
        }

        // A blank name, or a tenant id in another spelling, creates nothing.
        let before = store.ilks.clone();
        let (code, _) =
            ed_refusal(ed_create(&mut store, LC_TENANT, "  ", None).expect_err("blank"));
        assert_eq!(code, "INVALID_REQUEST");
        let err = ed_create(&mut store, &LC_TENANT.to_uppercase(), "Laura", None)
            .expect_err("another spelling");
        assert_eq!(err, "INVALID_REQUEST");
        // A name or a company longer than the SHM's 128 bytes creates nothing; 128 is fine.
        let long = "ñ".repeat(65);
        for (name, company) in [(long.as_str(), None), ("Laura", Some(long.as_str()))] {
            let (code, _) =
                ed_refusal(ed_create(&mut store, LC_TENANT, name, company).expect_err("too long"));
            assert_eq!(code, "INVALID_REQUEST");
        }
        assert_eq!(store.ilks, before);
        ed_create(&mut store, LC_TENANT, &"a".repeat(128), None).expect("128 bytes fit");
    }

    #[test]
    fn a_virtual_person_is_never_born_in_the_root_or_a_deleted_or_unknown_tenant() {
        let mut store = sc_store();
        store.tenants.get_mut(SC_OTHER).unwrap().deleted_at_ms = Some(1);
        let before = store.ilks.clone();
        for (tenant_id, code) in [
            (DEFAULT_ROOT_TENANT_ID, "TENANT_ROOT_NOT_REGISTRABLE"),
            (SC_OTHER, "TENANT_DELETED"),
            ("tnt:44444444-4444-4444-8444-444444444444", "INVALID_TENANT"),
            (SC_SUSPENDED, "TENANT_SUSPENDED"),
        ] {
            let err = ed_create(&mut store, tenant_id, "Laura", Some("Acme")).expect_err(tenant_id);
            assert_eq!(err, code, "{tenant_id}");
        }
        assert_eq!(store.ilks, before);
    }

    /// ILK_CREATE_VIRTUAL is the motherbee's SY.admin's alone, on the primary only: another hive's
    /// SY.admin, Archi, the frontdesk, an orchestrator, an IO and identity itself are refused before
    /// anything else, and a replica answers NOT_PRIMARY.
    #[tokio::test]
    async fn only_sy_admin_at_motherbee_creates_a_virtual_person_on_the_primary() {
        let primary = IdentityRuntime::new(
            &test_hive(Some("SY.frontdesk.gov@motherbee")),
            PathBuf::from("/tmp"),
            true,
            None,
        );
        assert!(primary.is_authorized(MSG_ILK_CREATE_VIRTUAL, Some("SY.admin@motherbee")));
        for caller in [
            None,
            Some("SY.admin@worker1"),
            Some("SY.admin.relay@motherbee"),
            Some("SY.architect@motherbee"),
            Some("SY.frontdesk.gov@motherbee"),
            Some("SY.orchestrator@motherbee"),
            Some("SY.identity@motherbee"),
            Some("SY.cloud@motherbee"),
            Some("IO.api@motherbee"),
            Some("WF.ed@motherbee"),
        ] {
            assert!(
                !primary.is_authorized(MSG_ILK_CREATE_VIRTUAL, caller),
                "{caller:?}"
            );
        }
        assert!(action_requires_primary(MSG_ILK_CREATE_VIRTUAL));
        assert!(!is_lifecycle_action(MSG_ILK_CREATE_VIRTUAL));
        assert_eq!(
            response_name(MSG_ILK_CREATE_VIRTUAL),
            MSG_ILK_CREATE_VIRTUAL_RESPONSE
        );

        let answer = |hive_id: &str, is_primary: bool, caller: &str| {
            let hive = rt_hive(hive_id, if is_primary { "motherbee" } else { "worker" });
            let caller = caller.to_string();
            let identity = format!("SY.identity@{hive_id}");
            async move {
                let mut runtime =
                    IdentityRuntime::new(&hive, PathBuf::from("/tmp"), is_primary, None);
                let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
                    &identity,
                    build_identity_rpc_profile().expect("profile"),
                );
                let request = Message {
                    routing: Routing {
                        src: Uuid::new_v4().to_string(),
                        src_l2_name: Some(caller),
                        dst: Destination::Unicast(identity.clone()),
                        ttl: 16,
                        trace_id: Uuid::new_v4().to_string(),
                    },
                    meta: Meta {
                        msg_type: SYSTEM_KIND.to_string(),
                        msg: Some(MSG_ILK_CREATE_VIRTUAL.to_string()),
                        ..Meta::default()
                    },
                    payload: json!({"tenant_id": LC_TENANT, "display_name": "Laura",
                                    "company_name": "Acme"}),
                };
                let mut control = IdentityControlState {
                    schema_version: IDENTITY_CONFIG_SCHEMA_VERSION,
                    config_version: 0,
                    secret_source: IdentityDbSecretSource::Missing,
                    db_ready: false,
                    last_error: None,
                };
                let deltas = runtime
                    .process_system_message(
                        &client.sender_snapshot(),
                        &request,
                        None,
                        &mut control,
                        &identity,
                    )
                    .await
                    .expect("handled");
                assert!(deltas.is_empty());
                assert!(!runtime.store.ilks.values().any(|ilk| ilk.is_virtual));
                let reply = harness
                    .next_outgoing_within(Duration::from_secs(1))
                    .await
                    .expect("an answer");
                assert_eq!(
                    reply.meta.msg.as_deref(),
                    Some(MSG_ILK_CREATE_VIRTUAL_RESPONSE)
                );
                reply.payload["error_code"].clone()
            }
        };
        for caller in [
            "SY.admin@worker1",
            "SY.architect@motherbee",
            "SY.orchestrator@motherbee",
        ] {
            assert_eq!(
                answer("motherbee", true, caller).await,
                json!("UNAUTHORIZED_REGISTRAR"),
                "{caller}"
            );
        }
        assert_eq!(
            answer("worker1", false, "SY.admin@motherbee").await,
            json!("NOT_PRIMARY")
        );
        // Past both checks: a primary without its database writes nothing.
        assert_eq!(
            answer("motherbee", true, "SY.admin@motherbee").await,
            json!("DB_NOT_READY")
        );
    }

    #[test]
    fn the_shm_entry_of_a_virtual_person_carries_the_flag_and_a_persons_does_not() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);

        let entry = ilk_entry_from_record(&store.ilks[&laura]).expect("Laura's entry");
        assert_eq!(entry.flags, FLAG_ACTIVE | ILK_FLAG_VIRTUAL);
        assert_eq!(entry.ilk_type, SHM_ILK_TYPE_HUMAN);
        let entry = ilk_entry_from_record(&store.ilks[&ana]).expect("Ana's entry");
        assert_eq!(entry.flags, FLAG_ACTIVE);

        // The full rebuild writes the same flags.
        let entries = identity_shm_entries(&store).expect("region entries");
        let flags_of = |ilk_id: &str| {
            let uuid = *parse_prefixed_uuid(ilk_id, "ilk").unwrap().as_bytes();
            entries
                .ilks
                .iter()
                .find(|entry| entry.ilk_id == uuid)
                .map(|entry| entry.flags)
        };
        assert_eq!(flags_of(&laura), Some(FLAG_ACTIVE | ILK_FLAG_VIRTUAL));
        assert_eq!(flags_of(&ana), Some(FLAG_ACTIVE));
        // Every other entry stays a plain active one.
        assert_eq!(
            entries
                .ilks
                .iter()
                .filter(|entry| entry.flags & ILK_FLAG_VIRTUAL != 0)
                .count(),
            1
        );
    }

    /// A person with no name has none in the shared memory, never their ILK, which a reader would take
    /// for a name (FINDINGS A-483); a name, or else a node's name, is written as it is.
    #[test]
    fn the_shm_entry_of_a_person_with_no_name_has_no_name() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        store.ilks.get_mut(&ana).expect("Ana").identification = json!({});
        let name_of = |entry: &IlkEntry| {
            let end = entry
                .display_name
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(entry.display_name.len());
            String::from_utf8_lossy(&entry.display_name[..end]).into_owned()
        };

        let entry = ilk_entry_from_record(&store.ilks[&ana]).expect("Ana's entry");
        assert_eq!(name_of(&entry), "");
        let entry = ilk_entry_from_record(&store.ilks[&laura]).expect("Laura's entry");
        assert_eq!(name_of(&entry), "Laura");
        let mut node = store.ilks[&ana].clone();
        node.identification = json!({"node_name": "AI.sales@worker1"});
        let entry = ilk_entry_from_record(&node).expect("the node's entry");
        assert_eq!(name_of(&entry), "AI.sales@worker1");

        // The full rebuild writes the same.
        let entries = identity_shm_entries(&store).expect("region entries");
        let uuid = *parse_prefixed_uuid(&ana, "ilk").unwrap().as_bytes();
        let entry = entries
            .ilks
            .iter()
            .find(|entry| entry.ilk_id == uuid)
            .expect("Ana's entry in the region");
        assert_eq!(name_of(entry), "");
    }

    #[test]
    fn virtual_rides_the_wire_and_the_reads_only_when_true() {
        let mut primary = rg_store();
        let mut replica = primary.clone();
        let laura = ed_laura(&mut primary);
        let ana = rg_with_ana(&mut primary);

        let record = serde_json::to_value(&primary.ilks[&laura]).expect("record");
        assert_eq!(record["virtual"], json!(true));
        assert!(record.get("is_virtual").is_none());
        let person = serde_json::to_value(&primary.ilks[&ana]).expect("record");
        assert!(person.get("virtual").is_none());

        // ILK_GET carries the record, ILK_LIST its row.
        let got = primary.get_ilk_payload(&laura, None).expect("get");
        assert_eq!(got["ilk"]["virtual"], json!(true));
        let got = primary.get_ilk_payload(&ana, None).expect("get");
        assert!(got["ilk"].get("virtual").is_none());
        let listed = primary.list_ilks_payload(false, false, &PageAsk::default());
        let row = |ilk_id: &str| {
            listed["ilks"]
                .as_array()
                .expect("rows")
                .iter()
                .find(|row| row["ilk_id"] == ilk_id)
                .cloned()
                .expect("a row")
        };
        assert_eq!(row(&laura)["virtual"], json!(true));
        assert!(row(&ana).get("virtual").is_none());

        // A replica takes it from the primary's delta, as it goes over the wire.
        let envelope = delta_envelope(IdentityDelta::IlkUpsert {
            ilk: primary.ilks[&laura].clone(),
        });
        let line = serde_json::to_string(&envelope).expect("encode");
        let received: IdentityDeltaEnvelope = serde_json::from_str(&line).expect("decode");
        replica.apply_delta(received.delta);
        assert!(replica.ilks[&laura].is_virtual);
        assert_eq!(replica.ilks[&laura], primary.ilks[&laura]);
    }

    #[test]
    fn a_record_without_virtual_reads_as_a_person() {
        let old = json!({
            "ilk_id": "ilk:55555555-5555-4555-8555-555555555555",
            "ilk_type": "human",
            "registration_status": "complete",
            "tenant_id": LC_TENANT,
            "identification": {"display_name": "Ana"},
            "definition": {},
            "channels": [],
            "deleted_at_ms": null
        });
        let record: IlkRecord = serde_json::from_value(old.clone()).expect("an old record");
        assert!(!record.is_virtual);
        // A delta from a binary that predates the flag, too.
        let delta: IdentityDelta =
            serde_json::from_value(json!({"type": "ilk_upsert", "ilk": old}))
                .expect("an old delta");
        let IdentityDelta::IlkUpsert { ilk } = delta else {
            panic!("an ilk upsert");
        };
        assert!(!ilk.is_virtual);
    }

    #[test]
    fn no_email_proof_merges_anyone_into_a_virtual_person() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        // A later stage may give her an email; a stranger who got the code from her inbox, through
        // her conscious, registers a temporary with it.
        store.ilks.get_mut(&laura).unwrap().identification["email"] = json!("laura@acme.com");
        let stranger = rg_provision(&mut store, LC_TENANT, "whatsapp", "+5491100000077");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();

        // Her email is hers alone (FINDINGS A-376): the registration is refused before any merge.
        let err = rg_register(
            &mut store,
            &stranger,
            LC_TENANT,
            json!({"display_name": "Laura", "email": "laura@acme.com"}),
        )
        .expect_err("no merge into Laura");
        let (code, detail) = ed_refusal(err);
        assert_eq!(code, ADDRESS_TAKEN);
        assert!(detail.contains("a person's vouched email"), "{detail}");
        // A new ILK with her email is refused the same way.
        let err = rg_register(
            &mut store,
            "ilk:66666666-6666-4666-8666-666666666661",
            LC_TENANT,
            json!({"email": "laura@acme.com"}),
        )
        .expect_err("no new ILK with her email");
        assert_eq!(ed_refusal(err).0, ADDRESS_TAKEN);
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        assert!(store.aliases.is_empty());

        // The merge itself refuses her, whatever path reaches it.
        let err = store
            .merge_temporary_ilk(&stranger, &laura, MERGE_TTL_SECS)
            .expect_err("the net under every merge");
        let (code, _) = ed_refusal(err);
        assert_eq!(code, ILK_VIRTUAL);
        assert_eq!(store.ilks, ilks);
    }

    #[test]
    fn a_virtual_person_is_never_registered_again() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let before = store.ilks[&laura].clone();
        for ilk_type in ["human", "agent"] {
            let err = store
                .register_ilk(
                    IlkRegisterRequest {
                        ilk_id: laura.clone(),
                        ilk_type: ilk_type.to_string(),
                        tenant_id: LC_TENANT.to_string(),
                        identification: json!({"display_name": "Not Laura",
                                               "email": "x@acme.com"}),
                    },
                    MERGE_TTL_SECS,
                )
                .expect_err(ilk_type);
            ed_assert_virtual_refusal(err, MSG_ILK_REGISTER);
        }
        assert_eq!(store.ilks[&laura], before);
    }

    /// An ED takes no channel in a tenant's scope (docs/digital-executive-v1-stage-4.md §1.2): an IO
    /// that does not work for it is refused, and so is ILK_UPDATE, a node's own channels. No merge
    /// joins it, in or out, as before.
    #[test]
    fn a_virtual_person_takes_no_channel_from_a_stranger_and_no_merge() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U31");
        let request =
            |target: &str, channel: ChannelInput, merge_from: Option<&str>| IlkAddChannelRequest {
                ilk_id: target.to_string(),
                channel,
                merge_from_ilk_id: merge_from.map(str::to_string),
                change_reason: None,
            };
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();

        // A plain channel from an IO that does not work for her.
        let err = store
            .add_channel(
                request(&laura, sc_slack_channel("U77"), None),
                Some("IO.slack@motherbee"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("not her IO");
        let (code, detail) = ed_refusal(err);
        assert_eq!(code, NOT_ITS_CHANNEL);
        assert!(!detail.contains("U77"), "{detail}");
        // Nor through ILK_UPDATE.
        let err = store
            .update_ilk(IlkUpdateRequest {
                ilk_id: laura.clone(),
                add_channels: vec![sc_slack_channel("U81")],
                change_reason: None,
            })
            .expect_err("no channel of hers through an update");
        ed_assert_virtual_refusal(err, MSG_ILK_UPDATE);
        assert!(store.ilks[&laura].channels.is_empty());
        assert!(store.ilks[&laura].is_virtual);
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        // A merge into her, refused by the net every merge passes.
        let err = store
            .add_channel(
                request(&laura, sc_slack_channel("U80"), Some(&temp)),
                Some("SY.frontdesk.gov@motherbee"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("no merge into her");
        ed_assert_virtual_refusal(err, "merge");
        // A merge of her into a person, refused by ILK_ADD_CHANNEL itself.
        let err = store
            .add_channel(
                request(&ana, sc_slack_channel("U82"), Some(&laura)),
                Some("SY.frontdesk.gov@motherbee"),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("no merge of her");
        ed_assert_virtual_refusal(err, MSG_ILK_ADD_CHANNEL);
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        assert!(store.aliases.is_empty());
    }

    /// Stage 1 leaves the operator's lifecycle of a virtual person as a person's: SY.admin refuses
    /// Fluxbee Cloud's (docs/digital-executive-v1-stage-1.md §2.2), identity does not.
    #[test]
    fn the_operator_still_deletes_restores_and_recharges_a_virtual_person() {
        let mut store = sc_store();
        let laura = ed_laura(&mut store);
        store.delete_ilk(lc_ilk(&laura), 5).expect("delete");
        assert_eq!(store.ilks[&laura].deleted_at_ms, Some(5));
        assert!(store.ilks[&laura].is_virtual);
        store.restore_ilk(lc_ilk(&laura)).expect("restore");
        assert!(store.ilks[&laura].deleted_at_ms.is_none());
        store
            .set_ilk_tenant(&sc_set_tenant(&laura, SC_OTHER), "operator")
            .expect("recharge");
        assert_eq!(store.ilks[&laura].tenant_id, SC_OTHER);
        assert!(store.ilks[&laura].is_virtual);
    }

    #[test]
    fn the_works_for_migration_adds_its_two_columns_and_stamps_v7() {
        let sql = MIGRATION_V7_WORKS_FOR;
        assert!(sql.contains(
            "ALTER TABLE identity_ilks ADD COLUMN IF NOT EXISTS works_for TEXT NULL, \
             ADD COLUMN IF NOT EXISTS work_role TEXT NULL;"
        ));
        assert!(sql.contains(
            "INSERT INTO identity_schema_migrations (version, name) VALUES (7, 'works_for') \
             ON CONFLICT (version) DO NOTHING;"
        ));
        // The two statements, and nothing that rewrites a row or sets a default.
        assert_eq!(sql.matches(';').count(), 2);
        assert!(!sql.contains("UPDATE"));
        assert!(!sql.contains("DEFAULT"));
    }

    /// An agent's ILK that works for Laura, as `ILK_SET_WORKS_FOR` will set it (2C).
    fn wf_channel_of(person: &str) -> IlkRecord {
        let mut channel = ilk_for(
            "IO.wapp.ed4qm7k2xa@worker1",
            "ilk:abababab-abab-4bab-8bab-abababababab",
        );
        channel.works_for = Some(person.to_string());
        channel.work_role = Some("channel".to_string());
        channel
    }

    #[test]
    fn the_shm_entry_names_whom_an_ilk_works_for_and_its_role() {
        use json_router::shm::{
            ILK_WORK_ROLE_AGENT, ILK_WORK_ROLE_CHANNEL, ILK_WORK_ROLE_CONNECTOR,
            ILK_WORK_ROLE_CONSCIOUS,
        };
        let laura = "ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a";
        let laura_bytes = *Uuid::parse_str(&laura[4..]).unwrap().as_bytes();
        let channel = wf_channel_of(laura);
        let entry = ilk_entry_from_record(&channel).expect("the channel's entry");
        assert_eq!(entry.works_for, laura_bytes);
        assert_eq!(entry.work_role, ILK_WORK_ROLE_CHANNEL);
        // Each role its own byte.
        for (role, code) in [
            ("conscious", ILK_WORK_ROLE_CONSCIOUS),
            ("channel", ILK_WORK_ROLE_CHANNEL),
            ("agent", ILK_WORK_ROLE_AGENT),
            ("connector", ILK_WORK_ROLE_CONNECTOR),
            ("capability", ILK_WORK_ROLE_CAPABILITY),
        ] {
            let mut part = channel.clone();
            part.work_role = Some(role.to_string());
            let entry = ilk_entry_from_record(&part).expect("the part's entry");
            assert_eq!((entry.works_for, entry.work_role), (laura_bytes, code));
        }
        // A capability of every ED of its tenant: its role, and nobody.
        let mut for_every_ed = channel.clone();
        for_every_ed.works_for = None;
        for_every_ed.work_role = Some("capability".to_string());
        let entry = ilk_entry_from_record(&for_every_ed).expect("the capability's entry");
        assert_eq!(
            (entry.works_for, entry.work_role),
            ([0u8; 16], ILK_WORK_ROLE_CAPABILITY)
        );

        // Nobody, and a pair that is not whole or not valid, is written as zeros.
        let alone = ilk_for(
            "IO.slack@worker1",
            "ilk:cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd",
        );
        let mut no_role = channel.clone();
        no_role.work_role = None;
        let mut no_person = channel.clone();
        no_person.works_for = None;
        let mut unknown_role = channel.clone();
        unknown_role.work_role = Some("soul".to_string());
        let mut not_an_ilk = channel.clone();
        not_an_ilk.works_for = Some(laura.replace("ilk:", "tnt:"));
        let mut other_spelling = channel.clone();
        other_spelling.works_for = Some(laura.to_ascii_uppercase().replace("ILK:", "ilk:"));
        let mut capability_of_no_ilk = not_an_ilk.clone();
        capability_of_no_ilk.work_role = Some("capability".to_string());
        for record in [
            &alone,
            &no_role,
            &no_person,
            &unknown_role,
            &not_an_ilk,
            &other_spelling,
            &capability_of_no_ilk,
        ] {
            let entry = ilk_entry_from_record(record).expect("an entry");
            assert_eq!(entry.works_for, [0u8; 16], "{record:?}");
            assert_eq!(entry.work_role, ILK_WORK_ROLE_NONE, "{record:?}");
        }

        // The full rebuild writes the same.
        let mut store = IdentityStore::default();
        store.tenants.insert(
            DEFAULT_ROOT_TENANT_ID.to_string(),
            TenantRecord {
                tenant_id: DEFAULT_ROOT_TENANT_ID.to_string(),
                name: "fluxbee".to_string(),
                domain: None,
                status: "active".to_string(),
                settings: json!({}),
                sponsor_tenant_id: None,
                deleted_at_ms: None,
            },
        );
        store.ilks.insert(channel.ilk_id.clone(), channel.clone());
        store.ilks.insert(alone.ilk_id.clone(), alone.clone());
        let entries = identity_shm_entries(&store).expect("region entries");
        let relation_of = |ilk_id: &str| {
            let uuid = *parse_prefixed_uuid(ilk_id, "ilk").unwrap().as_bytes();
            entries
                .ilks
                .iter()
                .find(|entry| entry.ilk_id == uuid)
                .map(|entry| (entry.works_for, entry.work_role))
        };
        assert_eq!(
            relation_of(&channel.ilk_id),
            Some((laura_bytes, ILK_WORK_ROLE_CHANNEL))
        );
        assert_eq!(
            relation_of(&alone.ilk_id),
            Some(([0u8; 16], ILK_WORK_ROLE_NONE))
        );
    }

    /// The writer's region, read by the Rust SDK's reader: `ilk:<uuid>` and the role's name for an
    /// ILK that works for someone, and nothing for one that works for nobody.
    #[test]
    fn whom_an_ilk_works_for_reads_back_through_the_sdk() {
        let name = format!("/jsid-wf-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let limits = IdentityRegionLimits {
            max_ilks: 4,
            max_tenants: 2,
            max_vocabulary: 1,
            max_ilk_aliases: 2,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("identity region");
        let laura = "ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a";
        let channel = wf_channel_of(laura);
        let alone = ilk_for(
            "IO.slack@worker1",
            "ilk:cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd",
        );
        let mut for_every_ed = ilk_for(
            "WF.billing.acme@worker1",
            "ilk:efefefef-efef-4fef-8fef-efefefefefef",
        );
        for_every_ed.work_role = Some("capability".to_string());
        for record in [&channel, &alone, &for_every_ed] {
            writer
                .upsert_ilk_entry(ilk_entry_from_record(record).expect("an entry"))
                .expect("upsert");
        }

        let read = |ilk_id: &str| {
            fluxbee_sdk::identity::find_ilk_by_id_from_shm_name(&name, ilk_id)
                .expect("read the region")
                .expect("the ILK")
        };
        let option = read(&channel.ilk_id);
        assert_eq!(option.works_for.as_deref(), Some(laura));
        assert_eq!(option.work_role.as_deref(), Some("channel"));
        let option = read(&alone.ilk_id);
        assert_eq!(option.works_for, None);
        assert_eq!(option.work_role, None);
        let option = read(&for_every_ed.ilk_id);
        assert_eq!(option.works_for, None);
        assert_eq!(option.work_role.as_deref(), Some("capability"));

        drop(writer);
        if let Ok(cstr) = std::ffi::CString::new(name) {
            let _ = nix::sys::mman::shm_unlink(cstr.as_c_str());
        }
    }

    #[test]
    fn works_for_rides_the_wire_and_the_list_only_when_set() {
        let laura = "ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a";
        let channel = wf_channel_of(laura);
        let alone = ilk_for(
            "IO.slack@worker1",
            "ilk:cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd",
        );
        let record = serde_json::to_value(&channel).expect("record");
        assert_eq!(record["works_for"], json!(laura));
        assert_eq!(record["work_role"], json!("channel"));
        let record = serde_json::to_value(&alone).expect("record");
        assert!(record.get("works_for").is_none());
        assert!(record.get("work_role").is_none());

        // A record and a delta from a binary that predates them, which never name them, read as
        // working for nobody.
        let old = serde_json::to_value(&alone).expect("record");
        let record: IlkRecord = serde_json::from_value(old.clone()).expect("an old record");
        assert_eq!((record.works_for, record.work_role), (None, None));
        let delta: IdentityDelta =
            serde_json::from_value(json!({"type": "ilk_upsert", "ilk": old}))
                .expect("an old delta");
        let IdentityDelta::IlkUpsert { ilk } = delta else {
            panic!("an ilk upsert");
        };
        assert_eq!((ilk.works_for, ilk.work_role), (None, None));

        // A replica takes them from the primary's delta, as it goes over the wire.
        let mut primary = IdentityStore::default();
        primary.ilks.insert(channel.ilk_id.clone(), channel.clone());
        primary.ilks.insert(alone.ilk_id.clone(), alone.clone());
        let mut replica = IdentityStore::default();
        let envelope = delta_envelope(IdentityDelta::IlkUpsert {
            ilk: channel.clone(),
        });
        let line = serde_json::to_string(&envelope).expect("encode");
        let received: IdentityDeltaEnvelope = serde_json::from_str(&line).expect("decode");
        replica.apply_delta(received.delta);
        assert_eq!(replica.ilks[&channel.ilk_id], channel);

        // ILK_GET carries the record, ILK_LIST its row.
        let got = primary.get_ilk_payload(&channel.ilk_id, None).expect("get");
        assert_eq!(got["ilk"]["works_for"], json!(laura));
        assert_eq!(got["ilk"]["work_role"], json!("channel"));
        let got = primary.get_ilk_payload(&alone.ilk_id, None).expect("get");
        assert!(got["ilk"].get("works_for").is_none());
        let listed = primary.list_ilks_payload(false, false, &PageAsk::default());
        let row = |ilk_id: &str| {
            listed["ilks"]
                .as_array()
                .expect("rows")
                .iter()
                .find(|row| row["ilk_id"] == ilk_id)
                .cloned()
                .expect("a row")
        };
        assert_eq!(row(&channel.ilk_id)["works_for"], json!(laura));
        assert_eq!(row(&channel.ilk_id)["work_role"], json!("channel"));
        assert!(row(&alone.ilk_id).get("works_for").is_none());
        assert!(row(&alone.ilk_id).get("work_role").is_none());
    }

    /// Only ILK_SET_WORKS_FOR and ILK_SET_DOCUMENT set whom an ILK works for and a person's
    /// document: every ILK the other paths make works for nobody and has none.
    #[test]
    fn no_ilk_identity_makes_works_for_anyone() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U9");
        for ilk_id in [&laura, &ana, &temp] {
            let record = &store.ilks[ilk_id];
            assert_eq!((&record.works_for, &record.work_role), (&None, &None));
            assert_eq!((&record.document, &record.document_hash), (&None, &None));
        }
    }

    // ---- The Digital Executive's stage 2, release 2C (docs/digital-executive-v1-stage-2.md §1) ----

    const ED2_LAURA: &str = "ilk:5a5a5a5a-5a5a-45a5-85a5-5a5a5a5a5a5a";

    fn ed2_create_with_id(
        store: &mut IdentityStore,
        tenant_id: &str,
        display_name: &str,
        company_name: Option<&str>,
        ilk_id: &str,
    ) -> Result<(Value, bool), String> {
        store.create_virtual_person(IlkCreateVirtualRequest {
            tenant_id: tenant_id.to_string(),
            display_name: display_name.to_string(),
            company_name: company_name.map(str::to_string),
            ilk_id: Some(ilk_id.to_string()),
            email: None,
        })
    }

    /// A node's ILK charged to `tenant_id`, as the orchestrator registers it.
    fn ed2_node(store: &mut IdentityStore, node_name: &str, tenant_id: &str) -> String {
        let ilk_id = t_ilk(node_name);
        let mut node = ilk_for(node_name, &ilk_id);
        node.tenant_id = tenant_id.to_string();
        store.ilks.insert(ilk_id.clone(), node);
        ilk_id
    }

    fn ed2_works_for(
        store: &mut IdentityStore,
        ilk_id: &str,
        works_for: Option<&str>,
        work_role: Option<&str>,
    ) -> Result<(Value, bool), String> {
        store.set_ilk_works_for(&IlkSetWorksForRequest {
            ilk_id: ilk_id.to_string(),
            works_for: works_for.map(str::to_string),
            work_role: work_role.map(str::to_string),
            change_reason: None,
        })
    }

    /// Laura's layer 2: her names and her personality's settings.
    fn ed2_laura_document() -> Value {
        json!({
            "schema": 1,
            "display_name": "Laura Gómez",
            "company_name": "Acme",
            "personality": {"timezone": "America/Argentina/Buenos_Aires", "country_code": "AR"},
        })
    }

    fn ed2_document(
        store: &IdentityStore,
        ilk_id: &str,
        document: Value,
    ) -> Result<IlkDocument, String> {
        store.prepare_person_document(ed2_whole(ilk_id, document))
    }

    /// ILK_SET_DOCUMENT's whole mode, as SY.deploy sends it at a birth.
    fn ed2_whole(ilk_id: &str, document: Value) -> IlkSetDocumentRequest {
        IlkSetDocumentRequest {
            ilk_id: ilk_id.to_string(),
            document: Some(document),
            settings: None,
        }
    }

    /// ILK_SET_DOCUMENT's settings mode (docs/digital-executive-v1-cloud-asks.md §1.4).
    fn ed2_settings(
        store: &IdentityStore,
        ilk_id: &str,
        settings: Value,
    ) -> Result<IlkDocument, String> {
        store.prepare_person_document(IlkSetDocumentRequest {
            ilk_id: ilk_id.to_string(),
            document: None,
            settings: Some(settings),
        })
    }

    /// Laura's document as the plain ED's package writes it at her birth: her names, her short id
    /// and her personality, its asset's hash and its settings.
    fn ed2_plain_ed_document() -> Value {
        json!({
            "schema": 1,
            "display_name": "Laura Gómez",
            "company_name": "Acme",
            "short_id": "ed4qm7k2xa",
            "personality": {
                "asset": format!("sha256:{}", "a".repeat(64)),
                "timezone": "America/Argentina/Buenos_Aires",
                "country_code": "AR",
                "primary_language": "es",
            },
        })
    }

    fn ed2_temp_blob_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("fluxbee-identity-{tag}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("a temp blob root");
        root
    }

    /// The files in `dir`, sorted.
    fn ed2_files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn ed2_set_mtime(path: &Path, secs_ago: u64) {
        let file = OpenOptions::new().write(true).open(path).expect("open");
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(secs_ago))
            .expect("set its modification time");
    }

    #[test]
    fn the_person_document_migration_adds_its_two_columns_and_stamps_v8() {
        let sql = MIGRATION_V8_PERSON_DOCUMENT;
        assert!(sql.contains(
            "ALTER TABLE identity_ilks ADD COLUMN IF NOT EXISTS document JSONB NULL, \
             ADD COLUMN IF NOT EXISTS document_hash TEXT NULL;"
        ));
        assert!(sql.contains(
            "INSERT INTO identity_schema_migrations (version, name) VALUES (8, 'person_document') \
             ON CONFLICT (version) DO NOTHING;"
        ));
        // The two statements, and nothing that rewrites a row or sets a default.
        assert_eq!(sql.matches(';').count(), 2);
        assert!(!sql.contains("UPDATE"));
        assert!(!sql.contains("DEFAULT"));
    }

    /// ILK_CREATE_VIRTUAL with an `ilk_id`: born with it; the same call again answers the same and
    /// changes nothing; any other holder of the id answers ILK_ID_TAKEN, and nothing changes.
    #[test]
    fn a_virtual_person_born_with_its_id_is_born_once() {
        let mut store = rg_store();
        let (ok, created) =
            ed2_create_with_id(&mut store, LC_TENANT, " Laura ", Some("Acme"), ED2_LAURA)
                .expect("born with its id");
        assert!(created);
        let expected =
            json!({"status": "ok", "ilk_id": ED2_LAURA, "tenant_id": LC_TENANT, "virtual": true});
        assert_eq!(ok, expected);
        let record = store.ilks[ED2_LAURA].clone();
        assert!(record.is_virtual);
        assert_eq!(record.ilk_type, "human");
        assert_eq!(
            record.identification,
            json!({"display_name": "Laura", "company_name": "Acme"})
        );

        // Again, with the same values (the names as the record trims them): the same, created
        // nothing.
        let before = store.ilks.clone();
        for (name, company) in [("Laura", Some("Acme")), ("  Laura", Some(" Acme  "))] {
            let (again, created) =
                ed2_create_with_id(&mut store, LC_TENANT, name, company, ED2_LAURA)
                    .expect("the same person");
            assert!(!created);
            assert_eq!(again, expected);
        }
        assert_eq!(store.ilks, before);

        // Another tenant, other names, no company where she has one: the id is taken.
        for (tenant_id, name, company) in [
            (OTHER_TENANT, "Laura", Some("Acme")),
            (LC_TENANT, "Laura G.", Some("Acme")),
            (LC_TENANT, "Laura", Some("Acme Inc")),
            (LC_TENANT, "Laura", None),
        ] {
            let (code, detail) = ed_refusal(
                ed2_create_with_id(&mut store, tenant_id, name, company, ED2_LAURA)
                    .expect_err("taken"),
            );
            assert_eq!(code, ILK_ID_TAKEN, "{tenant_id} {name} {company:?}");
            // The detail repeats none of the request's values.
            assert!(!detail.contains("Laura"), "{detail}");
        }

        // A real person's id, a node's, a system ILK's and a marked virtual person's are taken too.
        let ana = rg_with_ana(&mut store);
        let node = ed2_node(&mut store, "AI.ed4qm7k2xa@worker1", LC_TENANT);
        let system = deterministic_system_ilk_id("SY.admin@motherbee");
        store
            .ilks
            .insert(system.clone(), rt_seeded("SY.admin", "motherbee"));
        let marked = "ilk:6b6b6b6b-6b6b-46b6-86b6-6b6b6b6b6b6b";
        ed2_create_with_id(&mut store, LC_TENANT, "Pablo", None, marked).expect("Pablo");
        store.ilks.get_mut(marked).unwrap().deleted_at_ms = Some(1);
        for holder in [&ana, &node, &system, &marked.to_string()] {
            let (code, _) = ed_refusal(
                ed2_create_with_id(&mut store, LC_TENANT, "Pablo", None, holder)
                    .expect_err("taken"),
            );
            assert_eq!(code, ILK_ID_TAKEN, "{holder}");
        }
        // And an id an alias still names, a merged temporary's.
        let merged = "ilk:7c7c7c7c-7c7c-47c7-87c7-7c7c7c7c7c7c";
        store.aliases.insert(
            merged.to_string(),
            AliasRecord {
                canonical_ilk_id: ana.clone(),
                expires_at_ms: u64::MAX,
            },
        );
        let (code, _) = ed_refusal(
            ed2_create_with_id(&mut store, LC_TENANT, "Pablo", None, merged).expect_err("taken"),
        );
        assert_eq!(code, ILK_ID_TAKEN);

        // An id in another spelling is refused before anything else.
        for spelling in [
            ED2_LAURA.to_ascii_uppercase(),
            ED2_LAURA.replace("ilk:", "tnt:"),
            ED2_LAURA.trim_start_matches("ilk:").to_string(),
            "ilk:not-a-uuid".to_string(),
        ] {
            let (code, _) = ed_refusal(
                ed2_create_with_id(&mut store, LC_TENANT, "Pablo", None, &spelling)
                    .expect_err("another spelling"),
            );
            assert_eq!(code, "INVALID_REQUEST", "{spelling}");
        }
        assert_eq!(store.ilks[ED2_LAURA], record);

        // The request takes the id on the wire, and only the known keys.
        let req: IlkCreateVirtualRequest = serde_json::from_value(json!({
            "tenant_id": LC_TENANT, "display_name": "Laura", "ilk_id": ED2_LAURA
        }))
        .expect("with an id");
        assert_eq!(req.ilk_id.as_deref(), Some(ED2_LAURA));
        assert!(serde_json::from_value::<IlkCreateVirtualRequest>(json!({
            "tenant_id": LC_TENANT, "display_name": "Laura", "id": ED2_LAURA
        }))
        .is_err());
    }

    /// ILK_SET_WORKS_FOR's rules: each refusal changes nothing; a set, the same again, a new role
    /// and a clear, each changing the record only when it differs.
    #[test]
    fn whom_a_node_works_for_is_set_checked_and_cleared() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let conscious = ed2_node(&mut store, "AI.ed4qm7k2xa@worker1", LC_TENANT);
        let other_node = ed2_node(&mut store, "IO.wapp.ed4qm7k2xa@worker1", LC_TENANT);
        let foreigner = ed_create(&mut store, OTHER_TENANT, "Otto", None).expect("Otto")["ilk_id"]
            .as_str()
            .unwrap()
            .to_string();
        let system = deterministic_system_ilk_id("SY.admin@motherbee");
        store
            .ilks
            .insert(system.clone(), rt_seeded("SY.admin", "motherbee"));
        let gone_person = ed_create(&mut store, LC_TENANT, "Gone", None).expect("Gone")["ilk_id"]
            .as_str()
            .unwrap()
            .to_string();
        store.ilks.get_mut(&gone_person).unwrap().deleted_at_ms = Some(1);
        let gone_node = ed2_node(&mut store, "AI.gone@worker1", LC_TENANT);
        store.ilks.get_mut(&gone_node).unwrap().deleted_at_ms = Some(1);
        let nobody = "ilk:9d9d9d9d-9d9d-49d9-89d9-9d9d9d9d9d9d";
        let laura_upper = laura.to_ascii_uppercase();
        let conscious_upper = conscious.to_ascii_uppercase();

        let before = store.ilks.clone();
        for (ilk_id, works_for, work_role, code) in [
            // The ILK: a node's, active.
            (
                nobody,
                Some(laura.as_str()),
                Some("conscious"),
                "ILK_NOT_FOUND",
            ),
            (
                gone_node.as_str(),
                Some(laura.as_str()),
                Some("conscious"),
                "ILK_NOT_FOUND",
            ),
            (
                ana.as_str(),
                Some(laura.as_str()),
                Some("conscious"),
                "INVALID_ILK_TYPE",
            ),
            (
                system.as_str(),
                Some(laura.as_str()),
                Some("agent"),
                "INVALID_ILK_TYPE",
            ),
            // The person: an active person of the ILK's own tenant.
            (
                conscious.as_str(),
                Some(nobody),
                Some("conscious"),
                PERSON_NOT_FOUND,
            ),
            (
                conscious.as_str(),
                Some(gone_person.as_str()),
                Some("conscious"),
                PERSON_NOT_FOUND,
            ),
            (
                conscious.as_str(),
                Some(other_node.as_str()),
                Some("conscious"),
                "INVALID_ILK_TYPE",
            ),
            (
                conscious.as_str(),
                Some(foreigner.as_str()),
                Some("conscious"),
                TENANT_MISMATCH,
            ),
            // The pair: a known role, and a person and a role together.
            (
                conscious.as_str(),
                Some(laura.as_str()),
                Some("soul"),
                "INVALID_REQUEST",
            ),
            (
                conscious.as_str(),
                Some(laura.as_str()),
                Some("Conscious"),
                "INVALID_REQUEST",
            ),
            (
                conscious.as_str(),
                Some(laura.as_str()),
                None,
                "INVALID_REQUEST",
            ),
            (
                conscious.as_str(),
                None,
                Some("conscious"),
                "INVALID_REQUEST",
            ),
            // Only a capability works for nobody.
            (
                conscious.as_str(),
                None,
                Some("connector"),
                "INVALID_REQUEST",
            ),
            (
                conscious.as_str(),
                None,
                Some("Capability"),
                "INVALID_REQUEST",
            ),
            // Ids in their canonical spelling only.
            (
                conscious.as_str(),
                Some(laura_upper.as_str()),
                Some("conscious"),
                "INVALID_REQUEST",
            ),
            (
                conscious_upper.as_str(),
                Some(laura.as_str()),
                Some("conscious"),
                "INVALID_REQUEST",
            ),
        ] {
            let (code_seen, _) = ed_refusal(
                ed2_works_for(&mut store, ilk_id, works_for, work_role).expect_err("refused"),
            );
            assert_eq!(code_seen, code, "{ilk_id} {works_for:?} {work_role:?}");
        }
        assert_eq!(store.ilks, before);

        // Set: the record and its SHM entry name Laura and the role.
        let (ok, changed) =
            ed2_works_for(&mut store, &conscious, Some(&laura), Some("conscious")).expect("set");
        assert!(changed);
        assert_eq!(
            ok,
            json!({"status": "ok", "ilk_id": conscious, "works_for": laura,
                   "work_role": "conscious"})
        );
        assert_eq!(
            store.ilks[&conscious].works_for.as_deref(),
            Some(laura.as_str())
        );
        assert_eq!(
            store.ilks[&conscious].work_role.as_deref(),
            Some("conscious")
        );
        let laura_bytes = *parse_prefixed_uuid(&laura, "ilk").unwrap().as_bytes();
        let entry = ilk_entry_from_record(&store.ilks[&conscious]).expect("its entry");
        assert_eq!(
            (entry.works_for, entry.work_role),
            (laura_bytes, json_router::shm::ILK_WORK_ROLE_CONSCIOUS)
        );

        // The same again changes nothing.
        let set = store.ilks.clone();
        let (again, changed) =
            ed2_works_for(&mut store, &conscious, Some(&laura), Some("conscious")).expect("again");
        assert!(!changed);
        assert_eq!(again, ok);
        assert_eq!(store.ilks, set);

        // A real person is a person too, and another role is a change.
        let (_, changed) =
            ed2_works_for(&mut store, &other_node, Some(&ana), Some("channel")).expect("Ana's");
        assert!(changed);
        let (_, changed) =
            ed2_works_for(&mut store, &other_node, Some(&ana), Some("agent")).expect("a new role");
        assert!(changed);
        assert_eq!(store.ilks[&other_node].work_role.as_deref(), Some("agent"));

        // Two nulls clear it, and a clear again changes nothing.
        let (cleared, changed) = ed2_works_for(&mut store, &conscious, None, None).expect("clear");
        assert!(changed);
        assert_eq!(
            cleared,
            json!({"status": "ok", "ilk_id": conscious, "works_for": null, "work_role": null})
        );
        assert_eq!(
            (
                &store.ilks[&conscious].works_for,
                &store.ilks[&conscious].work_role
            ),
            (&None, &None)
        );
        let entry = ilk_entry_from_record(&store.ilks[&conscious]).expect("its entry");
        assert_eq!(
            (entry.works_for, entry.work_role),
            ([0u8; 16], ILK_WORK_ROLE_NONE)
        );
        let (_, changed) = ed2_works_for(&mut store, &conscious, None, None).expect("clear again");
        assert!(!changed);

        // The stage 3 roles (docs/digital-executive-v1-stage-3.md §2): a connector and a capability
        // work for a person as the others do, and a capability alone may work for nobody, a
        // capability of every ED of its tenant.
        let (_, changed) = ed2_works_for(&mut store, &other_node, Some(&laura), Some("connector"))
            .expect("a connector");
        assert!(changed);
        let (_, changed) = ed2_works_for(&mut store, &other_node, Some(&laura), Some("capability"))
            .expect("a capability of Laura");
        assert!(changed);
        let entry = ilk_entry_from_record(&store.ilks[&other_node]).expect("its entry");
        assert_eq!(
            (entry.works_for, entry.work_role),
            (laura_bytes, ILK_WORK_ROLE_CAPABILITY)
        );
        let (for_every_ed, changed) =
            ed2_works_for(&mut store, &other_node, None, Some("capability"))
                .expect("a capability of every ED");
        assert!(changed);
        assert_eq!(
            for_every_ed,
            json!({"status": "ok", "ilk_id": other_node, "works_for": null,
                   "work_role": "capability"})
        );
        assert_eq!(
            (
                store.ilks[&other_node].works_for.as_deref(),
                store.ilks[&other_node].work_role.as_deref()
            ),
            (None, Some("capability"))
        );
        let entry = ilk_entry_from_record(&store.ilks[&other_node]).expect("its entry");
        assert_eq!(
            (entry.works_for, entry.work_role),
            ([0u8; 16], ILK_WORK_ROLE_CAPABILITY)
        );
        let (_, changed) = ed2_works_for(&mut store, &other_node, None, Some("capability"))
            .expect("the same again");
        assert!(!changed);
        let (_, changed) =
            ed2_works_for(&mut store, &other_node, None, None).expect("cleared again");
        assert!(changed);
    }

    /// ILK_SET_WORKS_FOR's request names `works_for` and `work_role` always, null to clear: a
    /// request that leaves one out is refused, never read as a clear.
    #[test]
    fn whom_a_node_works_for_is_never_cleared_by_omission() {
        let parse = |payload: Value| serde_json::from_value::<IlkSetWorksForRequest>(payload);
        let req = parse(json!({"ilk_id": ED2_LAURA, "works_for": null, "work_role": null}))
            .expect("a clear");
        assert_eq!((req.works_for, req.work_role), (None, None));
        let req = parse(json!({"ilk_id": ED2_LAURA, "works_for": ED2_LAURA,
                               "work_role": "channel", "change_reason": "cd_deploy step 8"}))
        .expect("a set");
        assert_eq!(req.work_role.as_deref(), Some("channel"));
        assert_eq!(req.change_reason.as_deref(), Some("cd_deploy step 8"));
        for payload in [
            json!({"ilk_id": ED2_LAURA}),
            json!({"ilk_id": ED2_LAURA, "works_for": null}),
            json!({"ilk_id": ED2_LAURA, "work_role": null}),
            json!({"ilk_id": ED2_LAURA, "works_for": null, "work_role": null, "role": null}),
            json!({"ilk_id": ED2_LAURA, "works_for": 7, "work_role": null}),
        ] {
            assert!(parse(payload.clone()).is_err(), "{payload}");
        }
    }

    /// The document's checks, each `INVALID_REQUEST` naming what it takes; its canonical bytes
    /// (keys sorted at every depth, compact) and their SHA-256.
    #[test]
    fn a_persons_document_is_checked_and_hashed_from_its_canonical_bytes() {
        let (canonical, bytes) = check_person_document(&ed2_laura_document()).expect("valid");
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            "{\"company_name\":\"Acme\",\"display_name\":\"Laura Gómez\",\
             \"personality\":{\"country_code\":\"AR\",\"timezone\":\"America/Argentina/Buenos_Aires\"},\
             \"schema\":1}"
        );
        assert_eq!(canonical, ed2_laura_document());
        assert_eq!(
            sha256_hex_of(&bytes),
            "a639fac4b01806adaac2c7cdeef8d670d37a47c9ab7912cadbeaea164a16831e"
        );
        // Every key of the list is taken.
        let mut every = Map::new();
        for key in PERSON_DOCUMENT_KEYS {
            every.insert(key.to_string(), json!({}));
        }
        every.insert("schema".to_string(), json!(1));
        check_person_document(&Value::Object(every)).expect("every key");
        // A zone as the IANA database spells it, an old name kept as a link among them; or a
        // personality that names none.
        for personality in [
            json!({"timezone": "America/Buenos_Aires"}),
            json!({"timezone": "Europe/Madrid", "country_code": "ES"}),
            json!({"country_code": "AR"}),
        ] {
            check_person_document(&json!({"schema": 1, "personality": personality}))
                .expect("a zone, or none");
        }

        // Exactly 64 KiB once serialized is fine; one byte more is not.
        let at_limit = |extra: usize| {
            let base = serde_json::to_vec(&json!({"schema": 1, "public": ""}))
                .unwrap()
                .len();
            json!({"schema": 1, "public": "x".repeat(PERSON_DOCUMENT_MAX_BYTES - base + extra)})
        };
        let (_, bytes) = check_person_document(&at_limit(0)).expect("64 KiB");
        assert_eq!(bytes.len(), PERSON_DOCUMENT_MAX_BYTES);

        for (document, reason) in [
            (json!(["schema", 1]), "a JSON object"),
            (json!("{}"), "a JSON object"),
            (json!({"display_name": "Laura"}), "\"schema\": 1"),
            (json!({"schema": 2}), "\"schema\": 1"),
            (json!({"schema": "1"}), "\"schema\": 1"),
            (json!({"schema": 1.5}), "\"schema\": 1"),
            (
                json!({"schema": 1, "email": "laura@acme.com"}),
                "top-level keys",
            ),
            (at_limit(1), "65536 bytes"),
            (
                json!({"schema": 1, "personality": {"timezone": "America/Buenos Aires"}}),
                "IANA",
            ),
            (
                json!({"schema": 1, "personality": {"timezone": "europe/madrid"}}),
                "IANA",
            ),
            (json!({"schema": 1, "personality": {"timezone": 3}}), "IANA"),
        ] {
            let (code, detail) = ed_refusal(check_person_document(&document).expect_err("refused"));
            assert_eq!(code, "INVALID_REQUEST", "{document}");
            assert!(detail.contains(reason), "{detail}");
            // The detail names what the document takes, never what it held.
            for value in ["laura@acme.com", "Buenos Aires", "europe/madrid"] {
                assert!(!detail.contains(value), "{detail}");
            }
        }
    }

    /// The document is a person's, real or virtual, active: a node, a system ILK, a marked person
    /// and an unknown id are refused. The same document again is no new version.
    #[test]
    fn only_an_active_person_has_a_document_and_the_same_one_is_no_new_version() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let node = ed2_node(&mut store, "AI.ed4qm7k2xa@worker1", LC_TENANT);
        let system = deterministic_system_ilk_id("SY.admin@motherbee");
        store
            .ilks
            .insert(system.clone(), rt_seeded("SY.admin", "motherbee"));
        let gone = ed_create(&mut store, LC_TENANT, "Gone", None).expect("Gone")["ilk_id"]
            .as_str()
            .unwrap()
            .to_string();
        store.ilks.get_mut(&gone).unwrap().deleted_at_ms = Some(1);
        let laura_upper = laura.to_ascii_uppercase();
        for (ilk_id, code) in [
            (node.as_str(), "INVALID_ILK_TYPE"),
            (system.as_str(), "INVALID_ILK_TYPE"),
            (gone.as_str(), "ILK_NOT_FOUND"),
            ("ilk:9d9d9d9d-9d9d-49d9-89d9-9d9d9d9d9d9d", "ILK_NOT_FOUND"),
            (laura_upper.as_str(), "INVALID_REQUEST"),
        ] {
            let (seen, _) = ed_refusal(
                ed2_document(&store, ilk_id, ed2_laura_document()).expect_err("refused"),
            );
            assert_eq!(seen, code, "{ilk_id}");
        }

        for person in [&laura, &ana] {
            let document = ed2_document(&store, person, ed2_laura_document()).expect("a person's");
            assert!(document.changed);
            assert_eq!(document.hash, sha256_hex_of(&document.bytes));
            // Checking changes nothing; applying does.
            assert_eq!(store.ilks[person].document_hash, None);
            store.apply_person_document(&document);
            assert_eq!(
                store.ilks[person].document_hash.as_deref(),
                Some(document.hash.as_str())
            );
            assert_eq!(
                store.ilks[person].document.as_ref(),
                Some(&ed2_laura_document())
            );
            // The same document, its keys in another order, is the same version.
            let mut reordered = Map::new();
            for (key, value) in ed2_laura_document().as_object().unwrap().iter().rev() {
                reordered.insert(key.clone(), value.clone());
            }
            let again = ed2_document(&store, person, Value::Object(reordered)).expect("again");
            assert!(!again.changed);
            assert_eq!(again.hash, document.hash);
            // Another is a new version.
            let mut changed = ed2_laura_document();
            changed["short_id"] = json!("ed4qm7k2xa");
            assert!(
                ed2_document(&store, person, changed)
                    .expect("another")
                    .changed
            );
        }
        let uuid = laura.trim_start_matches("ilk:");
        let document = ed2_document(&store, &laura, ed2_laura_document()).expect("Laura's");
        assert_eq!(
            document.file_name().as_deref(),
            Some(format!("person-{uuid}_{}.json", &document.hash[..16]).as_str())
        );
    }

    /// ILK_SET_DOCUMENT's request: its person and one of `document` and `settings`, a null one read
    /// as absent; any other field, or no person, is refused before any check, with a fixed text
    /// (`process_system_message`).
    #[test]
    fn the_document_request_reads_a_document_or_settings_and_nothing_else() {
        let parse = serde_json::from_value::<IlkSetDocumentRequest>;
        let settings = parse(json!({"ilk_id": "ilk:x", "settings": {"timezone": "Europe/Madrid"}}))
            .expect("settings");
        assert_eq!(settings.mode(), "settings");
        assert!(settings.document.is_none());
        let whole = parse(json!({"ilk_id": "ilk:x", "document": {"schema": 1}, "settings": null}))
            .expect("a document");
        assert_eq!(whole.mode(), "document");
        assert!(whole.settings.is_none());
        for payload in [
            json!({"ilk_id": "ilk:x", "document": {"schema": 1}, "tenant_id": "tnt:x"}),
            json!({"document": {"schema": 1}}),
            json!({"ilk_id": 7, "settings": {"timezone": "Europe/Madrid"}}),
        ] {
            assert!(parse(payload.clone()).is_err(), "{payload}");
        }
    }

    /// The settings mode (docs/digital-executive-v1-cloud-asks.md §1.4): only the settings it names
    /// change, in the personality of the document the person was born with, every other field as
    /// it was; `region_code` and `deals_with` are set and removed; the same settings again are no new
    /// version; an old zone name kept as a link is taken.
    #[test]
    fn a_persons_settings_change_only_its_settings() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let born = ed2_document(&store, &laura, ed2_plain_ed_document()).expect("born");
        store.apply_person_document(&born);

        // Laura moves to Madrid.
        let moved = ed2_settings(
            &store,
            &laura,
            json!({"timezone": "Europe/Madrid", "country_code": "ES"}),
        )
        .expect("moved");
        let mut expected = ed2_plain_ed_document();
        expected["personality"]["timezone"] = json!("Europe/Madrid");
        expected["personality"]["country_code"] = json!("ES");
        assert_eq!(moved.document, expected);
        assert!(moved.changed);
        assert_eq!(moved.hash, sha256_hex_of(&moved.bytes));
        // Checking changes nothing; applying does.
        assert_eq!(
            store.ilks[&laura].document_hash.as_deref(),
            Some(born.hash.as_str())
        );
        store.apply_person_document(&moved);
        assert_eq!(store.ilks[&laura].document.as_ref(), Some(&expected));

        // The same settings again: the same version.
        let again = ed2_settings(&store, &laura, json!({"country_code": "ES"})).expect("again");
        assert!(!again.changed);
        assert_eq!(again.hash, moved.hash);

        // A region and what she deals with set, then removed with an old zone name the database
        // keeps as a link.
        let deals_with = "Facturación y cobranzas de Acme.";
        let set = ed2_settings(
            &store,
            &laura,
            json!({"region_code": "MD", "deals_with": deals_with}),
        )
        .expect("set");
        let personality = &set.document["personality"];
        assert_eq!(personality["region_code"], json!("MD"));
        assert_eq!(personality["deals_with"], json!(deals_with));
        store.apply_person_document(&set);
        let back = ed2_settings(
            &store,
            &laura,
            json!({
                "region_code": null,
                "deals_with": null,
                "timezone": "America/Buenos_Aires"
            }),
        )
        .expect("back");
        let mut expected = ed2_plain_ed_document();
        expected["personality"]["timezone"] = json!("America/Buenos_Aires");
        expected["personality"]["country_code"] = json!("ES");
        assert_eq!(back.document, expected);
        // Removing what is not there changes nothing.
        store.apply_person_document(&back);
        let none = ed2_settings(&store, &laura, json!({"region_code": null})).expect("none");
        assert!(!none.changed);
    }

    /// The settings mode's refusals, each INVALID_REQUEST naming what it takes and never a value:
    /// its own shape; a zone the IANA database does not spell so; a person with no document yet, or
    /// one whose document has no personality; both modes at once, or neither. The person's ILK is
    /// checked as in the whole mode.
    #[test]
    fn a_persons_settings_are_checked_and_change_only_a_born_persons_document() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let node = ed2_node(&mut store, "AI.ed4qm7k2xa@worker1", LC_TENANT);
        let born = ed2_document(&store, &laura, ed2_plain_ed_document()).expect("born");
        store.apply_person_document(&born);

        for (settings, reason) in [
            (json!("Europe/Madrid"), "in a JSON object"),
            (json!({}), "in a JSON object"),
            (json!({"display_name": "Lucía"}), "and nothing else"),
            (
                json!({"timezone": "Europe/Madrid", "email": "lucia@acme.com"}),
                "and nothing else",
            ),
            (json!({"timezone": null}), "timezone is text"),
            (json!({"country_code": ""}), "country_code is text"),
            (json!({"country_code": "  "}), "country_code is text"),
            (json!({"primary_language": 7}), "primary_language is text"),
            (
                json!({"primary_language": "e".repeat(65)}),
                "at most 64 bytes",
            ),
            (json!({"region_code": "M\nD"}), "or null to remove it"),
            (
                json!({"deals_with": "x".repeat(1025)}),
                "at most 1024 bytes",
            ),
            (
                json!({"deals_with": "Sales.\nInvoices."}),
                "or null to remove it",
            ),
            (json!({"timezone": "Europe/Atlantis"}), "IANA"),
            (json!({"timezone": "europe/madrid"}), "IANA"),
            (json!({"timezone": " Europe/Madrid"}), "IANA"),
        ] {
            let (code, detail) =
                ed_refusal(ed2_settings(&store, &laura, settings.clone()).expect_err("refused"));
            assert_eq!(code, "INVALID_REQUEST", "{settings}");
            assert!(detail.contains(reason), "{settings}: {detail}");
            for value in ["Lucía", "lucia@acme.com", "Atlantis", "europe/madrid"] {
                assert!(!detail.contains(value), "{detail}");
            }
        }

        // A person with no document yet, then one whose document has no personality.
        let (code, detail) = ed_refusal(
            ed2_settings(&store, &ana, json!({"timezone": "Europe/Madrid"})).expect_err("none yet"),
        );
        assert_eq!(code, "INVALID_REQUEST");
        assert!(detail.contains("no document yet"), "{detail}");
        let bare = ed2_document(&store, &ana, json!({"schema": 1, "display_name": "Ana"}))
            .expect("a document with no personality");
        store.apply_person_document(&bare);
        let (code, detail) = ed_refusal(
            ed2_settings(&store, &ana, json!({"timezone": "Europe/Madrid"})).expect_err("none"),
        );
        assert_eq!(code, "INVALID_REQUEST");
        assert!(detail.contains("no personality"), "{detail}");

        // Both modes at once, or neither.
        for (document, settings) in [
            (
                Some(ed2_plain_ed_document()),
                Some(json!({"timezone": "Europe/Madrid"})),
            ),
            (None, None),
        ] {
            let (code, detail) = ed_refusal(
                store
                    .prepare_person_document(IlkSetDocumentRequest {
                        ilk_id: laura.clone(),
                        document,
                        settings,
                    })
                    .expect_err("exactly one"),
            );
            assert_eq!(code, "INVALID_REQUEST");
            assert!(
                detail.contains("exactly one of document and settings"),
                "{detail}"
            );
        }

        // An ILK that is no active person, as in the whole mode.
        for (ilk_id, code) in [
            (node.as_str(), "INVALID_ILK_TYPE"),
            ("ilk:9d9d9d9d-9d9d-49d9-89d9-9d9d9d9d9d9d", "ILK_NOT_FOUND"),
        ] {
            let (seen, _) = ed_refusal(
                ed2_settings(&store, ilk_id, json!({"timezone": "Europe/Madrid"}))
                    .expect_err("refused"),
            );
            assert_eq!(seen, code, "{ilk_id}");
        }
        // No refusal changed Laura's document.
        assert_eq!(
            store.ilks[&laura].document_hash.as_deref(),
            Some(born.hash.as_str())
        );
    }

    /// The file: exactly the canonical bytes, under its name, 0644, the folder made when missing,
    /// no temp file left behind; each person keeps its newest three, and the current one always.
    #[test]
    fn a_persons_document_is_written_whole_and_its_newest_three_are_kept() {
        use std::os::unix::fs::PermissionsExt as _;
        let blob_root = ed2_temp_blob_root("people");
        let people = blob_root.join(PEOPLE_DIR_NAME);
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let version = |store: &IdentityStore, person: &str, n: u64| {
            let mut document = ed2_laura_document();
            document["short_id"] = json!(format!("v{n}"));
            ed2_document(store, person, document).expect("a version")
        };

        let first = version(&store, &laura, 1);
        let name = write_person_document_file(&people, &first).expect("written");
        assert_eq!(Some(name.clone()), first.file_name());
        let path = people.join(&name);
        assert_eq!(fs::read(&path).expect("read back"), first.bytes);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        // Only the people folder in the blob root, and only the file in it.
        assert_eq!(ed2_files(&blob_root), vec![PEOPLE_DIR_NAME.to_string()]);
        assert_eq!(ed2_files(&people), vec![name.clone()]);
        // Written again, it is the same file.
        write_person_document_file(&people, &first).expect("again");
        assert_eq!(fs::read(&path).unwrap(), first.bytes);

        // Ana's file, and a file that is no person's, are never pruned with Laura's.
        let anas = write_person_document_file(&people, &version(&store, &ana, 1)).expect("Ana's");
        fs::write(people.join("README"), b"not a person's").unwrap();
        let laura_prefix = format!("person-{}_", laura.trim_start_matches("ilk:"));
        fs::write(people.join(format!("{laura_prefix}not-hex.json")), b"{}").unwrap();

        // Laura's versions 2 to 4, each newer than the last.
        let mut names = vec![name];
        for n in 2..=4 {
            let next = version(&store, &laura, n);
            names.push(write_person_document_file(&people, &next).expect("a version"));
        }
        for (age, name) in names.iter().rev().enumerate() {
            ed2_set_mtime(&people.join(name), 100 * (age as u64 + 1));
        }
        let removed =
            prune_person_documents(&people, PERSON_FILE_PREFIX, &laura, &names[3]).expect("pruned");
        assert_eq!(removed, vec![names[0].clone()]);
        let left = ed2_files(&people);
        for kept in &names[1..] {
            assert!(left.contains(kept), "{left:?}");
        }
        assert!(left.contains(&anas));
        assert!(left.contains(&"README".to_string()));
        assert!(left.contains(&format!("{laura_prefix}not-hex.json")));

        // The current file stays even when it is the oldest: version 2 named again.
        ed2_set_mtime(&people.join(&names[1]), 10_000);
        let removed =
            prune_person_documents(&people, PERSON_FILE_PREFIX, &laura, &names[1]).expect("pruned");
        assert!(removed.is_empty(), "{removed:?}");
        let fifth = version(&store, &laura, 5);
        let fifth_name = write_person_document_file(&people, &fifth).expect("v5");
        let removed =
            prune_person_documents(&people, PERSON_FILE_PREFIX, &laura, &names[1]).expect("pruned");
        assert_eq!(
            removed,
            vec![names[2].clone()],
            "v3 is the oldest but the current"
        );
        let left = ed2_files(&people);
        for kept in [&names[1], &names[3], &fifth_name] {
            assert!(left.contains(kept), "{left:?}");
        }

        // A people folder that cannot be made writes nothing and says so.
        let blocked = blob_root.join("blocked");
        fs::write(&blocked, b"a file").unwrap();
        assert!(write_person_document_file(&blocked.join(PEOPLE_DIR_NAME), &first).is_err());
        let _ = fs::remove_dir_all(&blob_root);
    }

    /// ILK_SET_DOCUMENT's write on the primary: the file, then the record and its delta; the same
    /// document again is no delta, and rewrites a missing file; a file that cannot be written
    /// changes nothing.
    #[tokio::test]
    async fn the_primary_writes_a_persons_document_and_its_record_together() {
        let blob_root = ed2_temp_blob_root("primary");
        let mut runtime = IdentityRuntime::new(
            &test_hive(Some("SY.frontdesk.gov@motherbee")),
            PathBuf::from("/tmp"),
            true,
            None,
        );
        assert_eq!(
            runtime.people_dir,
            PathBuf::from(DEFAULT_BLOB_ROOT).join(PEOPLE_DIR_NAME)
        );
        runtime.people_dir = blob_root.join(PEOPLE_DIR_NAME);
        runtime.store = rg_store();
        let laura = ed_laura(&mut runtime.store);

        let document = runtime
            .store
            .prepare_person_document(ed2_whole(&laura, ed2_laura_document()))
            .expect("checked");
        let hash = document.hash.clone();
        let file = document.file_name().expect("its file");
        let mut deltas = Vec::new();
        let answer = runtime
            .commit_person_document(&mut deltas, document.clone())
            .await;
        assert_eq!(
            answer,
            json!({"status": "ok", "ilk_id": laura, "document_hash": hash, "file": file})
        );
        assert_eq!(
            fs::read(runtime.people_dir.join(&file)).expect("its file"),
            document.bytes
        );
        assert_eq!(
            runtime.store.ilks[&laura].document_hash.as_deref(),
            Some(hash.as_str())
        );
        assert_eq!(deltas.len(), 1);
        let IdentityDelta::IlkUpsert { ilk } = &deltas[0].delta else {
            panic!("an ilk upsert");
        };
        assert_eq!(ilk.document_hash.as_deref(), Some(hash.as_str()));
        assert_eq!(ilk.document.as_ref(), Some(&ed2_laura_document()));

        // The same again: no delta. With its file removed by hand, the file comes back, no delta.
        let again = runtime
            .store
            .prepare_person_document(ed2_whole(&laura, ed2_laura_document()))
            .expect("checked");
        assert!(!again.changed);
        let mut deltas = Vec::new();
        assert_eq!(
            runtime
                .commit_person_document(&mut deltas, again.clone())
                .await,
            answer
        );
        assert!(deltas.is_empty());
        fs::remove_file(runtime.people_dir.join(&file)).unwrap();
        assert_eq!(
            runtime.commit_person_document(&mut deltas, again).await,
            answer
        );
        assert!(deltas.is_empty());
        assert!(runtime.people_dir.join(&file).is_file());

        // Five versions more: the newest three files are left.
        let mut files = vec![file.clone()];
        for n in 1..=5 {
            let mut changed = ed2_laura_document();
            changed["short_id"] = json!(format!("v{n}"));
            let next = runtime
                .store
                .prepare_person_document(ed2_whole(&laura, changed))
                .expect("checked");
            // Each file older than the next, whatever the clock's grain.
            for (index, name) in files.iter().enumerate() {
                let path = runtime.people_dir.join(name);
                if path.exists() {
                    ed2_set_mtime(&path, 1_000 - 10 * index as u64);
                }
            }
            files.push(next.file_name().unwrap());
            let mut deltas = Vec::new();
            let answer = runtime.commit_person_document(&mut deltas, next).await;
            assert_eq!(answer["status"], json!("ok"));
            assert_eq!(deltas.len(), 1);
        }
        let mut newest = files[files.len() - PERSON_DOCUMENT_VERSIONS_KEPT..].to_vec();
        newest.sort();
        assert_eq!(ed2_files(&runtime.people_dir), newest);

        // A people folder that cannot be written: DOCUMENT_WRITE_FAILED, nothing changed.
        let held = runtime.store.ilks[&laura].clone();
        let blocked = blob_root.join("blocked");
        fs::write(&blocked, b"a file").unwrap();
        runtime.people_dir = blocked.join(PEOPLE_DIR_NAME);
        let mut changed = ed2_laura_document();
        changed["short_id"] = json!("v6");
        let next = runtime
            .store
            .prepare_person_document(ed2_whole(&laura, changed))
            .expect("checked");
        let mut deltas = Vec::new();
        let answer = runtime.commit_person_document(&mut deltas, next).await;
        assert_eq!(answer["error_code"], json!(DOCUMENT_WRITE_FAILED));
        assert!(deltas.is_empty());
        assert_eq!(runtime.store.ilks[&laura], held);
        let _ = fs::remove_dir_all(&blob_root);
    }

    /// `person-<the ilk's uuid>_<n as 16 hex>.json`: a document file's name for the folder tests.
    fn ed2_file_of(ilk_id: &str, n: u64) -> String {
        format!("person-{}_{n:016x}.json", ilk_id.trim_start_matches("ilk:"))
    }

    /// A purge's documents (FINDINGS A-425): every file of the purged people goes, theirs alone:
    /// another person's, a name that is no document's and a link named as theirs stay. Ids that
    /// are not canonical, none at all, or a folder that is not there remove nothing.
    #[test]
    fn remove_people_documents_takes_the_purged_peoples_files_alone() {
        let blob_root = ed2_temp_blob_root("remove-documents");
        let people = blob_root.join(PEOPLE_DIR_NAME);
        fs::create_dir_all(&people).unwrap();
        let (laura, pedro, ana) = (
            format!("ilk:{}", Uuid::new_v4()),
            format!("ilk:{}", Uuid::new_v4()),
            format!("ilk:{}", Uuid::new_v4()),
        );
        for name in [
            ed2_file_of(&laura, 1),
            ed2_file_of(&laura, 2),
            ed2_file_of(&pedro, 1),
            ed2_file_of(&ana, 1),
        ] {
            fs::write(people.join(name), b"{}").unwrap();
        }
        let laura_prefix = format!("person-{}_", laura.trim_start_matches("ilk:"));
        let not_hex = format!("{laura_prefix}not-hex.json");
        fs::write(people.join("README"), b"not a person's").unwrap();
        fs::write(people.join(&not_hex), b"{}").unwrap();
        let link = ed2_file_of(&laura, 3);
        std::os::unix::fs::symlink(people.join(ed2_file_of(&ana, 1)), people.join(&link)).unwrap();

        let mut purged = vec![
            ed2_file_of(&laura, 1),
            ed2_file_of(&laura, 2),
            ed2_file_of(&pedro, 1),
        ];
        purged.sort();
        let removed = remove_people_documents(
            &people,
            &[laura.clone(), pedro.clone(), "not-an-ilk".to_string()],
        )
        .expect("removed");
        assert_eq!(removed, purged);
        let mut left = vec![
            ed2_file_of(&ana, 1),
            "README".to_string(),
            not_hex.clone(),
            link.clone(),
        ];
        left.sort();
        assert_eq!(ed2_files(&people), left);

        // Nothing more to remove, no id, an id that is no ilk's, no folder: nothing removed.
        assert!(
            remove_people_documents(&people, std::slice::from_ref(&laura))
                .expect("again")
                .is_empty()
        );
        assert!(remove_people_documents(&people, &[])
            .expect("none")
            .is_empty());
        assert!(remove_people_documents(&people, &["tnt:x".to_string()])
            .expect("not an ilk")
            .is_empty());
        assert!(
            remove_people_documents(&blob_root.join("missing"), std::slice::from_ref(&ana))
                .expect("no folder")
                .is_empty()
        );
        assert_eq!(ed2_files(&people), left);
        let _ = fs::remove_dir_all(&blob_root);
    }

    /// A purge takes the person's documents out of the people folder on the primary (FINDINGS
    /// A-425): an ILK's purge, and a tenant's, which takes the people marked in it. A mark keeps
    /// them, and a replica never touches the folder.
    #[tokio::test]
    async fn a_purge_removes_the_persons_documents_on_the_primary_alone() {
        let blob_root = ed2_temp_blob_root("purge-documents");
        for is_primary in [true, false] {
            let mut runtime = IdentityRuntime::new(
                &test_hive(Some("SY.frontdesk.gov@motherbee")),
                PathBuf::from("/tmp"),
                is_primary,
                None,
            );
            let people = blob_root
                .join(if is_primary { "primary" } else { "replica" })
                .join(PEOPLE_DIR_NAME);
            fs::create_dir_all(&people).unwrap();
            runtime.people_dir = people.clone();
            runtime.store = rg_store();
            let laura = ed_laura(&mut runtime.store);
            let pedro = ed_create(&mut runtime.store, LC_TENANT, "Pedro", Some("Acme"))
                .expect("Pedro is born")["ilk_id"]
                .as_str()
                .expect("ilk_id")
                .to_string();
            let stranger = format!("ilk:{}", Uuid::new_v4());
            let mut all = vec![
                ed2_file_of(&laura, 1),
                ed2_file_of(&laura, 2),
                ed2_file_of(&pedro, 1),
                ed2_file_of(&stranger, 1),
            ];
            all.sort();
            for name in &all {
                fs::write(people.join(name), b"{}").unwrap();
            }
            let request = |ilk_id: &str| IlkDeleteRequest {
                ilk_id: ilk_id.to_string(),
                tenant_id: None,
                ilk_type: None,
                reason: None,
            };
            let mut deltas = Vec::new();

            let marked = runtime
                .run_lifecycle_op(&mut deltas, "mark", |store| {
                    store.delete_ilk(request(&laura), 1_000)
                })
                .await;
            assert_eq!(marked["status"], json!("ok"), "{marked}");
            assert_eq!(ed2_files(&people), all, "a mark keeps them");

            let purged = runtime
                .run_lifecycle_op(&mut deltas, "purge", |store| {
                    store.purge_ilk(request(&laura))
                })
                .await;
            assert_eq!(purged["status"], json!("ok"), "{purged}");
            let mut after_laura = vec![ed2_file_of(&pedro, 1), ed2_file_of(&stranger, 1)];
            after_laura.sort();
            assert_eq!(
                ed2_files(&people),
                if is_primary { after_laura } else { all.clone() },
                "primary {is_primary}"
            );

            for (what, done) in [
                (
                    "mark Pedro",
                    runtime
                        .run_lifecycle_op(&mut deltas, "mark", |store| {
                            store.delete_ilk(request(&pedro), 2_000)
                        })
                        .await,
                ),
                (
                    "mark the tenant",
                    runtime
                        .run_lifecycle_op(&mut deltas, "mark", |store| {
                            store.delete_tenant(lc_tenant(LC_TENANT), 3_000)
                        })
                        .await,
                ),
                (
                    "purge the tenant",
                    runtime
                        .run_lifecycle_op(&mut deltas, "purge", |store| {
                            store.purge_tenant(lc_tenant(LC_TENANT))
                        })
                        .await,
                ),
            ] {
                assert_eq!(done["status"], json!("ok"), "{what}: {done}");
            }
            assert!(!runtime.store.ilks.contains_key(&pedro));
            assert_eq!(
                ed2_files(&people),
                if is_primary {
                    vec![ed2_file_of(&stranger, 1)]
                } else {
                    all.clone()
                },
                "primary {is_primary}"
            );
        }
        let _ = fs::remove_dir_all(&blob_root);
    }

    /// The people folder follows `blob.path`, as the orchestrator's folders do.
    #[test]
    fn the_people_folder_is_under_the_configured_blob_root() {
        let mut hive = rt_hive("motherbee", "motherbee");
        assert_eq!(
            configured_blob_root(&hive),
            PathBuf::from("/var/lib/fluxbee/blob")
        );
        hive.blob = Some(BlobSection {
            path: Some("  ".to_string()),
        });
        assert_eq!(
            configured_blob_root(&hive),
            PathBuf::from(DEFAULT_BLOB_ROOT)
        );
        hive.blob = Some(BlobSection {
            path: Some(" /srv/fluxbee/blob ".to_string()),
        });
        let runtime = IdentityRuntime::new(&hive, PathBuf::from("/tmp"), true, None);
        assert_eq!(
            runtime.people_dir,
            PathBuf::from("/srv/fluxbee/blob/people")
        );
        let parsed: HiveFile = serde_yaml::from_str(
            "hive_id: motherbee\nrole: motherbee\nblob:\n  path: /data/blob\n  sync:\n    api_port: 8384\n",
        )
        .expect("a hive.yaml with a blob section");
        assert_eq!(configured_blob_root(&parsed), PathBuf::from("/data/blob"));
    }

    /// The SHM entry carries the document hash's first 8 bytes, on both projection paths, zeros for
    /// none or for a record whose hash is not 64 hex.
    #[test]
    fn the_shm_entry_carries_the_documents_hash_prefix() {
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let ana = rg_with_ana(&mut store);
        let document = ed2_document(&store, &laura, ed2_laura_document()).expect("checked");
        store.apply_person_document(&document);
        let prefix: [u8; 8] = hex::decode(&document.hash[..16])
            .unwrap()
            .try_into()
            .unwrap();

        let entry = ilk_entry_from_record(&store.ilks[&laura]).expect("Laura's entry");
        assert_eq!(entry.document_hash, prefix);
        let entry = ilk_entry_from_record(&store.ilks[&ana]).expect("Ana's entry");
        assert_eq!(entry.document_hash, [0u8; 8]);
        let mut broken = store.ilks[&laura].clone();
        broken.document_hash = Some("not-a-hash".to_string());
        assert_eq!(
            ilk_entry_from_record(&broken)
                .expect("an entry")
                .document_hash,
            [0u8; 8]
        );

        let entries = identity_shm_entries(&store).expect("region entries");
        let hash_of = |ilk_id: &str| {
            let uuid = *parse_prefixed_uuid(ilk_id, "ilk").unwrap().as_bytes();
            entries
                .ilks
                .iter()
                .find(|entry| entry.ilk_id == uuid)
                .map(|entry| entry.document_hash)
        };
        assert_eq!(hash_of(&laura), Some(prefix));
        assert_eq!(hash_of(&ana), Some([0u8; 8]));
    }

    /// What the two writes make reaches the region by the deltas they emit, and the Rust SDK reads
    /// them back: whom the node works for and the person's document hash prefix.
    #[test]
    fn the_relation_and_the_document_move_the_shm() {
        let name = format!("/jsid-ed2-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let limits = IdentityRegionLimits {
            max_ilks: 16,
            max_tenants: 4,
            max_vocabulary: 1,
            max_ilk_aliases: 4,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("identity region");
        let mut store = rg_store();
        let laura = ed_laura(&mut store);
        let conscious = ed2_node(&mut store, "AI.ed4qm7k2xa@motherbee", LC_TENANT);
        sync_identity_shm_mappings(&mut writer, &store).expect("the first snapshot");
        let read = |ilk_id: &str| {
            fluxbee_sdk::identity::find_ilk_by_id_from_shm_name(&name, ilk_id)
                .expect("read the region")
                .expect("the ILK")
        };
        assert_eq!(read(&conscious).works_for, None);
        assert_eq!(read(&laura).document_hash, None);

        ed2_works_for(&mut store, &conscious, Some(&laura), Some("conscious")).expect("set");
        let document = ed2_document(&store, &laura, ed2_laura_document()).expect("checked");
        store.apply_person_document(&document);
        let deltas: Vec<IdentityDeltaEnvelope> = [&conscious, &laura]
            .iter()
            .map(|ilk_id| {
                delta_envelope(IdentityDelta::IlkUpsert {
                    ilk: store.ilks[*ilk_id].clone(),
                })
            })
            .collect();
        apply_identity_shm_deltas(&mut writer, &store, MSG_ILK_SET_WORKS_FOR, &deltas[..1])
            .expect("the relation's delta");
        apply_identity_shm_deltas(&mut writer, &store, MSG_ILK_SET_DOCUMENT, &deltas[1..])
            .expect("the document's delta");
        let node = read(&conscious);
        assert_eq!(node.works_for.as_deref(), Some(laura.as_str()));
        assert_eq!(node.work_role.as_deref(), Some("conscious"));
        assert_eq!(
            read(&laura).document_hash.as_deref(),
            Some(&document.hash[..16])
        );

        // Cleared, it reads as nobody again.
        ed2_works_for(&mut store, &conscious, None, None).expect("clear");
        let delta = delta_envelope(IdentityDelta::IlkUpsert {
            ilk: store.ilks[&conscious].clone(),
        });
        apply_identity_shm_deltas(&mut writer, &store, MSG_ILK_SET_WORKS_FOR, &[delta])
            .expect("the clear's delta");
        assert_eq!(read(&conscious).works_for, None);
        assert_eq!(read(&conscious).work_role, None);

        drop(writer);
        if let Ok(cstr) = std::ffi::CString::new(name) {
            let _ = nix::sys::mman::shm_unlink(cstr.as_c_str());
        }
    }

    /// The document rides the wire only when set, so an older binary's record reads as none; a
    /// replica takes it from the primary's delta; ILK_GET carries it, and ILK_LIST its hash only.
    #[test]
    fn the_document_rides_the_wire_and_the_reads() {
        let mut primary = rg_store();
        let laura = ed_laura(&mut primary);
        let ana = rg_with_ana(&mut primary);
        let document = ed2_document(&primary, &laura, ed2_laura_document()).expect("checked");
        primary.apply_person_document(&document);

        let record = serde_json::to_value(&primary.ilks[&laura]).expect("record");
        assert_eq!(record["document"], ed2_laura_document());
        assert_eq!(record["document_hash"], json!(document.hash));
        let without = serde_json::to_value(&primary.ilks[&ana]).expect("record");
        assert!(without.get("document").is_none());
        assert!(without.get("document_hash").is_none());
        let old: IlkRecord = serde_json::from_value(without).expect("an old record");
        assert_eq!((old.document, old.document_hash), (None, None));

        let mut replica = rg_store();
        let line = serde_json::to_string(&delta_envelope(IdentityDelta::IlkUpsert {
            ilk: primary.ilks[&laura].clone(),
        }))
        .expect("encode");
        let received: IdentityDeltaEnvelope = serde_json::from_str(&line).expect("decode");
        replica.apply_delta(received.delta);
        assert_eq!(replica.ilks[&laura], primary.ilks[&laura]);

        let got = primary.get_ilk_payload(&laura, None).expect("get");
        assert_eq!(got["ilk"]["document"], ed2_laura_document());
        assert_eq!(got["ilk"]["document_hash"], json!(document.hash));
        let got = primary.get_ilk_payload(&ana, None).expect("get");
        assert!(got["ilk"].get("document").is_none());
        let listed = primary.list_ilks_payload(false, false, &PageAsk::default());
        let row = |ilk_id: &str| {
            listed["ilks"]
                .as_array()
                .expect("rows")
                .iter()
                .find(|row| row["ilk_id"] == ilk_id)
                .cloned()
                .expect("a row")
        };
        assert_eq!(row(&laura)["document_hash"], json!(document.hash));
        assert!(row(&laura).get("document").is_none());
        assert!(row(&ana).get("document_hash").is_none());
    }

    /// ILK_SET_WORKS_FOR and ILK_SET_DOCUMENT are the motherbee's SY.admin's alone, on the primary
    /// only: any other caller is refused before anything else, a replica answers NOT_PRIMARY, and a
    /// primary without its database DB_NOT_READY.
    #[tokio::test]
    async fn only_sy_admin_at_motherbee_sets_the_relation_and_the_document_on_the_primary() {
        let primary = IdentityRuntime::new(
            &test_hive(Some("SY.frontdesk.gov@motherbee")),
            PathBuf::from("/tmp"),
            true,
            None,
        );
        for (action, response) in [
            (MSG_ILK_SET_WORKS_FOR, MSG_ILK_SET_WORKS_FOR_RESPONSE),
            (MSG_ILK_SET_DOCUMENT, MSG_ILK_SET_DOCUMENT_RESPONSE),
        ] {
            assert!(primary.is_authorized(action, Some("SY.admin@motherbee")));
            for caller in [
                None,
                Some("SY.admin@worker1"),
                Some("SY.admin.relay@motherbee"),
                Some("SY.architect@motherbee"),
                Some("SY.frontdesk.gov@motherbee"),
                Some("SY.orchestrator@motherbee"),
                Some("SY.identity@motherbee"),
                Some("SY.deploy@motherbee"),
                Some("SY.cloud@motherbee"),
                Some("AI.ed4qm7k2xa@worker1"),
            ] {
                assert!(
                    !primary.is_authorized(action, caller),
                    "{action} {caller:?}"
                );
            }
            assert!(action_requires_primary(action));
            assert!(!is_lifecycle_action(action));
            assert_eq!(response_name(action), response);
        }

        let answer =
            |hive_id: &str, is_primary: bool, caller: &str, action: &str, payload: Value| {
                let hive = rt_hive(hive_id, if is_primary { "motherbee" } else { "worker" });
                let caller = caller.to_string();
                let action = action.to_string();
                let identity = format!("SY.identity@{hive_id}");
                async move {
                    let mut runtime =
                        IdentityRuntime::new(&hive, PathBuf::from("/tmp"), is_primary, None);
                    runtime.store = rg_store();
                    let laura = ed_laura(&mut runtime.store);
                    let node = ed2_node(&mut runtime.store, "AI.ed4qm7k2xa@worker1", LC_TENANT);
                    let before = runtime.store.ilks.clone();
                    let mut payload = payload;
                    payload["ilk_id"] = json!(if action == MSG_ILK_SET_WORKS_FOR {
                        node
                    } else {
                        laura.clone()
                    });
                    if payload.get("works_for").is_some() {
                        payload["works_for"] = json!(laura);
                    }
                    let (client, mut harness) = fluxbee_sdk::RouterDispatcherTestHarness::new(
                        &identity,
                        build_identity_rpc_profile().expect("profile"),
                    );
                    let request = Message {
                        routing: Routing {
                            src: Uuid::new_v4().to_string(),
                            src_l2_name: Some(caller),
                            dst: Destination::Unicast(identity.clone()),
                            ttl: 16,
                            trace_id: Uuid::new_v4().to_string(),
                        },
                        meta: Meta {
                            msg_type: SYSTEM_KIND.to_string(),
                            msg: Some(action.clone()),
                            ..Meta::default()
                        },
                        payload,
                    };
                    let mut control = IdentityControlState {
                        schema_version: IDENTITY_CONFIG_SCHEMA_VERSION,
                        config_version: 0,
                        secret_source: IdentityDbSecretSource::Missing,
                        db_ready: false,
                        last_error: None,
                    };
                    let deltas = runtime
                        .process_system_message(
                            &client.sender_snapshot(),
                            &request,
                            None,
                            &mut control,
                            &identity,
                        )
                        .await
                        .expect("handled");
                    assert!(deltas.is_empty());
                    assert_eq!(runtime.store.ilks, before);
                    let reply = harness
                        .next_outgoing_within(Duration::from_secs(1))
                        .await
                        .expect("an answer");
                    assert_eq!(reply.meta.msg.as_deref(), Some(response_name(&action)));
                    reply.payload["error_code"].clone()
                }
            };
        for (action, payload) in [
            (
                MSG_ILK_SET_WORKS_FOR,
                json!({"works_for": "", "work_role": "conscious"}),
            ),
            (
                MSG_ILK_SET_DOCUMENT,
                json!({"document": ed2_laura_document()}),
            ),
        ] {
            for caller in [
                "SY.admin@worker1",
                "SY.architect@motherbee",
                "SY.orchestrator@motherbee",
            ] {
                assert_eq!(
                    answer("motherbee", true, caller, action, payload.clone()).await,
                    json!("UNAUTHORIZED_REGISTRAR"),
                    "{action} {caller}"
                );
            }
            assert_eq!(
                answer(
                    "worker1",
                    false,
                    "SY.admin@motherbee",
                    action,
                    payload.clone()
                )
                .await,
                json!("NOT_PRIMARY"),
                "{action}"
            );
            // Past both checks: a primary without its database writes nothing.
            assert_eq!(
                answer(
                    "motherbee",
                    true,
                    "SY.admin@motherbee",
                    action,
                    payload.clone()
                )
                .await,
                json!("DB_NOT_READY"),
                "{action}"
            );
        }
    }

    // ---- ILK_DELETE's reason: the orchestrator's retire mode (docs/digital-executive-v1-stage-2.md §9) ----

    fn nr_delete(ilk_id: &str, reason: Option<&str>) -> IlkDeleteRequest {
        IlkDeleteRequest {
            ilk_id: ilk_id.to_string(),
            tenant_id: None,
            ilk_type: None,
            reason: reason.map(str::to_string),
        }
    }

    /// The orchestrator's retire mark records `node_retired`, replicates as every mark (its
    /// record is the IlkUpsert the handler sends) and keeps the ILK holding its node's name; no
    /// reason stays `direct`; any other value is refused and marks nothing.
    #[test]
    fn an_orchestrators_retire_mark_records_node_retired() {
        let mut store = IdentityStore::with_default_tenant();
        let retired = t_ilk("AI.retired@worker1");
        let deleted = t_ilk("AI.deleted@worker1");
        store
            .ilks
            .insert(retired.clone(), ilk_for("AI.retired@worker1", &retired));
        store
            .ilks
            .insert(deleted.clone(), ilk_for("AI.deleted@worker1", &deleted));

        let before = store.ilks.clone();
        for other in ["retired", "direct", "NODE_RETIRED", "node_retired ", ""] {
            let (code, _) = ed_refusal(
                store
                    .delete_ilk(nr_delete(&retired, Some(other)), 7)
                    .expect_err("another value"),
            );
            assert_eq!(code, "INVALID_REQUEST", "{other:?}");
        }
        assert_eq!(store.ilks, before);

        let (ok, changes) = store
            .delete_ilk(nr_delete(&retired, Some("node_retired")), 7)
            .expect("the retire mark");
        assert_eq!(ok["state"], json!("deleted"));
        assert_eq!(ok["already_deleted"], json!(false));
        let record = &store.ilks[&retired];
        assert_eq!(record.deleted_at_ms, Some(7));
        assert_eq!(record.deleted_reason.as_deref(), Some("node_retired"));
        assert_eq!(changes.ilks.len(), 1);
        assert_eq!(
            changes.ilks[0].deleted_reason.as_deref(),
            Some(DELETED_REASON_NODE_RETIRED)
        );
        assert!(changes.purged_ilks.is_empty());
        // A mark, never a purge: the ILK holds its node's name, and is no retired system ILK.
        assert_eq!(
            store
                .deleted_ilk_holding_identification("node_name", "AI.retired@worker1")
                .as_deref(),
            Some(retired.as_str())
        );
        assert!(!is_retired_system_ilk(record));
        // Again: already marked, the reason it was marked with stays.
        let (again, changes) = store
            .delete_ilk(nr_delete(&retired, Some("node_retired")), 9)
            .expect("again");
        assert_eq!(again["already_deleted"], json!(true));
        assert!(changes.ilks.is_empty());
        assert_eq!(store.ilks[&retired].deleted_at_ms, Some(7));

        // No reason: `direct`, as before.
        store
            .delete_ilk(nr_delete(&deleted, None), 8)
            .expect("a delete");
        assert_eq!(
            store.ilks[&deleted].deleted_reason.as_deref(),
            Some(DELETED_REASON_DIRECT)
        );

        // ILK_RESTORE and ILK_PURGE take no reason; the plain restore brings it back.
        for refused in [
            store.restore_ilk(nr_delete(&retired, Some("node_retired"))),
            store.purge_ilk(nr_delete(&retired, Some("node_retired"))),
        ] {
            let (code, _) = ed_refusal(refused.expect_err("no reason"));
            assert_eq!(code, "INVALID_REQUEST");
        }
        assert!(store.ilks.contains_key(&retired));
        store
            .restore_ilk(nr_delete(&retired, None))
            .expect("restored");
        assert_eq!(store.ilks[&retired].deleted_reason, None);

        // On the wire, `reason` is the only new key.
        let req: IlkDeleteRequest =
            serde_json::from_value(json!({"ilk_id": retired, "reason": "node_retired"}))
                .expect("a retire mark");
        assert_eq!(req.reason.as_deref(), Some("node_retired"));
        assert!(serde_json::from_value::<IlkDeleteRequest>(
            json!({"ilk_id": retired, "deleted_reason": "node_retired"})
        )
        .is_err());
    }

    /// `reason` comes from an orchestrator only: from any other sender, an ILK_DELETE that names
    /// it is refused, whatever its value; without it, every sender's delete passes as before.
    #[test]
    fn only_an_orchestrator_names_a_delete_reason() {
        let retire = json!({"ilk_id": t_ilk("AI.retired@worker1"), "reason": "node_retired"});
        for caller in ["SY.orchestrator@worker1", "SY.orchestrator@motherbee"] {
            assert!(
                authorize_delete_reason(MSG_ILK_DELETE, &retire, Some(caller)).is_ok(),
                "{caller}"
            );
        }
        for caller in [
            None,
            Some("SY.admin@motherbee"),
            Some("SY.identity@motherbee"),
            Some("SY.orchestrator@"),
            Some("SY.orchestrator.relay@worker1"),
            Some("SY.cloud@motherbee"),
            Some("AI.ed4qm7k2xa@worker1"),
        ] {
            for payload in [
                retire.clone(),
                json!({"ilk_id": t_ilk("AI.retired@worker1"), "reason": "direct"}),
                json!({"ilk_id": t_ilk("AI.retired@worker1"), "reason": null}),
            ] {
                let refusal = authorize_delete_reason(MSG_ILK_DELETE, &payload, caller)
                    .expect_err("not an orchestrator");
                assert_eq!(
                    refusal["error_code"],
                    json!("INVALID_REQUEST"),
                    "{caller:?}"
                );
            }
        }
        // Without a reason, and for any other message, nothing changes.
        let plain = json!({"ilk_id": t_ilk("AI.retired@worker1")});
        for caller in [Some("SY.admin@motherbee"), Some("SY.orchestrator@worker1")] {
            assert!(authorize_delete_reason(MSG_ILK_DELETE, &plain, caller).is_ok());
        }
        assert!(
            authorize_delete_reason(MSG_ILK_RESTORE, &retire, Some("SY.admin@motherbee")).is_ok()
        );
    }

    // ---- FINDINGS A-385: a replica publishes its hive's system ILKs alone, and the primary takes
    // nothing else from it and removes nothing because of a frame; FINDINGS A-386: nothing but the
    // seed names the seed's source ----

    /// An ED's IO on worker1, and another node of that hive.
    const PM_IO: &str = "ilk:e4e4e4e4-e4e4-4e4e-8e4e-e4e4e4e4e4e4";
    const PM_IO_NAME: &str = "IO.slack.ed4qm7k2xa@worker1";
    const PM_OTHER: &str = "ilk:e5e5e5e5-e5e5-4e5e-8e5e-e5e5e5e5e5e5";
    const PM_OTHER_NAME: &str = "IO.slack.ops@worker1";

    /// The key of a Slack channel of LC_TENANT.
    fn pm_key(address: &str) -> (String, String, String) {
        canonical_ich_key("slack", address, LC_TENANT)
    }

    /// The primary as worker1's orchestrator left it: both nodes registered in LC_TENANT, each
    /// holding a channel of its own (`U_ED_IO`, `U_OPS_IO`); and worker1's system ILKs, as its
    /// first frame brought them.
    fn pm_primary() -> IdentityStore {
        let mut store = rg_store();
        for (ilk_id, node_name, address) in [
            (PM_IO, PM_IO_NAME, "U_ED_IO"),
            (PM_OTHER, PM_OTHER_NAME, "U_OPS_IO"),
        ] {
            store
                .register_ilk(os_node_request(ilk_id, node_name), MERGE_TTL_SECS)
                .expect("the node");
            store
                .update_ilk(ic_add(ilk_id, address))
                .expect("its channel");
        }
        for node in HiveRole::Worker.settings().system_nodes.nodes {
            let ilk = rt_seeded(node, "worker1");
            store.ilks.insert(ilk.ilk_id.clone(), ilk);
        }
        store
    }

    /// Whether the identity SHM `store` writes holds a channel of the ILK `ilk_id`.
    fn pm_ich_in_shm(store: &IdentityStore, ilk_id: &str) -> bool {
        let uuid = *parse_prefixed_uuid(ilk_id, "ilk")
            .expect("an ilk id")
            .as_bytes();
        identity_shm_entries(store)
            .expect("the SHM entries")
            .ichs
            .iter()
            .any(|entry| entry.ilk_id == uuid)
    }

    /// What a replica publishes: its own hive's SY nodes' system ILKs as its seed keeps them,
    /// active and retired, by id. Not its nodes' ILKs, marked or not, nor a person, nor another
    /// hive's system ILK, nor one of its own in another shape than the seed's (a channel the
    /// primary let another node add), which stays as the primary holds it.
    #[test]
    fn the_replica_s_frame_holds_only_its_seeded_system_ilks() {
        let worker1 = rt_hive("worker1", "worker");
        let mut replica = rt_prod_store();
        replica.ensure_system_ilks_from_hive(&worker1);
        let mut tomb = ilk_for("AI.tomb@worker1", &t_ilk("tomb"));
        tomb.deleted_at_ms = Some(3);
        tomb.deleted_reason = Some(DELETED_REASON_NODE_RETIRED.to_string());
        replica.ilks.insert(tomb.ilk_id.clone(), tomb);
        let cognition = rt_id("SY.cognition@worker1");
        replica
            .ilks
            .get_mut(&cognition)
            .expect("worker1's cognition")
            .channels
            .push(sc_channel(
                "ich:c1c1c1c1-c1c1-4c1c-8c1c-c1c1c1c1c1c1",
                "slack",
                "U_SYSTEM",
                DEFAULT_ROOT_TENANT_ID,
            ));

        let frame = replica.seeded_system_ilks("worker1");
        let mut expected: Vec<String> = HiveRole::Worker
            .settings()
            .system_nodes
            .nodes
            .iter()
            .filter(|node| **node != "SY.cognition")
            .map(|node| rt_id(&format!("{node}@worker1")))
            .chain([rt_id("SY.policy@worker1")])
            .collect();
        expected.sort_unstable();
        let ids: Vec<String> = frame.iter().map(|ilk| ilk.ilk_id.clone()).collect();
        assert_eq!(ids, expected);
        assert!(frame.iter().all(|ilk| is_seed_record(ilk, "worker1")));
        assert_eq!(
            frame
                .iter()
                .filter(|ilk| ilk.deleted_reason.as_deref() == Some(RETIRED_REASON_NODE))
                .count(),
            1,
            "SY.policy, which the release no longer runs there"
        );
    }

    /// The race of FINDINGS A-385: a replica's store from before it heard a node's ILK_REGISTER
    /// lacks the node, and until 0.1.171 its snapshot deleted the fresh ILK on the primary and on
    /// every replica. Its frame carries no node's ILK at all, and the primary removes nothing
    /// because of a frame, an empty one included: the fresh node stays, in the lookup and the SHM.
    #[test]
    fn a_node_ilk_the_primary_registered_survives_a_frame_that_lacks_it() {
        let mut primary = pm_primary();
        let registry = rt_registry(&["worker1"]);
        // worker1's store, from before its orchestrator registered a new node on the primary.
        let replica = primary.clone();
        let fresh = "ilk:e6e6e6e6-e6e6-4e6e-8e6e-e6e6e6e6e6e6";
        primary
            .register_ilk(os_node_request(fresh, "AI.fresh@worker1"), MERGE_TTL_SECS)
            .expect("the new node");
        primary
            .update_ilk(ic_add(fresh, "U_FRESH"))
            .expect("its channel");
        let before = primary.ilks.clone();

        let frame = replica.seeded_system_ilks("worker1");
        assert_eq!(
            frame.len(),
            HiveRole::Worker.settings().system_nodes.nodes.len()
        );
        assert!(frame.iter().all(|ilk| ilk.ilk_id != fresh));
        assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
        assert!(rt_take(&mut primary, "worker1", Vec::new(), &registry).is_empty());
        assert_eq!(primary.ilks, before);
        assert!(rt_in_shm(&primary, fresh));
        assert!(pm_ich_in_shm(&primary, fresh));
        assert_eq!(
            primary
                .ich_lookup
                .get(&pm_key("U_FRESH"))
                .map(String::as_str),
            Some(fresh)
        );
        let _ = fs::remove_dir_all(registry.root());
    }

    /// A frame that carries a node's ILK is refused whole (FINDINGS A-385), an exact echo of the
    /// primary's included: an older copy can no longer undo the primary's writes. worker1's copy
    /// of the ED's IO is from before the primary gave it a definition and a second channel, enabled
    /// its first, and the orchestrator retired it (gate0269's case, FINDINGS A-384). Pushed with the
    /// hive's system ILKs or alone, it changes nothing, not even the retirement of a system ILK the
    /// same frame carries; that frame without it is taken.
    #[test]
    fn a_stale_copy_of_a_node_ilk_changes_nothing_on_the_primary() {
        let mut primary = pm_primary();
        let registry = rt_registry(&["worker1"]);
        let replica = primary.clone();
        let first_ich = primary.ilks[PM_IO].channels[0].ich_id.clone();
        primary
            .set_ilk_definition(IlkSetDefinitionRequest {
                ilk_id: PM_IO.to_string(),
                definition: json!({"personality_hash": "9".repeat(64)}),
            })
            .expect("its definition");
        primary
            .update_ilk(ic_add(PM_IO, "U_ED_IO_2"))
            .expect("a second channel");
        primary
            .set_ich_enabled(&first_ich, true)
            .expect("its first channel enabled");
        primary
            .delete_ilk(nr_delete(PM_IO, Some(DELETED_REASON_NODE_RETIRED)), 7)
            .expect("the orchestrator's retire mark");
        let held = primary.ilks[PM_IO].clone();
        let stale = replica.ilks[PM_IO].clone();
        assert_ne!(held.definition, stale.definition);
        assert_eq!((held.channels.len(), stale.channels.len()), (2, 1));
        assert!(held.channels[0].enabled && !stale.channels[0].enabled);
        assert!(stale.deleted_at_ms.is_none());

        // worker1's release no longer runs SY.wf-rules: a change of its own in the same frame.
        let mut seeded = replica.clone();
        let wf = rt_id("SY.wf-rules@worker1");
        seeded
            .mark_ilk_unchecked(&wf, RETIRED_REASON_NODE, 5)
            .expect("the seed's retirement");
        let before = primary.ilks.clone();
        let mut with_node = seeded.seeded_system_ilks("worker1");
        with_node.push(stale.clone());
        for frame in [with_node, vec![stale], vec![primary.ilks[PM_OTHER].clone()]] {
            assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
            assert_eq!(primary.ilks, before);
        }
        assert_eq!(primary.ilks[PM_IO], held);
        assert_eq!(primary.ilks[PM_IO].deleted_at_ms, Some(7));
        assert!(!rt_in_shm(&primary, PM_IO));
        assert!(!pm_ich_in_shm(&primary, PM_IO));
        assert!(!primary.ich_lookup.contains_key(&pm_key("U_ED_IO")));
        assert_eq!(
            primary.check_channel_free(&pm_key("U_ED_IO"), &[]),
            Err("ILK_DELETED".to_string())
        );

        let taken = rt_take(
            &mut primary,
            "worker1",
            seeded.seeded_system_ilks("worker1"),
            &registry,
        );
        assert_eq!(taken, vec![seeded.ilks[&wf].clone()]);
        assert!(!rt_in_shm(&primary, &wf));
        assert_eq!(primary.ilks[PM_IO], held);
        let _ = fs::remove_dir_all(registry.root());
    }

    /// A node's ILK the primary purged stays purged (FINDINGS A-385): a frame that still carries
    /// worker1's copy, active or marked, is refused whole, and the ILK's channel and node name stay
    /// free.
    #[test]
    fn a_node_ilk_the_primary_purged_does_not_come_back() {
        let mut primary = pm_primary();
        let registry = rt_registry(&["worker1"]);
        let replica = primary.clone();
        primary
            .delete_ilk(nr_delete(PM_OTHER, None), 3)
            .expect("the mark");
        let marked = primary.ilks[PM_OTHER].clone();
        primary.purge_ilk(lc_ilk(PM_OTHER)).expect("the purge");
        let before = primary.ilks.clone();

        let mut frame = replica.seeded_system_ilks("worker1");
        frame.push(replica.ilks[PM_OTHER].clone());
        assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
        assert!(rt_take(&mut primary, "worker1", vec![marked], &registry).is_empty());
        assert_eq!(primary.ilks, before);
        assert!(!primary.ilks.contains_key(PM_OTHER));
        assert_eq!(primary.check_channel_free(&pm_key("U_OPS_IO"), &[]), Ok(()));
        assert!(primary
            .find_active_ilk_by_identification_key("node_name", PM_OTHER_NAME)
            .is_none());
        assert!(primary
            .deleted_ilk_holding_identification("node_name", PM_OTHER_NAME)
            .is_none());
        let _ = fs::remove_dir_all(registry.root());
    }

    /// The primary seeds no other hive's system ILKs: it learns a worker's from the worker's first
    /// frame, all of them, into the SHM (FINDINGS A-385, A-191). The same frame again takes
    /// nothing; after a release that runs SY.wf-rules there no more, the next frame retires that
    /// one alone.
    #[test]
    fn a_hive_s_first_frame_brings_its_system_ilks() {
        let worker3 = rt_hive("worker3", "worker");
        let registry = rt_registry(&["worker3"]);
        let mut primary = rt_prod_store();
        // The new worker's store: the primary's full sync, and its seed on top.
        let mut replica = primary.clone();
        replica.ensure_system_ilks_from_hive(&worker3);
        let nodes = HiveRole::Worker.settings().system_nodes.nodes;
        let frame = replica.seeded_system_ilks("worker3");
        assert_eq!(frame.len(), nodes.len());

        let taken = rt_take(&mut primary, "worker3", frame.clone(), &registry);
        assert_eq!(taken, frame);
        for node in nodes {
            let ilk_id = rt_id(&format!("{node}@worker3"));
            assert_eq!(primary.ilks[&ilk_id], rt_seeded(node, "worker3"), "{node}");
            assert!(rt_in_shm(&primary, &ilk_id), "{node}");
        }
        assert!(rt_take(&mut primary, "worker3", frame, &registry).is_empty());

        let runs: Vec<String> = nodes
            .iter()
            .filter(|node| **node != "SY.wf-rules")
            .map(|node| node.to_string())
            .collect();
        assert_eq!(
            replica
                .retire_dropped_system_ilks("worker3", &runs, 11)
                .len(),
            1
        );
        let wf = rt_id("SY.wf-rules@worker3");
        let taken = rt_take(
            &mut primary,
            "worker3",
            replica.seeded_system_ilks("worker3"),
            &registry,
        );
        assert_eq!(taken, vec![replica.ilks[&wf].clone()]);
        assert_eq!(
            primary.ilks[&wf].deleted_reason.as_deref(),
            Some(RETIRED_REASON_NODE)
        );
        assert!(!rt_in_shm(&primary, &wf));
        let _ = fs::remove_dir_all(registry.root());
    }

    /// What `is_seed_record` takes: an SY node's system ILK of the publisher's hive exactly as the
    /// seed writes it, active, `retired: node` or `retired: hive`. Any other record, however close,
    /// gets the whole frame refused, and the record beside it, which the primary would take alone,
    /// is not taken either.
    #[test]
    fn the_primary_takes_only_the_seed_s_records() {
        let registry = rt_registry(&["worker1"]);
        let seeded = rt_seeded("SY.timer", "worker1");
        let retired = |reason: &str| {
            let mut ilk = seeded.clone();
            ilk.deleted_at_ms = Some(5);
            ilk.deleted_reason = Some(reason.to_string());
            ilk
        };
        for ilk in [
            seeded.clone(),
            retired(RETIRED_REASON_NODE),
            retired(RETIRED_REASON_HIVE),
        ] {
            assert!(is_seed_record(&ilk, "worker1"), "{ilk:?}");
            assert!(!is_seed_record(&ilk, "worker2"), "{ilk:?}");
        }
        let changed = |change: &dyn Fn(&mut IlkRecord)| {
            let mut ilk = seeded.clone();
            change(&mut ilk);
            ilk
        };
        let mut strays = vec![
            changed(&|ilk| ilk.ilk_type = "agent".to_string()),
            changed(&|ilk| ilk.registration_status = "temporary".to_string()),
            changed(&|ilk| ilk.tenant_id = LC_TENANT.to_string()),
            changed(&|ilk| ilk.identification["service"] = json!("sy-other")),
            changed(&|ilk| ilk.identification["extra"] = json!("x")),
            changed(&|ilk| {
                ilk.identification
                    .as_object_mut()
                    .expect("an object")
                    .remove("service");
            }),
            changed(&|ilk| ilk.identification["source"] = json!("forged")),
            changed(&|ilk| ilk.identification["hive_id"] = json!("worker2")),
            changed(&|ilk| ilk.definition = json!({"personality_hash": "9".repeat(64)})),
            changed(&|ilk| {
                ilk.channels.push(sc_channel(
                    "ich:c2c2c2c2-c2c2-4c2c-8c2c-c2c2c2c2c2c2",
                    "slack",
                    "U_SYSTEM",
                    DEFAULT_ROOT_TENANT_ID,
                ))
            }),
            changed(&|ilk| ilk.is_virtual = true),
            changed(&|ilk| ilk.works_for = Some(t_ilk("ed"))),
            changed(&|ilk| ilk.work_role = Some("channel".to_string())),
            changed(&|ilk| ilk.document = Some(json!({"schema": 1}))),
            changed(&|ilk| ilk.document_hash = Some("a".repeat(64))),
            changed(&|ilk| ilk.deleted_at_ms = Some(5)),
            changed(&|ilk| ilk.deleted_reason = Some(RETIRED_REASON_NODE.to_string())),
            changed(&|ilk| ilk.ilk_id = t_ilk("SY.timer@worker1")),
            retired(DELETED_REASON_DIRECT),
            retired(DELETED_REASON_NODE_RETIRED),
            retired("retired: forged"),
            rt_seeded("SY.timer", "worker2"),
            rt_seeded("AI.timer", "worker1"),
            ilk_for("AI.bot@worker1", &t_ilk("bot")),
        ];
        for spelling in other_spellings(&seeded.ilk_id) {
            strays.push(changed(&|ilk| ilk.ilk_id = spelling.clone()));
        }

        // The primary lacks worker1's SY.cognition, which each frame also carries.
        let mut primary = rt_prod_store();
        let cognition = rt_seeded("SY.cognition", "worker1");
        primary.ilks.remove(&cognition.ilk_id);
        let before = primary.ilks.clone();
        for stray in strays {
            assert!(!is_seed_record(&stray, "worker1"), "{stray:?}");
            let frame = vec![cognition.clone(), stray];
            assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
            assert_eq!(primary.ilks, before);
        }
        assert_eq!(
            rt_take(&mut primary, "worker1", vec![cognition.clone()], &registry),
            vec![cognition]
        );
        let _ = fs::remove_dir_all(registry.root());
    }

    /// The primary takes a record only where it holds a system ILK of that hive, or nothing: a
    /// node's ILK it holds under an SY node's deterministic id (one a registration chose before the
    /// worker's first frame) stays as it is, and the rest of the frame is taken.
    #[test]
    fn a_frame_takes_no_id_the_primary_holds_as_another_ilk() {
        let registry = rt_registry(&["worker1"]);
        let mut primary = rt_prod_store();
        let timer = rt_seeded("SY.timer", "worker1");
        let squatter = ilk_for("AI.squat@worker1", &timer.ilk_id);
        primary
            .ilks
            .insert(squatter.ilk_id.clone(), squatter.clone());
        let cognition = rt_seeded("SY.cognition", "worker1");
        primary.ilks.remove(&cognition.ilk_id);

        let taken = rt_take(
            &mut primary,
            "worker1",
            vec![timer.clone(), cognition.clone()],
            &registry,
        );
        assert_eq!(taken, vec![cognition]);
        assert_eq!(primary.ilks[&timer.ilk_id], squatter);
        let _ = fs::remove_dir_all(registry.root());
    }

    /// FINDINGS A-386: a frame that carries a node's ILK under the seed's source, as a forged push
    /// would to make it read as a system ILK (which a delete, a restore and its tenant's purge then
    /// refuse), is refused whole, with a system ILK's type and tenant too: the primary's record
    /// keeps its own identification and stays a node's ILK, which a delete takes.
    #[test]
    fn a_node_ilk_under_the_seed_s_source_is_refused_whole() {
        let mut primary = pm_primary();
        let registry = rt_registry(&["worker1"]);
        let held = primary.ilks[PM_OTHER].clone();
        let mut forged = held.clone();
        forged.identification["source"] = json!(SYSTEM_ILK_SOURCE);
        forged.identification["system_node"] = json!("IO.slack.ops");
        forged.identification["hive_id"] = json!("worker1");
        assert!(is_well_known_system_ilk(&forged));
        let mut typed = forged.clone();
        typed.ilk_type = "system".to_string();
        typed.tenant_id = DEFAULT_ROOT_TENANT_ID.to_string();
        let before = primary.ilks.clone();
        for ilk in [forged, typed] {
            let mut frame = primary.seeded_system_ilks("worker1");
            frame.push(ilk);
            assert!(rt_take(&mut primary, "worker1", frame, &registry).is_empty());
            assert_eq!(primary.ilks, before);
        }
        assert_eq!(primary.ilks[PM_OTHER].identification, held.identification);
        assert!(!is_well_known_system_ilk(&primary.ilks[PM_OTHER]));
        primary
            .delete_ilk(nr_delete(PM_OTHER, None), 4)
            .expect("a node's ILK, which a delete takes");
        let _ = fs::remove_dir_all(registry.root());
    }

    /// FINDINGS A-386 on the write path: ILK_REGISTER refuses an identification that names the
    /// seed's source (padded or not), for a new node, a node registered again and a person whose
    /// registration would merge into the email's holder, with INVALID_REQUEST naming the field,
    /// never the value; nothing changes. Another source is plain data.
    #[test]
    fn a_registration_never_names_the_seed_s_source() {
        let mut store = rg_store();
        store
            .register_ilk(
                os_node_request(OS_W1_NODE, "AI.bot@worker1"),
                MERGE_TTL_SECS,
            )
            .expect("a node");
        let holder = rg_provision(&mut store, LC_TENANT, "slack", "U_ANA");
        rg_register(
            &mut store,
            &holder,
            LC_TENANT,
            json!({"email": "ana@acme.com"}),
        )
        .expect("a person");
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U_ANA_2");
        let with_source = |mut request: IlkRegisterRequest, source: &str| {
            request.identification["source"] = json!(source);
            request
        };
        let before = store.ilks.clone();
        for request in [
            with_source(
                os_node_request(OS_NEW_ILK, "AI.new@worker1"),
                SYSTEM_ILK_SOURCE,
            ),
            with_source(
                os_node_request(OS_W1_NODE, "AI.bot@worker1"),
                SYSTEM_ILK_SOURCE,
            ),
            with_source(
                os_node_request(OS_NEW_ILK, "AI.new@worker1"),
                " hive.system_nodes ",
            ),
            IlkRegisterRequest {
                ilk_id: temp.clone(),
                ilk_type: "human".to_string(),
                tenant_id: LC_TENANT.to_string(),
                identification: json!({"email": "ana@acme.com", "source": SYSTEM_ILK_SOURCE}),
            },
        ] {
            let err = store
                .register_ilk(request, MERGE_TTL_SECS)
                .expect_err("the seed's source");
            assert_eq!(lc_code(err.clone()), "INVALID_REQUEST");
            let reply = op_error_payload(&err, "failed to register ilk");
            assert_eq!(reply["error_code"], "INVALID_REQUEST");
            let message = reply["message"].as_str().expect("a message");
            assert!(message.contains("identification.source"), "{message}");
            assert!(!message.contains(SYSTEM_ILK_SOURCE), "{message}");
            assert_eq!(store.ilks, before);
        }
        assert!(store
            .ilks
            .values()
            .all(|ilk| !is_well_known_system_ilk(ilk)));
        store
            .register_ilk(
                with_source(os_node_request(OS_NEW_ILK, "AI.new@worker1"), "crm"),
                MERGE_TTL_SECS,
            )
            .expect("another source");
        assert_eq!(store.ilks[OS_NEW_ILK].identification["source"], "crm");
    }

    /// The 0.1.171 primary and a replica of 0.1.170, between the motherbee's update and the
    /// worker's: that replica's frames, its snapshot of every ILK of its hive
    /// (`IDENTITY_PUBLISH_SNAPSHOT`) and its deltas (`IDENTITY_DELTA`), each end the publish stream
    /// unacked, before anything of them reaches the main loop. The primary already holds the hive's
    /// system ILKs, so nothing is lost; the replica dials again a second later, and its next frame
    /// is refused the same way.
    #[tokio::test]
    async fn the_primary_ends_a_publish_stream_at_a_replica_s_old_frames() {
        let node = ilk_for("AI.bot@worker1", &t_ilk("bot"));
        let snapshot = json!({
            "operation": "IDENTITY_PUBLISH_SNAPSHOT",
            "seq": 1,
            "hive_id": "worker1",
            "ilks": [node.clone()],
        });
        let upsert = serde_json::to_value(IdentityDeltaEnvelope {
            version: IDENTITY_SYNC_VERSION,
            operation: SYNC_OP_DELTA.to_string(),
            seq: 1,
            delta: IdentityDelta::IlkUpsert { ilk: node },
        })
        .expect("an upsert");
        let delete = serde_json::to_value(ilk_delete_envelope(1)).expect("a delete");
        for frame in [snapshot, upsert, delete] {
            let ((mut p_reader, mut p_writer), (mut r_reader, mut r_writer)) = sync_link().await;
            let (ingest_tx, mut ingest_rx) = mpsc::channel::<SystemIlksFrame>(4);
            let primary = tokio::spawn(async move {
                run_publish_reader(
                    &mut p_reader,
                    &mut p_writer,
                    "worker1".to_string(),
                    ingest_tx,
                )
                .await
            });
            r_writer
                .write_all(format!("{frame}\n").as_bytes())
                .await
                .expect("the old frame");
            let ended = time::timeout(Duration::from_secs(5), primary)
                .await
                .expect("the stream ends at once")
                .expect("no panic");
            let err = ended.expect_err("an old frame").to_string();
            assert!(err.contains("unsupported publish frame operation"), "{err}");
            assert!(
                ingest_rx.try_recv().is_err(),
                "nothing reached the main loop"
            );
            let mut line = String::new();
            let read = time::timeout(
                Duration::from_secs(5),
                read_capped_line(&mut r_reader, &mut line, MAX_SYNC_LINE_BYTES),
            )
            .await
            .expect("the end of the stream");
            assert!(matches!(read, Ok(0) | Err(_)), "no ack: {line}");
        }
    }

    /// A replica of 0.1.171 and its primary, over the wire: each set of the hive's system ILKs the
    /// main loop hands over goes out as one frame, reaches the primary's main loop as that hive's,
    /// and is acked; the stream ends when the main loop does.
    #[tokio::test]
    async fn a_replica_s_system_ilks_reach_the_primary_s_main_loop() {
        let (admission, keys) = ad_admission(&["worker1"], &["worker1"]);
        let mut primary = ad_primary(&admission).await;
        let (tx, mut rx) = watch::channel::<Vec<IlkRecord>>(Vec::new());
        let upstream = primary.upstream.clone();
        let key = keys["worker1"].clone();
        let replica = tokio::spawn(async move {
            publish_to_primary(&upstream, "worker1", &mut rx, Some(&key)).await
        });
        for set in [
            vec![
                rt_seeded("SY.cognition", "worker1"),
                rt_seeded("SY.timer", "worker1"),
            ],
            Vec::new(),
        ] {
            tx.send_replace(set.clone());
            let frame = time::timeout(Duration::from_secs(5), primary.ingest.recv())
                .await
                .expect("a frame within 5 s")
                .expect("the stream is up");
            assert_eq!(frame.publisher_hive, "worker1");
            assert_eq!(frame.ilks, set);
        }
        drop(tx);
        let ended = time::timeout(Duration::from_secs(5), replica)
            .await
            .expect("the stream ends with the main loop")
            .expect("no panic");
        assert!(ended.is_ok(), "{ended:?}");
        ad_cleanup(&admission);
    }

    /// A primary of 0.1.170 and a replica of 0.1.171 (the motherbee rolled back alone): that
    /// primary opens a publish stream for `IDENTITY_DELTA_PUBLISH` and takes on it only
    /// `IDENTITY_PUBLISH_SNAPSHOT`, to which it reconciles the hive, removing every ILK of the hive
    /// the snapshot lacks, and `IDENTITY_DELTA`; at any other frame it ends the stream before its
    /// main loop sees anything. So the replica keeps that request and names its frame otherwise:
    /// the old primary refuses each frame, one every 30 s, and keeps the worker's node ILKs. Under a
    /// request of its own name that primary would refuse every connection, and the replica would
    /// dial again every second. Here, a primary that answers the request and ends the stream at the
    /// frame as that one does: the replica's stream fails once the frame finds no ack, and the set
    /// it sent waits for the next.
    #[tokio::test]
    async fn a_primary_of_0_1_170_takes_the_stream_and_refuses_its_frames() {
        assert_eq!(SYNC_OP_PUBLISH, "IDENTITY_DELTA_PUBLISH");
        assert_eq!(SYNC_OP_PUBLISH_OK, "IDENTITY_DELTA_PUBLISH_OK");
        assert_eq!(SYNC_OP_DELTA, "IDENTITY_DELTA");
        for taken_by_0_1_170 in ["IDENTITY_PUBLISH_SNAPSHOT", SYNC_OP_DELTA] {
            assert_ne!(SYNC_OP_PUBLISH_SYSTEM_ILKS, taken_by_0_1_170);
        }

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let upstream = listener.local_addr().expect("local addr").to_string();
        let old_primary = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.expect("the replica");
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);
            let mut lines = Vec::new();
            for answer in [
                Some(json!({"status": "ok", "operation": SYNC_OP_PUBLISH_OK})),
                None,
            ] {
                let mut line = String::new();
                read_capped_line(&mut reader, &mut line, MAX_SYNC_LINE_BYTES)
                    .await
                    .expect("a line");
                lines.push(serde_json::from_str::<Value>(line.trim()).expect("JSON"));
                if let Some(answer) = answer {
                    write_half
                        .write_all(format!("{answer}\n").as_bytes())
                        .await
                        .expect("the answer");
                }
            }
            lines
        });
        let (tx, mut rx) = watch::channel::<Vec<IlkRecord>>(Vec::new());
        tx.send_replace(vec![rt_seeded("SY.timer", "worker1")]);
        let ended = time::timeout(
            Duration::from_secs(20),
            publish_to_primary(&upstream, "worker1", &mut rx, None),
        )
        .await
        .expect("the stream ends");
        assert!(ended.is_err(), "no ack");
        let lines = old_primary.await.expect("no panic");
        assert_eq!(lines[0]["operation"], "IDENTITY_DELTA_PUBLISH");
        assert_eq!(lines[0]["hive_id"], "worker1");
        assert_eq!(lines[1]["operation"], "IDENTITY_PUBLISH_SYSTEM_ILKS");
        assert_eq!(lines[1]["ilks"][0]["ilk_id"], rt_id("SY.timer@worker1"));
        assert!(!rx.has_changed().expect("the sender is up"), "sent once");
    }

    // ---- The Digital Executive's stage 4, release 4A: the ED's addresses in identity
    // (docs/digital-executive-v1-stage-4.md §1) ----

    const ED4_EMAIL: &str = "laura@acme.example";
    const ED4_IO: &str = "IO.imap.laura@worker1";

    fn ed4_create(
        store: &mut IdentityStore,
        tenant_id: &str,
        display_name: &str,
        ilk_id: Option<&str>,
        email: Option<&str>,
    ) -> Result<(Value, bool), String> {
        store.create_virtual_person(IlkCreateVirtualRequest {
            tenant_id: tenant_id.to_string(),
            display_name: display_name.to_string(),
            company_name: Some("Acme".to_string()),
            ilk_id: ilk_id.map(str::to_string),
            email: email.map(str::to_string),
        })
    }

    /// A node's ILK charged to `tenant_id` that works for `person` as `role`, as SY.deploy sets it.
    fn ed4_io(
        store: &mut IdentityStore,
        node_name: &str,
        tenant_id: &str,
        person: &str,
        role: &str,
    ) -> String {
        let io = ed2_node(store, node_name, tenant_id);
        ed2_works_for(store, &io, Some(person), Some(role)).expect("works for the ED");
        io
    }

    /// Laura, an ED of LC_TENANT born with her email, and the IO that works for her as her
    /// channel.
    fn ed4_laura_and_io(store: &mut IdentityStore) -> (String, String) {
        let (ok, created) = ed4_create(store, LC_TENANT, "Laura", Some(ED2_LAURA), Some(ED4_EMAIL))
            .expect("Laura is born");
        assert!(created);
        let laura = ok["ilk_id"].as_str().expect("ilk_id").to_string();
        let io = ed4_io(store, ED4_IO, LC_TENANT, &laura, WORK_ROLE_CHANNEL);
        (laura, io)
    }

    /// An address's key in the installation's scope.
    fn ed4_key(channel_type: &str, address: &str) -> (String, String, String) {
        canonical_ich_key(channel_type, address, INSTALLATION_SCOPE)
    }

    /// The id an IO derives for an address in the installation's scope, as io-common's
    /// `register_own_address` does: the type and the address trimmed and lowercased, seeded with
    /// the root tenant's id.
    fn ed4_ich(channel_type: &str, address: &str) -> String {
        fluxbee_sdk::stable_ich_id(
            &channel_type.trim().to_ascii_lowercase(),
            &address.trim().to_ascii_lowercase(),
            fluxbee_sdk::DEFAULT_ROOT_TENANT_ID,
        )
        .expect("an id")
    }

    fn ed4_channel(
        channel_type: &str,
        address: &str,
        ich_id: &str,
        scope: Option<&str>,
    ) -> ChannelInput {
        ChannelInput {
            ich_id: ich_id.to_string(),
            channel_type: channel_type.to_string(),
            address: address.to_string(),
            scope: scope.map(str::to_string),
        }
    }

    /// ILK_ADD_CHANNEL from `caller`, with no merge.
    fn ed4_add(
        store: &mut IdentityStore,
        target: &str,
        caller: Option<&str>,
        channel: ChannelInput,
    ) -> Result<Value, String> {
        store.add_channel(
            IlkAddChannelRequest {
                ilk_id: target.to_string(),
                channel,
                merge_from_ilk_id: None,
                change_reason: None,
            },
            caller,
            MERGE_TTL_SECS,
            TEST_CLOUD_RELAY,
        )
    }

    /// A sender provisioned by an IO of `tenant_id`, its address lowercased as io-common sends
    /// it: never a move between tenants.
    fn ed4_provision(
        store: &mut IdentityStore,
        tenant_id: &str,
        channel_type: &str,
        address: &str,
    ) -> Result<Value, String> {
        sc_provision(
            store,
            Some("IO.mail@worker1"),
            channel_type,
            &address.trim().to_ascii_lowercase(),
            tenant_id,
            None,
        )
        .map(|(ok, change)| {
            assert!(change.is_none(), "an IO's provision moves nobody");
            ok
        })
    }

    /// The ILK a provision answered, its status and tenant, and whether it was created.
    fn ed4_found(ok: &Value) -> (String, Value, Value, Value) {
        (
            ok["ilk_id"].as_str().expect("ilk_id").to_string(),
            ok["registration_status"].clone(),
            ok["tenant_id"].clone(),
            ok["created"].clone(),
        )
    }

    /// An ED born with its email keeps it twice: as its vouched email, and as its `email` channel
    /// in the installation's scope, enabled, owned by no IO, with the id an IO derives for it; the
    /// lookup and the reads carry it (§1.1).
    #[test]
    fn an_ed_is_born_with_its_email_as_its_vouched_email_and_its_channel() {
        let mut store = rg_store();
        let (ok, created) = ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some("  Laura@Acme.EXAMPLE "),
        )
        .expect("Laura is born");
        assert!(created);
        assert_eq!(
            ok,
            json!({"status": "ok", "ilk_id": ED2_LAURA, "tenant_id": LC_TENANT, "virtual": true,
                   "email": ED4_EMAIL})
        );
        let laura = &store.ilks[ED2_LAURA];
        assert!(laura.is_virtual);
        assert_eq!(
            laura.identification,
            json!({"display_name": "Laura", "company_name": "Acme", "email": ED4_EMAIL})
        );
        // The installation's scope is the root tenant's id, the seed io-common uses, and the
        // channel's id is the one its IO derives from the address as it reads it.
        assert_eq!(INSTALLATION_SCOPE, fluxbee_sdk::DEFAULT_ROOT_TENANT_ID);
        assert_eq!(
            laura.channels,
            vec![ChannelRecord {
                ich_id: ed4_ich(" Email ", "  Laura@Acme.EXAMPLE "),
                channel_type: "email".to_string(),
                address: ED4_EMAIL.to_string(),
                owner_l2_name: None,
                enabled: true,
                scope: INSTALLATION_SCOPE.to_string(),
            }]
        );
        assert_eq!(
            store
                .ich_lookup
                .get(&ed4_key("Email", "LAURA@acme.example")),
            Some(&ED2_LAURA.to_string())
        );
        let got = store.get_ilk_payload(ED2_LAURA, None).expect("get");
        assert_eq!(got["ilk"]["identification"]["email"], json!(ED4_EMAIL));
        assert_eq!(
            got["ilk"]["channels"][0]["scope"],
            json!(INSTALLATION_SCOPE)
        );
        // Without one, as before: no channel, no email, none in the answer.
        let (ok, _) = ed4_create(&mut store, LC_TENANT, "Pablo", None, None).expect("Pablo");
        assert!(ok.get("email").is_none());
        let pablo = &store.ilks[ok["ilk_id"].as_str().expect("ilk_id")];
        assert!(pablo.channels.is_empty());
        assert!(identification_str(&pablo.identification, "email").is_none());
    }

    /// An email of another shape creates nothing, and the refusal never repeats it (FINDINGS
    /// A-232). The longest that fits the SHM's address, 256 bytes, is taken.
    #[test]
    fn a_bad_email_creates_no_ed() {
        let mut store = rg_store();
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        let too_long = format!("{}@acme.example", "a".repeat(ICH_ADDRESS_MAX_LEN));
        for bad in [
            "",
            "   ",
            "laura",
            "laura@",
            "@acme.example",
            "laura@acme",
            "laura@.acme.example",
            "laura@acme.example.",
            "laura@@acme.example",
            "laura@sales@acme.example",
            "lau ra@acme.example",
            "laura@acme\t.example",
            "laura\u{7}@acme.example",
            too_long.as_str(),
        ] {
            let err = ed4_create(&mut store, LC_TENANT, "Laura", None, Some(bad)).expect_err(bad);
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, "INVALID_REQUEST", "{bad:?}");
            assert!(detail.contains("email must be one address"), "{detail}");
            assert!(
                bad.trim().is_empty() || !detail.contains(bad.trim()),
                "{detail}"
            );
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        let longest = format!(
            "{}@acme.example",
            "a".repeat(ICH_ADDRESS_MAX_LEN - "@acme.example".len())
        );
        assert_eq!(longest.len(), ICH_ADDRESS_MAX_LEN);
        ed4_create(&mut store, LC_TENANT, "Laura", None, Some(&longest)).expect("256 bytes fit");
    }

    /// No other ILK may hold an ED's email in any form an address takes: another ED's address, a
    /// Fluxbee Cloud login, a vouched email of any tenant, an email channel of any tenant's scope,
    /// in any letter case. The refusal names the form, never the address; nothing changes (§1.1).
    #[test]
    fn an_eds_email_is_unique_in_the_installation() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            SC_OTHER,
            "Pablo",
            None,
            Some("pablo@acme.example"),
        )
        .expect("Pablo");
        sc_account_provision(&mut store, SC_OTHER, "zoe@acme.example").expect("Zoe's signup");
        let kim = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        rg_register(
            &mut store,
            &kim,
            SC_OTHER,
            json!({"display_name": "Kim", "email": "Kim@Acme.Example"}),
        )
        .expect("Kim");
        ed4_provision(&mut store, SC_OTHER, "email", "ivan@acme.example").expect("Ivan wrote in");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for (email, form) in [
            ("pablo@acme.example", "an ED's address"),
            ("ZOE@acme.example", "a Fluxbee Cloud login"),
            ("kim@acme.example", "a person's vouched email"),
            ("ivan@ACME.example", "a channel of a tenant's scope"),
        ] {
            let err = ed4_create(&mut store, LC_TENANT, "Laura", Some(ED2_LAURA), Some(email))
                .expect_err(email);
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, ADDRESS_TAKEN, "{email}");
            assert!(detail.contains(form), "{email}: {detail}");
            assert!(!detail.contains(&email.to_ascii_lowercase()), "{detail}");
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("a free one");
    }

    /// A marked ILK keeps the address reserved, as its keys are, until it is purged (§1.4).
    #[test]
    fn a_marked_holder_keeps_the_address_until_it_is_purged() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("Laura");
        store
            .delete_ilk(lc_ilk(ED2_LAURA), 5)
            .expect("Laura removed");
        let kim = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        rg_register(
            &mut store,
            &kim,
            SC_OTHER,
            json!({"display_name": "Kim", "email": "kim@acme.example"}),
        )
        .expect("Kim");
        store.delete_ilk(lc_ilk(&kim), 6).expect("Kim removed");
        let ilks = store.ilks.clone();
        for email in [ED4_EMAIL, "kim@acme.example"] {
            let err = ed4_create(&mut store, SC_OTHER, "Ana", None, Some(email)).expect_err(email);
            assert_eq!(ed_refusal(err).0, "ILK_DELETED", "{email}");
        }
        assert_eq!(store.ilks, ilks);
        store.purge_ilk(lc_ilk(ED2_LAURA)).expect("Laura purged");
        ed4_create(&mut store, SC_OTHER, "Ana", None, Some(ED4_EMAIL)).expect("free again");
    }

    /// The same ED asked for again with its id answers the same when its email is the same, in
    /// any spelling, none being the same as none; another email, or none for one born with one,
    /// is another person: ILK_ID_TAKEN, which never repeats the email (§1.1).
    #[test]
    fn the_same_ed_with_the_same_email_answers_the_same() {
        let mut store = rg_store();
        let (first, created) = ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("born");
        assert!(created);
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for spelling in [ED4_EMAIL, " LAURA@acme.example "] {
            let (again, created) = ed4_create(
                &mut store,
                LC_TENANT,
                "Laura",
                Some(ED2_LAURA),
                Some(spelling),
            )
            .expect(spelling);
            assert!(!created);
            assert_eq!(again, first);
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        for email in [Some("laura@other.example"), None] {
            let err = ed4_create(&mut store, LC_TENANT, "Laura", Some(ED2_LAURA), email)
                .expect_err("another email");
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, ILK_ID_TAKEN, "{email:?}");
            assert!(!detail.contains('@'), "{detail}");
        }
        assert_eq!(store.ilks, ilks);

        let pablo = "ilk:6b6b6b6b-6b6b-46b6-86b6-6b6b6b6b6b6b";
        ed4_create(&mut store, LC_TENANT, "Pablo", Some(pablo), None).expect("Pablo");
        let (_, created) =
            ed4_create(&mut store, LC_TENANT, "Pablo", Some(pablo), None).expect("again");
        assert!(!created);
        let err = ed4_create(
            &mut store,
            LC_TENANT,
            "Pablo",
            Some(pablo),
            Some("pablo@acme.example"),
        )
        .expect_err("now with one");
        assert_eq!(ed_refusal(err).0, ILK_ID_TAKEN);
        assert!(store.ilks[pablo].channels.is_empty());
    }

    /// The IO that works for an ED as its channel takes its identifying email over, as io-common's
    /// `register_own_address` asks (no scope, the id it derives): the same record, now the IO's,
    /// still enabled, in the installation's scope whether the request names it or not, in any
    /// letter case. The new owner then switches it with ICH_SET_ENABLED, which it could not before.
    /// With an id of its own, the record takes it. Never a second record. Another scope, a Cloud
    /// account and another ILK's id are refused before anything changes (§1.2).
    #[test]
    fn the_eds_channel_io_takes_its_email_over() {
        let mut store = rg_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let born_id = ed4_ich("email", ED4_EMAIL);
        // Owned by nobody yet, no IO switches it.
        let refusal = authorize_ich_enabled_mutation(&store, &born_id, Some(ED4_IO))
            .expect_err("not its channel yet");
        assert_eq!(refusal["error_code"], json!("UNAUTHORIZED"));
        for scope in [None, Some(INSTALLATION_SCOPE)] {
            let ok = ed4_add(
                &mut store,
                &laura,
                Some(ED4_IO),
                ed4_channel("email", ED4_EMAIL, &born_id, scope),
            )
            .expect("taken over");
            assert_eq!(
                ok,
                json!({"status": "ok", "ilk_id": laura, "ich_id": born_id,
                       "owner_l2_name": ED4_IO, "enabled": true, "change_reason": null})
            );
            let channels = &store.ilks[&laura].channels;
            assert_eq!(channels.len(), 1, "never a second record");
            assert_eq!(channels[0].owner_l2_name.as_deref(), Some(ED4_IO));
            assert_eq!(channels[0].scope, INSTALLATION_SCOPE);
        }
        // Its owner now, the IO switches it, and another IO still may not.
        assert!(authorize_ich_enabled_mutation(&store, &born_id, Some(ED4_IO)).is_ok());
        assert!(
            authorize_ich_enabled_mutation(&store, &born_id, Some("IO.slack@worker1")).is_err()
        );
        for enabled in [false, true] {
            let ok = store
                .set_ich_enabled(&born_id, enabled)
                .expect("switched by its owner");
            assert_eq!(ok["ilk_id"], json!(laura));
            assert_eq!(store.ilks[&laura].channels[0].enabled, enabled);
        }
        ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("Email", "LAURA@Acme.example", &born_id, None),
        )
        .expect("the same key");
        assert_eq!(store.ilks[&laura].channels.len(), 1);
        assert_eq!(store.ilks[&laura].channels[0].address, ED4_EMAIL);

        // An id of its own, as an IO that seeds it with its tenant would send.
        let io_id = fluxbee_sdk::stable_ich_id("email", ED4_EMAIL, LC_TENANT).expect("an id");
        let ok = ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("email", ED4_EMAIL, &io_id, None),
        )
        .expect("its own id");
        assert_eq!(ok["ich_id"], json!(io_id));
        let channels = &store.ilks[&laura].channels;
        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].ich_id, io_id);
        assert!(store.check_ich_id_free(&born_id, &[]).is_ok());
        assert!(authorize_ich_enabled_mutation(&store, &io_id, Some(ED4_IO)).is_ok());
        assert_eq!(
            store.ich_lookup.get(&ed4_key("email", ED4_EMAIL)),
            Some(&laura)
        );

        let ana = rg_with_ana(&mut store);
        let anas_id = store.ilks[&ana].channels[0].ich_id.clone();
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        let err = ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("email", ED4_EMAIL, &anas_id, None),
        )
        .expect_err("Ana's id");
        assert_eq!(err, "ICH_ID_CONFLICT");
        let err = ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("email", ED4_EMAIL, &io_id, Some(LC_TENANT)),
        )
        .expect_err("a tenant's scope");
        assert_eq!(ed_refusal(err).0, "INVALID_SCOPE");
        let err = ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("cloud", ED4_EMAIL, &ed4_ich("cloud", ED4_EMAIL), None),
        )
        .expect_err("no Cloud account");
        assert_eq!(err, "CLOUD_CHANNEL_RESERVED");
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        // Taken over, Laura asked for again is still the same person.
        let (_, created) = ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("the same");
        assert!(!created);
    }

    /// The ED's channel IO adds another address, of any type: a new record of the installation's
    /// scope, the IO's, enabled when the IO asks, as every channel added is. An address another ILK
    /// holds in any of its forms is refused, and another ED's IO takes no address of hers (§1.2).
    #[test]
    fn the_eds_channel_io_adds_another_address_unique_in_the_installation() {
        let mut store = sc_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let sales = "sales@acme.example";
        let ok = ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("email", sales, &ed4_ich("email", sales), None),
        )
        .expect("a second address");
        assert_eq!(ok["enabled"], json!(false));
        let channels = &store.ilks[&laura].channels;
        assert_eq!(channels.len(), 2);
        assert_eq!(
            channels[1],
            ChannelRecord {
                ich_id: ed4_ich("email", sales),
                channel_type: "email".to_string(),
                address: sales.to_string(),
                owner_l2_name: Some(ED4_IO.to_string()),
                enabled: false,
                scope: INSTALLATION_SCOPE.to_string(),
            }
        );
        assert_eq!(store.ich_lookup.get(&ed4_key("email", sales)), Some(&laura));
        // Her identifying email is still the first, owned by nobody until the IO takes it.
        assert_eq!(
            identification_str(&store.ilks[&laura].identification, "email"),
            Some(ED4_EMAIL)
        );
        assert_eq!(store.ilks[&laura].channels[0].owner_l2_name, None);
        let phone = "+5491100000099";
        ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("whatsapp", phone, &ed4_ich("whatsapp", phone), None),
        )
        .expect("a number");
        assert_eq!(
            store.ich_lookup.get(&ed4_key("whatsapp", phone)),
            Some(&laura)
        );

        sc_account_provision(&mut store, SC_OTHER, "zoe@acme.example").expect("Zoe's signup");
        let (pablo, _) = ed4_create(
            &mut store,
            SC_OTHER,
            "Pablo",
            None,
            Some("pablo@acme.example"),
        )
        .expect("Pablo");
        let pablo = pablo["ilk_id"].as_str().expect("ilk_id").to_string();
        let pablos_io = "IO.imap.pablo@worker1";
        ed4_io(&mut store, pablos_io, SC_OTHER, &pablo, WORK_ROLE_CHANNEL);
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for (address, form) in [
            ("zoe@acme.example", "a Fluxbee Cloud login"),
            ("pablo@acme.example", "an ED's address"),
        ] {
            let err = ed4_add(
                &mut store,
                &laura,
                Some(ED4_IO),
                ed4_channel("email", address, &ed4_ich("email", address), None),
            )
            .expect_err(address);
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, ADDRESS_TAKEN, "{address}");
            assert!(detail.contains(form), "{address}: {detail}");
        }
        let err = ed4_add(
            &mut store,
            &pablo,
            Some(pablos_io),
            ed4_channel("email", ED4_EMAIL, &ed4_ich("email", ED4_EMAIL), None),
        )
        .expect_err("Laura's email");
        assert_eq!(ed_refusal(err).0, ADDRESS_TAKEN);
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
    }

    /// Only the IO whose ILK works for the ED as its channel adds one of its addresses: an IO that
    /// works for nobody, for another ED, for her in another role, a marked one, her IO's name on
    /// another hive, the frontdesk and the Cloud relay answer NOT_ITS_CHANNEL, which never repeats
    /// the address. A merge into her stays refused as a merge (§1.2).
    #[test]
    fn only_the_eds_own_channel_io_adds_its_addresses() {
        let mut store = sc_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let (pablo, _) = ed4_create(
            &mut store,
            LC_TENANT,
            "Pablo",
            None,
            Some("pablo@acme.example"),
        )
        .expect("Pablo");
        let pablo = pablo["ilk_id"].as_str().expect("ilk_id").to_string();
        ed4_io(
            &mut store,
            "IO.imap.pablo@worker1",
            LC_TENANT,
            &pablo,
            WORK_ROLE_CHANNEL,
        );
        ed4_io(
            &mut store,
            "AI.laura@worker1",
            LC_TENANT,
            &laura,
            "conscious",
        );
        ed4_io(
            &mut store,
            "IO.crm.laura@worker1",
            LC_TENANT,
            &laura,
            "connector",
        );
        ed2_node(&mut store, "IO.slack@worker1", LC_TENANT);
        let retired = ed4_io(
            &mut store,
            "IO.imap.old@worker1",
            LC_TENANT,
            &laura,
            WORK_ROLE_CHANNEL,
        );
        store
            .ilks
            .get_mut(&retired)
            .expect("the old IO")
            .deleted_at_ms = Some(7);
        let temp = rg_provision(&mut store, LC_TENANT, "slack", "U31");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for caller in [
            Some("IO.slack@worker1"),
            Some("IO.imap.pablo@worker1"),
            Some("AI.laura@worker1"),
            Some("IO.crm.laura@worker1"),
            Some("IO.imap.old@worker1"),
            Some("IO.imap.laura@motherbee"),
            Some("SY.frontdesk.gov@motherbee"),
            None,
        ] {
            let err = ed4_add(
                &mut store,
                &laura,
                caller,
                ed4_channel("email", ED4_EMAIL, &ed4_ich("email", ED4_EMAIL), None),
            )
            .expect_err("not her channel IO");
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, NOT_ITS_CHANNEL, "{caller:?}");
            assert!(!detail.contains(ED4_EMAIL), "{detail}");
        }
        // SY.cloud adds to its own ILK alone (docs/io-to-sy-v1.md §2, decision 5).
        let err = ed4_add(
            &mut store,
            &laura,
            Some(TEST_CLOUD_RELAY),
            ed4_channel("email", ED4_EMAIL, &ed4_ich("email", ED4_EMAIL), None),
        )
        .expect_err("not its own ILK");
        assert_eq!(ed_refusal(err).0, "UNAUTHORIZED");
        let err = store
            .add_channel(
                IlkAddChannelRequest {
                    ilk_id: laura.clone(),
                    channel: sc_slack_channel("U80"),
                    merge_from_ilk_id: Some(temp),
                    change_reason: None,
                },
                Some(ED4_IO),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("no merge into her");
        ed_assert_virtual_refusal(err, "merge");
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
    }

    /// ILK_PROVISION looks a sender up in order (§1.3): an ED's address of any type, a Cloud
    /// login's email as `email` (a complete account or a pending signup), the key in the tenant's
    /// scope, a vouched email of the tenant in any letter case, else someone new. What the other
    /// steps find is answered as it is, wherever it is charged, with nothing written.
    #[test]
    fn a_sender_is_looked_up_in_order() {
        let mut store = sc_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let phone = "+5491100000099";
        ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("whatsapp", phone, &ed4_ich("whatsapp", phone), None),
        )
        .expect("her number");
        let zoe = sc_account(&mut store, SC_OTHER, "zoe@acme.example");
        let (signup, _) =
            sc_account_provision(&mut store, SC_OTHER, "max@acme.example").expect("Max's signup");
        let max = signup["ilk_id"].as_str().expect("ilk_id").to_string();
        let kim = rg_provision(&mut store, LC_TENANT, "slack", "U5");
        rg_register(
            &mut store,
            &kim,
            LC_TENANT,
            json!({"display_name": "Kim", "email": "Kim@Acme.Example"}),
        )
        .expect("Kim");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();

        // 1. An ED's address, of any type, from another tenant's IO.
        for (channel_type, address) in [("email", "Laura@Acme.Example"), ("whatsapp", phone)] {
            let ok = ed4_provision(&mut store, SC_OTHER, channel_type, address).expect(address);
            assert_eq!(
                ed4_found(&ok),
                (
                    laura.clone(),
                    json!("complete"),
                    json!(LC_TENANT),
                    json!(false)
                )
            );
        }
        // 2. A Cloud login's email, as `email`: the person, with no duplicate.
        let ok = ed4_provision(&mut store, LC_TENANT, "email", "zoe@acme.example").expect("Zoe");
        assert_eq!(
            ed4_found(&ok),
            (
                zoe.clone(),
                json!("complete"),
                json!(SC_OTHER),
                json!(false)
            )
        );
        let ok = ed4_provision(&mut store, LC_TENANT, "email", "max@acme.example").expect("Max");
        assert_eq!(
            ed4_found(&ok),
            (
                max.clone(),
                json!("temporary"),
                json!(SC_OTHER),
                json!(false)
            )
        );
        // 4. A vouched email of the tenant.
        let ok = ed4_provision(&mut store, LC_TENANT, "email", "kim@acme.example").expect("Kim");
        assert_eq!(
            ed4_found(&ok),
            (
                kim.clone(),
                json!("complete"),
                json!(LC_TENANT),
                json!(false)
            )
        );
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        // Another tenant's vouched email is someone new there, in its own scope.
        let ok = ed4_provision(&mut store, SC_OTHER, "email", "kim@acme.example").expect("not Kim");
        assert_eq!(ok["created"], json!(true));
        let stranger = ok["ilk_id"].as_str().expect("ilk_id").to_string();
        assert_ne!(stranger, kim);
        assert_eq!(store.ilks[&stranger].tenant_id, SC_OTHER);
        assert_eq!(store.ilks[&stranger].channels[0].scope, SC_OTHER);
        // 3. The key in the tenant's scope, as before.
        let ok = ed4_provision(&mut store, SC_OTHER, "email", "kim@acme.example").expect("again");
        assert_eq!(
            ed4_found(&ok),
            (stranger, json!("temporary"), json!(SC_OTHER), json!(false))
        );
        // 5. Otherwise a new temporary person of the tenant.
        let ok = ed4_provision(&mut store, LC_TENANT, "email", "new@client.example").expect("new");
        assert_eq!(ok["created"], json!(true));
        let new = &store.ilks[ok["ilk_id"].as_str().expect("ilk_id")];
        assert_eq!(new.registration_status, "temporary");
        assert_eq!(new.tenant_id, LC_TENANT);
        assert_eq!(new.channels[0].scope, LC_TENANT);
        // A Slack id that looks like an email meets no Cloud login and no vouched email.
        let ok = ed4_provision(&mut store, LC_TENANT, "slack", "zoe@acme.example").expect("Slack");
        assert_eq!(ok["created"], json!(true));
    }

    /// A removed ED, and a removed person's Cloud login, keep a sender's address reserved:
    /// ILK_DELETED, and nobody new is made (§1.3, §1.4).
    #[test]
    fn a_marked_ed_or_cloud_login_keeps_the_senders_address() {
        let mut store = sc_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let zoe = sc_account(&mut store, SC_OTHER, "zoe@acme.example");
        store.delete_ilk(lc_ilk(&laura), 5).expect("Laura removed");
        store.delete_ilk(lc_ilk(&zoe), 6).expect("Zoe removed");
        let ilks = store.ilks.clone();
        for address in [ED4_EMAIL, "zoe@acme.example"] {
            let err = ed4_provision(&mut store, LC_TENANT, "email", address).expect_err(address);
            assert_eq!(err, "ILK_DELETED", "{address}");
        }
        assert_eq!(store.ilks, ilks);
    }

    /// The root tenant's scope is the installation's: a temporary that one of its IOs provisioned
    /// is no ED's address. Its own IO finds it again by its key; another tenant's sender with that
    /// address is someone new, as before; and no ED takes the address while it is held.
    #[test]
    fn a_root_tenant_temporary_is_no_eds_address() {
        let mut store = sc_store();
        let ok = ed4_provision(
            &mut store,
            DEFAULT_ROOT_TENANT_ID,
            "email",
            "ops@acme.example",
        )
        .expect("a root IO's sender");
        let root_temp = ok["ilk_id"].as_str().expect("ilk_id").to_string();
        assert_eq!(store.ilks[&root_temp].channels[0].scope, INSTALLATION_SCOPE);
        let ok = ed4_provision(
            &mut store,
            DEFAULT_ROOT_TENANT_ID,
            "email",
            "ops@acme.example",
        )
        .expect("again");
        assert_eq!(ok["ilk_id"], json!(root_temp));
        let ok =
            ed4_provision(&mut store, LC_TENANT, "email", "ops@acme.example").expect("someone new");
        assert_eq!(ok["created"], json!(true));
        assert_ne!(ok["ilk_id"], json!(root_temp));
        let err = ed4_create(&mut store, LC_TENANT, "Ops", None, Some("ops@acme.example"))
            .expect_err("held");
        assert_eq!(ed_refusal(err).0, ADDRESS_TAKEN);
    }

    /// The Cloud relay's provisions of an account keep their own path: an abandoned signup is
    /// charged to the tenant asking, and a vouched email of the tenant answers no signup (§1.3).
    #[test]
    fn the_cloud_relays_account_provisions_are_unchanged() {
        let mut store = sc_store();
        let (first, _) = sc_account_provision(&mut store, SC_OTHER, "max@acme.example")
            .expect("an abandoned signup");
        let max = first["ilk_id"].as_str().expect("ilk_id").to_string();
        let (again, change) = sc_account_provision(&mut store, LC_TENANT, "max@acme.example")
            .expect("signed up again");
        assert_eq!(again["ilk_id"], json!(max));
        assert_eq!(again["tenant_id"], json!(LC_TENANT));
        assert_eq!(change.expect("charged anew").from_tenant_id, SC_OTHER);

        let kim = rg_provision(&mut store, LC_TENANT, "slack", "U5");
        rg_register(
            &mut store,
            &kim,
            LC_TENANT,
            json!({"display_name": "Kim", "email": "kim@acme.example"}),
        )
        .expect("Kim");
        let (signup, change) =
            sc_account_provision(&mut store, LC_TENANT, "kim@acme.example").expect("Kim's signup");
        assert_eq!(signup["created"], json!(true));
        assert_ne!(signup["ilk_id"], json!(kim));
        assert!(change.is_none());
    }

    /// An ED's address reaches the identity SHM as any channel does, in the installation's scope,
    /// where the SDK resolves it, and nowhere else; its IO's takeover, with a new id, moves the
    /// region by its delta; a replica takes it from the full sync and from the delta, as they go
    /// over the wire (§1.1, §1.2).
    #[test]
    fn an_eds_address_reaches_the_shm_and_the_replicas() {
        let mut store = rg_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let laura_bytes = *parse_prefixed_uuid(&laura, "ilk").unwrap().as_bytes();
        let installation = *parse_prefixed_uuid(INSTALLATION_SCOPE, "tnt")
            .unwrap()
            .as_bytes();
        let born_id = ed4_ich("email", ED4_EMAIL);
        let born_bytes = *parse_prefixed_uuid(&born_id, "ich").unwrap().as_bytes();

        let entries = identity_shm_entries(&store).expect("region entries");
        let entry = entries
            .ichs
            .iter()
            .find(|entry| entry.ilk_id == laura_bytes)
            .expect("her channel's entry");
        assert_eq!(entry.ich_id, born_bytes);
        assert_eq!(entry.tenant_id, installation);
        assert_eq!(entry.enabled, 1);
        assert_eq!(&entry.channel_type[..6], b"email\0");
        assert_eq!(&entry.address[..ED4_EMAIL.len()], ED4_EMAIL.as_bytes());
        assert_eq!(
            entries.channel_to_ich.get(&ed4_key("email", ED4_EMAIL)),
            Some(&born_bytes)
        );

        let mut replica = IdentityStore::from_full_sync_chunks(
            &store.build_full_sync_chunks(2, IDENTITY_FULL_SYNC_CHUNK_BYTES),
        )
        .expect("a replica");
        assert_eq!(replica.ilks[&laura], store.ilks[&laura]);
        assert_eq!(
            replica.ich_lookup.get(&ed4_key("email", ED4_EMAIL)),
            Some(&laura)
        );

        let name = format!("/jsid-ed4-{}", &Uuid::new_v4().simple().to_string()[..8]);
        let limits = IdentityRegionLimits {
            max_ilks: 16,
            max_tenants: 4,
            max_vocabulary: 1,
            max_ilk_aliases: 4,
        };
        let mut writer =
            IdentityRegionWriter::open_or_create(&name, Uuid::new_v4(), "sandbox", true, limits)
                .expect("identity region");
        sync_identity_shm_mappings(&mut writer, &store).expect("the snapshot");
        let resolve = |scope: &str| {
            fluxbee_sdk::identity::resolve_identity_option_from_shm_name_strict(
                &name, "email", ED4_EMAIL, scope,
            )
            .expect("read the region")
        };
        let option = resolve(INSTALLATION_SCOPE).expect("her address");
        assert_eq!(option.ilk.ilk_id, laura);
        assert!(option.ilk.is_virtual);
        assert_eq!(option.ich_id, born_id);
        assert_eq!(option.owner_l2_name, None);
        assert!(option.enabled);
        assert!(resolve(LC_TENANT).is_none(), "no tenant's scope holds it");

        let io_id = fluxbee_sdk::stable_ich_id("email", ED4_EMAIL, LC_TENANT).expect("an id");
        ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("email", ED4_EMAIL, &io_id, None),
        )
        .expect("taken over");
        let delta = delta_envelope(IdentityDelta::IlkUpsert {
            ilk: store.ilks[&laura].clone(),
        });
        apply_identity_shm_deltas(
            &mut writer,
            &store,
            MSG_ILK_ADD_CHANNEL,
            std::slice::from_ref(&delta),
        )
        .expect("the delta");
        let option = resolve(INSTALLATION_SCOPE).expect("her address");
        assert_eq!(option.ilk.ilk_id, laura);
        assert_eq!(option.ich_id, io_id);
        assert_eq!(option.owner_l2_name.as_deref(), Some(ED4_IO));
        drop(writer);
        if let Ok(cstr) = std::ffi::CString::new(name) {
            let _ = nix::sys::mman::shm_unlink(cstr.as_c_str());
        }

        let line = serde_json::to_string(&delta).expect("encode");
        let received: IdentityDeltaEnvelope = serde_json::from_str(&line).expect("decode");
        replica.apply_delta(received.delta);
        assert_eq!(replica.ilks[&laura], store.ilks[&laura]);
        assert_eq!(
            replica.ich_lookup.get(&ed4_key("email", ED4_EMAIL)),
            Some(&laura)
        );
    }

    // ---- An ED's email is held by that ED alone (FINDINGS A-376, A-377, A-378) ----

    /// A person as data from before these checks left it, put in the store as it is: what took an
    /// ED's address that no verb gives anyone else now.
    fn ed4_person_from_before(
        store: &mut IdentityStore,
        ilk_id: &str,
        tenant_id: &str,
        registration_status: &str,
        identification: Value,
        channels: Vec<ChannelRecord>,
    ) {
        for channel in &channels {
            store
                .ich_lookup
                .insert(channel_key(channel), ilk_id.to_string());
        }
        store.ilks.insert(
            ilk_id.to_string(),
            IlkRecord {
                ilk_id: ilk_id.to_string(),
                ilk_type: "human".to_string(),
                registration_status: registration_status.to_string(),
                tenant_id: tenant_id.to_string(),
                identification,
                definition: json!({}),
                channels,
                deleted_at_ms: None,
                deleted_reason: None,
                is_virtual: false,
                works_for: None,
                work_role: None,
                document: None,
                document_hash: None,
            },
        );
    }

    /// FINDINGS A-378: Fluxbee Cloud's signup never takes an ED's email, from the ED's tenant or
    /// another, in any letter case, whether the ED holds it as its email channel or only as its
    /// vouched email: ADDRESS_TAKEN, naming the form and never the address, with nothing made, a
    /// signup that holds the key already included. A marked ED keeps it (ILK_DELETED) until it is
    /// purged. A free email signs up as before.
    #[test]
    fn a_cloud_signup_never_takes_an_eds_email() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("Laura");
        // An ED that holds an email as its vouched email alone.
        let pablo = ed_create(&mut store, SC_OTHER, "Pablo", None).expect("Pablo")["ilk_id"]
            .as_str()
            .expect("ilk_id")
            .to_string();
        store.ilks.get_mut(&pablo).unwrap().identification["email"] = json!("pablo@acme.example");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for (email, form) in [
            ("Laura@Acme.Example", "an ED's address"),
            ("PABLO@acme.example", "a person's vouched email"),
        ] {
            for tenant_id in [LC_TENANT, SC_OTHER] {
                let err = sc_account_provision(&mut store, tenant_id, email).expect_err(email);
                let (code, detail) = ed_refusal(err);
                assert_eq!(code, ADDRESS_TAKEN, "{email} from {tenant_id}");
                assert!(detail.contains(form), "{email}: {detail}");
                assert!(
                    !detail
                        .to_ascii_lowercase()
                        .contains(&email.to_ascii_lowercase()),
                    "{detail}"
                );
            }
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        // A signup made before this check holds Pablo's email as its key: it is not answered.
        let stale = "ilk:a3780000-0000-4000-8000-000000000001";
        ed4_person_from_before(
            &mut store,
            stale,
            SC_OTHER,
            "temporary",
            json!({}),
            vec![ChannelRecord {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: CLOUD_ACCOUNT_CHANNEL.to_string(),
                address: "pablo@acme.example".to_string(),
                owner_l2_name: None,
                enabled: false,
                scope: INSTALLATION_SCOPE.to_string(),
            }],
        );
        let err = sc_account_provision(&mut store, LC_TENANT, "pablo@acme.example")
            .expect_err("still Pablo's");
        assert_eq!(ed_refusal(err).0, ADDRESS_TAKEN);
        assert_eq!(store.ilks[stale].tenant_id, SC_OTHER, "never charged anew");

        // A free email signs up.
        let (ok, change) =
            sc_account_provision(&mut store, LC_TENANT, "max@acme.example").expect("Max's signup");
        assert_eq!(ok["created"], json!(true));
        assert!(change.is_none());

        // A marked ED keeps hers until it is purged.
        store
            .delete_ilk(lc_ilk(ED2_LAURA), 5)
            .expect("Laura removed");
        let err = sc_account_provision(&mut store, SC_OTHER, ED4_EMAIL).expect_err("kept");
        assert_eq!(ed_refusal(err).0, "ILK_DELETED");
        store.purge_ilk(lc_ilk(ED2_LAURA)).expect("Laura purged");
        let (ok, _) =
            sc_account_provision(&mut store, SC_OTHER, ED4_EMAIL).expect("a free email again");
        assert_eq!(ok["created"], json!(true));
    }

    /// SY.cloud, Fluxbee Cloud's door, adds its own door channel to its own system ILK and enables
    /// it; any other target, or a merge, is UNAUTHORIZED with nothing changed, and it changes the
    /// enabled state of no ICH but its own (docs/io-to-sy-v1.md §2, decision 5).
    #[test]
    fn sy_cloud_adds_its_own_door_channel_alone() {
        let mut store = sc_store();
        let own = seeded_system_ilk("SY.cloud", "motherbee");
        let own_id = own.ilk_id.clone();
        assert_eq!(own_id, deterministic_system_ilk_id(TEST_CLOUD_RELAY));
        store.ilks.insert(own_id.clone(), own);
        let door = |ich: &str| ChannelInput {
            ich_id: ich.to_string(),
            channel_type: CLOUD_ACCOUNT_CHANNEL.to_string(),
            address: "door".to_string(),
            scope: None,
        };
        let door_ich = format!("ich:{}", Uuid::new_v4());
        ed4_add(&mut store, &own_id, Some(TEST_CLOUD_RELAY), door(&door_ich))
            .expect("its own door");
        assert!(authorize_ich_enabled_mutation(&store, &door_ich, Some(TEST_CLOUD_RELAY)).is_ok());

        let juan = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        let ilks = store.ilks.clone();
        let err = ed4_add(
            &mut store,
            &juan,
            Some(TEST_CLOUD_RELAY),
            door(&format!("ich:{}", Uuid::new_v4())),
        )
        .expect_err("another ILK");
        assert_eq!(ed_refusal(err).0, "UNAUTHORIZED");
        let err = store
            .add_channel(
                IlkAddChannelRequest {
                    ilk_id: own_id.clone(),
                    channel: door(&format!("ich:{}", Uuid::new_v4())),
                    merge_from_ilk_id: Some(juan.clone()),
                    change_reason: None,
                },
                Some(TEST_CLOUD_RELAY),
                MERGE_TTL_SECS,
                TEST_CLOUD_RELAY,
            )
            .expect_err("a merge");
        assert_eq!(ed_refusal(err).0, "UNAUTHORIZED");
        assert_eq!(store.ilks, ilks);
        let juans_ich = store.ilks[&juan].channels[0].ich_id.clone();
        assert!(
            authorize_ich_enabled_mutation(&store, &juans_ich, Some(TEST_CLOUD_RELAY)).is_err()
        );
    }

    /// FINDINGS A-383: no ILK_ADD_CHANNEL gives a person an ED's email, as an email channel from
    /// an IO or as a Fluxbee Cloud login from the frontdesk, in any tenant and letter case:
    /// ADDRESS_TAKEN with nothing changed; a marked ED keeps it (ILK_DELETED). A free email is
    /// added as before.
    #[test]
    fn no_channel_gives_a_person_an_eds_email() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("Laura");
        let juan = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for (caller, channel_type) in [
            ("IO.mail@worker1", EMAIL_CHANNEL),
            ("SY.frontdesk.gov@motherbee", CLOUD_ACCOUNT_CHANNEL),
        ] {
            let channel = ChannelInput {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: channel_type.to_string(),
                address: "Laura@ACME.example".to_string(),
                scope: None,
            };
            let err = ed4_add(&mut store, &juan, Some(caller), channel).expect_err(channel_type);
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, ADDRESS_TAKEN, "{channel_type}");
            assert!(detail.contains("an ED's address"), "{detail}");
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);

        let free = ChannelInput {
            ich_id: format!("ich:{}", Uuid::new_v4()),
            channel_type: EMAIL_CHANNEL.to_string(),
            address: "juan@globex.example".to_string(),
            scope: None,
        };
        ed4_add(&mut store, &juan, Some("IO.mail@worker1"), free).expect("Juan's own email");

        store
            .delete_ilk(lc_ilk(ED2_LAURA), 5)
            .expect("Laura removed");
        let kept = ChannelInput {
            ich_id: format!("ich:{}", Uuid::new_v4()),
            channel_type: EMAIL_CHANNEL.to_string(),
            address: ED4_EMAIL.to_string(),
            scope: None,
        };
        let err = ed4_add(&mut store, &juan, Some("IO.mail@worker1"), kept).expect_err("kept");
        assert_eq!(ed_refusal(err).0, "ILK_DELETED");
    }

    /// FINDINGS A-383: a person who holds an ED's email (data from before the checks) does not
    /// come back: its vouched email, or an email channel of its tenant's scope, answers
    /// ILK_KEY_CONFLICT and it stays marked. One whose email is its own comes back.
    #[test]
    fn a_person_holding_an_eds_email_is_not_restored() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("Laura");
        let vouched = "ilk:a3830000-0000-4000-8000-000000000001";
        let channel = "ilk:a3830000-0000-4000-8000-000000000002";
        let own = "ilk:a3830000-0000-4000-8000-000000000003";
        ed4_person_from_before(
            &mut store,
            vouched,
            SC_OTHER,
            "complete",
            json!({"display_name": "Juan", "email": "LAURA@acme.example"}),
            Vec::new(),
        );
        ed4_person_from_before(
            &mut store,
            channel,
            SC_OTHER,
            "temporary",
            json!({}),
            vec![ChannelRecord {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: EMAIL_CHANNEL.to_string(),
                address: ED4_EMAIL.to_string(),
                owner_l2_name: Some("IO.mail@worker1".to_string()),
                enabled: false,
                scope: SC_OTHER.to_string(),
            }],
        );
        ed4_person_from_before(
            &mut store,
            own,
            SC_OTHER,
            "complete",
            json!({"display_name": "Ana", "email": "ana@globex.example"}),
            Vec::new(),
        );
        for ilk in [vouched, channel, own] {
            store.delete_ilk(lc_ilk(ilk), 5).expect("marked");
        }
        for (ilk, what) in [(vouched, "its email"), (channel, "its channel")] {
            let err = store.restore_ilk(lc_ilk(ilk)).expect_err(ilk);
            let (code, detail) = ed_refusal(err);
            assert_eq!(code, "ILK_KEY_CONFLICT", "{ilk}");
            assert!(detail.contains(what), "{detail}");
            assert!(
                store.ilks[ilk].deleted_at_ms.is_some(),
                "{ilk} stays marked"
            );
        }
        store.restore_ilk(lc_ilk(own)).expect("Ana comes back");
        assert!(store.ilks[own].deleted_at_ms.is_none());
    }

    /// FINDINGS A-376: a registration's vouched email that an ED holds answers ADDRESS_TAKEN in any
    /// tenant, the ED's own included, in any letter case, for a temporary and for a new ILK alike,
    /// naming the form and never the address, and nothing changes. A marked ED keeps it
    /// (ILK_DELETED) until it is purged. A free email registers in another tenant as before, and a
    /// claimed one never collides.
    #[test]
    fn no_registration_takes_an_eds_email_in_any_tenant() {
        let mut store = sc_store();
        ed4_create(
            &mut store,
            LC_TENANT,
            "Laura",
            Some(ED2_LAURA),
            Some(ED4_EMAIL),
        )
        .expect("Laura");
        let globex = rg_provision(&mut store, SC_OTHER, "slack", "U5");
        let acme = rg_provision(&mut store, LC_TENANT, "slack", "U6");
        let ilks = store.ilks.clone();
        let lookup = store.ich_lookup.clone();
        for (ilk_id, tenant_id) in [
            (globex.as_str(), SC_OTHER),
            (acme.as_str(), LC_TENANT),
            ("ilk:a3760000-0000-4000-8000-000000000001", SC_OTHER),
        ] {
            for email in [ED4_EMAIL, "Laura@ACME.example"] {
                let err = rg_register(
                    &mut store,
                    ilk_id,
                    tenant_id,
                    json!({"display_name": "Laura", "email": email}),
                )
                .expect_err(email);
                let (code, detail) = ed_refusal(err);
                assert_eq!(code, ADDRESS_TAKEN, "{ilk_id} in {tenant_id}: {email}");
                assert!(detail.contains("an ED's address"), "{detail}");
                assert!(!detail.to_ascii_lowercase().contains(ED4_EMAIL), "{detail}");
            }
        }
        assert_eq!(store.ilks, ilks);
        assert_eq!(store.ich_lookup, lookup);
        assert!(store.aliases.is_empty());

        // A claim is plain data, and a free email registers in another tenant.
        let claimant = rg_provision(&mut store, SC_OTHER, "slack", "U7");
        rg_register(
            &mut store,
            &claimant,
            SC_OTHER,
            json!({"display_name": "Kim", "claimed_email": ED4_EMAIL}),
        )
        .expect("a claim never collides");
        let kim = rg_provision(&mut store, SC_OTHER, "slack", "U8");
        let ok = rg_register(
            &mut store,
            &kim,
            SC_OTHER,
            json!({"display_name": "Kim", "email": "kim@acme.example"}),
        )
        .expect("a free email");
        assert_eq!(ok["merged"], json!(false));
        assert_eq!(ok["registration_status"], json!("complete"));

        // A marked ED keeps hers until it is purged.
        store
            .delete_ilk(lc_ilk(ED2_LAURA), 5)
            .expect("Laura removed");
        let err = rg_register(
            &mut store,
            &globex,
            SC_OTHER,
            json!({"display_name": "Laura", "email": ED4_EMAIL}),
        )
        .expect_err("kept");
        assert_eq!(ed_refusal(err).0, "ILK_DELETED");
        store.purge_ilk(lc_ilk(ED2_LAURA)).expect("Laura purged");
        rg_register(
            &mut store,
            &globex,
            SC_OTHER,
            json!({"display_name": "Laura", "email": ED4_EMAIL}),
        )
        .expect("a free email again");
    }

    /// FINDINGS A-377: restoring an ED checks each of its addresses, its email and every channel,
    /// in the whole installation, as its birth and its IO's add do. One another ILK of another
    /// tenant took meanwhile answers ADDRESS_TAKEN, naming the form and never the address; one
    /// another marked ILK keeps answers ILK_DELETED; the ED stays marked and nothing changes. Once
    /// they are hers alone again she comes back with them, as she does at once when nobody took
    /// any.
    #[test]
    fn restoring_an_ed_minds_her_addresses_in_the_whole_installation() {
        let mut store = sc_store();
        let (laura, _io) = ed4_laura_and_io(&mut store);
        let phone = "+5491100000099";
        ed4_add(
            &mut store,
            &laura,
            Some(ED4_IO),
            ed4_channel("whatsapp", phone, &ed4_ich("whatsapp", phone), None),
        )
        .expect("her number");
        store.delete_ilk(lc_ilk(&laura), 5).expect("Laura removed");
        store.restore_ilk(lc_ilk(&laura)).expect("nobody took them");
        store.delete_ilk(lc_ilk(&laura), 6).expect("removed again");

        // Taken in another tenant while she was marked, as data from before these checks left it.
        let kim = "ilk:a3770000-0000-4000-8000-000000000001";
        ed4_person_from_before(
            &mut store,
            kim,
            SC_OTHER,
            "complete",
            json!({"display_name": "Kim", "email": "Laura@Acme.Example"}),
            Vec::new(),
        );
        let ivan = "ilk:a3770000-0000-4000-8000-000000000002";
        ed4_person_from_before(
            &mut store,
            ivan,
            SC_OTHER,
            "temporary",
            json!({}),
            vec![ChannelRecord {
                ich_id: format!("ich:{}", Uuid::new_v4()),
                channel_type: "whatsapp".to_string(),
                address: phone.to_string(),
                owner_l2_name: None,
                enabled: false,
                scope: SC_OTHER.to_string(),
            }],
        );
        let refused = |store: &mut IdentityStore| {
            let ilks = store.ilks.clone();
            let lookup = store.ich_lookup.clone();
            let err = store.restore_ilk(lc_ilk(&laura)).expect_err("taken");
            assert_eq!(store.ilks, ilks);
            assert_eq!(store.ich_lookup, lookup);
            assert!(store.ilks[&laura].deleted_at_ms.is_some());
            let (code, detail) = ed_refusal(err);
            assert!(!detail.to_ascii_lowercase().contains(ED4_EMAIL), "{detail}");
            assert!(!detail.contains(phone), "{detail}");
            (code, detail)
        };
        let (code, detail) = refused(&mut store);
        assert_eq!(code, ADDRESS_TAKEN);
        assert!(detail.contains("a person's vouched email"), "{detail}");
        store.delete_ilk(lc_ilk(kim), 7).expect("Kim removed");
        assert_eq!(refused(&mut store).0, "ILK_DELETED");
        store.purge_ilk(lc_ilk(kim)).expect("Kim purged");
        let (code, detail) = refused(&mut store);
        assert_eq!(code, ADDRESS_TAKEN);
        assert!(detail.contains("a channel of a tenant's scope"), "{detail}");
        store.delete_ilk(lc_ilk(ivan), 8).expect("Ivan removed");
        store.purge_ilk(lc_ilk(ivan)).expect("Ivan purged");

        store.restore_ilk(lc_ilk(&laura)).expect("hers alone again");
        assert!(store.ilks[&laura].deleted_at_ms.is_none());
        for (channel_type, address) in [("email", ED4_EMAIL), ("whatsapp", phone)] {
            assert_eq!(
                store.ich_lookup.get(&ed4_key(channel_type, address)),
                Some(&laura),
                "{address}"
            );
        }
    }

    // ---- The legal entity (docs/digital-executive-v1-layer-3.md §14, step 1) ----

    /// A registered person of `tenant_id`, a human with an email, through Fluxbee Cloud's channel.
    fn le_person(store: &mut IdentityStore, tenant_id: &str, name: &str, email: &str) -> String {
        let temp = rg_provision(store, tenant_id, "cloud", email);
        rg_register(
            store,
            &temp,
            tenant_id,
            json!({"display_name": name, "email": email}),
        )
        .expect("registered");
        temp
    }

    /// Acme with its people: Marta, Juan and Carlos registered, Laura an ED, Olga of another tenant,
    /// and a contact who wrote once (a temporary person); its legal entity named.
    struct LeCompany {
        store: IdentityStore,
        marta: String,
        juan: String,
        carlos: String,
        laura: String,
        olga: String,
        contact: String,
    }

    fn le_company() -> LeCompany {
        let mut store = rg_store();
        let marta = le_person(&mut store, LC_TENANT, "Marta", "marta@acme.com");
        let juan = le_person(&mut store, LC_TENANT, "Juan", "juan@acme.com");
        let carlos = le_person(&mut store, LC_TENANT, "Carlos", "carlos@acme.com");
        let laura = ed_laura(&mut store);
        let olga = le_person(&mut store, OTHER_TENANT, "Olga", "olga@other.com");
        let contact = rg_provision(&mut store, LC_TENANT, "slack", "U-contact");
        le_name(&mut store, LC_TENANT, "Acme S.A.").expect("named");
        LeCompany {
            store,
            marta,
            juan,
            carlos,
            laura,
            olga,
            contact,
        }
    }

    /// LEGAL_ENTITY_SET, applied to the store as its commit does.
    fn le_name(store: &mut IdentityStore, tenant_id: &str, name: &str) -> Result<Value, String> {
        let req = LegalEntitySetRequest {
            tenant_id: tenant_id.to_string(),
            name: name.to_string(),
        };
        let (record, document, created) = store.prepare_legal_entity_name(&req)?;
        let answer = json!({"legal_entity": record.ilk_id, "created": created,
                            "changed": document.changed, "file": document.file_name()});
        store.ilks.insert(record.ilk_id.clone(), record);
        Ok(answer)
    }

    fn le_position(id: &str, reports_to: Option<&str>, holder: Option<&str>) -> Value {
        json!({
            "id": id,
            "name": format!("Position {id}"),
            "reports_to": reports_to,
            "holder": holder.map(|ilk| json!({"ilk": ilk, "contact_channels": ["email"]})),
            "responsibilities": [{"id": format!("r-{id}"), "text": format!("What {id} handles")}],
        })
    }

    /// LEGAL_ENTITY_SET_POSITION, applied to the store as its commit does.
    fn le_set(store: &mut IdentityStore, position: Value) -> Result<bool, String> {
        let (record, _, created) = store.prepare_position_write(LegalEntitySetPositionRequest {
            tenant_id: LC_TENANT.to_string(),
            position,
        })?;
        store.ilks.insert(record.ilk_id.clone(), record);
        Ok(created)
    }

    fn le_remove(store: &mut IdentityStore, id: &str) -> Result<(), String> {
        let (record, _) = store.prepare_position_removal(&LegalEntityRemovePositionRequest {
            tenant_id: LC_TENANT.to_string(),
            id: id.to_string(),
        })?;
        store.ilks.insert(record.ilk_id.clone(), record);
        Ok(())
    }

    fn le_get(store: &IdentityStore, limit: Option<usize>, cursor: Option<&str>) -> Value {
        store
            .legal_entity_page(&LegalEntityGetRequest {
                tenant_id: LC_TENANT.to_string(),
                limit: limit.map(|limit| json!(limit)),
                cursor: cursor.map(|cursor| json!(cursor)),
            })
            .expect("read")
    }

    /// The structure of the design's example (§4): Marta at the top, Juan under her, Laura (ED)
    /// under Juan, Carlos under Marta.
    fn le_example(company: &mut LeCompany) {
        let (marta, juan, carlos, laura) = (
            company.marta.clone(),
            company.juan.clone(),
            company.carlos.clone(),
            company.laura.clone(),
        );
        let store = &mut company.store;
        let rows = [
            ("general-manager", None, marta),
            ("sales-manager", Some("general-manager"), juan),
            ("sales-assistant", Some("sales-manager"), laura),
            ("logistics", Some("general-manager"), carlos),
        ];
        for (id, boss, holder) in rows {
            let created = le_set(store, le_position(id, boss, Some(holder.as_str()))).expect(id);
            assert!(created, "{id} is new");
        }
    }

    fn le_code(err: String) -> String {
        ed_refusal(err).0
    }

    #[test]
    fn the_legal_entity_id_is_fixed_by_its_tenant() {
        let id = fluxbee_sdk::legal_entity_ilk_id(LC_TENANT);
        assert!(is_canonical_id(&id, "ilk"));
        assert_eq!(id, fluxbee_sdk::legal_entity_ilk_id(LC_TENANT));
        assert_ne!(id, fluxbee_sdk::legal_entity_ilk_id(OTHER_TENANT));
        assert_ne!(id, deterministic_system_ilk_id(LC_TENANT));
    }

    #[test]
    fn a_legal_entity_is_born_once_and_renamed_after() {
        let mut store = rg_store();
        let first = le_name(&mut store, LC_TENANT, "  Acme S.A.  ").expect("named");
        assert_eq!(first["created"], true);
        let id = first["legal_entity"].as_str().unwrap().to_string();
        assert_eq!(id, fluxbee_sdk::legal_entity_ilk_id(LC_TENANT));
        let file = first["file"].as_str().unwrap();
        assert!(
            file.starts_with("legal-") && file.ends_with(".json"),
            "{file}"
        );
        let record = &store.ilks[&id];
        assert_eq!(record.ilk_type, ILK_TYPE_LEGAL_ENTITY);
        assert_eq!(record.tenant_id, LC_TENANT);
        assert_eq!(record.identification, json!({"display_name": "Acme S.A."}));
        assert_eq!(
            record.document,
            Some(json!({"name": "Acme S.A.", "positions": [], "schema": 1}))
        );
        assert_eq!(
            parse_ilk_type_for_shm(&record.ilk_type),
            SHM_ILK_TYPE_LEGAL_ENTITY
        );
        // The same name again changes nothing; another renames it, the same ILK.
        let again = le_name(&mut store, LC_TENANT, "Acme S.A.").expect("again");
        assert_eq!(
            (again["created"].clone(), again["changed"].clone()),
            (json!(false), json!(false))
        );
        let renamed = le_name(&mut store, LC_TENANT, "Acme Argentina").expect("renamed");
        assert_eq!(renamed["legal_entity"], json!(id));
        assert_eq!(renamed["changed"], true);
        assert_eq!(
            store.ilks[&id].identification["display_name"],
            "Acme Argentina"
        );
        // Neither the root tenant, nor one unknown, nor a blank name.
        assert_eq!(
            le_code(le_name(&mut store, DEFAULT_ROOT_TENANT_ID, "System").unwrap_err()),
            "INVALID_REQUEST"
        );
        let unknown = format!("tnt:{}", Uuid::new_v4());
        assert_eq!(
            le_name(&mut store, &unknown, "X").unwrap_err(),
            "TENANT_NOT_FOUND"
        );
        assert_eq!(
            le_code(le_name(&mut store, LC_TENANT, "   ").unwrap_err()),
            "INVALID_REQUEST"
        );
        // It is no person of its tenant, and it goes only with its tenant.
        assert!(!store.tenant_people(LC_TENANT).contains(&id));
        let err = store
            .delete_ilk(
                IlkDeleteRequest {
                    ilk_id: id.clone(),
                    ilk_type: None,
                    tenant_id: None,
                    reason: None,
                },
                1,
            )
            .unwrap_err();
        assert_eq!(le_code(err), "INVALID_ILK_TYPE");
        // ILK_GET names its hash and leaves its document to LEGAL_ENTITY_GET.
        let got = store.get_ilk_payload(&id, None).expect("got");
        assert!(got["ilk"].get("document").is_none());
        assert!(got["ilk"]["document_hash"].is_string());
    }

    #[test]
    fn positions_are_written_one_at_a_time_and_read_in_pages() {
        let mut company = le_company();
        // Nothing before the legal entity is named.
        let bare = rg_store();
        let err = bare
            .prepare_position_write(LegalEntitySetPositionRequest {
                tenant_id: LC_TENANT.to_string(),
                position: le_position("p", None, None),
            })
            .unwrap_err();
        assert_eq!(le_code(err), LEGAL_ENTITY_NOT_FOUND);

        le_example(&mut company);
        let page = le_get(&company.store, None, None);
        assert_eq!(page["name"], "Acme S.A.");
        assert_eq!(page["total"], 4);
        let ids: Vec<&str> = page["positions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "general-manager",
                "logistics",
                "sales-assistant",
                "sales-manager"
            ]
        );
        assert!(page.get("next_cursor").is_none());
        // One at a time, by id, to the end.
        let mut cursor: Option<String> = None;
        let mut read = Vec::new();
        loop {
            let page = le_get(&company.store, Some(1), cursor.as_deref());
            read.push(page["positions"][0]["id"].as_str().unwrap().to_string());
            match page.get("next_cursor").and_then(Value::as_str) {
                Some(next) => cursor = Some(next.to_string()),
                None => break,
            }
        }
        assert_eq!(read, ids);
        let err = company
            .store
            .legal_entity_page(&LegalEntityGetRequest {
                tenant_id: LC_TENANT.to_string(),
                limit: None,
                cursor: Some(json!("Not An Id")),
            })
            .unwrap_err();
        assert_eq!(le_code(err), mesh_reply::INVALID_CURSOR);

        // Replaced whole: its responsibilities as written, its texts trimmed.
        let mut assistant = le_position(
            "sales-assistant",
            Some("sales-manager"),
            Some(&company.laura),
        );
        assistant["responsibilities"] = json!([{
            "id": "sales", "text": "  Sales: clients, quotes\nand orders ",
            "limits": "Discounts up to 5%", "approver": null
        }, {"id": "returns", "text": "Returns", "limits": null}]);
        assert!(!le_set(&mut company.store, assistant).unwrap());
        let page = le_get(&company.store, None, Some("logistics"));
        assert_eq!(page["positions"][0]["id"], "sales-assistant");
        assert_eq!(
            page["positions"][0]["responsibilities"],
            json!([{"id": "sales", "text": "Sales: clients, quotes\nand orders",
                    "limits": "Discounts up to 5%", "approver": null},
                   {"id": "returns", "text": "Returns", "limits": "", "approver": null}])
        );
    }

    #[test]
    fn identity_refuses_a_position_that_breaks_the_rules() {
        let mut company = le_company();
        le_example(&mut company);
        let LeCompany {
            store,
            marta,
            laura,
            olga,
            contact,
            ..
        } = &mut company;
        let before = store.clone();
        let refused = |store: &mut IdentityStore, position: Value| {
            le_code(le_set(store, position).unwrap_err())
        };

        // Out of its form.
        assert_eq!(
            refused(store, le_position("Sales", None, None)),
            INVALID_POSITION
        );
        let mut extra = le_position("x", None, None);
        extra["salary"] = json!(1);
        assert_eq!(refused(store, extra), INVALID_POSITION);
        let mut forgotten = le_position("x", None, None);
        forgotten.as_object_mut().unwrap().remove("holder");
        assert_eq!(refused(store, forgotten), INVALID_POSITION);
        let mut channels = le_position("x", None, Some(marta.as_str()));
        channels["holder"]["contact_channels"] = json!(["email", "fax"]);
        assert_eq!(refused(store, channels), INVALID_POSITION);
        // What it names of the rest.
        assert_eq!(
            refused(store, le_position("x", Some("nobody"), None)),
            REPORTS_TO_UNKNOWN
        );
        assert_eq!(
            refused(
                store,
                le_position(
                    "general-manager",
                    Some("sales-assistant"),
                    Some(marta.as_str())
                )
            ),
            REPORTS_IN_A_CYCLE
        );
        let mut taken = le_position("x", None, None);
        taken["responsibilities"] = json!([{"id": "r-logistics", "text": "Stock"}]);
        assert_eq!(refused(store, taken), RESPONSIBILITY_ID_TAKEN);
        let mut approver = le_position("x", None, None);
        approver["responsibilities"] = json!([{"id": "r-x", "text": "Stock", "approver": "board"}]);
        assert_eq!(refused(store, approver), APPROVER_UNKNOWN);
        // The holder: a registered person of the tenant, never a contact or another tenant's.
        for holder in [contact.as_str(), olga.as_str()] {
            assert_eq!(
                refused(
                    store,
                    le_position("x", Some("general-manager"), Some(holder))
                ),
                HOLDER_NOT_A_MEMBER
            );
        }
        // An ED with no filled position above.
        assert_eq!(
            refused(store, le_position("x", None, Some(laura.as_str()))),
            ED_WITHOUT_BOSS
        );
        // Each failure named, the first's code.
        let err = le_set(store, le_position("x", Some("nobody"), Some(olga.as_str()))).unwrap_err();
        let (code, detail) = ed_refusal(err);
        assert_eq!(code, REPORTS_TO_UNKNOWN);
        assert!(detail.contains(HOLDER_NOT_A_MEMBER), "{detail}");
        // Too large: past 1 MiB, whole.
        let mut large = le_position("x", None, None);
        large["responsibilities"] = Value::Array(
            (0..600)
                .map(|i| json!({"id": format!("big-{i}"), "text": "t".repeat(2000)}))
                .collect(),
        );
        assert_eq!(refused(store, large), LEGAL_ENTITY_TOO_LARGE);
        // None of it changed anything.
        assert_eq!(store.ilks, before.ilks);
    }

    #[test]
    fn a_position_may_be_vacated_while_an_ed_keeps_a_boss_above() {
        let mut company = le_company();
        le_example(&mut company);
        let store = &mut company.store;
        // Juan leaves sales: Laura's boss is Marta, the nearest filled position above.
        le_set(
            store,
            le_position("sales-manager", Some("general-manager"), None),
        )
        .expect("vacated");
        // With Marta gone too, Laura would have nobody: refused.
        let err = le_set(store, le_position("general-manager", None, None)).unwrap_err();
        assert_eq!(le_code(err), ED_WITHOUT_BOSS);
        // An ED is removed from its position at once.
        le_set(
            store,
            le_position("sales-assistant", Some("sales-manager"), None),
        )
        .expect("removed");
        le_set(store, le_position("general-manager", None, None)).expect("now it is fine");
    }

    #[test]
    fn a_holder_who_is_gone_reads_as_vacant() {
        let mut company = le_company();
        le_example(&mut company);
        let laura = company.laura.clone();
        // The ED is removed (its ILK marked): nothing refuses it, and its position reads vacant.
        company
            .store
            .delete_ilk(
                IlkDeleteRequest {
                    ilk_id: laura.clone(),
                    ilk_type: None,
                    tenant_id: None,
                    reason: None,
                },
                1,
            )
            .expect("deleted");
        let page = le_get(&company.store, None, Some("logistics"));
        assert_eq!(page["positions"][0]["id"], "sales-assistant");
        assert_eq!(page["positions"][0]["holder"], Value::Null);
        assert_eq!(page["positions"][0]["holder_gone"], json!(laura));
        // The rest of the structure is still written; the gone holder is nobody.
        le_set(
            &mut company.store,
            le_position("sales-manager", Some("general-manager"), None),
        )
        .expect("written");
        // Written again, the gone holder is refused.
        let err = le_set(
            &mut company.store,
            le_position("sales-assistant", Some("sales-manager"), Some(&laura)),
        )
        .unwrap_err();
        assert_eq!(le_code(err), HOLDER_NOT_A_MEMBER);
    }

    #[test]
    fn a_position_is_removed_only_when_nothing_depends_on_it() {
        let mut company = le_company();
        le_example(&mut company);
        let store = &mut company.store;
        assert_eq!(
            le_code(le_remove(store, "board").unwrap_err()),
            POSITION_NOT_FOUND
        );
        let (code, detail) = ed_refusal(le_remove(store, "sales-manager").unwrap_err());
        assert_eq!(code, POSITION_HAS_REPORTS);
        assert!(detail.contains("sales-assistant"), "{detail}");
        // An approver counts as well.
        let mut logistics =
            le_position("logistics", Some("general-manager"), Some(&company.carlos));
        logistics["responsibilities"] =
            json!([{"id": "r-logistics", "text": "Stock", "approver": "sales-assistant"}]);
        le_set(&mut company.store, logistics).expect("approved by the assistant");
        let store = &mut company.store;
        assert_eq!(
            le_code(le_remove(store, "sales-assistant").unwrap_err()),
            POSITION_HAS_REPORTS
        );
        le_remove(store, "logistics").expect("a leaf");
        le_remove(store, "sales-assistant").expect("now a leaf");
        assert_eq!(le_get(store, None, None)["total"], 2);
    }

    #[test]
    fn a_phone_is_its_digits_with_its_plus() {
        assert_eq!(
            phone_key(" +54 9 (11) 5555-0000 ").as_deref(),
            Some("+5491155550000")
        );
        assert_eq!(phone_key("011.4444.5555").as_deref(), Some("01144445555"));
        assert_eq!(phone_key("123456").as_deref(), Some("123456"));
        for bad in [
            "12345",
            "+1234567890123456",
            "+54 11 5555 0101 ext 2",
            "54+11",
            "",
            "++54111111",
        ] {
            assert_eq!(phone_key(bad), None, "{bad}");
        }
    }

    #[test]
    fn update_person_changes_a_name_and_the_phones_never_an_ed() {
        let mut company = le_company();
        let store = &mut company.store;
        let update = |store: &mut IdentityStore, ilk: &str, tenant: &str, body: Value| {
            let mut req = json!({"tenant_id": tenant, "ilk_id": ilk});
            for (key, value) in body.as_object().unwrap() {
                req[key] = value.clone();
            }
            let req: IlkUpdatePersonRequest = serde_json::from_value(req).expect("request");
            store.update_person(&req)
        };
        let juan = company.juan.clone();
        // An old phone in the identification goes with the first write of phones.
        store.ilks.get_mut(&juan).unwrap().identification["phone"] = json!("+54 11 0000 0000");
        let (ok, changed) = update(
            store,
            &juan,
            LC_TENANT,
            json!({"display_name": " Juan Pérez ",
                   "phones": ["+54 9 11 5555-0000", "011 4444 5555"]}),
        )
        .expect("updated");
        assert!(changed);
        assert_eq!(ok["display_name"], "Juan Pérez");
        assert_eq!(ok["phones"], json!(["+5491155550000", "01144445555"]));
        let person = &store.ilks[&juan];
        assert_eq!(person.identification["email"], "juan@acme.com");
        assert!(person.identification.get("phone").is_none());
        let phone = person
            .channels
            .iter()
            .find(|channel| channel.address == "+5491155550000")
            .expect("a channel");
        assert_eq!(phone.channel_type, PHONE_CHANNEL);
        assert_eq!(phone.scope, LC_TENANT);
        assert!(!phone.enabled);
        assert_eq!(
            phone.ich_id,
            fluxbee_sdk::stable_ich_id(PHONE_CHANNEL, "+5491155550000", LC_TENANT).unwrap()
        );
        let key = canonical_ich_key(PHONE_CHANNEL, "+5491155550000", LC_TENANT);
        assert_eq!(store.ich_lookup.get(&key), Some(&juan));
        // The same data changes nothing.
        let (_, changed) = update(
            store,
            &juan,
            LC_TENANT,
            json!({"display_name": "Juan Pérez", "phones": ["+5491155550000", "01144445555"]}),
        )
        .unwrap();
        assert!(!changed);
        // The list is whole: one left, then none.
        let (ok, changed) =
            update(store, &juan, LC_TENANT, json!({"phones": ["01144445555"]})).unwrap();
        assert!(changed);
        assert_eq!(ok["phones"], json!(["01144445555"]));
        assert_eq!(store.ich_lookup.get(&key), None);
        let (ok, changed) = update(store, &juan, LC_TENANT, json!({"phones": []})).unwrap();
        assert!(changed);
        assert_eq!(ok["phones"], json!([]));
        assert!(store.ilks[&juan]
            .channels
            .iter()
            .all(|channel| channel.channel_type != PHONE_CHANNEL));
        // A number another person of the tenant holds; no number; twice; too many.
        let carlos = company.carlos.clone();
        update(
            store,
            &carlos,
            LC_TENANT,
            json!({"phones": ["+54 11 5555 0101"]}),
        )
        .unwrap();
        let taken = update(
            store,
            &juan,
            LC_TENANT,
            json!({"phones": ["+541155550101"]}),
        );
        assert_eq!(le_code(taken.unwrap_err()), ADDRESS_TAKEN);
        for phones in [
            json!(["call me"]),
            json!(["+541155550102", "+54 11 5555 0102"]),
            json!(["1111111", "2222222", "3333333", "4444444", "5555555", "6666666"]),
            json!([""]),
        ] {
            let refused = update(store, &juan, LC_TENANT, json!({"phones": phones}));
            assert_eq!(le_code(refused.unwrap_err()), "INVALID_REQUEST");
        }
        assert!(store.ilks[&juan]
            .channels
            .iter()
            .all(|channel| channel.channel_type != PHONE_CHANNEL));
        // Never the email, never step 1's `phone`, never an ED, never another tenant's, and
        // something to change.
        for body in [
            json!({"email": "x@acme.com"}),
            json!({"phone": "+541155550000"}),
        ] {
            let mut req = json!({"tenant_id": LC_TENANT, "ilk_id": juan});
            req.as_object_mut()
                .unwrap()
                .extend(body.as_object().unwrap().clone());
            assert!(serde_json::from_value::<IlkUpdatePersonRequest>(req).is_err());
        }
        let laura = company.laura.clone();
        assert_eq!(
            le_code(update(store, &laura, LC_TENANT, json!({"display_name": "L"})).unwrap_err()),
            PERSON_IS_AN_ED
        );
        assert_eq!(
            update(
                store,
                &company.olga.clone(),
                LC_TENANT,
                json!({"display_name": "O"})
            )
            .unwrap_err(),
            "ILK_TENANT_MISMATCH"
        );
        assert_eq!(
            le_code(update(store, &juan, LC_TENANT, json!({})).unwrap_err()),
            "INVALID_REQUEST"
        );
        let contact = company.contact.clone();
        assert_eq!(
            le_code(update(store, &contact, LC_TENANT, json!({"display_name": "C"})).unwrap_err()),
            "INVALID_REQUEST"
        );
    }

    #[test]
    fn a_full_sync_chunk_is_bounded_by_its_bytes() {
        let mut company = le_company();
        le_example(&mut company);
        let store = &company.store;
        let ilks = store.ilks.len();
        // By items alone, every record in one chunk; with a small bound, a chunk per record or so,
        // and every record still there.
        assert_eq!(store.build_full_sync_chunks(1_000, usize::MAX).len(), 1);
        let chunks = store.build_full_sync_chunks(1_000, 1);
        assert_eq!(chunks.len(), ilks);
        assert!(chunks.iter().all(|chunk| chunk.ilks.len() <= 1));
        let rebuilt = IdentityStore::from_full_sync_chunks(&chunks).expect("rebuilt");
        assert_eq!(rebuilt.ilks, store.ilks);
    }

    /// The legal entity's writes and ILK_UPDATE_PERSON are the motherbee's SY.admin's alone, on the
    /// primary; LEGAL_ENTITY_GET is any SY.admin's, on any replica.
    #[test]
    fn only_sy_admin_at_motherbee_writes_the_legal_entity() {
        let primary = IdentityRuntime::new(
            &test_hive(Some("SY.frontdesk.gov@motherbee")),
            PathBuf::from("/tmp"),
            true,
            None,
        );
        for (action, response) in [
            (MSG_LEGAL_ENTITY_SET, MSG_LEGAL_ENTITY_SET_RESPONSE),
            (
                MSG_LEGAL_ENTITY_SET_POSITION,
                MSG_LEGAL_ENTITY_SET_POSITION_RESPONSE,
            ),
            (
                MSG_LEGAL_ENTITY_REMOVE_POSITION,
                MSG_LEGAL_ENTITY_REMOVE_POSITION_RESPONSE,
            ),
            (MSG_ILK_UPDATE_PERSON, MSG_ILK_UPDATE_PERSON_RESPONSE),
        ] {
            assert!(primary.is_authorized(action, Some("SY.admin@motherbee")));
            for caller in [
                None,
                Some("SY.admin@worker1"),
                Some("SY.architect@motherbee"),
                Some("SY.cloud@motherbee"),
                Some("SY.deploy@motherbee"),
                Some("AI.ed4qm7k2xa@worker1"),
            ] {
                assert!(
                    !primary.is_authorized(action, caller),
                    "{action} {caller:?}"
                );
            }
            assert!(action_requires_primary(action));
            assert!(!is_lifecycle_action(action));
            assert_eq!(response_name(action), response);
        }
        assert!(primary.is_authorized(MSG_LEGAL_ENTITY_GET, Some("SY.admin@motherbee")));
        // SY.admin@ is same-hive only (F-07): another hive's admin reads nothing here.
        assert!(!primary.is_authorized(MSG_LEGAL_ENTITY_GET, Some("SY.admin@worker1")));
        assert!(!primary.is_authorized(MSG_LEGAL_ENTITY_GET, Some("SY.cloud@motherbee")));
        assert!(!action_requires_primary(MSG_LEGAL_ENTITY_GET));
        assert_eq!(
            response_name(MSG_LEGAL_ENTITY_GET),
            MSG_LEGAL_ENTITY_GET_RESPONSE
        );
    }

    #[test]
    fn a_legal_entitys_file_is_named_apart_from_a_persons() {
        let ilk = "ilk:2b7c0e8a-5d2f-4f11-9a3e-0c4b8f6d1e27";
        let hash = "0123456789abcdef".repeat(4);
        assert_eq!(
            document_file_name(LEGAL_ENTITY_FILE_PREFIX, ilk, &hash).as_deref(),
            Some("legal-2b7c0e8a-5d2f-4f11-9a3e-0c4b8f6d1e27_0123456789abcdef.json")
        );
        assert_eq!(
            document_file_name(PERSON_FILE_PREFIX, ilk, &hash).as_deref(),
            Some("person-2b7c0e8a-5d2f-4f11-9a3e-0c4b8f6d1e27_0123456789abcdef.json")
        );
        assert!(document_file_name(LEGAL_ENTITY_FILE_PREFIX, ilk, "short").is_none());
    }
}
